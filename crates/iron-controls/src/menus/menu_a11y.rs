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

/// Stable virtual ids per path (accessibility nodes).
#[derive(Debug, Default)]
// Shared with iron-components.
#[doc(hidden)]
pub struct MenuIds(RefCell<HashMap<Vec<usize>, WidgetId>>);

impl MenuIds {
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn id(&self, key: &[usize]) -> WidgetId {
        *self
            .0
            .borrow_mut()
            .entry(key.to_vec())
            .or_insert_with(WidgetId::next)
    }

    /// Path of an already emitted id.
    // Shared with iron-components.
    #[doc(hidden)]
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

/// Nodes of the open levels: one `Menu` per level and its items (without the
/// separators). `prefix` separates the cascades of the same widget.
#[allow(clippy::too_many_arguments)]
pub(crate) fn level_nodes(
    cascade: &MenuCascade,
    roots: &[Md3MenuItem],
    rects: &[LayoutRect],
    mm: &MenuMetrics,
    ids: &MenuIds,
    prefix: &[usize],
    label: &str,
    out: &mut Vec<AccessibleNode>,
) {
    for (depth, rect) in rects.iter().enumerate().take(cascade.levels.len()) {
        let path = cascade.path(depth);
        let mut key = prefix.to_vec();
        key.extend_from_slice(&path);
        let mut menu_key = key.clone();
        menu_key.push(MENU_NODE);
        let parent_label = if depth == 0 {
            label.to_owned()
        } else {
            let parent_items = items_at(roots, &cascade.path(depth - 1));
            cascade
                .levels
                .get(depth)
                .and_then(|l| parent_items.get(l.parent))
                .map(|i| parse_mnemonic(&i.label).text)
                .unwrap_or_default()
        };
        out.push(
            AccessibleNode::new(ids.id(&menu_key), AccessibilityRole::Menu, *rect)
                .with_label(parent_label),
        );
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
                out.push(separator_node(ids.id(&sep_key), r.intersect(*rect)));
                continue;
            }
            pos += 1;
            let mut item_key = key.clone();
            item_key.push(i);
            out.push(item_node(
                item,
                ids.id(&item_key),
                r.intersect(*rect),
                pos,
                size,
                Some(child == Some(i)),
            ));
        }
    }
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
