//! Pure half of the web accessibility mirror: turns the engine's
//! [`AccessibilityTree`] into a description of DOM elements and plans the
//! smallest set of operations that brings the previous DOM to the new tree.
//! Nothing here touches the browser, so the role mapping, the ARIA attributes
//! and the incremental diff are unit-tested on the desktop.
//!
//! Mapping (engine -> DOM):
//!
//! | Engine | DOM |
//! |---|---|
//! | `role` | `role="..."` on a `div` (see [`aria_role`]) |
//! | `label` | `aria-label`, or the element's text for static text, headings and live regions |
//! | `value` (textbox) | the element's text (already redacted for passwords) |
//! | `toggled` | `aria-checked` (checkbox, switch, radio, menu item) or `aria-pressed` (button) |
//! | `selected` | `aria-selected` (tab, option, cell, item) |
//! | `expanded` | `aria-expanded` (+ `aria-haspopup=listbox` on combo boxes) |
//! | `busy` | `aria-busy="true"` |
//! | `live` / `Status` / `Alert` | announced through persistent live regions, see [`announcements`] |
//! | `level` | `aria-level` |
//! | `range` | `aria-valuenow`, `aria-valuemin`, `aria-valuemax`, `aria-orientation` |
//! | `is_disabled` / `is_invalid` | `aria-disabled` / `aria-invalid` |
//! | `description` | `aria-description` |
//! | `active_descendant` | `aria-activedescendant` (element id of the target) |
//! | `is_focusable` / `is_focused` | `tabindex` `-1` / `0` (roving: only the focused one is a tab stop) |
//! | `bounds` | `left/top/width/height` relative to the parent element |
//! | `link_url` | the element is an `<a href>`: the browser's own link actions (Ctrl+Enter, Shift+Enter, the context menu) work on it |
use iron_semantics::accessibility::{
    AccessibilityRole, AccessibilityTree, AccessibleCurrent, AccessibleHasPopup, AccessibleLive,
    AccessibleNode, AccessibleOrientation, AccessibleSort, AccessibleToggled, SemanticAction,
};
use iron_semantics::geometry::LayoutRect;
use iron_semantics::id::WidgetId;
use std::collections::HashMap;

/// DOM `id` of the element mirroring `id`; also what `aria-activedescendant`
/// points at.
pub fn dom_id(id: WidgetId) -> String {
    format!("iron-a11y-{}", id.0)
}

/// WAI-ARIA role for an engine role, or `None` for generic content. Read from
/// the role table in `iron-semantics`: there is no wildcard arm, so a
/// role added to the table is mapped by its own row.
pub fn aria_role(role: AccessibilityRole) -> Option<&'static str> {
    role.aria()
}

/// Roles whose name is their text (read in place), not an `aria-label`.
fn named_by_content(role: AccessibilityRole) -> bool {
    role.is_named_by_content()
}

/// Everything the DOM needs to know about one element.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementSpec {
    /// `role` attribute.
    pub role: Option<&'static str>,
    /// Text content of the element (a single text node).
    pub text: Option<String>,
    /// Other attributes (`aria-*`, `tabindex`), sorted by name.
    pub attrs: Vec<(&'static str, String)>,
    /// Position and size relative to the parent element, CSS pixels.
    pub rect: [i32; 4],
    /// The element can take keyboard focus.
    pub focusable: bool,
    /// Click means activate (otherwise it means focus).
    pub activatable: bool,
    /// The node steps with arrows (a range).
    pub range: bool,
    /// Announced politely or assertively when it appears or its text changes.
    pub live: Option<AccessibleLive>,
    /// The link address; the element is then an `<a>` (also in
    /// `attrs` as `href`).
    pub href: Option<String>,
}

fn px(v: f32) -> i32 {
    if v.is_finite() {
        v.round().clamp(-1.0e6, 1.0e6) as i32
    } else {
        0
    }
}

