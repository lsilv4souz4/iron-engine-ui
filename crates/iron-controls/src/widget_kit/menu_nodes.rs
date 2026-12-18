//! The accessibility tree of a menu that another widget opens (a menu
//! button, a breadcrumb's "…", a message's actions, a menu bar title).
//!
//! One rule for every trigger: the `Menu` node carries the lit item as its
//! `active_descendant`, and the trigger gets the [`MenuLink`] that points to
//! that `Menu` (`controls`, `has_popup`, `expanded`) and, for the widget that
//! keeps the keyboard focus, to the lit item. A trigger that builds its node
//! through [`link_trigger`] cannot forget one of them.

use iron_engine_core::core::accessibility::{AccessibleHasPopup, AccessibleNode};
use iron_engine_core::core::widget::WidgetId;

/// What the trigger of an open menu needs from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuLink {
    /// The `Menu` node the trigger controls (`aria-controls`).
    pub menu: WidgetId,
    /// The lit item at the deepest open level, if any.
    pub active_descendant: Option<WidgetId>,
}

impl MenuLink {
    /// A link to the `Menu` node `menu` whose lit item is `active_descendant`.
    pub fn new(menu: WidgetId, active_descendant: Option<WidgetId>) -> Self {
        Self {
            menu,
            active_descendant,
        }
    }

    /// `node` (the widget that keeps the keyboard focus while the menu is
    /// open) with the lit item as its `active_descendant`; unchanged while
    /// no item is lit.
    pub fn lead_focus(self, mut node: AccessibleNode) -> AccessibleNode {
        if let Some(active) = self.active_descendant {
            node.active_descendant = Some(active);
        }
        node
    }
}

/// `node` as the trigger of a menu: `has_popup(Menu)`, `expanded` while
/// `link` is `Some` (the menu is open) and then `controls` the `Menu` node.
pub fn link_trigger(node: AccessibleNode, link: Option<MenuLink>) -> AccessibleNode {
    let mut node = node
        .with_has_popup(AccessibleHasPopup::Menu)
        .with_expanded(link.is_some());
    node.controls = link.map(|l| vec![l.menu]).unwrap_or_default();
    node
}

/// The accessibility nodes of a menu whose own widget node is not the menu
/// (the menu sits in a sibling component's popup). A kit trait, not part of
/// the menu's app-facing methods: a component imports it to reach these.
///
/// ```compile_fail
/// // Without the trait in scope the menu has no such method.
/// let menu = iron_controls::menus::menu::Md3ContextMenu::new(Vec::new());
/// let _ = menu.menu_link(&mut |_| iron_engine_core::core::widget::WidgetId::next());
/// ```
///
/// ```
/// use iron_controls::widget_kit::menu_nodes::MenuNodes as _;
/// let menu = iron_controls::menus::menu::Md3ContextMenu::new(Vec::new());
/// let _ = menu.menu_link(&mut |_| iron_engine_core::core::widget::WidgetId::next());
/// ```
pub trait MenuNodes {
    /// The link the trigger publishes, with the same ids as
    /// [`push_menu_nodes`](MenuNodes::push_menu_nodes). Does not depend on
    /// layout.
    fn menu_link(&self, id_of: &mut dyn FnMut(&[usize]) -> WidgetId) -> MenuLink;

    /// Pushes a `Menu` node (labeled with the menu's own label or `label`,
    /// `active_descendant` on the lit item) with the items and open
    /// submenus nested inside it (APG menu button), and returns the link the
    /// trigger publishes. `id_of` maps an index path to a node id. Does not
    /// depend on layout.
    fn push_menu_nodes(
        &self,
        label: &str,
        id_of: &mut dyn FnMut(&[usize]) -> WidgetId,
        out: &mut Vec<AccessibleNode>,
    ) -> MenuLink;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menus::menu::{Md3ContextMenu, Md3MenuItem};
    use crate::menus::menu_a11y::MenuIds;
    use iron_engine_core::core::accessibility::AccessibilityRole;
    use iron_engine_core::layout::engine::LayoutRect;

    #[test]
    fn the_menu_node_and_the_trigger_share_the_lit_item() -> Result<(), String> {
        let mut menu =
            Md3ContextMenu::new(vec![Md3MenuItem::new("a", "A"), Md3MenuItem::new("b", "B")]);
        menu.set_hovered_index(Some(1));
        let ids = MenuIds::default();
        let mut out = Vec::new();
        let link = menu.push_menu_nodes("Actions", &mut |k| ids.id(k), &mut out);
        assert_eq!(link, menu.menu_link(&mut |k| ids.id(k)), "same ids");
        let root = out.first().ok_or("no Menu node")?;
        assert_eq!(root.role, AccessibilityRole::Menu);
        assert_eq!(root.id, link.menu);
        assert_eq!(root.active_descendant, Some(ids.id(&[1])));
        assert_eq!(link.active_descendant, Some(ids.id(&[1])));

        let trigger = AccessibleNode::new(
            WidgetId::next(),
            AccessibilityRole::Button,
            LayoutRect::default(),
        );
        let open = link.lead_focus(link_trigger(trigger.clone(), Some(link)));
        assert_eq!(open.controls, vec![link.menu]);
        assert_eq!(open.expanded, Some(true));
        assert_eq!(open.has_popup, Some(AccessibleHasPopup::Menu));
        assert_eq!(open.active_descendant, Some(ids.id(&[1])));
        let closed = link_trigger(trigger, None);
        assert!(closed.controls.is_empty());
        assert_eq!(closed.expanded, Some(false));
        assert_eq!(closed.has_popup, Some(AccessibleHasPopup::Menu));
        Ok(())
    }
}
