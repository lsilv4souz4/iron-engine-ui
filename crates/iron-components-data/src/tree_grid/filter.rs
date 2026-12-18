//! Column filters of `Md3TreeGrid`: the data grid's [`ColumnFilter`] and its
//! test, over the tree.

use super::*;
use crate::data_grid_model::{ColumnFilter, PreparedFilter};
use crate::tree_view::{ChildState, TreeFilterView, MAX_TREE_DEPTH};
use iron_engine_core::core::id_hash::IdBuildHasher;
use std::collections::HashSet;

/// Why the rows are filtered again. Only a change of the filter itself is
/// announced: a refresh or an edit under the same filter is not news.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FilterCause {
    /// A filter was set, changed or removed: the new count is announced.
    FilterChanged,
    /// The data changed under the same filters (refresh, edit): silent.
    DataChanged,
}

impl Md3TreeGrid {
    /// Filter of the column with id `id` as the grid starts (builder form of
    /// [`set_filter`](Self::set_filter)).
    pub fn with_filter(mut self, id: &str, filter: ColumnFilter) -> Self {
        self.set_filter(id, Some(filter));
        self
    }

    /// Replaces the filter of the column with id `id` (`None` or an
    /// inactive filter removes it), filters again and announces the count.
    ///
    /// Filters of different columns combine with AND, by the data grid's
    /// rule ([`ColumnFilter`]; the tree column is tested by its label). A
    /// node that passes is listed with its ancestors, and the ancestors are
    /// shown open; the other nodes are hidden, and so are the children of a
    /// match that do not pass themselves. The expansion the user made (and
    /// a [`with_expanded`](Self::with_expanded) signal) is left as it was: closing an opened
    /// ancestor lasts while the filter is on, and clearing the filters
    /// brings the earlier expansion back. Only loaded children are searched
    /// (a lazy node is not asked for its children); a later
    /// [`refresh`](Self::refresh) or edit filters again.
    pub fn set_filter(&mut self, id: &str, filter: Option<ColumnFilter>) {
        let filter = filter.filter(ColumnFilter::is_active);
        let at = self.filters.iter().position(|(c, _)| c == id);
        match (at, filter) {
            (Some(i), Some(f)) => {
                if self.filters.get(i).is_some_and(|(_, old)| *old == f) {
                    return;
                }
                if let Some(slot) = self.filters.get_mut(i) {
                    slot.1 = f;
                }
            }
            (Some(i), None) => {
                self.filters.remove(i);
            }
            (None, Some(f)) => {
                if !self.cols.borrow().columns.iter().any(|c| c.id == id) {
                    return;
                }
                self.filters.push((id.to_owned(), f));
            }
            (None, None) => return,
        }
        self.refilter(FilterCause::FilterChanged);
    }

    /// Removes all filters; the user's expansion shows again.
    pub fn clear_filters(&mut self) {
        if self.filters.is_empty() {
            return;
        }
        self.filters.clear();
        self.refilter(FilterCause::FilterChanged);
    }

    /// Active filter of the column with id `id`, if any.
    pub fn filter(&self, id: &str) -> Option<&ColumnFilter> {
        self.filters.iter().find(|(c, _)| c == id).map(|(_, f)| f)
    }

    /// Nodes that pass the filters, or `None` without a filter.
    pub fn filter_match_count(&self) -> Option<usize> {
        self.shared.borrow().filter.as_ref().map(|f| f.matches)
    }

    /// "3 de 12 linhas" (pt-BR): the nodes that pass the filters out of the
    /// loaded nodes; empty without a filter.
    pub fn filter_count_text(&self) -> String {
        let (matches, total) = match &self.shared.borrow().filter {
            Some(f) => (f.matches, f.total),
            None => return String::new(),
        };
        let locale = self.cols.borrow().locale;
        crate::grid_common::filtered_count_text(UiStrings::of(locale), locale, matches, total)
    }