/// Number as short text (`50`, `0.25`).
pub fn number(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    if v == v.trunc() && v.abs() < 1.0e15 {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

fn push(attrs: &mut Vec<(&'static str, String)>, name: &'static str, value: impl Into<String>) {
    attrs.push((name, value.into()));
}

/// Description of the element for `node`. `parent` is the parent node's
/// bounds (the element is positioned relative to it).
pub fn element_spec(node: &AccessibleNode, parent: Option<LayoutRect>) -> ElementSpec {
    use AccessibilityRole as R;
    let role = aria_role(node.role);
    let mut attrs: Vec<(&'static str, String)> = Vec::new();
    let by_content = named_by_content(node.role);
    let label = node.label.clone().filter(|l| !l.is_empty());
    let mut text = None;
    if by_content {
        // A status keeps its message in the value when there is no label.
        text = label.clone().or_else(|| node.value.clone());
    } else if node.role == R::TextField {
        text = node.value.clone().filter(|v| !v.is_empty());
        if let Some(label) = &label {
            push(&mut attrs, "aria-label", label.as_str());
        }
    } else if let Some(label) = &label {
        push(&mut attrs, "aria-label", label.as_str());
    }

    // State. Checked-style roles take `toggled` (or `selected`); a plain button
    // with `toggled` is a toggle button.
    let checked_role = node.role.is_checked_style();
    match (node.toggled, node.selected) {
        (Some(t), _) => {
            let v = match t {
                AccessibleToggled::True => "true",
                AccessibleToggled::False => "false",
                AccessibleToggled::Mixed => "mixed",
            };
            push(
                &mut attrs,
                if checked_role {
                    "aria-checked"
                } else {
                    "aria-pressed"
                },
                v,
            );
        }
        (None, Some(sel)) if matches!(node.role, R::CheckBox | R::Switch | R::RadioButton) => {
            push(&mut attrs, "aria-checked", sel.to_string());
        }
        _ => {}
    }
    if let Some(sel) = node.selected {
        if matches!(
            node.role,
            R::Tab | R::ListBoxOption | R::GridCell | R::ListItem
        ) {
            push(&mut attrs, "aria-selected", sel.to_string());
        }
    }
    if let Some(expanded) = node.expanded {
        push(&mut attrs, "aria-expanded", expanded.to_string());
    }
    // A region still loading (skeleton, blocked UI).
    if node.busy {
        push(&mut attrs, "aria-busy", "true");
    }
    // Modal dialogs and nodes hidden from assistive technology.
    if node.modal {
        push(&mut attrs, "aria-modal", "true");
    }
    if node.hidden {
        push(&mut attrs, "aria-hidden", "true");
    }
    if let Some(popup) = node.has_popup {
        push(
            &mut attrs,
            "aria-haspopup",
            match popup {
                AccessibleHasPopup::Menu => "menu",
                AccessibleHasPopup::ListBox => "listbox",
                AccessibleHasPopup::Tree => "tree",
                AccessibleHasPopup::Grid => "grid",
                AccessibleHasPopup::Dialog => "dialog",
            },
        );
    } else if node.role == R::ComboBox {
        push(&mut attrs, "aria-haspopup", "listbox");
    }
    // Sets, tables and forms.
    if let Some(sort) = node.sort {
        push(
            &mut attrs,
            "aria-sort",
            match sort {
                AccessibleSort::Ascending => "ascending",
                AccessibleSort::Descending => "descending",
                AccessibleSort::Other => "other",
            },
        );
    }
    if let Some(current) = node.current {
        push(
            &mut attrs,
            "aria-current",
            match current {
                AccessibleCurrent::True => "true",
                AccessibleCurrent::Page => "page",
                AccessibleCurrent::Step => "step",
                AccessibleCurrent::Location => "location",
                AccessibleCurrent::Date => "date",
                AccessibleCurrent::Time => "time",
            },
        );
    }
    if let Some(pos) = node.pos_in_set {
        push(&mut attrs, "aria-posinset", pos.to_string());
    }
    if let Some(size) = node.set_size {
        push(&mut attrs, "aria-setsize", size.to_string());
    }
    if node.multiselectable {
        push(&mut attrs, "aria-multiselectable", "true");
    }
    if node.required {
        push(&mut attrs, "aria-required", "true");
    }
    if let Some(v) = node.row_index {
        push(&mut attrs, "aria-rowindex", (v + 1).to_string());
    }
    if let Some(v) = node.column_index {
        push(&mut attrs, "aria-colindex", (v + 1).to_string());
    }
    if let Some(v) = node.row_span {
        push(&mut attrs, "aria-rowspan", v.to_string());
    }
    if let Some(v) = node.column_span {
        push(&mut attrs, "aria-colspan", v.to_string());
    }
    if !node.controls.is_empty() {
        let ids: Vec<String> = node.controls.iter().map(|id| dom_id(*id)).collect();
        push(&mut attrs, "aria-controls", ids.join(" "));
    }
    if node.role == R::Dialog {
        push(&mut attrs, "aria-modal", "true");
    }
    if let Some(level) = node.level {
        push(&mut attrs, "aria-level", level.to_string());
    }
    if let Some(range) = node.range {
        push(&mut attrs, "aria-valuenow", number(range.value));
        // An unbounded side has no attribute.
        if let Some(min) = range.min_bound() {
            push(&mut attrs, "aria-valuemin", number(min));
        }
        if let Some(max) = range.max_bound() {
            push(&mut attrs, "aria-valuemax", number(max));
        }
        if let Some(value) = node.value.as_ref().filter(|v| !v.is_empty()) {
            push(&mut attrs, "aria-valuetext", value.as_str());
        }
    }
    if let Some(orientation) = node.orientation {
        push(
            &mut attrs,
            "aria-orientation",
            match orientation {
                AccessibleOrientation::Horizontal => "horizontal",
                AccessibleOrientation::Vertical => "vertical",
            },
        );
    } else if matches!(
        node.role,
        R::Slider | R::ScrollBar | R::Splitter | R::ProgressBar
    ) {
        let horizontal = node.bounds.width >= node.bounds.height;
        push(
            &mut attrs,
            "aria-orientation",
            if horizontal { "horizontal" } else { "vertical" },
        );
    }
    if node.role == R::TextField {
        if node.multiline || node.text.as_ref().is_some_and(|t| !t.line_runs.is_empty()) {
            push(&mut attrs, "aria-multiline", "true");
        }
        if let Some(t) = &node.text {
            if t.readonly {
                push(&mut attrs, "aria-readonly", "true");
            }
        }
        if node.is_password {
            // The engine already redacted the value; this tells the AT why.
            push(&mut attrs, "aria-roledescription", "password");
        }
    }
    if node.is_disabled {
        push(&mut attrs, "aria-disabled", "true");
    }
    if node.is_invalid {
        push(&mut attrs, "aria-invalid", "true");
    }
    if let Some(description) = node.description.as_ref().filter(|d| !d.is_empty()) {
        push(&mut attrs, "aria-description", description.as_str());
    }
    if let Some(keys) = node.key_shortcuts.as_ref().filter(|k| !k.is_empty()) {
        push(&mut attrs, "aria-keyshortcuts", keys.as_str());
    }
    if let Some(active) = node.active_descendant {
        push(&mut attrs, "aria-activedescendant", dom_id(active));
    }
    let href = node.link_url.clone().filter(|u| !u.is_empty());
    if let Some(href) = &href {
        push(&mut attrs, "href", href.as_str());
    }
    let focusable = node.is_focusable && !node.is_disabled;
    if focusable {
        push(
            &mut attrs,
            "tabindex",
            if node.is_focused { "0" } else { "-1" },
        );
    }
    // Live regions are announced by the persistent announcers (see
    // `announcements`): a region created together with its text is often not
    // read. The mirrored element is kept quiet so nothing is read twice.
    let live = match (node.role, node.live) {
        (_, Some(AccessibleLive::Off)) => None,
        (_, Some(l)) => Some(l),
        (role, None) => role.default_live(),
    };
    if live.is_some() || node.role.default_live().is_some() {
        push(&mut attrs, "aria-live", "off");
    }
    attrs.sort_by_key(|(name, _)| *name);

    let (ox, oy) = parent.map_or((0.0, 0.0), |p| (p.x, p.y));
    ElementSpec {
        role,
        text,
        attrs,
        rect: [
            px(node.bounds.x - ox),
            px(node.bounds.y - oy),
            px(node.bounds.width).max(0),
            px(node.bounds.height).max(0),
        ],
        focusable,
        activatable: node.activates(),
        range: node.range.is_some() && !matches!(node.role, R::ProgressBar),
        live,
        href,
    }
}

/// What the DOM holds, keyed by engine id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    /// Spec of every element.
    pub specs: HashMap<WidgetId, ElementSpec>,
    /// Parent of every element (`None` for the root).
    pub parents: HashMap<WidgetId, Option<WidgetId>>,
    /// Ordered children, per parent. `None` is the overlay root.
    pub children: HashMap<Option<WidgetId>, Vec<WidgetId>>,
    /// Focusable elements in document order (the Tab order of the overlay).
    pub focus_order: Vec<WidgetId>,
    /// The element that has keyboard focus in the engine.
    pub focused: Option<WidgetId>,
}

impl Snapshot {
    /// Builds the snapshot of `tree`. Nodes unreachable from the root are
    /// dropped; a node reachable twice keeps its first position.
    pub fn from_tree(tree: &AccessibilityTree) -> Self {
        let mut snap = Snapshot::default();
        let Some(root) = &tree.root else {
            return snap;
        };
        let mut stack = vec![(root.id, None::<WidgetId>)];
        // Iterative pre-order walk; children are pushed in reverse so they pop
        // in tree order.
        while let Some((id, parent)) = stack.pop() {
            if snap.parents.contains_key(&id) {
                continue;
            }
            let Some(node) = tree.nodes.get(&id) else {
                continue;
            };
            let parent_bounds = parent.and_then(|p| tree.nodes.get(&p)).map(|n| n.bounds);
            let spec = element_spec(node, parent_bounds);
            if spec.focusable {
                snap.focus_order.push(id);
            }
            if node.is_focused && spec.focusable {
                snap.focused = Some(id);
            }
            snap.specs.insert(id, spec);
            snap.parents.insert(id, parent);
            snap.children.entry(parent).or_default().push(id);
            if let Some(kids) = tree.children.get(&id) {
                for kid in kids.iter().rev() {
                    stack.push((*kid, Some(id)));
                }
            }
        }
        // Nothing focused in the engine: the first focusable element is the
        // tab stop, so Tab from the browser enters the overlay.
        if snap.focused.is_none() {
            if let Some(spec) = snap
                .focus_order
                .first()
                .and_then(|first| snap.specs.get_mut(first))
            {
                if let Some(slot) = spec.attrs.iter_mut().find(|(n, _)| *n == "tabindex") {
                    slot.1 = "0".into();
                }
            }
        }
        snap
    }

    /// Next/previous focusable element, wrapping never: `None` at the ends.
    pub fn neighbour(&self, from: WidgetId, backwards: bool) -> Option<WidgetId> {
        let at = self.focus_order.iter().position(|id| *id == from)?;
        if backwards {
            at.checked_sub(1)
                .and_then(|i| self.focus_order.get(i).copied())
        } else {
            self.focus_order.get(at + 1).copied()
        }
    }
}

/// One step of the plan, in the order to run them: removals, creations (parents
/// before children), updates, then child reorders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// Drop the element (its descendants have their own `Remove`).
    Remove(WidgetId),
    /// Create the element and append it to `parent` (reordered later).
    Create(WidgetId, Option<WidgetId>),
    /// Apply the new spec of an element that changed.
    Update(WidgetId),
    /// The ordered child list of `parent` changed: reconcile the DOM.
    SetChildren(Option<WidgetId>),
}

/// Operations that turn `old` into `new`. Unchanged elements cost nothing but
/// a comparison; a whole identical tree plans nothing.
pub fn plan(old: &Snapshot, new: &Snapshot) -> Vec<Op> {
    let mut ops = Vec::new();
    // Removals first so ids can be reused under another parent.
    let mut removed: Vec<WidgetId> = old
        .specs
        .keys()
        .filter(|id| !new.specs.contains_key(id))
        .copied()
        .collect();
    removed.sort_by_key(|id| id.0);
    ops.extend(removed.into_iter().map(Op::Remove));
    // Creations and updates follow document order of the new tree.
    let mut order = Vec::with_capacity(new.specs.len());
    let mut stack: Vec<WidgetId> = new
        .children
        .get(&None)
        .map(|c| c.iter().rev().copied().collect())
        .unwrap_or_default();
    while let Some(id) = stack.pop() {
        order.push(id);
        if let Some(kids) = new.children.get(&Some(id)) {
            stack.extend(kids.iter().rev().copied());
        }
    }
    let mut parents_to_fix: Vec<Option<WidgetId>> = Vec::new();
    for id in &order {
        match old.specs.get(id) {
            None => ops.push(Op::Create(*id, new.parents.get(id).copied().flatten())),
            // A `div` that becomes an `<a>` (or back) is a new element;
            // its children move into it.
            Some(old_spec)
                if new
                    .specs
                    .get(id)
                    .is_some_and(|spec| spec.href.is_some() != old_spec.href.is_some()) =>
            {
                ops.push(Op::Remove(*id));
                ops.push(Op::Create(*id, new.parents.get(id).copied().flatten()));
                parents_to_fix.push(Some(*id));
                parents_to_fix.push(new.parents.get(id).copied().flatten());
            }
            Some(old_spec) => {
                if new.specs.get(id).is_some_and(|spec| old_spec != spec) {
                    ops.push(Op::Update(*id));
                }
                if old.parents.get(id) != new.parents.get(id) {
                    parents_to_fix.push(new.parents.get(id).copied().flatten());
                }
            }
        }
    }
    // Creations first, then Updates are interleaved above; keep the contract by
    // stable-sorting on the phase.
    ops.sort_by_key(|op| match op {
        Op::Remove(_) => 0,
        Op::Create(..) => 1,
        Op::Update(_) => 2,
        Op::SetChildren(_) => 3,
    });
    for (parent, kids) in &new.children {
        if old.children.get(parent) != Some(kids) {
            parents_to_fix.push(*parent);
        }
    }
    parents_to_fix.sort_by_key(|p| p.map(|id| id.0));
    parents_to_fix.dedup();
    ops.extend(parents_to_fix.into_iter().map(Op::SetChildren));
    ops
}

/// A message for the persistent live regions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcement {
    /// `true` for `assertive` (alerts), `false` for `polite`.
    pub assertive: bool,
    /// The text to read.
    pub text: String,
}

/// Live-region messages caused by the change from `old` to `new`: every live
/// element that appeared with text, or whose text changed. Joined per
/// politeness, so one frame produces at most one message of each.
pub fn announcements(old: &Snapshot, new: &Snapshot) -> Vec<Announcement> {
    let mut polite = Vec::new();
    let mut assertive = Vec::new();
    let mut ids: Vec<&WidgetId> = new.specs.keys().collect();
    ids.sort_by_key(|id| id.0);
    for id in ids {
        let Some(spec) = new.specs.get(id) else {
            continue;
        };
        let Some(live) = spec.live else { continue };
        let Some(text) = spec.text.as_ref().filter(|t| !t.is_empty()) else {
            continue;
        };
        if old.specs.get(id).and_then(|o| o.text.as_ref()) == Some(text) {
            continue;
        }
        match live {
            AccessibleLive::Assertive => assertive.push(text.clone()),
            AccessibleLive::Polite => polite.push(text.clone()),
            AccessibleLive::Off => {}
        }
    }
    let mut out = Vec::new();
    if !assertive.is_empty() {
        out.push(Announcement {
            assertive: true,
            text: assertive.join(". "),
        });
    }
    if !polite.is_empty() {
        out.push(Announcement {
            assertive: false,
            text: polite.join(". "),
        });
    }
    out
}

/// Meaning of a key press inside the overlay.
#[derive(Debug, Clone, PartialEq)]
pub enum OverlayKey {
    /// Let the browser do its own thing (leave the page with Tab, shortcuts).
    Default,
    /// Hand the key to the engine canvas; `prevent` cancels the browser action.
    Forward {
        /// Whether the browser's default action is cancelled.
        prevent: bool,
    },
    /// A semantic action instead of a key (arrows on a range).
    Action(SemanticAction),
}

/// Key as the overlay sees it.
#[derive(Debug, Clone, Copy, Default)]
pub struct OverlayKeyInfo<'a> {
    /// `KeyboardEvent.key`.
    pub key: &'a str,
    /// Shift held.
    pub shift: bool,
    /// Ctrl or Meta held.
    pub command: bool,
    /// Alt held.
    pub alt: bool,
}

