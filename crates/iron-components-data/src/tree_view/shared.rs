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
    /// Motion of the theme, for the chevron springs.
    pub(crate) motion: md3_design::MotionTokens,
    pub(crate) checkboxes: bool,
    pub(crate) guides: bool,
    pub(crate) selection: TreeSelection,
    pub(crate) focus: usize,
    pub(crate) focused: bool,
    /// The row under the pointer, tracked while the rows have state patches.
    pub(crate) hovered: Option<NodeId>,
    /// State style of the rows set on the tree view.
    pub(crate) item_style: iron_controls::widget_kit::style::StyleOverride,
    /// Style change of the hovered or keyboard-current row of a tree view.
    pub(crate) rows_fade: iron_controls::widget_kit::state_fade::ItemFade<NodeId>,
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
    /// The treegrid's filter view (`None`: every node is listed).
    pub(crate) filter: Option<TreeFilterView>,
}

/// What a treegrid filter lists: the matching nodes and their ancestors,
/// the ancestors shown open. It lies over the expansion: `expanded`, the
/// user's own, is not touched, so clearing the filter brings it back.
#[derive(Debug, Clone, Default)]
pub(crate) struct TreeFilterView {
    /// Listed nodes: the matches and their ancestors.
    pub(crate) shown: HashSet<NodeId, IdBuildHasher>,
    /// Ancestors of a match: open while the filter is on.
    pub(crate) opened: HashSet<NodeId, IdBuildHasher>,
    /// Ancestors the user closed while the filter is on.
    pub(crate) closed: HashSet<NodeId, IdBuildHasher>,
    /// Nodes that pass the filter.
    pub(crate) matches: usize,
    /// Nodes the filter tested (the loaded tree).
    pub(crate) total: usize,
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
