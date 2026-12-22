//! Test infrastructure shared by the integration files.
//!
//! Promotes the helpers of `revision_8_components.rs` (`layout`, `settle`,
//! `paint`, `click`, `key`, `counter`, `Frame`) and adds:
//!
//! * [`A11yQuery`]: queries over the semantic tree (by role, by label,
//!   focused, active descendant) and [`A11yQuery::assert_tree_valid`];
//! * [`KeyDsl`]: `press("Ctrl+Shift+P")`, `type_text` and `ime`;
//! * [`matrix`]: density × text scale (1.0 and 2.0);
//! * [`assert_idle`]: settles, confirms `tick() == false` and stable capacity
//!   of the paint buffers over 3 frames;
//! * [`snapshot_page`]: compares `layout.txt`/`scene.txt` with
//!   `tests/snapshots/<name>/` (only `UPDATE_SNAPSHOTS=1` rewrites a
//!   diverging snapshot; a missing snapshot is written on the first run).
//!
//! Usage: `mod support; use support::*;` in the test file.
#![allow(dead_code)]
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::layout::engine::LayoutBoxes;
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
use iron_engine_ui::core::interaction::WidgetHitBox;
use iron_engine_ui::core::selector::{NameMatch, Selector, SelectorError};
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::js::events::{DomEvent, DomEventKind, EventModifiers};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;

/// Wall-clock budgets are asserted only when `IRON_TIME_BUDGETS` is
/// set, so the default test run does not depend on how busy the machine is.
/// What the tests assert by default is the work (counters), not the time.
pub fn time_budgets() -> bool {
    std::env::var_os("IRON_TIME_BUDGETS").is_some()
}

pub const BACKSPACE: u32 = 8;
pub const TAB: u32 = 9;
pub const ENTER: u32 = 13;
pub const ESCAPE: u32 = 27;
pub const SPACE: u32 = 32;
pub const PAGE_UP: u32 = 33;
pub const PAGE_DOWN: u32 = 34;
pub const END: u32 = 35;
pub const HOME: u32 = 36;
pub const LEFT: u32 = 37;
pub const UP: u32 = 38;
pub const RIGHT: u32 = 39;
pub const DOWN: u32 = 40;
pub const DELETE: u32 = 46;
pub const FRAME: f32 = 1.0 / 60.0;

/// Key without modifiers.
pub fn key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl: false,
        alt: false,
    })
}

pub fn center(r: LayoutRect) -> (f32, f32) {
    (r.x + r.width * 0.5, r.y + r.height * 0.5)
}

/// Pointer-down, pointer-up and click sequence; returns the click's response.
pub fn click(w: &mut dyn Widget, rect: LayoutRect, x: f32, y: f32) -> EventResponse {
    w.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
    w.handle_event(&DomEvent::pointer_up(x, y, 0), rect);
    w.handle_event(&DomEvent::click(x, y), rect)
}

/// Lays out a single widget as the host does and returns the rectangle.
pub fn layout(w: &mut dyn Widget, width: f32, metrics: UiMetrics) -> Result<LayoutRect, String> {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(width, 800.0).with_ui_metrics(metrics);
    let node = w.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, width, 800.0)
        .map_err(|e| e.to_string())?;
    engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .ok_or_else(|| "missing layout".to_string())
}

pub fn std_layout(w: &mut dyn Widget, width: f32) -> Result<LayoutRect, String> {
    layout(w, width, UiMetrics::default())
}

/// Advances at 60 Hz until rest; returns the number of frames, or `None`.
pub fn settle(w: &mut dyn Widget) -> Option<usize> {
    (0..1200).find(|_| !w.tick(FRAME))
}

pub fn paint(
    w: &dyn Widget,
    rect: LayoutRect,
) -> (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>) {
    paint_with(w, rect, &ThemeManager::default())
}

pub fn paint_with(
    w: &dyn Widget,
    rect: LayoutRect,
    theme: &ThemeManager,
) -> (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>) {
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    w.render(rect, rect, theme, &mut prims);
    w.render_text(rect, rect, theme, &mut text);
    (prims, text)
}

/// Counter shared by callbacks (`(read handle, clone for the callback)`).
pub fn counter() -> (Rc<Cell<u32>>, Rc<Cell<u32>>) {
    let c = Rc::new(Cell::new(0));
    (c.clone(), c)
}