/// Decides what a `keydown` on the overlay element `id` means. Tab moves the
/// engine focus (which the overlay then mirrors) except at the ends of the
/// overlay's tab order, where it is left to the browser so the keyboard is not
/// trapped in the page. Arrows on a range become increment/decrement.
pub fn overlay_keydown(snap: &Snapshot, id: WidgetId, k: &OverlayKeyInfo<'_>) -> OverlayKey {
    let Some(spec) = snap.specs.get(&id) else {
        return OverlayKey::Default;
    };
    if k.key == "Tab" && !k.command && !k.alt {
        return if snap.neighbour(id, k.shift).is_none() {
            OverlayKey::Default
        } else {
            OverlayKey::Forward { prevent: true }
        };
    }
    // Ctrl+Enter and Shift+Enter on a real link are the browser's
    // (new tab, new window).
    if spec.href.is_some() && k.key == "Enter" && (k.command || k.shift) && !k.alt {
        return OverlayKey::Default;
    }
    if k.command || k.alt {
        return OverlayKey::Forward { prevent: false };
    }
    if spec.range && !k.shift {
        match k.key {
            "ArrowRight" | "ArrowUp" => return OverlayKey::Action(SemanticAction::Increment(id)),
            "ArrowLeft" | "ArrowDown" => return OverlayKey::Action(SemanticAction::Decrement(id)),
            _ => {}
        }
    }
    OverlayKey::Forward {
        prevent: !(k.key.len() > 1 && k.key.starts_with('F') && k.key[1..].parse::<u8>().is_ok()),
    }
}

