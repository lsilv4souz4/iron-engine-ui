//! Reads the state of the `Md3TreeGrid` (visible rows, focus, selection).

use super::*;

impl Md3TreeGrid {
    // ------------------------------------------------------------- leitura

    /// Visible rows (flattened list).
    pub fn visible_len(&self) -> usize {
        self.shared.borrow().rows.len()
    }

    /// Node of visible row `index` (the flattened list, without the header).
    pub fn visible_node(&self, index: usize) -> Option<NodeId> {
        self.shared.borrow().rows.get(index).map(|r| r.id)
    }

    /// Level of visible row `index` (1 for roots).
    pub fn visible_level(&self, index: usize) -> Option<usize> {
        self.shared.borrow().rows.get(index).map(|r| r.level)
    }

    /// Visible index of the node, or `None` if it is not visible (collapsed ancestor).
    pub fn row_of(&self, node: NodeId) -> Option<usize> {
        self.shared.borrow().rows.position(node)
    }

    /// Text of the cell (visible row, column).
    pub fn cell_text(&self, index: usize, column: usize) -> String {
        let s = self.shared.borrow();
        match s.rows.get(index) {
            Some(r) => self.cols.borrow().text(&s, r.id, column),
            None => String::new(),
        }
    }

    /// Focused cell: (row, column); row 0 is the header, data rows
    /// start at 1.
    pub fn focus_cell(&self) -> (usize, usize) {
        if self.on_header {
            (0, self.focus_col)
        } else {
            (self.shared.borrow().focus + 1, self.focus_col)
        }
    }

    /// Node of the focused row.
    pub fn focused_node(&self) -> Option<NodeId> {
        let s = self.shared.borrow();
        s.rows.get(s.focus).map(|r| r.id)
    }

    /// Whether the node is shown expanded: opened by the user or, under a
    /// filter, an ancestor of a match (see [`set_filter`](Self::set_filter)).
    pub fn is_expanded(&self, node: NodeId) -> bool {
        self.shared.borrow().is_open(node)
    }

    /// Whether the node is loading (children request pending).
    pub fn is_loading(&self, node: NodeId) -> bool {
        let s = self.shared.borrow();
        s.pending.contains_key(&node)
            || s.rows
                .position(node)
                .and_then(|i| s.rows.get(i))
                .is_some_and(|r| r.loading)
    }

    /// Whether any expansion arrow is still animating.
    pub fn is_animating(&self) -> bool {
        self.shared
            .borrow()
            .chevrons
            .values()
            .any(|s| s.is_active())
    }

    /// Selected nodes, in ascending id order.
    pub fn selected(&self) -> Vec<NodeId> {
        let mut out: Vec<NodeId> = self.shared.borrow().selected.iter().copied().collect();
        out.sort_unstable();
        out
    }

    /// Checkbox state of the node (checked, unchecked or mixed).
    pub fn check_state(&self, node: NodeId) -> CheckState {
        self.shared.borrow().check_state(node)
    }

    /// Current sort: (column id, direction).
    pub fn sort(&self) -> Option<(String, SortDirection)> {
        let (c, d) = self.sort?;
        Some((self.cols.borrow().columns.get(c)?.id.clone(), d))
    }

    /// Microseconds spent sorting siblings in the last flatten.
    pub fn last_sort_micros(&self) -> u64 {
        self.shared.borrow().sort_micros
    }

    /// Rows currently mounted (the list is virtualized).
    pub fn mounted_count(&self) -> usize {
        self.body().map_or(0, VirtualList::mounted_count)
    }

    /// Current row height, in dp.
    pub fn row_height(&self) -> f32 {
        self.row_height
    }

    /// Id of the inner list (to dispatch the mouse wheel).
    pub fn list_id(&self) -> Option<WidgetId> {
        self.body().map(|b| b.id())
    }

    pub(super) fn total_cols(&self) -> usize {
        self.cols.borrow().columns.len()
    }

    pub(super) fn tree_col(&self) -> usize {
        self.cols.borrow().tree
    }
}