/// A complete frame of the tree (layout, painting, hit boxes).
#[derive(Default)]
pub struct Frame {
    pub hits: Vec<WidgetHitBox>,
    pub boxes: LayoutBoxes,
    pub instances: Vec<GpuPrimitiveInstance>,
    pub text: Vec<TextDrawCommand>,
    pub overlay_instances: Vec<GpuPrimitiveInstance>,
    pub overlay_text: Vec<TextDrawCommand>,
}

impl Frame {
    pub fn draw(root: &mut Box<dyn Widget>, width: f32, height: f32) -> Self {
        Self::draw_with(root, width, height, &ThemeManager::default())
    }

    pub fn draw_with(
        root: &mut Box<dyn Widget>,
        width: f32,
        height: f32,
        theme: &ThemeManager,
    ) -> Self {
        let mut frame = Self::default();
        let mut engine = LayoutEngine::new();
        render_widget_tree(
            root,
            &mut engine,
            &CssContext::new(width, height).with_ui_metrics(theme.ui_metrics()),
            theme,
            width,
            height,
            &mut RenderOutput::new(
                &mut frame.instances,
                &mut frame.text,
                &mut frame.overlay_instances,
                &mut frame.overlay_text,
                &mut frame.hits,
                &mut frame.boxes,
            ),
        );
        frame
    }
}

// ------------------------------------------------------------------ A11yQuery

/// Queries over the semantic tree of a widget or of a drawn root.
pub struct A11yQuery {
    pub tree: AccessibilityTree,
}

impl A11yQuery {
    /// Tree of a single widget already placed at `rect`.
    pub fn of_widget(w: &dyn Widget, rect: LayoutRect) -> Self {
        let mut boxes = LayoutBoxes::default();
        boxes.insert(w.id(), rect);
        Self {
            tree: AccessibilityTree::build_from_tree(w, &boxes),
        }
    }

    /// Tree of a root drawn by [`Frame::draw`].
    pub fn of_frame(root: &dyn Widget, frame: &Frame) -> Self {
        Self {
            tree: AccessibilityTree::build_from_tree(root, &frame.boxes),
        }
    }

    pub fn from_tree(tree: AccessibilityTree) -> Self {
        Self { tree }
    }

    fn sorted(&self) -> Vec<&AccessibleNode> {
        let mut nodes: Vec<_> = self.tree.nodes.values().collect();
        nodes.sort_by_key(|n| n.id.0);
        nodes
    }

    /// Nodes with the requested role, in creation order.
    pub fn by_role(&self, role: AccessibilityRole) -> Vec<&AccessibleNode> {
        self.sorted()
            .into_iter()
            .filter(|n| n.role == role)
            .collect()
    }

    /// First node with the exact label (case matters), in creation order. The
    /// comparison is the selector's `name==`, the one label match of the workspace.
    pub fn by_label(&self, label: &str) -> Option<&AccessibleNode> {
        let exact = NameMatch::exact(label);
        self.sorted()
            .into_iter()
            .find(|n| n.label.is_some() && exact.matches(n.label.as_deref()))
    }

    /// Nodes a selector matches (for example `role=button name=Save` or
    /// `role=list >> role=listitem nth=3`), in tree order. A text that does not
    /// parse is an error that says where and what was expected.
    pub fn select(&self, selector: &str) -> Result<Vec<&AccessibleNode>, SelectorError> {
        let found = Selector::parse(selector)?.select(&self.tree);
        Ok(found
            .iter()
            .filter_map(|id| self.tree.nodes.get(id))
            .collect())
    }

    pub fn focused(&self) -> Option<&AccessibleNode> {
        self.tree.find_focused()
    }

    /// The node `id` nests in.
    pub fn parent_of(&self, id: WidgetId) -> Option<&AccessibleNode> {
        self.tree
            .children
            .iter()
            .find(|(_, kids)| kids.contains(&id))
            .and_then(|(parent, _)| self.tree.nodes.get(parent))
    }

    /// The active descendant announced by the `owner` node.
    pub fn active_descendant_of(&self, owner: WidgetId) -> Option<&AccessibleNode> {
        let target = self.tree.nodes.get(&owner)?.active_descendant?;
        self.tree.nodes.get(&target)
    }