/// Action for a `click` (a screen reader's "activate") on element `id`.
pub fn click_action(snap: &Snapshot, id: WidgetId) -> SemanticAction {
    if snap.specs.get(&id).is_some_and(|s| s.activatable) {
        SemanticAction::Click(id)
    } else {
        SemanticAction::Focus(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_semantics::accessibility::{AccessibleRange, AccessibleText};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> LayoutRect {
        LayoutRect::new(x, y, w, h)
    }
    fn id(n: u64) -> WidgetId {
        WidgetId(n)
    }
    fn node(n: u64, role: AccessibilityRole, r: LayoutRect) -> AccessibleNode {
        AccessibleNode::new(id(n), role, r)
    }
    fn attr<'a>(spec: &'a ElementSpec, name: &str) -> Option<&'a str> {
        spec.attrs
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    }
    fn tree_of(nodes: Vec<(AccessibleNode, Option<u64>)>) -> AccessibilityTree {
        let mut tree = AccessibilityTree::new();
        for (n, parent) in nodes {
            tree.insert_node(n, parent.map(id));
        }
        tree
    }

    #[test]
    fn every_engine_role_has_an_aria_role_except_plain_text_and_the_window() {
        use AccessibilityRole as R;
        let expected = [
            (R::Window, None),
            (R::Dialog, Some("dialog")),
            (R::Button, Some("button")),
            (R::CheckBox, Some("checkbox")),
            (R::RadioButton, Some("radio")),
            (R::Switch, Some("switch")),
            (R::TextField, Some("textbox")),
            (R::Tab, Some("tab")),
            (R::TabList, Some("tablist")),
            (R::TabPanel, Some("tabpanel")),
            (R::Splitter, Some("separator")),
            (R::Menu, Some("menu")),
            (R::MenuItem, Some("menuitem")),
            (R::List, Some("list")),
            (R::ListItem, Some("listitem")),
            (R::StaticText, None),
            (R::ProgressBar, Some("progressbar")),
            (R::Slider, Some("slider")),
            (R::Group, Some("group")),
            (R::RadioGroup, Some("radiogroup")),
            (R::Heading, Some("heading")),
            (R::Link, Some("link")),
            (R::Image, Some("img")),
            (R::ComboBox, Some("combobox")),
            (R::ListBox, Some("listbox")),
            (R::ListBoxOption, Some("option")),
            (R::Toolbar, Some("toolbar")),
            (R::Tooltip, Some("tooltip")),
            (R::Alert, Some("alert")),
            (R::Status, Some("status")),
            (R::Grid, Some("grid")),
            (R::GridCell, Some("gridcell")),
            (R::ScrollBar, Some("scrollbar")),
            (R::Navigation, Some("navigation")),
        ];
        for (role, aria) in expected {
            assert_eq!(aria_role(role), aria, "{role:?}");
        }
    }

    /// TEMPORARY: the 49 `AccessibilityRole` variants, in declaration
    /// order. The enum has no list of its own yet; the role table
    /// replaces this constant. The count assertion below fails when a variant
    /// is added and not listed here.
    const TEMPORARY_ALL_ROLES: &[AccessibilityRole] = &[
        AccessibilityRole::Window,
        AccessibilityRole::Dialog,
        AccessibilityRole::Button,
        AccessibilityRole::CheckBox,
        AccessibilityRole::RadioButton,
        AccessibilityRole::Switch,
        AccessibilityRole::TextField,
        AccessibilityRole::Tab,
        AccessibilityRole::TabList,
        AccessibilityRole::TabPanel,
        AccessibilityRole::Splitter,
        AccessibilityRole::Menu,
        AccessibilityRole::MenuItem,
        AccessibilityRole::List,
        AccessibilityRole::ListItem,
        AccessibilityRole::StaticText,
        AccessibilityRole::ProgressBar,
        AccessibilityRole::Slider,
        AccessibilityRole::Group,
        AccessibilityRole::RadioGroup,
        AccessibilityRole::Heading,
        AccessibilityRole::Link,
        AccessibilityRole::Image,
        AccessibilityRole::ComboBox,
        AccessibilityRole::ListBox,
        AccessibilityRole::ListBoxOption,
        AccessibilityRole::Toolbar,
        AccessibilityRole::Tooltip,
        AccessibilityRole::Alert,
        AccessibilityRole::Status,
        AccessibilityRole::Grid,
        AccessibilityRole::GridCell,
        AccessibilityRole::ScrollBar,
        AccessibilityRole::Navigation,
        AccessibilityRole::Table,
        AccessibilityRole::Row,
        AccessibilityRole::Cell,
        AccessibilityRole::ColumnHeader,
        AccessibilityRole::RowHeader,
        AccessibilityRole::Tree,
        AccessibilityRole::TreeItem,
        AccessibilityRole::TreeGrid,
        AccessibilityRole::SpinButton,
        AccessibilityRole::Meter,
        AccessibilityRole::Disclosure,
        AccessibilityRole::MenuBar,
        AccessibilityRole::MenuItemCheckBox,
        AccessibilityRole::MenuItemRadio,
        AccessibilityRole::Separator,
    ];

    /// A role must not fall into the `_ => "group"` arm of
    /// `aria_role`. Only `Group` may be a generic group. Fails today for
    /// `Window`, which the web publishes as an extra group.
    #[test]
    fn every_engine_role_has_its_own_aria_role_and_not_a_generic_group() {
        assert_eq!(
            TEMPORARY_ALL_ROLES.len(),
            49,
            "a variant of AccessibilityRole is missing from the list"
        );
        let generic: Vec<String> = TEMPORARY_ALL_ROLES
            .iter()
            .copied()
            .filter(|&role| aria_role(role) == Some("group") && role != AccessibilityRole::Group)
            .map(|role| format!("{role:?}"))
            .collect();
        assert!(
            generic.is_empty(),
            "roles published as a generic group: {}",
            generic.join(", ")
        );
    }

    #[test]
    fn r9_roles_and_fields_reach_the_dom() {
        use AccessibilityRole as R;
        for (role, aria) in [
            (R::Table, "table"),
            (R::Row, "row"),
            (R::Cell, "cell"),
            (R::ColumnHeader, "columnheader"),
            (R::RowHeader, "rowheader"),
            (R::Tree, "tree"),
            (R::TreeItem, "treeitem"),
            (R::TreeGrid, "treegrid"),
            (R::SpinButton, "spinbutton"),
            (R::Meter, "meter"),
            (R::Disclosure, "button"),
            (R::MenuBar, "menubar"),
            (R::MenuItemCheckBox, "menuitemcheckbox"),
            (R::MenuItemRadio, "menuitemradio"),
            (R::Separator, "separator"),
        ] {
            assert_eq!(aria_role(role), Some(aria), "{role:?}");
        }
        let target = id(9);
        let n = node(1, R::ColumnHeader, rect(0.0, 0.0, 10.0, 10.0))
            .with_sort(AccessibleSort::Ascending)
            .with_current(AccessibleCurrent::Page)
            .with_position(2, 5)
            .with_multiselectable(true)
            .with_required(true)
            .with_cell(0, 3)
            .with_span(1, 2)
            .with_controls(vec![target])
            .with_has_popup(AccessibleHasPopup::Menu);
        let spec = element_spec(&n, None);
        for (name, value) in [
            ("aria-sort", "ascending"),
            ("aria-current", "page"),
            ("aria-posinset", "2"),
            ("aria-setsize", "5"),
            ("aria-multiselectable", "true"),
            ("aria-required", "true"),
            ("aria-rowindex", "1"),
            ("aria-colindex", "4"),
            ("aria-rowspan", "1"),
            ("aria-colspan", "2"),
            ("aria-controls", "iron-a11y-9"),
            ("aria-haspopup", "menu"),
        ] {
            assert_eq!(attr(&spec, name), Some(value), "{name}");
        }
        let field = node(2, R::TextField, rect(0.0, 0.0, 10.0, 10.0)).with_multiline(true);
        assert_eq!(
            attr(&element_spec(&field, None), "aria-multiline"),
            Some("true")
        );
    }

    #[test]
    fn a_button_is_named_by_aria_label_and_has_a_roving_tab_stop() {
        let mut b = node(2, AccessibilityRole::Button, rect(10.0, 20.0, 80.0, 40.0))
            .with_label("Save")
            .with_focusable(true);
        let spec = element_spec(&b, Some(rect(0.0, 0.0, 100.0, 100.0)));
        assert_eq!(spec.role, Some("button"));
        assert_eq!(attr(&spec, "aria-label"), Some("Save"));
        assert_eq!(attr(&spec, "tabindex"), Some("-1"));
        assert_eq!(spec.rect, [10, 20, 80, 40]);
        assert!(spec.focusable && spec.activatable && spec.text.is_none());
        b.is_focused = true;
        assert_eq!(attr(&element_spec(&b, None), "tabindex"), Some("0"));
        b.is_disabled = true;
        let spec = element_spec(&b, None);
        assert_eq!(attr(&spec, "aria-disabled"), Some("true"));
        assert_eq!(attr(&spec, "tabindex"), None);
        assert!(!spec.focusable);
    }

    #[test]
    fn position_is_relative_to_the_parent() {
        let child = node(3, AccessibilityRole::Button, rect(110.0, 25.0, 30.0, 10.0));
        let spec = element_spec(&child, Some(rect(100.0, 20.0, 200.0, 200.0)));
        assert_eq!(spec.rect, [10, 5, 30, 10]);
    }

    #[test]
    fn toggles_checks_and_selection_use_the_right_attributes() {
        let check = node(1, AccessibilityRole::CheckBox, rect(0.0, 0.0, 10.0, 10.0))
            .with_toggled(AccessibleToggled::Mixed);
        assert_eq!(
            attr(&element_spec(&check, None), "aria-checked"),
            Some("mixed")
        );
        let sw = node(1, AccessibilityRole::Switch, rect(0.0, 0.0, 10.0, 10.0)).with_toggled(true);
        assert_eq!(attr(&element_spec(&sw, None), "aria-checked"), Some("true"));
        let chip =
            node(1, AccessibilityRole::Button, rect(0.0, 0.0, 10.0, 10.0)).with_toggled(false);
        let spec = element_spec(&chip, None);
        assert_eq!(attr(&spec, "aria-pressed"), Some("false"));
        assert_eq!(attr(&spec, "aria-checked"), None);
        let tab = node(1, AccessibilityRole::Tab, rect(0.0, 0.0, 10.0, 10.0)).with_selected(true);
        assert_eq!(
            attr(&element_spec(&tab, None), "aria-selected"),
            Some("true")
        );
        let radio = node(
            1,
            AccessibilityRole::RadioButton,
            rect(0.0, 0.0, 10.0, 10.0),
        )
        .with_selected(true);
        assert_eq!(
            attr(&element_spec(&radio, None), "aria-checked"),
            Some("true")
        );
        let combo =
            node(1, AccessibilityRole::ComboBox, rect(0.0, 0.0, 10.0, 10.0)).with_expanded(false);
        let spec = element_spec(&combo, None);
        assert_eq!(attr(&spec, "aria-expanded"), Some("false"));
        assert_eq!(attr(&spec, "aria-haspopup"), Some("listbox"));
    }

    #[test]
    fn modal_hidden_and_orientation_are_mirrored() {
        let r = rect(0.0, 0.0, 10.0, 40.0);
        let dialog = node(1, AccessibilityRole::Dialog, r).with_modal(true);
        assert_eq!(
            attr(&element_spec(&dialog, None), "aria-modal"),
            Some("true")
        );
        let hidden = node(2, AccessibilityRole::Group, r).with_hidden(true);
        assert_eq!(
            attr(&element_spec(&hidden, None), "aria-hidden"),
            Some("true")
        );
        let plain = node(3, AccessibilityRole::Group, r);
        assert_eq!(attr(&element_spec(&plain, None), "aria-modal"), None);
        assert_eq!(attr(&element_spec(&plain, None), "aria-hidden"), None);
        assert_eq!(attr(&element_spec(&plain, None), "aria-orientation"), None);
        // A declared orientation wins over the shape.
        let slider = node(4, AccessibilityRole::Slider, r)
            .with_orientation(AccessibleOrientation::Horizontal);
        assert_eq!(
            attr(&element_spec(&slider, None), "aria-orientation"),
            Some("horizontal")
        );
        let tabs = node(5, AccessibilityRole::TabList, r)
            .with_orientation(AccessibleOrientation::Vertical);
        assert_eq!(
            attr(&element_spec(&tabs, None), "aria-orientation"),
            Some("vertical")
        );
    }

    #[test]
    fn a_busy_region_exposes_aria_busy() {
        let busy = node(1, AccessibilityRole::Group, rect(0.0, 0.0, 10.0, 10.0)).with_busy(true);
        assert_eq!(attr(&element_spec(&busy, None), "aria-busy"), Some("true"));
        let idle = node(1, AccessibilityRole::Group, rect(0.0, 0.0, 10.0, 10.0));
        assert_eq!(attr(&element_spec(&idle, None), "aria-busy"), None);
    }

    #[test]
    fn a_slider_exposes_its_range_and_orientation() {
        let slider = node(1, AccessibilityRole::Slider, rect(0.0, 0.0, 200.0, 20.0))
            .with_label("Volume")
            .with_range(AccessibleRange::new(0.25, 0.0, 1.0));
        let spec = element_spec(&slider, None);
        assert_eq!(attr(&spec, "aria-valuenow"), Some("0.25"));
        assert_eq!(attr(&spec, "aria-valuemin"), Some("0"));
        assert_eq!(attr(&spec, "aria-valuemax"), Some("1"));
        assert_eq!(attr(&spec, "aria-orientation"), Some("horizontal"));
        assert!(spec.range);
        let progress = node(
            2,
            AccessibilityRole::ProgressBar,
            rect(0.0, 0.0, 20.0, 200.0),
        )
        .with_range(AccessibleRange::new(50.0, 0.0, 100.0));
        let spec = element_spec(&progress, None);
        assert_eq!(attr(&spec, "aria-orientation"), Some("vertical"));
        assert!(!spec.range, "a progress bar is not adjustable");
    }

    #[test]
    fn text_fields_keep_the_redacted_value_and_flag_passwords() {
        let field = node(1, AccessibilityRole::TextField, rect(0.0, 0.0, 100.0, 40.0))
            .with_label("Senha")
            .with_value("•••")
            .with_password(true)
            .with_invalid(true);
        let spec = element_spec(&field, None);
        assert_eq!(spec.text.as_deref(), Some("•••"));
        assert_eq!(attr(&spec, "aria-label"), Some("Senha"));
        assert_eq!(attr(&spec, "aria-invalid"), Some("true"));
        assert_eq!(attr(&spec, "aria-roledescription"), Some("password"));
        let mut multi = node(2, AccessibilityRole::TextField, rect(0.0, 0.0, 100.0, 40.0));
        multi.text = Some(AccessibleText {
            run: id(3),
            value: "a\nb".into(),
            anchor: 0,
            focus: 0,
            readonly: true,
            line_runs: vec![id(3), id(4)],
            geometry: Vec::new(),
            anchor_affinity: Default::default(),
            focus_affinity: Default::default(),
        });
        let spec = element_spec(&multi, None);
        assert_eq!(attr(&spec, "aria-multiline"), Some("true"));
        assert_eq!(attr(&spec, "aria-readonly"), Some("true"));
    }

    #[test]
    fn headings_and_status_are_read_from_their_text() {
        let h = node(1, AccessibilityRole::Heading, rect(0.0, 0.0, 10.0, 10.0))
            .with_label("Title")
            .with_level(2);
        let spec = element_spec(&h, None);
        assert_eq!(spec.text.as_deref(), Some("Title"));
        assert_eq!(attr(&spec, "aria-level"), Some("2"));
        assert_eq!(attr(&spec, "aria-label"), None);
        let s = node(2, AccessibilityRole::Status, rect(0.0, 0.0, 10.0, 10.0))
            .with_label("Salvo")
            .with_live(AccessibleLive::Polite);
        let spec = element_spec(&s, None);
        assert_eq!(spec.live, Some(AccessibleLive::Polite));
        assert_eq!(attr(&spec, "aria-live"), Some("off"));
    }

    #[test]
    fn active_descendant_points_at_the_element_id() {
        let mut list = node(1, AccessibilityRole::ListBox, rect(0.0, 0.0, 10.0, 10.0));
        list.active_descendant = Some(id(42));
        assert_eq!(
            attr(&element_spec(&list, None), "aria-activedescendant"),
            Some("iron-a11y-42")
        );
        assert_eq!(dom_id(id(42)), "iron-a11y-42");
    }

    fn sample() -> AccessibilityTree {
        tree_of(vec![
            (
                node(1, AccessibilityRole::Window, rect(0.0, 0.0, 800.0, 600.0)),
                None,
            ),
            (
                node(2, AccessibilityRole::Button, rect(10.0, 10.0, 80.0, 40.0))
                    .with_label("A")
                    .with_focusable(true),
                Some(1),
            ),
            (
                node(3, AccessibilityRole::Button, rect(100.0, 10.0, 80.0, 40.0))
                    .with_label("B")
                    .with_focusable(true),
                Some(1),
            ),
        ])
    }

    #[test]
    fn the_first_snapshot_creates_everything_parents_first() {
        let new = Snapshot::from_tree(&sample());
        let ops = plan(&Snapshot::default(), &new);
        assert_eq!(
            ops,
            vec![
                Op::Create(id(1), None),
                Op::Create(id(2), Some(id(1))),
                Op::Create(id(3), Some(id(1))),
                Op::SetChildren(None),
                Op::SetChildren(Some(id(1))),
            ]
        );
        assert_eq!(new.focus_order, vec![id(2), id(3)]);
    }

    #[test]
    fn an_identical_tree_plans_nothing() {
        let a = Snapshot::from_tree(&sample());
        let b = Snapshot::from_tree(&sample());
        assert!(plan(&a, &b).is_empty());
    }

    #[test]
    fn one_changed_label_updates_one_element() {
        let old = Snapshot::from_tree(&sample());
        let mut tree = sample();
        if let Some(n) = tree.nodes.get_mut(&id(3)) {
            n.label = Some("C".into());
        }
        let new = Snapshot::from_tree(&tree);
        assert_eq!(plan(&old, &new), vec![Op::Update(id(3))]);
    }

    #[test]
    fn focus_moves_update_only_the_two_tab_stops() {
        let old = Snapshot::from_tree(&sample());
        let mut tree = sample();
        if let Some(n) = tree.nodes.get_mut(&id(2)) {
            n.is_focused = true;
        }
        let new = Snapshot::from_tree(&tree);
        assert_eq!(new.focused, Some(id(2)));
        // With nothing focused the first focusable is already the tab stop.
        assert_eq!(
            old.specs[&id(2)]
                .attrs
                .iter()
                .find(|(n, _)| *n == "tabindex")
                .map(|(_, v)| v.as_str()),
            Some("0")
        );
        assert!(plan(&old, &new).is_empty());
        let mut tree2 = sample();
        if let Some(n) = tree2.nodes.get_mut(&id(3)) {
            n.is_focused = true;
        }
        let newer = Snapshot::from_tree(&tree2);
        assert_eq!(
            plan(&new, &newer),
            vec![Op::Update(id(2)), Op::Update(id(3))]
        );
    }

    #[test]
    fn removed_and_reordered_children_are_planned() {
        let old = Snapshot::from_tree(&sample());
        let mut tree = sample();
        tree.nodes.remove(&id(2));
        tree.children.insert(id(1), vec![id(3)]);
        let new = Snapshot::from_tree(&tree);
        assert_eq!(
            plan(&old, &new),
            // 3 is now the first focusable element, hence the tab stop.
            vec![
                Op::Remove(id(2)),
                Op::Update(id(3)),
                Op::SetChildren(Some(id(1)))
            ]
        );
        let mut swapped = sample();
        swapped.children.insert(id(1), vec![id(3), id(2)]);
        let new = Snapshot::from_tree(&swapped);
        // The tab stop moves with the order.
        assert_eq!(
            plan(&old, &new),
            vec![
                Op::Update(id(3)),
                Op::Update(id(2)),
                Op::SetChildren(Some(id(1)))
            ]
        );
    }

    #[test]
    fn a_parent_that_moves_shifts_the_relative_position_of_its_children() {
        let old = Snapshot::from_tree(&sample());
        let mut tree = sample();
        if let Some(n) = tree.nodes.get_mut(&id(1)) {
            n.bounds = rect(0.0, 50.0, 800.0, 550.0);
        }
        let new = Snapshot::from_tree(&tree);
        let ops = plan(&old, &new);
        assert!(ops.contains(&Op::Update(id(1))));
        assert!(ops.contains(&Op::Update(id(2))));
        assert!(ops.contains(&Op::Update(id(3))));
    }

    fn live_tree(text: &str, role: AccessibilityRole) -> AccessibilityTree {
        tree_of(vec![
            (
                node(1, AccessibilityRole::Window, rect(0.0, 0.0, 10.0, 10.0)),
                None,
            ),
            (
                node(2, role, rect(0.0, 0.0, 10.0, 10.0)).with_label(text),
                Some(1),
            ),
        ])
    }

    #[test]
    fn live_regions_announce_when_they_appear_or_change() {
        let empty = Snapshot::from_tree(&tree_of(vec![(
            node(1, AccessibilityRole::Window, rect(0.0, 0.0, 10.0, 10.0)),
            None,
        )]));
        let shown = Snapshot::from_tree(&live_tree("File saved", AccessibilityRole::Status));
        assert_eq!(
            announcements(&empty, &shown),
            vec![Announcement {
                assertive: false,
                text: "File saved".into()
            }]
        );
        // Unchanged: silent.
        assert!(announcements(&shown, &shown).is_empty());
        // Changed text: announced again.
        let changed = Snapshot::from_tree(&live_tree("Network error", AccessibilityRole::Alert));
        assert_eq!(
            announcements(&shown, &changed),
            vec![Announcement {
                assertive: true,
                text: "Network error".into()
            }]
        );
        // Disappearing is silent.
        assert!(announcements(&shown, &empty).is_empty());
    }

    #[test]
    fn tab_leaves_the_overlay_at_both_ends_only() {
        let mut tree = sample();
        if let Some(n) = tree.nodes.get_mut(&id(2)) {
            n.is_focused = true;
        }
        let snap = Snapshot::from_tree(&tree);
        let tab = OverlayKeyInfo {
            key: "Tab",
            ..Default::default()
        };
        let shift_tab = OverlayKeyInfo {
            key: "Tab",
            shift: true,
            ..Default::default()
        };
        // First element: Tab moves on, Shift+Tab leaves.
        assert_eq!(
            overlay_keydown(&snap, id(2), &tab),
            OverlayKey::Forward { prevent: true }
        );
        assert_eq!(
            overlay_keydown(&snap, id(2), &shift_tab),
            OverlayKey::Default
        );
        // Last element: Tab leaves, Shift+Tab moves back.
        assert_eq!(overlay_keydown(&snap, id(3), &tab), OverlayKey::Default);
        assert_eq!(
            overlay_keydown(&snap, id(3), &shift_tab),
            OverlayKey::Forward { prevent: true }
        );
    }

    #[test]
    fn arrows_step_a_range_and_other_keys_reach_the_engine() {
        let tree = tree_of(vec![
            (
                node(1, AccessibilityRole::Window, rect(0.0, 0.0, 300.0, 100.0)),
                None,
            ),
            (
                node(2, AccessibilityRole::Slider, rect(0.0, 0.0, 200.0, 20.0))
                    .with_focusable(true)
                    .with_range(AccessibleRange::new(5.0, 0.0, 10.0)),
                Some(1),
            ),
        ]);
        let snap = Snapshot::from_tree(&tree);
        let key = |k| OverlayKeyInfo {
            key: k,
            ..Default::default()
        };
        assert_eq!(
            overlay_keydown(&snap, id(2), &key("ArrowRight")),
            OverlayKey::Action(SemanticAction::Increment(id(2)))
        );
        assert_eq!(
            overlay_keydown(&snap, id(2), &key("ArrowDown")),
            OverlayKey::Action(SemanticAction::Decrement(id(2)))
        );
        assert_eq!(
            overlay_keydown(&snap, id(2), &key("Home")),
            OverlayKey::Forward { prevent: true }
        );
        assert_eq!(
            overlay_keydown(&snap, id(2), &key("F5")),
            OverlayKey::Forward { prevent: false }
        );
        assert_eq!(
            overlay_keydown(
                &snap,
                id(2),
                &OverlayKeyInfo {
                    key: "r",
                    command: true,
                    ..Default::default()
                }
            ),
            OverlayKey::Forward { prevent: false }
        );
    }

    #[test]
    fn click_activates_buttons_and_only_focuses_other_nodes() {
        let tree = tree_of(vec![
            (
                node(1, AccessibilityRole::Window, rect(0.0, 0.0, 10.0, 10.0)),
                None,
            ),
            (
                node(2, AccessibilityRole::Button, rect(0.0, 0.0, 5.0, 5.0)).with_focusable(true),
                Some(1),
            ),
            (
                node(3, AccessibilityRole::TextField, rect(0.0, 0.0, 5.0, 5.0))
                    .with_focusable(true),
                Some(1),
            ),
        ]);
        let snap = Snapshot::from_tree(&tree);
        assert_eq!(click_action(&snap, id(2)), SemanticAction::Click(id(2)));
        assert_eq!(click_action(&snap, id(3)), SemanticAction::Focus(id(3)));
    }

    /// A node with a link address is mirrored as a real `<a href>`;
    /// gaining or losing the address recreates the element (the tag cannot
    /// change), and Ctrl+Enter or Shift+Enter on it are the browser's (new
    /// tab, new window).
    #[test]
    fn links_with_an_address_become_anchors() {
        let link = |url: Option<&str>| {
            tree_of(vec![
                (
                    node(
                        1,
                        AccessibilityRole::Navigation,
                        rect(0.0, 0.0, 100.0, 20.0),
                    ),
                    None,
                ),
                (
                    node(2, AccessibilityRole::Link, rect(0.0, 0.0, 40.0, 20.0))
                        .with_label("Home")
                        .with_focusable(true)
                        .with_link_url(url.map(str::to_owned)),
                    Some(1),
                ),
            ])
        };
        let with = Snapshot::from_tree(&link(Some("/app/")));
        let spec = &with.specs[&id(2)];
        assert_eq!(spec.href.as_deref(), Some("/app/"));
        assert_eq!(attr(spec, "href"), Some("/app/"));
        assert_eq!(spec.role, Some("link"));
        let without = Snapshot::from_tree(&link(None));
        assert_eq!(without.specs[&id(2)].href, None);
        assert_eq!(attr(&without.specs[&id(2)], "href"), None);
        let ops = plan(&without, &with);
        assert!(ops.contains(&Op::Remove(id(2))), "{ops:?}");
        assert!(ops.contains(&Op::Create(id(2), Some(id(1)))), "{ops:?}");
        assert!(ops.contains(&Op::SetChildren(Some(id(2)))), "{ops:?}");
        // Another address: an update in place.
        let other = Snapshot::from_tree(&link(Some("/app/x")));
        assert_eq!(plan(&with, &other), vec![Op::Update(id(2))]);
        let key = |key, command, shift| OverlayKeyInfo {
            key,
            shift,
            command,
            alt: false,
        };
        assert_eq!(
            overlay_keydown(&with, id(2), &key("Enter", true, false)),
            OverlayKey::Default
        );
        assert_eq!(
            overlay_keydown(&with, id(2), &key("Enter", false, true)),
            OverlayKey::Default
        );
        assert_eq!(
            overlay_keydown(&with, id(2), &key("Enter", false, false)),
            OverlayKey::Forward { prevent: true }
        );
        assert_eq!(
            overlay_keydown(&without, id(2), &key("Enter", true, false)),
            OverlayKey::Forward { prevent: false }
        );
    }

    #[test]
    fn numbers_are_short() {
        assert_eq!(number(50.0), "50");
        assert_eq!(number(0.25), "0.25");
        assert_eq!(number(0.1 + 0.2), "0.3");
        assert_eq!(number(f64::NAN), "0");
        assert_eq!(number(-3.0), "-3");
    }
}
