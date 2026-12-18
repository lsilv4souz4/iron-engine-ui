//! Accessibility of the cascading menus: virtual ids and accessibility tree nodes.

use std::cell::RefCell;
use std::collections::HashMap;

use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibleHasPopup, AccessibleNode,
};
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::layout::engine::LayoutRect;

use super::menu::{Md3MenuItem, MenuItemKind};
use super::menu_cascade::*;
use crate::widget_kit::menu_nodes::MenuLink;

/// Stable virtual ids per path (accessibility nodes).
#[derive(Debug, Default)]
pub struct MenuIds(RefCell<HashMap<Vec<usize>, WidgetId>>);

impl MenuIds {
    /// The id for the item at `key`, created on first use.
    pub fn id(&self, key: &[usize]) -> WidgetId {
        *self
            .0
            .borrow_mut()
            .entry(key.to_vec())
            .or_insert_with(WidgetId::next)
    }

    /// Path of an already emitted id.
    pub fn key_of(&self, id: WidgetId) -> Option<Vec<usize>> {
        self.0
            .borrow()
            .iter()
            .find(|(_, v)| **v == id)
            .map(|(k, _)| k.clone())
    }
}

/// The ids are an identity cache, not state: they do not take part in equality.
impl PartialEq for MenuIds {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Clone for MenuIds {
    fn clone(&self) -> Self {
        Self(RefCell::new(self.0.borrow().clone()))
    }
}

/// Marker for the node of a level (the menu itself) within the path.
pub(crate) const MENU_NODE: usize = usize::MAX;

/// Node of an item: role by kind, `toggled`, submenu, position in the set.
pub(crate) fn item_node(
    item: &Md3MenuItem,
    id: WidgetId,
    rect: LayoutRect,
    pos: usize,
    size: usize,
    expanded: Option<bool>,
) -> AccessibleNode {
    let role = match item.kind {
        MenuItemKind::Check => AccessibilityRole::MenuItemCheckBox,
        MenuItemKind::Radio => AccessibilityRole::MenuItemRadio,
        _ => AccessibilityRole::MenuItem,
    };
    let mut node = AccessibleNode::new(id, role, rect)
        .with_label(parse_mnemonic(&item.label).text)
        // The supporting text says what the item does; the shortcut is
        // also in `key_shortcuts`.
        .with_description(
            item.supporting_text
                .clone()
                .or_else(|| item.shortcut.clone()),
        )
        .with_key_shortcuts(item.shortcut.clone())
        .with_disabled(item.is_disabled)
        .with_focusable(!item.is_disabled)
        .with_position(pos, size);
    if matches!(item.kind, MenuItemKind::Check | MenuItemKind::Radio) {
        node = node.with_toggled(item.checked);
    }
    if item.has_submenu() {
        node = node
            .with_has_popup(AccessibleHasPopup::Menu)
            .with_expanded(expanded.unwrap_or(false));
    }
    node
}

/// Node of a divider: `Separator` role, not focusable, outside
/// `pos_in_set` (APG menu).
pub(crate) fn separator_node(id: WidgetId, rect: LayoutRect) -> AccessibleNode {
    AccessibleNode::new(id, AccessibilityRole::Separator, rect).with_focusable(false)
}

/// Where the first open level of a cascade sits in the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LevelRoot {
    /// A `Menu` node of its own under the widget (a trigger button, or a
    /// menu bar, beside the title that opens it).
    Menu,
    /// The widget's own node is the menu: the items go directly under it.
    Widget,
}

