//! Commands of `Md3TreeGrid`: expand, sort and change columns.

use super::*;
use iron_engine_core::core::prop::Bind;

impl Md3TreeGrid {
    /// Expands or collapses the visible row `index` (like the user).
    pub fn expand(&mut self, index: usize, open: bool) -> bool {
        let Some(node) = self.visible_node(index) else {
            return false;
        };
        let reduced = self.reduced;
        let changed = self.shared.borrow_mut().set_expanded(node, open, reduced);
        if changed {
            self.after_nodes_changed(&[node]);
            if let Some(cb) = self.on_expand.clone() {
                cb(node, open);
            }
        }
        changed
    }

    /// Reloads the rows after the provider changed (and applies the
    /// filters again to the new values).
    pub fn refresh(&mut self) {
        self.shared.borrow_mut().sorted.clear();
        if !self.refilter_if_filtered() {
            self.after_structure_change();
        }
    }

    /// Sorts by column `c` (cycles ascending, descending, unsorted).
    pub fn toggle_sort(&mut self, c: usize) {
        if !self
            .cols
            .borrow()
            .columns
            .get(c)
            .is_some_and(|col| col.sortable)
        {
            return;
        }
        let next = match self.sort {
            Some((col, SortDirection::Ascending)) if col == c => {
                Some((c, SortDirection::Descending))
            }
            Some((col, SortDirection::Descending)) if col == c => None,
            _ => Some((c, SortDirection::Ascending)),
        };
        self.apply_sort(next);
        let strings = UiStrings::of(self.cols.borrow().locale);
        let text = match self.sort() {
            Some((_, d)) => {
                let title = self
                    .cols
                    .borrow()
                    .columns
                    .get(c)
                    .map(|col| col.title.clone())
                    .unwrap_or_default();
                match d {
                    SortDirection::Ascending => {
                        fill(strings.grid_sort_asc_template, &[title.as_str()])
                    }
                    SortDirection::Descending => {
                        fill(strings.grid_sort_desc_template, &[title.as_str()])
                    }
                }
            }
            None => strings.grid_sort_none.to_string(),
        };
        announce(text, AccessibleLive::Polite);
    }

    pub(super) fn apply_sort(&mut self, sort: Option<(usize, SortDirection)>) {
        self.sort = sort;
        self.sync_sibling_sort();
        self.invalidate_rows();
    }

    /// Sends the current sort (by column id) to the provider siblings.
    pub(super) fn sync_sibling_sort(&mut self) {
        let key = self.sort.and_then(|(c, d)| {
            let cols = self.cols.borrow();
            let column = if c == cols.tree {
                None
            } else {
                Some(cols.columns.get(c)?.id.clone())
            };
            Some((column, d))
        });
        self.shared.borrow_mut().set_sibling_sort(key);
    }

    /// Replaces the columns by `edit` and reconciles the state by id: sort,
    /// tree column and focus; the header is rebuilt and the body invalidated
    /// once, so that the mounted rows remount with the new cells.
    pub(super) fn columns_changed(&mut self, edit: impl FnOnce(&mut Vec<Column>)) {
        // The editor belongs to a column that may move or go.
        self.cancel_edit();
        let sort_id = self.sort();
        let tree_id = {
            let cols = self.cols.borrow();
            cols.columns.get(cols.tree).map(|c| c.id.clone())
        };
        {
            let mut cols = self.cols.borrow_mut();
            edit(&mut cols.columns);
            cols.tree = tree_id
                .and_then(|id| cols.columns.iter().position(|c| c.id == id))
                .unwrap_or(0);
        }
        let total = self.total_cols();
        self.sort = sort_id.and_then(|(id, d)| {
            let c = self
                .cols
                .borrow()
                .columns
                .iter()
                .position(|col| col.id == id)?;
            Some((c, d))
        });
        self.focus_col = self.focus_col.min(total.saturating_sub(1));
        self.sync_sibling_sort();
        self.measure_columns();
        self.resolve_h_widths();
        self.sync_h_window(true);
        let header: Box<dyn Widget> = Box::new(self.header_row());
        if let Some(slot) = self.content.get_mut(0) {
            *slot = header;
        }
        self.header_ids.resize_with(total, WidgetId::next);
        self.header_ids.truncate(total);
        self.cell_ids.retain(|(_, c), _| *c < total);
        self.invalidate_rows();
        self.ensure_ids();
        // A filter of a removed column ends with it.
        let ids: Vec<String> = self
            .cols
            .borrow()
            .columns
            .iter()
            .map(|c| c.id.clone())
            .collect();
        let before = self.filters.len();
        self.filters.retain(|(id, _)| ids.contains(id));
        if before > 0 {
            // Announced only when a filter ended with its column.
            let cause = if self.filters.len() == before {
                super::filter::FilterCause::DataChanged
            } else {
                super::filter::FilterCause::FilterChanged
            };
            self.refilter(cause);
        }
    }

