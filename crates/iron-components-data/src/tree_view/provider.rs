//! Contract of the tree node provider (`TreeProvider`) and the children state.

use super::*;

/// State of a node's children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildState {
    /// Known children, in order.
    Loaded(Vec<NodeId>),
    /// The provider is already fetching (the row shows the loading indicator).
    Loading,
    /// Not requested yet: the tree calls `request_children` on expansion.
    Unloaded,
}

/// Lazy source of the nodes of an [`Md3TreeView`].
pub trait TreeProvider {
    /// How many roots.
    fn root_count(&self) -> usize;
    /// Id of root `index` (`0..root_count`).
    fn root(&self, index: usize) -> NodeId;
    /// Children of `node`.
    fn children(&self, node: NodeId) -> ChildState;
    /// `node` may have children (shows the chevron even before loading).
    fn has_children(&self, node: NodeId) -> bool;
    /// Requests the children of `node`, which were [`ChildState::Unloaded`].
    /// Reply with `reply.send(ids)` now or later (a conductor timer or
    /// executor). Dropping `reply` without replying collapses the node.
    fn request_children(&mut self, node: NodeId, reply: ChildReply) {
        let _ = (node, reply);
    }
    /// The tree received the children of `node` (through `request_children`).
    fn children_loaded(&mut self, node: NodeId, children: &[NodeId]) {
        let _ = (node, children);
    }
    /// Node label (also used by type-ahead search).
    fn label(&self, node: NodeId) -> String;
    /// SVG path (viewBox 24) of the node icon.
    fn icon(&self, node: NodeId) -> Option<&'static str> {
        let _ = node;
        None
    }
    /// Stable key (row reuse and accessibility ids).
    fn key(&self, node: NodeId) -> u64 {
        node
    }
    /// Whether the node is disabled; by default, none is.
    fn is_disabled(&self, node: NodeId) -> bool {
        let _ = node;
        false
    }
    /// Value of column `column` of the node (extra treegrid columns).
    fn cell(&self, node: NodeId, column: &str) -> CellValue {
        let _ = (node, column);
        CellValue::Empty
    }
    /// Moves `node` before, inside or after `target` (drag and drop
    /// or Ctrl+arrows). Return `true` when the tree changed: the widget then
    /// reloads the rows and calls its `with_drag_drop` callback. The
    /// default refuses, and the callback alone tells the owner.
    fn move_node(&mut self, node: NodeId, target: NodeId, position: DropPosition) -> bool {
        let _ = (node, target, position);
        false
    }
    /// Writes the value of column `column` of the node (treegrid cell
    /// editing). The default is read-only, like `RowProvider::set_cell`.
    fn set_cell(&mut self, node: NodeId, column: &str, value: CellValue) -> Result<(), String> {
        let _ = (node, column, value);
        Err(UiStrings::of(Locale::default()).grid_read_only.into())
    }
    /// Accepts [`TreeProvider::set_cell`]; without this the treegrid does not edit.
    fn is_editable(&self) -> bool {
        false
    }
}
