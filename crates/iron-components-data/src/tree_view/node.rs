//! In-memory tree (`TreeNode`) and the `VecTreeProvider` provider.

use super::*;

/// Node of an in-memory tree for [`VecTreeProvider`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TreeNode {
    /// Node label.
    pub label: String,
    /// Optional node icon.
    pub icon: Option<&'static str>,
    /// Direct children of the node.
    pub children: Vec<TreeNode>,
    /// Whether the node is disabled.
    pub disabled: bool,
    /// Values by column id (treegrid).
    pub cells: Vec<(String, CellValue)>,
}

impl TreeNode {
    /// Creates a node with the given label and no children.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            ..Self::default()
        }
    }
    /// Sets the node icon (builder).
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Sets the node children (builder).
    pub fn with_children(mut self, children: Vec<TreeNode>) -> Self {
        self.children = children;
        self
    }
    /// Adds a child to the node (builder).
    pub fn with_child(mut self, child: TreeNode) -> Self {
        self.children.push(child);
        self
    }
    with_disabled_builder!(
        /// Sets whether the node is disabled (builder).
        field disabled
    );
    /// Value of column `column` (treegrid).
    pub fn with_cell(mut self, column: impl Into<String>, value: impl Into<CellValue>) -> Self {
        self.cells.push((column.into(), value.into()));
        self
    }
}

/// Eager adapter: a tree of [`TreeNode`] in an arena. Ids
/// follow breadth-first order (roots first).
#[derive(Debug, Clone, Default)]
pub struct VecTreeProvider {
    pub(super) labels: Vec<String>,
    pub(super) icons: Vec<Option<&'static str>>,
    pub(super) disabled: Vec<bool>,
    pub(super) cells: Vec<Vec<(String, CellValue)>>,
    pub(super) children: Vec<Vec<NodeId>>,
    pub(super) parents: Vec<Option<NodeId>>,
    pub(super) roots: Vec<NodeId>,
}

impl VecTreeProvider {
    /// Creates the tree from the given root nodes.
    pub fn new(roots: Vec<TreeNode>) -> Self {
        let mut out = Self::default();
        let mut queue: VecDeque<(TreeNode, Option<NodeId>)> =
            roots.into_iter().map(|n| (n, None)).collect();
        while let Some((node, parent)) = queue.pop_front() {
            let id = out.labels.len() as NodeId;
            out.labels.push(node.label);
            out.icons.push(node.icon);
            out.disabled.push(node.disabled);
            out.cells.push(node.cells);
            out.children.push(Vec::with_capacity(node.children.len()));
            out.parents.push(parent);
            match parent {
                Some(p) => {
                    if let Some(list) = out.children.get_mut(p as usize) {
                        list.push(id);
                    }
                }
                None => out.roots.push(id),
            }
            queue.extend(node.children.into_iter().map(|c| (c, Some(id))));
        }
        out
    }
    /// Total number of nodes.
    pub fn len(&self) -> usize {
        self.labels.len()
    }
    /// Whether the tree has no nodes.
    pub fn is_empty(&self) -> bool {
        self.labels.is_empty()
    }
    /// Parent node of `node`, if any.
    pub fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.parents.get(node as usize).copied().flatten()
    }
    /// Ids of the direct children of `node`.
    pub fn child_ids(&self, node: NodeId) -> &[NodeId] {
        self.children
            .get(node as usize)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
    /// Whether `node` is `ancestor` or one of its descendants.
    fn is_within(&self, node: NodeId, ancestor: NodeId) -> bool {
        let mut at = Some(node);
        while let Some(n) = at {
            if n == ancestor {
                return true;
            }
            at = self.parent(n);
        }
        false
    }

    /// Detaches `node` from its parent (or the roots).
    fn detach(&mut self, node: NodeId) {
        match self.parent(node) {
            Some(p) => {
                if let Some(list) = self.children.get_mut(p as usize) {
                    list.retain(|c| *c != node);
                }
            }
            None => self.roots.retain(|c| *c != node),
        }
    }

    /// First node (breadth-first) with this label.
    pub fn find(&self, label: &str) -> Option<NodeId> {
        self.labels
            .iter()
            .position(|l| l == label)
            .map(|i| i as NodeId)
    }
}

impl TreeProvider for VecTreeProvider {
    fn root_count(&self) -> usize {
        self.roots.len()
    }
    fn root(&self, index: usize) -> NodeId {
        self.roots.get(index).copied().unwrap_or_default()
    }
    fn children(&self, node: NodeId) -> ChildState {
        ChildState::Loaded(self.child_ids(node).to_vec())
    }
    fn has_children(&self, node: NodeId) -> bool {
        !self.child_ids(node).is_empty()
    }
    fn label(&self, node: NodeId) -> String {
        self.labels.get(node as usize).cloned().unwrap_or_default()
    }
    fn icon(&self, node: NodeId) -> Option<&'static str> {
        self.icons.get(node as usize).copied().flatten()
    }
    fn is_disabled(&self, node: NodeId) -> bool {
        self.disabled.get(node as usize).copied().unwrap_or(false)
    }
    fn cell(&self, node: NodeId, column: &str) -> CellValue {
        self.cells
            .get(node as usize)
            .and_then(|cells| cells.iter().find(|(id, _)| id == column))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }
    /// Replaces (or adds) the node's value of `column`.
    fn set_cell(&mut self, node: NodeId, column: &str, value: CellValue) -> Result<(), String> {
        let cells = self.cells.get_mut(node as usize).ok_or_else(|| {
            UiStrings::of(Locale::default())
                .grid_row_missing
                .to_string()
        })?;
        match cells.iter_mut().find(|(id, _)| id == column) {
            Some((_, slot)) => *slot = value,
            None => cells.push((column.to_owned(), value)),
        }
        Ok(())
    }
    fn is_editable(&self) -> bool {
        true
    }
    /// Re-parents in the arena; refused onto itself or a descendant.
    fn move_node(&mut self, node: NodeId, target: NodeId, position: DropPosition) -> bool {
        let n = node as usize;
        if n >= self.labels.len() || (target as usize) >= self.labels.len() {
            return false;
        }
        if self.is_within(target, node) {
            return false;
        }
        self.detach(node);
        let parent = match position {
            DropPosition::Inside => Some(target),
            DropPosition::Before | DropPosition::After => self.parent(target),
        };
        let list = match parent {
            Some(p) => match self.children.get_mut(p as usize) {
                Some(list) => list,
                None => return false,
            },
            None => &mut self.roots,
        };
        match position {
            DropPosition::Inside => list.push(node),
            DropPosition::Before | DropPosition::After => {
                let at = list.iter().position(|c| *c == target).unwrap_or(list.len());
                let at = if position == DropPosition::After {
                    at + 1
                } else {
                    at
                };
                list.insert(at.min(list.len()), node);
            }
        }
        if let Some(slot) = self.parents.get_mut(n) {
            *slot = parent;
        }
        true
    }
}