/// Nodes of the open levels (APG menu and menu bar): one `Menu` per level
/// with its items nested inside it; a deeper level's `Menu` sits beside the
/// item that opens it, inside the level above (`menuitem` children are
/// presentational, so a menu is never inside its item). `prefix` separates
/// the cascades of the same widget; `root` places the first level.
#[allow(clippy::too_many_arguments)]
pub(crate) fn level_nodes(
    cascade: &MenuCascade,
    roots: &[Md3MenuItem],
    rects: &[LayoutRect],
    mm: &MenuMetrics,
    ids: &MenuIds,
    prefix: &[usize],
    label: &str,
    root: LevelRoot,
    out: &mut Vec<AccessibleNode>,
) {
    // The node the current level's items nest in (`None`: the widget).
    let nest = |node: AccessibleNode, parent: Option<WidgetId>| match parent {
        Some(p) => node.with_virtual_parent(p),
        None => node,
    };
    let mut parent = None;
    for (depth, rect) in rects.iter().enumerate().take(cascade.levels.len()) {
        let path = cascade.path(depth);
        let mut key = prefix.to_vec();
        key.extend_from_slice(&path);
        if depth > 0 || root == LevelRoot::Menu {
            let menu_id = level_menu_id(ids, &key);
            out.push(nest(
                AccessibleNode::new(menu_id, AccessibilityRole::Menu, *rect)
                    .with_label(level_label(cascade, roots, depth, label)),
                parent,
            ));
            parent = Some(menu_id);
        }
        let items = items_at(roots, &path);
        let size = items.iter().filter(|i| !i.is_separator()).count();
        let child = cascade.levels.get(depth + 1).map(|l| l.parent);
        let mut pos = 0;
        let level_scroll = cascade.levels.get(depth).map_or(0.0, |l| l.scroll);
        let content = scrolled(items, *rect, mm, level_scroll);
        for (i, (item, r)) in items.iter().zip(item_rects(items, content, mm)).enumerate() {
            if item.is_separator() {
                let mut sep_key = key.clone();
                sep_key.push(i);
                out.push(nest(
                    separator_node(ids.id(&sep_key), r.intersect(*rect)),
                    parent,
                ));
                continue;
            }
            pos += 1;
            let mut item_key = key.clone();
            item_key.push(i);
            out.push(nest(
                item_node(
                    item,
                    ids.id(&item_key),
                    r.intersect(*rect),
                    pos,
                    size,
                    Some(child == Some(i)),
                ),
                parent,
            ));
        }
    }
}

/// Name of the `Menu` node of level `depth`: `label` for the first level,
/// the label of the item that opens it for the others.
fn level_label(cascade: &MenuCascade, roots: &[Md3MenuItem], depth: usize, label: &str) -> String {
    if depth == 0 {
        return label.to_owned();
    }
    let parent_items = items_at(roots, &cascade.path(depth - 1));
    cascade
        .levels
        .get(depth)
        .and_then(|l| parent_items.get(l.parent))
        .map(|i| parse_mnemonic(&i.label).text)
        .unwrap_or_default()
}

/// Id of the `Menu` node of the level whose items have the key `key`
/// (`prefix` + index path): the one [`level_nodes`] publishes and the
/// trigger controls.
fn level_menu_id(ids: &MenuIds, key: &[usize]) -> WidgetId {
    let mut menu_key = key.to_vec();
    menu_key.push(MENU_NODE);
    ids.id(&menu_key)
}

/// The link the trigger of the open cascade under `prefix` publishes (a
/// menu bar title, a tiered menu's button): it controls the first level's
/// `Menu` node (published by [`level_nodes`] with [`LevelRoot::Menu`]) and
/// carries the lit item. `None` while the cascade is closed.
pub(crate) fn cascade_link(
    cascade: &MenuCascade,
    ids: &MenuIds,
    prefix: &[usize],
) -> Option<MenuLink> {
    if !cascade.is_open() {
        return None;
    }
    let mut key = prefix.to_vec();
    key.extend_from_slice(&cascade.path(0));
    Some(MenuLink::new(
        level_menu_id(ids, &key),
        active_id(cascade, ids, prefix),
    ))
}

/// Id of the lit item at the deepest level (active descendant).
pub(crate) fn active_id(
    cascade: &MenuCascade,
    ids: &MenuIds,
    prefix: &[usize],
) -> Option<WidgetId> {
    let (depth, index) = cascade.active()?;
    let mut key = prefix.to_vec();
    key.extend_from_slice(&cascade.path(depth));
    key.push(index);
    Some(ids.id(&key))
}

/// Activation coming from assistive technology: the id path (without the prefix)
/// becomes open levels and the item is activated.
pub(crate) fn activate_path(
    cascade: &mut MenuCascade,
    roots: &mut [Md3MenuItem],
    path: &[usize],
    activate: bool,
) -> MenuOutcome {
    let Some((&index, parents)) = path.split_last() else {
        return MenuOutcome::Ignored;
    };
    if index == MENU_NODE {
        return MenuOutcome::Ignored;
    }
    cascade.open(roots, Highlight::None);
    for (depth, &p) in parents.iter().enumerate() {
        if !cascade.open_child(roots, depth, p, false) {
            return MenuOutcome::Ignored;
        }
    }
    let depth = parents.len();
    if let Some(level) = cascade.levels.get_mut(depth) {
        level.hovered = Some(index);
    }
    if activate {
        cascade.activate(roots, depth, index)
    } else {
        MenuOutcome::Changed
    }
}
