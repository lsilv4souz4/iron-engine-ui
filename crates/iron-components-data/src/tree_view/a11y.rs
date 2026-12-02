//! Accessibility of the `Md3TreeView`: the node of each row.

use super::*;

impl Md3TreeView {
    pub(super) fn item_node(&self, index: usize) -> Option<AccessibleNode> {
        let s = self.shared.borrow();
        let row = s.rows.get(index)?;
        let key = s.provider.key(row.id);
        let id = self.list()?.virtual_id(key)?;
        let disabled = s.provider.is_disabled(row.id);
        let mut node = AccessibleNode::new(id, AccessibilityRole::TreeItem, self.row_rect(index))
            .within(self.bounds)
            .with_label(s.provider.label(row.id))
            .with_level(row.level)
            .with_position(row.pos, row.size)
            .with_disabled(disabled)
            .with_focusable(!disabled)
            .with_focused(s.focused && s.focus == index);
        if row.branch {
            node = node.with_expanded(s.expanded.contains(&row.id));
        }
        if row.loading {
            node = node.with_busy(true);
        }
        if s.selection != TreeSelection::None {
            node = node.with_selected(s.selected.contains(&row.id));
        }
        if s.checkboxes {
            node = node.with_toggled(match s.check_state(row.id) {
                CheckState::Checked => AccessibleToggled::True,
                CheckState::Unchecked => AccessibleToggled::False,
                CheckState::Indeterminate => AccessibleToggled::Mixed,
            });
        }
        Some(node)
    }
}