    /// Applies the filters again (after a change of filter, data or
    /// columns) and relists the rows. The count is announced only for
    /// [`FilterCause::FilterChanged`].
    pub(super) fn refilter(&mut self, cause: FilterCause) {
        let view = self.filter_view();
        let announce_count = view.is_some() && cause == FilterCause::FilterChanged;
        {
            let mut s = self.shared.borrow_mut();
            // The nodes the user closed under the old filter stay closed.
            let closed = s.filter.take().map(|f| f.closed).unwrap_or_default();
            s.filter = view.map(|mut v| {
                v.closed = closed
                    .into_iter()
                    .filter(|id| v.opened.contains(id))
                    .collect();
                v
            });
        }
        self.after_structure_change();
        if announce_count {
            announce(self.filter_count_text(), AccessibleLive::Polite);
        }
    }

    /// Filters again, silently, only when a filter is on (the data changed,
    /// not the filter).
    pub(super) fn refilter_if_filtered(&mut self) -> bool {
        if self.filters.is_empty() {
            return false;
        }
        self.refilter(FilterCause::DataChanged);
        true
    }

    /// Walks the loaded tree and lists the matches and their ancestors.
    fn filter_view(&self) -> Option<TreeFilterView> {
        let cols = self.cols.borrow();
        let active: Vec<(usize, PreparedFilter)> = self
            .filters
            .iter()
            .filter_map(|(id, f)| {
                let c = cols.columns.iter().position(|col| col.id == *id)?;
                Some((c, f.prepared()))
            })
            .collect();
        if active.is_empty() {
            return None;
        }
        let s = self.shared.borrow();
        let passes = |node: NodeId| {
            active.iter().all(|(c, f)| {
                let Some(column) = cols.columns.get(*c) else {
                    return true;
                };
                if *c == cols.tree {
                    // The label is the value and the text: no copy of it.
                    let value = CellValue::Text(s.provider.label(node));
                    return crate::grid_common::cell_passes(column, &value, f, || match &value {
                        CellValue::Text(label) => label.as_str(),
                        _ => "",
                    });
                }
                let value = s.provider.cell(node, &column.id);
                crate::grid_common::cell_passes(column, &value, f, || {
                    format_cell(column, &value, cols.locale, &cols.calendar)
                })
            })
        };
        // Depth first, each node once (a cycle from the provider ends there).
        let mut order: Vec<(NodeId, Option<NodeId>)> = Vec::new();
        let mut seen: HashSet<NodeId, IdBuildHasher> = HashSet::default();
        let mut stack: Vec<(NodeId, Option<NodeId>, usize)> = (0..s.provider.root_count())
            .rev()
            .map(|i| (s.provider.root(i), None, 1))
            .collect();
        while let Some((node, parent, level)) = stack.pop() {
            if !seen.insert(node) {
                continue;
            }
            order.push((node, parent));
            if level >= MAX_TREE_DEPTH {
                continue;
            }
            // Children the tree loaded are read in place, and the provider
            // is asked only for a node that says it has children: a leaf
            // costs no list.
            let below = |child: &NodeId| (*child, Some(node), level + 1);
            if let Some(children) = s.loaded.get(&node) {
                stack.extend(children.iter().rev().map(below));
            } else if s.provider.has_children(node) {
                if let ChildState::Loaded(children) = s.provider.children(node) {
                    stack.extend(children.iter().rev().map(below));
                }
            }
        }
        let mut view = TreeFilterView {
            total: order.len(),
            ..TreeFilterView::default()
        };
        // Children come after their parent: walking back, a node knows
        // whether one of its children is shown.
        for &(node, parent) in order.iter().rev() {
            let hit = passes(node);
            view.matches += usize::from(hit);
            if hit || view.opened.contains(&node) {
                view.shown.insert(node);
                if let Some(parent) = parent {
                    view.opened.insert(parent);
                }
            }
        }
        Some(view)
    }
}
