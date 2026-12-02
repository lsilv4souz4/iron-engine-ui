//! Shared tree state (`TreeShared`) and the flattening stack.

use super::*;

pub(crate) struct TreeShared {
    pub(crate) provider: Box<dyn TreeProvider>,
    /// In blocks; a row's parent and a node's row are looked up.
    pub(crate) rows: RowStore,
    /// Looked up for every listed row, so with the id hasher.
    pub(crate) expanded: HashSet<NodeId, IdBuildHasher>,
    pub(crate) loaded: HashMap<NodeId, Vec<NodeId>, IdBuildHasher>,
    pub(crate) pending: HashMap<NodeId, Reply<Vec<NodeId>>>,
    pub(crate) notify: Arc<ReplyNotify>,
    /// Nodes seen visible since the last prune: a seen node the
    /// provider no longer reaches is gone. The rows listed now are
    /// seen without being copied here; this holds the nodes the last prune
    /// reached and the rows that left the list since (a folder closed, a
    /// rebuild), so listing 10 million rows adds nothing to it.
    pub(crate) seen: HashSet<NodeId, IdBuildHasher>,
    pub(crate) selected: HashSet<NodeId>,
    pub(crate) checks: HashMap<NodeId, CheckState>,
    pub(crate) chevrons: HashMap<NodeId, ExpressiveSpring>,
    pub(crate) checkboxes: bool,
    pub(crate) guides: bool,
    pub(crate) selection: TreeSelection,
    pub(crate) focus: usize,
    pub(crate) focused: bool,
    pub(crate) spinner: f32,
    pub(crate) indent: f32,
    pub(crate) metrics: UiMetrics,
    /// Sibling order (`None`: the provider's order).
    pub(crate) sibling_sort: Option<SiblingSort>,
    /// Sorted sibling lists by parent (`None`: the roots).
    pub(crate) sorted: HashMap<Option<NodeId>, SortedSiblings>,
    /// Time spent sorting siblings in the last `refresh` (µs).
    pub(crate) sort_micros: u64,
    /// Rows with `loading` set, kept by `flatten`: `tick`
    /// asks "is anything loading?" without walking every row.
    pub(crate) loading_rows: usize,
}

impl std::fmt::Debug for TreeShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TreeShared")
            .field("rows", &self.rows.len())
            .field("expanded", &self.expanded.len())
            .field("pending", &self.pending.len())
            .finish_non_exhaustive()
    }
}

pub(super) struct StackFrame {
    pub(super) ids: Vec<NodeId>,
    pub(super) next: usize,
    pub(super) level: usize,
}
