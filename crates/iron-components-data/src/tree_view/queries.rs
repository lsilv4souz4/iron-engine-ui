//! Reads the state of the `Md3TreeView` (visible rows, focus, selection).

use super::*;

impl Md3TreeView {
    // ---------------------------------------------------------- queries

    /// Visible nodes (flattened list).
    pub fn visible_len(&self) -> usize {
        self.shared.borrow().rows.len()
    }

    /// Node of visible row `index`.
    pub fn visible_node(&self, index: usize) -> Option<NodeId> {
        self.shared.borrow().rows.get(index).map(|r| r.id)
    }

    /// Label of visible row `index`.
    pub fn visible_label(&self, index: usize) -> Option<String> {
        let s = self.shared.borrow();
        s.rows.get(index).map(|r| s.provider.label(r.id))
    }

    /// Level (1 for roots) of visible row `index`.
    pub fn visible_level(&self, index: usize) -> Option<usize> {
        self.shared.borrow().rows.get(index).map(|r| r.level)
    }

    /// Visible row of node `node`.
    pub fn row_of(&self, node: NodeId) -> Option<usize> {
        self.shared.borrow().rows.position(node)
    }

    /// Index of the node with keyboard focus.
    pub fn focus_index(&self) -> usize {
        self.shared.borrow().focus
    }

    /// Node with keyboard focus, if any.
    pub fn focused_node(&self) -> Option<NodeId> {
        let s = self.shared.borrow();
        s.rows.get(s.focus).map(|r| r.id)
    }

    /// Whether the node is expanded.
    pub fn is_expanded(&self, node: NodeId) -> bool {
        self.shared.borrow().expanded.contains(&node)
    }

    /// Expanded nodes, in ascending id order.
    pub fn expanded(&self) -> Vec<NodeId> {
        let mut out: Vec<NodeId> = self.shared.borrow().expanded.iter().copied().collect();
        out.sort_unstable();
        out
    }

    /// Visible rows awaiting children (counter kept during
    /// rebuild). For tests.
    #[doc(hidden)]
    pub fn loading_row_count(&self) -> usize {
        self.shared.borrow().loading_rows
    }

    /// `node` is awaiting its children.
    pub fn is_loading(&self, node: NodeId) -> bool {
        let s = self.shared.borrow();
        s.pending.contains_key(&node)
            || s.rows
                .position(node)
                .and_then(|i| s.rows.get(i))
                .is_some_and(|r| r.loading)
    }

    /// Selected nodes, in ascending id order.
    pub fn selected(&self) -> Vec<NodeId> {
        let mut out: Vec<NodeId> = self.shared.borrow().selected.iter().copied().collect();
        out.sort_unstable();
        out
    }

    /// Checked state of the node.
    pub fn check_state(&self, node: NodeId) -> CheckState {
        self.shared.borrow().check_state(node)
    }

    /// Chevron springs in motion.
    pub fn is_animating(&self) -> bool {
        self.shared
            .borrow()
            .chevrons
            .values()
            .any(|s| s.is_active())
    }

    /// Rows mounted right now.
    pub fn mounted_count(&self) -> usize {
        self.list().map_or(0, VirtualList::mounted_count)
    }

    /// Row widgets created by the current virtual list.
    pub fn build_count(&self) -> u64 {
        self.list().map_or(0, VirtualList::build_count)
    }

    /// Height of a row (dp) with the current metrics.
    pub fn row_height(&self) -> f32 {
        self.row_height
    }

    /// Id of the inner virtual list (to dispatch the mouse wheel).
    pub fn list_id(&self) -> Option<WidgetId> {
        self.list.first().map(|w| w.id())
    }

    /// Virtual accessibility id of the node, if the row was already published.
    pub fn virtual_id(&self, node: NodeId) -> Option<WidgetId> {
        let key = self.shared.borrow().provider.key(node);
        self.list()?.virtual_id(key)
    }
}