    /// Number of columns.
    pub fn column_count(&self) -> usize {
        self.total_cols()
    }

    /// Replaces all columns (the given order is the new one). Sort and the
    /// tree column follow by id; if the tree column is gone, the
    /// first becomes the tree column.
    pub fn set_columns(&mut self, columns: Vec<Column>) {
        // Without columns there is no tree cell: ignore.
        if columns.is_empty() {
            return;
        }
        self.columns_changed(|cols| *cols = columns);
    }

    /// Adds the column `column` at position `at` (at the end, if `None`; a
    /// position past the end is clamped to the end). Does nothing if a column
    /// with the same id already exists.
    pub fn add_column(&mut self, column: Column, at: Option<usize>) {
        if self.cols.borrow().columns.iter().any(|c| c.id == column.id) {
            return;
        }
        self.columns_changed(|cols| {
            let at = at.unwrap_or(cols.len()).min(cols.len());
            cols.insert(at, column);
        });
    }

    /// Removes the column with id `id`. Returns `false` if the id does not exist or if
    /// it is the only column (the grid needs at least one).
    pub fn remove_column(&mut self, id: &str) -> bool {
        let (position, len) = {
            let cols = self.cols.borrow();
            (
                cols.columns.iter().position(|c| c.id == id),
                cols.columns.len(),
            )
        };
        let Some(position) = position else {
            return false;
        };
        if len <= 1 {
            return false;
        }
        self.columns_changed(|cols| {
            cols.remove(position);
        });
        true
    }

    pub(super) fn invalidate_rows(&mut self) {
        if let Some(list) = self.body_mut() {
            list.invalidate();
        }
        self.focus_body();
    }

    pub(super) fn after_structure_change(&mut self) {
        self.shared.borrow_mut().refresh();
        self.after_rows_changed();
    }

    /// [`after_structure_change`](Self::after_structure_change)
    /// when only `nodes` opened, closed or got their children.
    pub(super) fn after_nodes_changed(&mut self, nodes: &[NodeId]) {
        self.shared.borrow_mut().refresh_nodes(nodes);
        self.after_rows_changed();
    }

    fn after_rows_changed(&mut self) {
        self.sync_total();
        self.invalidate_rows();
        self.ensure_ids();
        self.sync_expanded_bind();
        self.follow_edit_node();
    }

    /// Expanded nodes, sorted.
    pub(super) fn expanded_nodes(&self) -> Vec<NodeId> {
        let mut out: Vec<NodeId> = self.shared.borrow().expanded.iter().copied().collect();
        out.sort_unstable();
        out
    }

    /// Sets the expanded nodes (from a list or from the signal) and remembers
    /// them, so that the write-back does not echo them.
    pub(super) fn apply_expanded(&mut self, nodes: &[NodeId]) {
        {
            let mut s = self.shared.borrow_mut();
            s.expanded = nodes.iter().copied().collect();
            s.chevrons.clear();
        }
        self.expanded_written = self.expanded_nodes();
        self.after_structure_change();
    }

    /// Applies a new value of the signal; true when there was one.
    pub(super) fn sync_bind(&mut self) -> bool {
        match self.expanded_bind.as_ref().and_then(Bind::take) {
            Some(nodes) => {
                self.apply_expanded(&nodes);
                true
            }
            None => false,
        }
    }

    /// Writes the expansion to the signal, once per change.
    pub(super) fn sync_expanded_bind(&mut self) {
        let Some(bind) = &self.expanded_bind else {
            return;
        };
        let now = self.expanded_nodes();
        if now != self.expanded_written {
            bind.write(now.clone());
            self.expanded_written = now;
        }
    }
}