    /// Tree invariants: children and active descendants exist, children are not
    /// repeated and every focusable, enabled node has a name. Composites nest
    /// (APG): an option sits inside a list box (directly or through a group),
    /// and an active descendant lies inside its owner or inside a node the
    /// owner controls.
    pub fn assert_tree_valid(&self) -> Result<(), String> {
        let mut problems = Vec::new();
        let parent_of: HashMap<WidgetId, WidgetId> = self
            .tree
            .children
            .iter()
            .flat_map(|(parent, kids)| kids.iter().map(move |kid| (*kid, *parent)))
            .collect();
        let ancestors = |id: WidgetId| {
            let mut out = Vec::new();
            let mut at = id;
            while let Some(parent) = parent_of.get(&at).copied() {
                if out.contains(&parent) || parent == id {
                    break;
                }
                out.push(parent);
                at = parent;
            }
            out
        };
        for (parent, children) in &self.tree.children {
            if !self.tree.nodes.contains_key(parent) {
                problems.push(format!("parent {parent:?} without a node"));
            }
            let mut seen = std::collections::HashSet::new();
            for child in children {
                if !self.tree.nodes.contains_key(child) {
                    problems.push(format!("child {child:?} of {parent:?} without a node"));
                }
                if !seen.insert(*child) {
                    problems.push(format!("child {child:?} repeated in {parent:?}"));
                }
            }
        }
        for node in self.sorted() {
            if let Some(active) = node.active_descendant {
                if !self.tree.nodes.contains_key(&active) {
                    problems.push(format!(
                        "{:?} {:?}: active descendant {active:?} does not exist",
                        node.role, node.id
                    ));
                } else {
                    let up = ancestors(active);
                    let inside = active == node.id
                        || up.contains(&node.id)
                        || node.controls.iter().any(|c| *c == active || up.contains(c));
                    if !inside {
                        problems.push(format!(
                            "{:?} {:?}: active descendant {active:?} lies outside it",
                            node.role, node.id
                        ));
                    }
                }
            }
            // An item nests in its container, directly or through groups.
            let containers: &[AccessibilityRole] = match node.role {
                AccessibilityRole::ListBoxOption => &[AccessibilityRole::ListBox],
                AccessibilityRole::MenuItem
                | AccessibilityRole::MenuItemCheckBox
                | AccessibilityRole::MenuItemRadio => {
                    &[AccessibilityRole::Menu, AccessibilityRole::MenuBar]
                }
                AccessibilityRole::Tab => &[AccessibilityRole::TabList],
                AccessibilityRole::TreeItem => &[AccessibilityRole::Tree],
                _ => &[],
            };
            if !containers.is_empty() {
                let mut container = None;
                for a in ancestors(node.id) {
                    match self.tree.nodes.get(&a).map(|n| n.role) {
                        Some(AccessibilityRole::Group) => continue,
                        role => {
                            container = role;
                            break;
                        }
                    }
                }
                if !container.is_some_and(|r| containers.contains(&r)) {
                    problems.push(format!(
                        "{:?} {:?}: not inside a {:?} (parent is {container:?})",
                        node.role, node.id, containers
                    ));
                }
            }
            // A menu owns its items: a `Menu` with no children is a
            // container its items were left beside.
            if node.role == AccessibilityRole::Menu
                && self
                    .tree
                    .children
                    .get(&node.id)
                    .is_none_or(|k| k.is_empty())
            {
                problems.push(format!("Menu {:?}: has no items inside it", node.id));
            }
            let named = node.label.as_deref().is_some_and(|l| !l.trim().is_empty())
                || node.value.as_deref().is_some_and(|v| !v.trim().is_empty());
            if node.is_focusable && !node.is_disabled && !named {
                problems.push(format!(
                    "{:?} {:?}: focusable without a name",
                    node.role, node.id
                ));
            }
            // Position in set.
            match (node.pos_in_set, node.set_size) {
                (Some(pos), Some(size)) if pos == 0 || pos > size => problems.push(format!(
                    "{:?} {:?}: pos_in_set {pos} outside 1..={size}",
                    node.role, node.id
                )),
                (Some(_), None) => problems.push(format!(
                    "{:?} {:?}: pos_in_set without set_size",
                    node.role, node.id
                )),
                _ => {}
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }
}

// --------------------------------------------------------------------- KeyDsl

/// Generates keyboard events from text.
pub struct KeyDsl;

impl KeyDsl {
    /// `"Ctrl+Shift+P"`, `"Alt+F4"`, `"Down"`, `"PageUp"`, `"a"`.
    pub fn press(chord: &str) -> Result<DomEvent, String> {
        // The parser is the core `KeyChord`.
        let parsed = iron_engine_ui::core::keyboard::KeyChord::parse(chord)
            .map_err(|e| format!("{chord}: {e}"))?;
        let (key_code, shift, ctrl, alt) = (parsed.key.vk(), parsed.shift, parsed.ctrl, parsed.alt);
        let mut event = DomEvent::new(DomEventKind::KeyDown {
            key_code,
            shift,
            ctrl,
            alt,
        });
        event.modifiers = EventModifiers { ctrl, shift, alt };
        Ok(event)
    }

    /// One `TextInput` per typed character.
    pub fn type_text(text: &str) -> Vec<DomEvent> {
        text.chars()
            .map(|c| DomEvent::new(DomEventKind::TextInput(c.to_string())))
            .collect()
    }

    /// Input-method composition: each pre-edit, the clearing of the
    /// pre-edit and the final text.
    pub fn ime(preedits: &[&str], commit: &str) -> Vec<DomEvent> {
        let mut events: Vec<DomEvent> = preedits
            .iter()
            .map(|p| {
                let caret = p.chars().count();
                DomEvent::new(DomEventKind::ImePreedit(
                    (*p).to_owned(),
                    Some((caret, caret)),
                ))
            })
            .collect();
        events.push(DomEvent::new(DomEventKind::ImePreedit(String::new(), None)));
        events.push(DomEvent::new(DomEventKind::TextInput(commit.to_owned())));
        events
    }

    /// Delivers each event to `w`; returns the responses.
    pub fn send(w: &mut dyn Widget, rect: LayoutRect, events: &[DomEvent]) -> Vec<EventResponse> {
        events.iter().map(|e| w.handle_event(e, rect)).collect()
    }
}

// --------------------------------------------------------------------- matrix

/// A case of the metrics matrix.
#[derive(Debug, Clone, Copy)]
pub struct MatrixCase {
    pub density: UiDensity,
    pub text_scale: f32,
    pub metrics: UiMetrics,
}

/// Density (compact, default, comfortable) × text scale (1.0 and 2.0).
/// States vary per widget and are left to the caller.
pub fn matrix() -> Vec<MatrixCase> {
    let mut out = Vec::new();
    for density in [
        UiDensity::Compact,
        UiDensity::Standard,
        UiDensity::Comfortable,
    ] {
        for text_scale in [1.0_f32, 2.0] {
            if let Ok(metrics) = UiMetrics::new(text_scale, density) {
                out.push(MatrixCase {
                    density,
                    text_scale,
                    metrics,
                });
            }
        }
    }
    out
}

// ---------------------------------------------------------------- assert_idle

/// Settles the widget, confirms `tick() == false` and that painting 3 more frames
/// does not grow the buffers (stable capacity, no reallocation). Does not use
/// a counting allocator so as not to add `unsafe` to the tests.
pub fn assert_idle(w: &mut dyn Widget, rect: LayoutRect) -> Result<(), String> {
    settle(w).ok_or("the widget does not settle in 1200 frames")?;
    if w.tick(FRAME) {
        return Err("tick() stays true after settling".into());
    }
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    let mut capacities = Vec::new();
    for _ in 0..4 {
        prims.clear();
        text.clear();
        w.render(rect, rect, &theme, &mut prims);
        w.render_text(rect, rect, &theme, &mut text);
        if w.tick(FRAME) {
            return Err("tick() went back to true in a frame at rest".into());
        }
        capacities.push((prims.len(), prims.capacity(), text.len(), text.capacity()));
    }
    if capacities[1..].windows(2).any(|p| p[0] != p[1]) {
        return Err(format!("buffers vary at rest: {capacities:?}"));
    }
    Ok(())
}

// --------------------------------------------------------------- snapshot_page

fn hex(c: [f32; 4]) -> String {
    let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        to(c[0]),
        to(c[1]),
        to(c[2]),
        to(c[3])
    )
}

/// Stable layout text: rectangles sorted by position, no ids.
pub fn layout_text(frame: &Frame) -> String {
    let mut rects: Vec<_> = frame.boxes.values().copied().collect();
    rects.sort_by(|a, b| {
        (a.y, a.x, a.height, a.width)
            .partial_cmp(&(b.y, b.x, b.height, b.width))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out = String::new();
    for r in rects {
        let _ = writeln!(out, "{:.1} {:.1} {:.1} {:.1}", r.x, r.y, r.width, r.height);
    }
    out
}

fn prim_line(out: &mut String, tag: &str, p: &GpuPrimitiveInstance) {
    let _ = writeln!(
        out,
        "{tag} [{:.1} {:.1} {:.1} {:.1}] r{:.1} bg {} border {} w{:.1} state {}",
        p.bounds[0],
        p.bounds[1],
        p.bounds[2],
        p.bounds[3],
        p.corner_radii[0],
        hex(p.bg_color),
        hex(p.border_color),
        p.border_width(),
        hex(p.state_color),
    );
}

fn text_line(out: &mut String, tag: &str, t: &TextDrawCommand) {
    let what = if t.icon_path.is_some() || t.owned_icon_path.is_some() {
        "<icon>".to_owned()
    } else if let Some((c, _)) = t.material_symbol {
        format!("<symbol {:04x}>", c as u32)
    } else {
        t.text.as_str().to_owned()
    };
    let _ = writeln!(
        out,
        "{tag} {what:?} @{:.1},{:.1} {}pt{} {}",
        t.x,
        t.baseline_y,
        t.size_pt,
        // Styled weights (regular is 0 and keeps the old line).
        if t.weight == 0 {
            String::new()
        } else {
            format!(" w{}", t.weight)
        },
        hex(t.color)
    );
}

/// Stable scene text: primitives and texts in paint order.
pub fn scene_text(frame: &Frame) -> String {
    let mut out = String::new();
    for p in &frame.instances {
        prim_line(&mut out, "prim", p);
    }
    for t in &frame.text {
        text_line(&mut out, "text", t);
    }
    for p in &frame.overlay_instances {
        prim_line(&mut out, "overlay-prim", p);
    }
    for t in &frame.overlay_text {
        text_line(&mut out, "overlay-text", t);
    }
    out
}

/// Result of a snapshot comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotOutcome {
    Matched,
    Recorded,
    Updated,
}

fn snapshot_dir(page: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots")
        .join(page)
}

/// Compares `actual` with `tests/snapshots/<page>/<file>`. Divergence fails
/// with the first differing line, unless `UPDATE_SNAPSHOTS=1`.
pub fn check_snapshot(page: &str, file: &str, actual: &str) -> Result<SnapshotOutcome, String> {
    let update = std::env::var("UPDATE_SNAPSHOTS").is_ok_and(|v| v == "1");
    compare_snapshot(&snapshot_dir(page), file, actual, update)
}

/// Core of [`check_snapshot`] with the folder and the policy explicit.
pub fn compare_snapshot(
    dir: &std::path::Path,
    file: &str,
    actual: &str,
    update: bool,
) -> Result<SnapshotOutcome, String> {
    let path = dir.join(file);
    let existing = std::fs::read_to_string(&path).ok();
    match existing {
        Some(expected) if expected.replace("\r\n", "\n") == actual => Ok(SnapshotOutcome::Matched),
        Some(expected) if !update => {
            let expected = expected.replace("\r\n", "\n");
            let first = expected
                .lines()
                .zip(actual.lines())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| expected.lines().count().min(actual.lines().count()));
            Err(format!(
                "snapshot {} differs at line {} (UPDATE_SNAPSHOTS=1 rewrites it)\n expected: {:?}\n got:      {:?}",
                path.display(),
                first + 1,
                expected.lines().nth(first),
                actual.lines().nth(first)
            ))
        }
        existing => {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            std::fs::write(&path, actual).map_err(|e| e.to_string())?;
            Ok(if existing.is_some() {
                SnapshotOutcome::Updated
            } else {
                SnapshotOutcome::Recorded
            })
        }
    }
}

/// Draws `root` at `width`×`height` and compares `layout.txt` and `scene.txt`
/// with `tests/snapshots/<page>/`.
pub fn snapshot_page(
    page: &str,
    root: &mut Box<dyn Widget>,
    width: f32,
    height: f32,
) -> Result<Frame, String> {
    // A snapshot lists what the page builds, shown or not (a page as wide
    // as its content can be zero points wide): every widget draws.
    iron_engine_ui::core::widget::set_paint_culling(false);
    let frame = Frame::draw(root, width, height);
    iron_engine_ui::core::widget::set_paint_culling(true);
    // Snapshots are recorded with the embedded Geist face, so they are
    // the same on every machine. Without the font features the metrics come
    // from the host's system fonts and cannot match: no comparison then.
    if !iron_engine_ui::text::font_system::builtin_families()
        .contains(&iron_engine_ui::text::font_system::EmbeddedFamily::Geist)
    {
        return Ok(frame);
    }
    check_snapshot(page, "layout.txt", &layout_text(&frame))?;
    check_snapshot(page, "scene.txt", &scene_text(&frame))?;
    Ok(frame)
}

pub mod gpu;
pub mod image;

#[cfg(feature = "charts")]
pub mod charts;

#[cfg(feature = "components-data")]
pub mod grid;
pub mod widgets;
