//! Tree model types: ids, aliases, selection mode and sibling ordering.

use super::*;

/// Identity of a node, defined by the provider.
pub type NodeId = u64;

/// Reply to [`TreeProvider::request_children`]: send the children ids.
pub type ChildReply = ReplySender<Vec<NodeId>>;

/// Default height of a tree row (dp), before density.
pub const TREE_ROW_DP: f32 = 48.0;
/// Initial row margin (dp).
pub(crate) const ROW_PAD: f32 = 12.0;
/// Icons, chevron and checkbox (dp).
pub(crate) const GLYPH: f32 = 24.0;
/// Chevron rest threshold.
pub(super) const CHEVRON_REST: f32 = 0.002;
/// Synchronous load rounds in one `refresh` (providers that reply immediately).
pub(super) const MAX_SYNC_ROUNDS: usize = 64;
/// Deepest level (1 for roots) whose children are opened. A node at this
/// level is listed but not expanded, so a chain of nodes ends here.
pub(super) const MAX_TREE_DEPTH: usize = 256;

/// Selection mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TreeSelection {
    /// No selection (Space only toggles the checkbox, if any).
    #[default]
    None,
    /// One node at a time.
    Single,
    /// Multiple nodes (`multiselectable` on the root).
    Multi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FlatRow {
    pub(crate) id: NodeId,
    /// 1 for roots.
    pub(crate) level: usize,
    pub(crate) pos: usize,
    pub(crate) size: usize,
    pub(crate) branch: bool,
    pub(crate) loading: bool,
}

/// Ordering of siblings (treegrid): column id (`None`: the label)
/// and direction.
pub(crate) type SiblingSort = (Option<String>, SortDirection);

/// Cached sort of one parent's children: the provider's order it was built
/// from (the key) and the sorted result. Reused only while the provider still
/// returns exactly the same ids in the same order.
pub(crate) struct SortedSiblings {
    pub(super) input: Vec<NodeId>,
    pub(super) output: Vec<NodeId>,
}
