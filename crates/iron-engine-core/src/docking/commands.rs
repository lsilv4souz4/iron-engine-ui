//! # Docking Commands & Invariant Preservation
//!
//! Atomic operations that maintain docking tree integrity:
//! - No panel duplication or loss
//! - Prunes empty TabGroups and collapses single-child splits
//! - Clamps split ratios according to min-size constraints

use crate::docking::model::{
    DockNode, DockZone, NodeIndex, PanelId, SplitAxis, TabGroupModel, WorkspaceModel,
};

/// Errors from invariant violations or command execution.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum InvariantError {
    /// Panel does not exist in the workspace.
    PanelNotFound(PanelId),
    /// Panel already exists in the workspace.
    PanelAlreadyExists(PanelId),
    /// Target tab group does not exist.
    TargetGroupNotFound(NodeIndex),
    /// The zone splits or joins a specific group, but none was given.
    TargetGroupRequired,
    /// Invalid splitter ratio (not finite or outside (0, 1)).
    InvalidRatio(String),
    /// Workspace with no root and no panels.
    EmptyWorkspace,
    /// Tab group with no panels.
    EmptyTabGroup(NodeIndex),
    /// Active tab outside the bounds of the group.
    InvalidActiveTab(NodeIndex),
    /// Duplicate node identifier in the tree.
    DuplicateNodeIndex(NodeIndex),
    /// Next node identifier is not greater than the ones present.
    InvalidNextNodeId {
        /// Next node identifier provided.
        next_id: u32,
        /// Greatest node identifier present in the tree.
        max_present: u32,
    },
    /// Invalid geometry (dimensions or position not finite or not positive).
    InvalidGeometry(String),
    /// Node identifier space exhausted.
    NodeIdExhausted,
    /// Tab index outside the bounds of the group.
    TabIndexOutOfBounds {
        /// Group that contains the tab.
        group_id: NodeIndex,
        /// Source index of the tab.
        from: usize,
        /// Destination index of the tab.
        to: usize,
    },
}

impl std::fmt::Display for InvariantError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PanelNotFound(p) => write!(f, "Panel not found in workspace: {}", p),
            Self::PanelAlreadyExists(p) => write!(f, "Panel already exists in workspace: {}", p),
            Self::TargetGroupNotFound(id) => {
                write!(f, "Target TabGroup with id {:?} not found", id)
            }
            Self::TargetGroupRequired => {
                write!(f, "This dock zone requires a target TabGroup")
            }
            Self::InvalidRatio(s) => write!(f, "Invalid split ratio: {}", s),
            Self::EmptyWorkspace => write!(f, "Workspace has no root or panels"),
            Self::EmptyTabGroup(id) => write!(f, "TabGroup {:?} is empty", id),
            Self::InvalidActiveTab(id) => {
                write!(f, "TabGroup {:?} has active_tab out of bounds", id)
            }
            Self::DuplicateNodeIndex(id) => write!(f, "Duplicate NodeIndex {:?}", id),
            Self::InvalidNextNodeId {
                next_id,
                max_present,
            } => {
                write!(
                    f,
                    "next_node_id ({}) must be > max_present ({})",
                    next_id, max_present
                )
            }
            Self::InvalidGeometry(s) => write!(f, "Invalid geometry: {}", s),
            Self::NodeIdExhausted => write!(f, "NodeIndex space exhausted (reached u32::MAX)"),
            Self::TabIndexOutOfBounds { group_id, from, to } => write!(
                f,
                "Tab index out of bounds in group {:?}: from {} to {}",
                group_id, from, to
            ),
        }
    }
}

impl std::error::Error for InvariantError {}

/// Atomic workspace commands.
#[derive(Debug, Clone, PartialEq)]
pub enum DockCommand {
    /// Activates a specific tab in a TabGroup.
    SelectTab {
        /// Panel of the tab to activate.
        panel: PanelId,
    },
    /// Reorders tabs within the same group.
    ReorderTab {
        /// Group where the tab is reordered.
        group_id: NodeIndex,
        /// Current position of the tab.
        from: usize,
        /// New position of the tab.
        to: usize,
    },
    /// Closes a workspace panel.
    ClosePanel {
        /// Painel a fechar.
        panel: PanelId,
    },
    /// Docks a panel into a specific zone of a target group or of the outer edge.
    DockPanel {
        /// Painel a encaixar.
        source_panel: PanelId,
        /// Target group; None for the outer edges.
        target_group: Option<NodeIndex>,
        /// Docking zone in the target group.
        zone: DockZone,
    },
    /// Resizes a split divider.
    ResizeSplit {
        /// Identifier of the splitter to resize.
        split_id: NodeIndex,
        /// New ratio of the first child.
        new_ratio: f32,
    },
    /// Detaches a panel into an independent floating window.
    FloatPanel {
        /// Painel a desacoplar.
        panel: PanelId,
        /// Initial rectangle of the floating window.
        bounds: crate::docking::model::DockRect,
    },
}

impl WorkspaceModel {
    /// Applies an atomic command, guaranteeing all invariants and preserving the model on error.
    pub fn apply(&mut self, cmd: DockCommand) -> Result<(), InvariantError> {
        // Local commands (tab, order, divider) check their
        // preconditions before changing anything and do not alter the shape of the tree,
        // so they apply in place, without cloning the workspace.
        if matches!(
            cmd,
            DockCommand::SelectTab { .. }
                | DockCommand::ReorderTab { .. }
                | DockCommand::ResizeSplit { .. }
        ) {
            return self.apply_internal(cmd);
        }
        let mut candidate = self.clone();
        candidate.apply_internal(cmd)?;
        candidate.normalize();
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }

    /// Applies a batch transaction of commands atomically.
    /// If any command fails or breaks the invariants, no change is committed.
    pub fn apply_batch(&mut self, commands: &[DockCommand]) -> Result<(), InvariantError> {
        let mut candidate = self.clone();
        for cmd in commands {
            candidate.apply_internal(cmd.clone())?;
            candidate.normalize();
        }
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }

    fn apply_internal(&mut self, cmd: DockCommand) -> Result<(), InvariantError> {
        match cmd {
            DockCommand::SelectTab { panel } => {
                if !self.contains_panel(&panel) {
                    return Err(InvariantError::PanelNotFound(panel));
                }
                self.select_tab_internal(&panel);
                self.focused_panel = Some(panel);
                Ok(())
            }
            DockCommand::ReorderTab { group_id, from, to } => {
                self.reorder_tab_internal(group_id, from, to)
            }
            DockCommand::ClosePanel { panel } => {
                if !self.contains_panel(&panel) {
                    return Err(InvariantError::PanelNotFound(panel));
                }
                // The neighbour in the same group (right, else left) is read before
                // the tab leaves it, so focus stays where the user is.
                let neighbour = self.find_panel_group(&panel).and_then(|g| {
                    let index = g.tabs.iter().position(|p| p == &panel)?;
                    g.tabs
                        .get(index + 1)
                        .or_else(|| index.checked_sub(1).and_then(|i| g.tabs.get(i)))
                        .cloned()
                });
                self.remove_panel_internal(&panel);
                self.normalize();
                if self.focused_panel.as_ref() == Some(&panel) {
                    match neighbour.filter(|next| self.contains_panel(next)) {
                        Some(next) => {
                            self.select_tab_internal(&next);
                            self.focused_panel = Some(next);
                        }
                        None => self.focused_panel = self.all_panels().first().cloned(),
                    }
                }
                Ok(())
            }
            DockCommand::ResizeSplit {
                split_id,
                new_ratio,
            } => {
                if !new_ratio.is_finite() || new_ratio <= 0.0 || new_ratio >= 1.0 {
                    return Err(InvariantError::InvalidRatio(format!("{:.4}", new_ratio)));
                }
                let clamped = new_ratio.clamp(0.05, 0.95);
                if !self.resize_split_internal(split_id, clamped) {
                    return Err(InvariantError::TargetGroupNotFound(split_id));
                }
                Ok(())
            }
            DockCommand::DockPanel {
                source_panel,
                target_group,
                zone,
            } => {
                // If a target_group is given, check that it exists in the model BEFORE removing
                if let Some(target_id) = target_group {
                    let target_exists = self.find_tab_group(target_id).is_some();
                    if !target_exists {
                        return Err(InvariantError::TargetGroupNotFound(target_id));
                    }

                    // If the operation targets the group that already holds the panel:
                    if let Some(current_group) = self.find_panel_group(&source_panel) {
                        if current_group.id == target_id {
                            match zone {
                                DockZone::CenterTab => {
                                    // Auto-dock in the same group only selects the tab
                                    self.select_tab_internal(&source_panel);
                                    self.focused_panel = Some(source_panel);
                                    return Ok(());
                                }
                                DockZone::Left
                                | DockZone::Right
                                | DockZone::Top
                                | DockZone::Bottom
                                    if current_group.tabs.len() == 1 =>
                                {
                                    return Err(InvariantError::InvalidGeometry(
                                        "Cannot split a single-panel group with itself".to_string(),
                                    ));
                                }
                                _ => {}
                            }
                        }
                    }
                }

                // 1. Remove from the source, if present
                let panel_was_present = self.contains_panel(&source_panel);
                if panel_was_present {
                    self.remove_panel_internal(&source_panel);
                    self.normalize();
                }

                // 2. Insert into the requested zone
                self.dock_panel_internal(source_panel.clone(), target_group, zone)?;
                self.normalize();
                self.focused_panel = Some(source_panel);
                Ok(())
            }
            DockCommand::FloatPanel { panel, bounds } => {
                if !self.contains_panel(&panel) {
                    return Err(InvariantError::PanelNotFound(panel));
                }
                if !bounds.x.is_finite() || !bounds.y.is_finite() {
                    return Err(InvariantError::InvalidGeometry(
                        "Floating window position must be finite".to_string(),
                    ));
                }
                if !bounds.width.is_finite()
                    || !bounds.height.is_finite()
                    || bounds.width <= 0.0
                    || bounds.height <= 0.0
                {
                    return Err(InvariantError::InvalidGeometry(
                        "Floating window dimensions must be positive finite values".to_string(),
                    ));
                }
                self.remove_panel_internal(&panel);
                self.normalize();
                let fl_id = self.allocate_id()?;
                let grp_id = self.allocate_id()?;
                let group = TabGroupModel::new(grp_id, panel.clone());
                let fl = crate::docking::model::FloatingWindowModel::new(
                    fl_id,
                    panel.as_str(),
                    DockNode::Tabs(group),
                    bounds,
                );
                self.floating.push(fl);
                self.focused_panel = Some(panel);
                Ok(())
            }
        }
    }

    /// Finds a tab group by its ID.
    pub fn find_tab_group(&self, id: NodeIndex) -> Option<&TabGroupModel> {
        if let Some(root) = &self.root {
            if let Some(g) = Self::find_group_in_node(root, id) {
                return Some(g);
            }
        }
        for f in &self.floating {
            if let Some(g) = Self::find_group_in_node(&f.root, id) {
                return Some(g);
            }
        }
        None
    }

    fn find_group_in_node(node: &DockNode, id: NodeIndex) -> Option<&TabGroupModel> {
        match node {
            DockNode::Tabs(g) => {
                if g.id == id {
                    Some(g)
                } else {
                    None
                }
            }
            DockNode::Split { first, second, .. } => {
                Self::find_group_in_node(first, id).or_else(|| Self::find_group_in_node(second, id))
            }
        }
    }

    /// Finds the tab group that contains a panel.
    pub fn find_panel_group(&self, panel: &PanelId) -> Option<&TabGroupModel> {
        if let Some(root) = &self.root {
            if let Some(g) = root.find_panel_group(panel) {
                return Some(g);
            }
        }
        for f in &self.floating {
            if let Some(g) = f.root.find_panel_group(panel) {
                return Some(g);
            }
        }
        None
    }

    fn select_tab_internal(&mut self, panel: &PanelId) {
        if let Some(root) = &mut self.root {
            Self::select_in_node(root, panel);
        }
        for f in &mut self.floating {
            Self::select_in_node(&mut f.root, panel);
        }
    }

    fn select_in_node(node: &mut DockNode, panel: &PanelId) -> bool {
        match node {
            DockNode::Tabs(g) => g.select_panel(panel),
            DockNode::Split { first, second, .. } => {
                Self::select_in_node(first, panel) || Self::select_in_node(second, panel)
            }
        }
    }

    /// Allocates a new unique node identifier, guaranteeing there is no saturation/overflow.
    pub fn allocate_id(&mut self) -> Result<NodeIndex, InvariantError> {
        if self.next_node_id == u32::MAX {
            return Err(InvariantError::NodeIdExhausted);
        }
        let id = NodeIndex(self.next_node_id);
        self.next_node_id = self.next_node_id.saturating_add(1);
        Ok(id)
    }

    fn reorder_tab_internal(
        &mut self,
        group_id: NodeIndex,
        from: usize,
        to: usize,
    ) -> Result<(), InvariantError> {
        if let Some(root) = &mut self.root {
            if let Some(res) = Self::reorder_in_node(root, group_id, from, to) {
                return res;
            }
        }
        for f in &mut self.floating {
            if let Some(res) = Self::reorder_in_node(&mut f.root, group_id, from, to) {
                return res;
            }
        }
        Err(InvariantError::TargetGroupNotFound(group_id))
    }

    fn reorder_in_node(
        node: &mut DockNode,
        group_id: NodeIndex,
        from: usize,
        to: usize,
    ) -> Option<Result<(), InvariantError>> {
        match node {
            DockNode::Tabs(g) => {
                if g.id == group_id {
                    if from >= g.tabs.len() || to >= g.tabs.len() {
                        Some(Err(InvariantError::TabIndexOutOfBounds {
                            group_id,
                            from,
                            to,
                        }))
                    } else {
                        let active_panel = g.active_panel().cloned();
                        let item = g.tabs.remove(from);
                        g.tabs.insert(to, item);
                        if let Some(active) = &active_panel {
                            if let Some(pos) = g.tabs.iter().position(|p| p == active) {
                                g.active_tab = pos;
                            }
                        }
                        Some(Ok(()))
                    }
                } else {
                    None
                }
            }
            DockNode::Split { first, second, .. } => {
                Self::reorder_in_node(first, group_id, from, to)
                    .or_else(|| Self::reorder_in_node(second, group_id, from, to))
            }
        }
    }

    fn remove_panel_internal(&mut self, panel: &PanelId) {
        if let Some(root) = &mut self.root {
            Self::remove_from_node(root, panel);
        }
        for f in &mut self.floating {
            Self::remove_from_node(&mut f.root, panel);
        }
    }

    fn remove_from_node(node: &mut DockNode, panel: &PanelId) -> bool {
        match node {
            DockNode::Tabs(g) => g.remove_panel(panel),
            DockNode::Split { first, second, .. } => {
                Self::remove_from_node(first, panel) || Self::remove_from_node(second, panel)
            }
        }
    }

    fn resize_split_internal(&mut self, split_id: NodeIndex, ratio: f32) -> bool {
        if let Some(root) = &mut self.root {
            if Self::resize_in_node(root, split_id, ratio) {
                return true;
            }
        }
        for f in &mut self.floating {
            if Self::resize_in_node(&mut f.root, split_id, ratio) {
                return true;
            }
        }
        false
    }

    fn resize_in_node(node: &mut DockNode, split_id: NodeIndex, ratio: f32) -> bool {
        match node {
            DockNode::Split {
                id,
                ratio: r,
                first,
                second,
                ..
            } => {
                if *id == split_id {
                    *r = ratio;
                    true
                } else {
                    Self::resize_in_node(first, split_id, ratio)
                        || Self::resize_in_node(second, split_id, ratio)
                }
            }
            DockNode::Tabs(_) => false,
        }
    }

    fn dock_panel_internal(
        &mut self,
        panel: PanelId,
        target_group: Option<NodeIndex>,
        zone: DockZone,
    ) -> Result<(), InvariantError> {
        // An empty root accepts the first group, unless the caller targets a
        // specific group (which may live in a floating window).
        let outer = matches!(
            zone,
            DockZone::OuterLeft | DockZone::OuterRight | DockZone::OuterTop | DockZone::OuterBottom
        );
        if self.root.is_none() && (target_group.is_none() || outer) {
            let id = self.allocate_id()?;
            self.root = Some(DockNode::Tabs(TabGroupModel::new(id, panel)));
            return Ok(());
        }

        match zone {
            DockZone::CenterTab => {
                let tid = target_group.ok_or(InvariantError::TargetGroupRequired)?;
                let mut added = false;
                if let Some(root) = &mut self.root {
                    added = Self::add_tab_to_group(root, tid, panel.clone());
                }
                if !added {
                    for f in &mut self.floating {
                        if Self::add_tab_to_group(&mut f.root, tid, panel.clone()) {
                            added = true;
                            break;
                        }
                    }
                }
                if !added {
                    return Err(InvariantError::TargetGroupNotFound(tid));
                }
            }
            DockZone::Left | DockZone::Right | DockZone::Top | DockZone::Bottom => {
                let tid = target_group.ok_or(InvariantError::TargetGroupRequired)?;
                let (axis, first_is_new, ratio) = match zone {
                    DockZone::Left => (SplitAxis::Horizontal, true, 0.35),
                    DockZone::Right => (SplitAxis::Horizontal, false, 0.65),
                    DockZone::Top => (SplitAxis::Vertical, true, 0.35),
                    _ => (SplitAxis::Vertical, false, 0.65),
                };
                let in_root = self
                    .root
                    .as_ref()
                    .is_some_and(|root| Self::find_group_in_node(root, tid).is_some());
                let floating_index = if in_root {
                    None
                } else {
                    let index = self
                        .floating
                        .iter()
                        .position(|f| Self::find_group_in_node(&f.root, tid).is_some())
                        .ok_or(InvariantError::TargetGroupNotFound(tid))?;
                    Some(index)
                };
                let new_group_id = self.allocate_id()?;
                let split_id = self.allocate_id()?;
                let new_node = DockNode::Tabs(TabGroupModel::new(new_group_id, panel));
                let split = |node: DockNode, new_node: DockNode| {
                    Self::split_target_node(
                        node,
                        tid,
                        split_id,
                        axis,
                        ratio,
                        first_is_new,
                        new_node,
                    )
                };
                let replaced = match floating_index {
                    None => {
                        let root = self.root.take().ok_or(InvariantError::EmptyWorkspace)?;
                        let (node, ok) = split(root, new_node);
                        self.root = Some(node);
                        ok
                    }
                    Some(index) => {
                        // The new single-tab node is a valid placeholder while
                        // the window root is rebuilt around the target group.
                        let Some(window) = self.floating.get_mut(index) else {
                            return Err(InvariantError::TargetGroupNotFound(tid));
                        };
                        let old = std::mem::replace(&mut window.root, new_node.clone());
                        let (node, ok) = split(old, new_node);
                        window.root = node;
                        ok
                    }
                };
                if !replaced {
                    return Err(InvariantError::TargetGroupNotFound(tid));
                }
            }
            DockZone::OuterLeft
            | DockZone::OuterRight
            | DockZone::OuterTop
            | DockZone::OuterBottom => {
                let new_group_id = self.allocate_id()?;
                let split_id = self.allocate_id()?;
                let new_node = DockNode::Tabs(TabGroupModel::new(new_group_id, panel));
                let old_root = self.root.take().ok_or(InvariantError::EmptyWorkspace)?;

                let (axis, ratio, first, second) = match zone {
                    DockZone::OuterLeft => (
                        SplitAxis::Horizontal,
                        0.25,
                        Box::new(new_node),
                        Box::new(old_root),
                    ),
                    DockZone::OuterRight => (
                        SplitAxis::Horizontal,
                        0.75,
                        Box::new(old_root),
                        Box::new(new_node),
                    ),
                    DockZone::OuterTop => (
                        SplitAxis::Vertical,
                        0.25,
                        Box::new(new_node),
                        Box::new(old_root),
                    ),
                    _ => (
                        SplitAxis::Vertical,
                        0.75,
                        Box::new(old_root),
                        Box::new(new_node),
                    ),
                };

                self.root = Some(DockNode::Split {
                    id: split_id,
                    axis,
                    ratio,
                    first,
                    second,
                    min_first_dp: 120.0,
                    min_second_dp: 120.0,
                });
            }
        }
        Ok(())
    }

    fn add_tab_to_group(node: &mut DockNode, target_id: NodeIndex, panel: PanelId) -> bool {
        match node {
            DockNode::Tabs(g) => {
                if g.id == target_id {
                    if !g.tabs.contains(&panel) {
                        g.tabs.push(panel);
                        g.active_tab = g.tabs.len() - 1;
                    }
                    true
                } else {
                    false
                }
            }
            DockNode::Split { first, second, .. } => {
                Self::add_tab_to_group(first, target_id, panel.clone())
                    || Self::add_tab_to_group(second, target_id, panel)
            }
        }
    }

    fn split_target_node(
        current: DockNode,
        target_id: NodeIndex,
        split_id: NodeIndex,
        axis: SplitAxis,
        ratio: f32,
        first_is_new: bool,
        new_node: DockNode,
    ) -> (DockNode, bool) {
        match current {
            DockNode::Tabs(g) => {
                if g.id == target_id {
                    let (first, second) = if first_is_new {
                        (Box::new(new_node), Box::new(DockNode::Tabs(g)))
                    } else {
                        (Box::new(DockNode::Tabs(g)), Box::new(new_node))
                    };
                    (
                        DockNode::Split {
                            id: split_id,
                            axis,
                            ratio,
                            first,
                            second,
                            min_first_dp: 120.0,
                            min_second_dp: 120.0,
                        },
                        true,
                    )
                } else {
                    (DockNode::Tabs(g), false)
                }
            }
            DockNode::Split {
                id,
                axis: a,
                ratio: r,
                first,
                second,
                min_first_dp,
                min_second_dp,
            } => {
                let (new_first, ok1) = Self::split_target_node(
                    *first,
                    target_id,
                    split_id,
                    axis,
                    ratio,
                    first_is_new,
                    new_node.clone(),
                );
                if ok1 {
                    (
                        DockNode::Split {
                            id,
                            axis: a,
                            ratio: r,
                            first: Box::new(new_first),
                            second,
                            min_first_dp,
                            min_second_dp,
                        },
                        true,
                    )
                } else {
                    let (new_second, ok2) = Self::split_target_node(
                        *second,
                        target_id,
                        split_id,
                        axis,
                        ratio,
                        first_is_new,
                        new_node,
                    );
                    (
                        DockNode::Split {
                            id,
                            axis: a,
                            ratio: r,
                            first: Box::new(new_first),
                            second: Box::new(new_second),
                            min_first_dp,
                            min_second_dp,
                        },
                        ok2,
                    )
                }
            }
        }
    }

    /// Normalizes the tree:
    /// - Prunes empty TabGroups
    /// - Collapses redundant Splits where one of the sides was emptied
    pub fn normalize(&mut self) {
        if let Some(root) = self.root.take() {
            self.root = Self::normalize_node(root);
        }
        // Move each root instead of cloning it; empty windows are dropped.
        self.floating = std::mem::take(&mut self.floating)
            .into_iter()
            .filter_map(|mut window| {
                let root = window.root;
                let norm_root = Self::normalize_node(root)?;
                window.root = norm_root;
                Some(window)
            })
            .collect();
    }

    fn normalize_node(node: DockNode) -> Option<DockNode> {
        match node {
            DockNode::Tabs(g) => {
                if g.tabs.is_empty() {
                    None
                } else {
                    Some(DockNode::Tabs(g))
                }
            }
            DockNode::Split {
                id,
                axis,
                ratio,
                first,
                second,
                min_first_dp,
                min_second_dp,
            } => {
                let norm_first = Self::normalize_node(*first);
                let norm_second = Self::normalize_node(*second);

                match (norm_first, norm_second) {
                    (None, None) => None,
                    (Some(f), None) => Some(f),
                    (None, Some(s)) => Some(s),
                    (Some(f), Some(s)) => Some(DockNode::Split {
                        id,
                        axis,
                        ratio,
                        first: Box::new(f),
                        second: Box::new(s),
                        min_first_dp,
                        min_second_dp,
                    }),
                }
            }
        }
    }
}

/// Additive commands: splitter with minimum size and floating
/// windows. All validate before changing; on error the model stays intact.
impl WorkspaceModel {
    /// Like [`DockCommand::ResizeSplit`], but clamps the ratio so that the
    /// two sides respect the `min_size` of their groups, given the total size
    /// of the split along the axis (`extent`, in dp). Returns the applied ratio.
    pub fn resize_split_within(
        &mut self,
        split_id: NodeIndex,
        new_ratio: f32,
        extent: f32,
    ) -> Result<f32, InvariantError> {
        if !new_ratio.is_finite() || new_ratio <= 0.0 || new_ratio >= 1.0 {
            return Err(InvariantError::InvalidRatio(format!("{:.4}", new_ratio)));
        }
        if !extent.is_finite() || extent <= 0.0 {
            return Err(InvariantError::InvalidGeometry(
                "Split extent must be a positive finite value".to_string(),
            ));
        }
        let (min_first, min_second) = self
            .split_min_extents(split_id)
            .ok_or(InvariantError::TargetGroupNotFound(split_id))?;
        let mut lo = (min_first / extent).max(0.05);
        let mut hi = (1.0 - min_second / extent).min(0.95);
        if lo > hi {
            // It does not fit: split in proportion to the minimums.
            let total = (min_first + min_second).max(f32::EPSILON);
            let mid = (min_first / total).clamp(0.05, 0.95);
            lo = mid;
            hi = mid;
        }
        let ratio = new_ratio.clamp(lo, hi);
        if !self.resize_split_internal(split_id, ratio) {
            return Err(InvariantError::TargetGroupNotFound(split_id));
        }
        Ok(ratio)
    }

    /// Minimums (first, second) along the axis of split `split_id`.
    fn split_min_extents(&self, split_id: NodeIndex) -> Option<(f32, f32)> {
        let roots = self
            .root
            .iter()
            .chain(self.floating.iter().map(|f| &f.root));
        for root in roots {
            if let Some(DockNode::Split {
                axis,
                first,
                second,
                min_first_dp,
                min_second_dp,
                ..
            }) = root.find_node(split_id)
            {
                let (w1, h1) = first.min_size();
                let (w2, h2) = second.min_size();
                return Some(match axis {
                    SplitAxis::Horizontal => (w1.max(*min_first_dp), w2.max(*min_second_dp)),
                    SplitAxis::Vertical => (h1.max(*min_first_dp), h2.max(*min_second_dp)),
                });
            }
        }
        None
    }

    fn floating_mut(
        &mut self,
        window: NodeIndex,
    ) -> Result<&mut crate::docking::model::FloatingWindowModel, InvariantError> {
        self.floating
            .iter_mut()
            .find(|f| f.id == window)
            .ok_or(InvariantError::TargetGroupNotFound(window))
    }

    /// Moves floating window `window` to `(x, y)`.
    pub fn move_floating(
        &mut self,
        window: NodeIndex,
        x: f32,
        y: f32,
    ) -> Result<(), InvariantError> {
        if !x.is_finite() || !y.is_finite() {
            return Err(InvariantError::InvalidGeometry(
                "Floating window position must be finite".to_string(),
            ));
        }
        let fl = self.floating_mut(window)?;
        fl.bounds.x = x;
        fl.bounds.y = y;
        Ok(())
    }

    /// Resizes floating window `window`, without going below the minimum
    /// content size. Returns the applied size.
    pub fn resize_floating(
        &mut self,
        window: NodeIndex,
        width: f32,
        height: f32,
    ) -> Result<(f32, f32), InvariantError> {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return Err(InvariantError::InvalidGeometry(
                "Floating window dimensions must be positive finite values".to_string(),
            ));
        }
        let fl = self.floating_mut(window)?;
        let (min_w, min_h) = fl.root.min_size();
        fl.bounds.width = width.max(min_w);
        fl.bounds.height = height.max(min_h);
        fl.is_maximized = false;
        Ok((fl.bounds.width, fl.bounds.height))
    }

    /// Closes floating window `window` and returns the panels it had.
    pub fn close_floating(&mut self, window: NodeIndex) -> Result<Vec<PanelId>, InvariantError> {
        let index = self
            .floating
            .iter()
            .position(|f| f.id == window)
            .ok_or(InvariantError::TargetGroupNotFound(window))?;
        let closed = self.floating.remove(index).root.collect_panels();
        if self
            .focused_panel
            .as_ref()
            .is_some_and(|p| closed.contains(p))
        {
            self.focused_panel = self.all_panels().first().cloned();
        }
        Ok(closed)
    }
}

#[cfg(test)]
#[allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn two_panels() -> (WorkspaceModel, NodeIndex) {
        let mut ws = WorkspaceModel::new();
        let a = PanelId::new("a");
        ws.apply(DockCommand::DockPanel {
            source_panel: a.clone(),
            target_group: None,
            zone: DockZone::CenterTab,
        })
        .unwrap();
        let gid = ws.find_panel_group(&a).unwrap().id;
        ws.apply(DockCommand::DockPanel {
            source_panel: PanelId::new("b"),
            target_group: Some(gid),
            zone: DockZone::Left,
        })
        .unwrap();
        let split = match &ws.root {
            Some(DockNode::Split { id, .. }) => *id,
            _ => panic!("expected a split"),
        };
        (ws, split)
    }

    #[test]
    fn r10_resize_within_respects_min_size() {
        let (mut ws, split) = two_panels();
        // 400 dp, minimum 120 per side: range [0.3, 0.7].
        let r = ws.resize_split_within(split, 0.1, 400.0).unwrap();
        assert!((r - 0.3).abs() < 1e-4);
        let r = ws.resize_split_within(split, 0.9, 400.0).unwrap();
        assert!((r - 0.7).abs() < 1e-4);
        assert!(ws.validate().is_ok());
        assert!(ws.resize_split_within(NodeIndex(999), 0.5, 400.0).is_err());
    }

    #[test]
    fn r10_resize_in_place_keeps_model_on_error() {
        let (mut ws, split) = two_panels();
        let before = ws.clone();
        assert!(ws
            .apply(DockCommand::ResizeSplit {
                split_id: split,
                new_ratio: 1.5
            })
            .is_err());
        assert_eq!(ws, before);
    }

    #[test]
    fn r10_floating_commands() {
        let (mut ws, _) = two_panels();
        let b = PanelId::new("b");
        ws.apply(DockCommand::FloatPanel {
            panel: b.clone(),
            bounds: crate::docking::model::DockRect {
                x: 0.0,
                y: 0.0,
                width: 300.0,
                height: 200.0,
            },
        })
        .unwrap();
        let id = ws.floating[0].id;
        ws.move_floating(id, 50.0, 60.0).unwrap();
        assert_eq!(
            (ws.floating[0].bounds.x, ws.floating[0].bounds.y),
            (50.0, 60.0)
        );
        assert_eq!(ws.resize_floating(id, 10.0, 10.0).unwrap(), (120.0, 80.0));
        assert!(ws.move_floating(id, f32::NAN, 0.0).is_err());
        assert_eq!(ws.close_floating(id).unwrap(), vec![b]);
        assert!(ws.floating.is_empty());
        assert!(ws.validate().is_ok());
        assert!(ws.close_floating(id).is_err());
    }

    #[test]
    fn test_dock_panel_uniqueness_and_collapse() {
        let mut ws = WorkspaceModel::new();
        let p_editor = PanelId::new("editor");
        let p_explorer = PanelId::new("explorer");
        let p_terminal = PanelId::new("terminal");

        // 1. Start with an editor
        assert!(ws
            .apply(DockCommand::DockPanel {
                source_panel: p_editor.clone(),
                target_group: None,
                zone: DockZone::CenterTab,
            })
            .is_ok());

        assert_eq!(ws.all_panels(), vec![p_editor.clone()]);
        let editor_group_id = match &ws.root {
            Some(root) => match root.find_panel_group(&p_editor) {
                Some(g) => g.id,
                None => panic!("Editor group not found"),
            },
            None => panic!("Root is empty"),
        };

        // 2. Dock explorer on the left (Split Horizontal)
        assert!(ws
            .apply(DockCommand::DockPanel {
                source_panel: p_explorer.clone(),
                target_group: Some(editor_group_id),
                zone: DockZone::Left,
            })
            .is_ok());

        assert_eq!(ws.all_panels().len(), 2);
        assert!(matches!(
            ws.root,
            Some(DockNode::Split {
                axis: SplitAxis::Horizontal,
                ..
            })
        ));

        // 3. Dock terminal below on the outer edge (OuterBottom)
        assert!(ws
            .apply(DockCommand::DockPanel {
                source_panel: p_terminal.clone(),
                target_group: None,
                zone: DockZone::OuterBottom,
            })
            .is_ok());

        assert_eq!(ws.all_panels().len(), 3);
        assert!(matches!(
            ws.root,
            Some(DockNode::Split {
                axis: SplitAxis::Vertical,
                ..
            })
        ));

        // 4. Move explorer to become a tab next to the editor (CenterTab)
        assert!(ws
            .apply(DockCommand::DockPanel {
                source_panel: p_explorer.clone(),
                target_group: Some(editor_group_id),
                zone: DockZone::CenterTab,
            })
            .is_ok());

        // Uniqueness invariant: each panel exists only once
        assert_eq!(ws.all_panels().len(), 3);
        if let Some(root) = &ws.root {
            if let Some(ed_group) = root.find_panel_group(&p_editor) {
                assert_eq!(ed_group.tabs, vec![p_editor.clone(), p_explorer.clone()]);
            } else {
                panic!("ed_group not found");
            }
        } else {
            panic!("root is None");
        }

        // 5. Close terminal -> the remaining vertical split must collapse cleanly
        assert!(ws
            .apply(DockCommand::ClosePanel { panel: p_terminal })
            .is_ok());
        assert_eq!(ws.all_panels().len(), 2);
        // The resulting node is now directly the TabGroup with [editor, explorer]
        assert!(matches!(ws.root, Some(DockNode::Tabs(_))));
    }

    #[test]
    fn test_cycle_and_close_active_tab() {
        let mut ws = WorkspaceModel::new();
        let p1 = PanelId::new("tab1");
        let p2 = PanelId::new("tab2");
        let p3 = PanelId::new("tab3");

        let gid = ws.next_id();
        let mut group = TabGroupModel::new(gid, p1.clone());
        group.tabs.push(p2.clone());
        group.tabs.push(p3.clone());
        ws.root = Some(DockNode::Tabs(group));
        ws.focused_panel = Some(p1.clone());

        // 1. Cycle to the next tab (Forward) -> p2
        let next = ws.cycle_active_tab(true);
        assert_eq!(next, Some(p2.clone()));
        assert_eq!(ws.focused_panel, Some(p2.clone()));

        // 2. Cycle to the next tab (Forward) -> p3
        let next = ws.cycle_active_tab(true);
        assert_eq!(next, Some(p3.clone()));

        // 3. Cycle to the next tab (Forward) -> back to p1 (wrap around)
        let next = ws.cycle_active_tab(true);
        assert_eq!(next, Some(p1.clone()));

        // 4. Cycle backward (Backward) -> p3
        let prev = ws.cycle_active_tab(false);
        assert_eq!(prev, Some(p3.clone()));

        // 5. Close the active tab (p3)
        let closed = ws.close_active_tab();
        assert_eq!(closed, Ok(p3));
        assert_eq!(ws.all_panels().len(), 2);
    }

    #[test]
    fn test_atomic_command_preserves_model_on_invalid_target() {
        let mut ws = WorkspaceModel::new();
        let p1 = PanelId::new("panel1");
        assert!(ws
            .apply(DockCommand::DockPanel {
                source_panel: p1.clone(),
                target_group: None,
                zone: DockZone::CenterTab,
            })
            .is_ok());

        let before = ws.clone();

        // Try to dock a new panel into a nonexistent target_group
        let p_invalid = PanelId::new("p_invalid");
        let res = ws.apply(DockCommand::DockPanel {
            source_panel: p_invalid.clone(),
            target_group: Some(NodeIndex(9999)),
            zone: DockZone::Left,
        });

        assert!(matches!(res, Err(InvariantError::TargetGroupNotFound(_))));
        // The original model MUST be fully preserved (no partial loss or inclusion)
        assert_eq!(ws, before);

        // Try to move the existing panel p1 to a nonexistent target
        let res2 = ws.apply(DockCommand::DockPanel {
            source_panel: p1.clone(),
            target_group: Some(NodeIndex(9999)),
            zone: DockZone::Right,
        });

        assert!(matches!(res2, Err(InvariantError::TargetGroupNotFound(_))));
        // p1 must NOT have been removed or lost!
        assert_eq!(ws, before);
        assert!(ws.contains_panel(&p1));
    }

    #[test]
    fn test_self_docking_and_nan_ratio_rejection() {
        let mut ws = WorkspaceModel::new();
        let p1 = PanelId::new("single_panel");
        assert!(ws
            .apply(DockCommand::DockPanel {
                source_panel: p1.clone(),
                target_group: None,
                zone: DockZone::CenterTab,
            })
            .is_ok());

        let group_id = ws.root.as_ref().unwrap().find_panel_group(&p1).unwrap().id;

        // Auto-dock as CenterTab in the same group is idempotent and keeps the panel
        assert!(ws
            .apply(DockCommand::DockPanel {
                source_panel: p1.clone(),
                target_group: Some(group_id),
                zone: DockZone::CenterTab,
            })
            .is_ok());
        assert_eq!(ws.all_panels(), vec![p1.clone()]);

        // Auto-split of the only panel with itself must be rejected without loss
        let res_split = ws.apply(DockCommand::DockPanel {
            source_panel: p1.clone(),
            target_group: Some(group_id),
            zone: DockZone::Left,
        });
        assert!(res_split.is_err());
        assert_eq!(ws.all_panels(), vec![p1.clone()]);

        // ResizeSplit with NaN must be rejected with InvalidRatio
        let res_nan = ws.apply(DockCommand::ResizeSplit {
            split_id: NodeIndex(1),
            new_ratio: f32::NAN,
        });
        assert!(matches!(res_nan, Err(InvariantError::InvalidRatio(_))));

        // ResizeSplit with infinity or <= 0.0 must be rejected
        let res_inf = ws.apply(DockCommand::ResizeSplit {
            split_id: NodeIndex(1),
            new_ratio: f32::INFINITY,
        });
        assert!(matches!(res_inf, Err(InvariantError::InvalidRatio(_))));
    }

    #[test]
    fn test_float_panel_and_apply_batch() {
        let mut ws = WorkspaceModel::new();
        let p1 = PanelId::new("panel_a");
        let p2 = PanelId::new("panel_b");
        let p3 = PanelId::new("panel_c");

        // Apply the initial batch
        let batch = vec![
            DockCommand::DockPanel {
                source_panel: p1.clone(),
                target_group: None,
                zone: DockZone::CenterTab,
            },
            DockCommand::DockPanel {
                source_panel: p2.clone(),
                target_group: None,
                zone: DockZone::OuterRight,
            },
            DockCommand::DockPanel {
                source_panel: p3.clone(),
                target_group: None,
                zone: DockZone::OuterBottom,
            },
        ];
        assert!(ws.apply_batch(&batch).is_ok());
        assert_eq!(ws.all_panels().len(), 3);

        // Float p2
        assert!(ws
            .apply(DockCommand::FloatPanel {
                panel: p2.clone(),
                bounds: crate::docking::model::DockRect {
                    x: 50.0,
                    y: 50.0,
                    width: 300.0,
                    height: 200.0
                },
            })
            .is_ok());

        assert_eq!(ws.floating.len(), 1);
        assert_eq!(ws.floating[0].bounds.width, 300.0);
        assert!(ws.contains_panel(&p2));

        // Cycle tabs while the floating window is focused
        ws.focused_panel = Some(p2.clone());
        let cycled = ws.cycle_active_tab(true);
        assert_eq!(cycled, Some(p2.clone()));

        // An atomic batch that fails must roll back the whole batch
        let before = ws.clone();
        let bad_batch = vec![
            DockCommand::ClosePanel { panel: p1.clone() },
            DockCommand::DockPanel {
                source_panel: PanelId::new("ghost"),
                target_group: Some(NodeIndex(9999)),
                zone: DockZone::Left,
            },
        ];
        assert!(ws.apply_batch(&bad_batch).is_err());
        assert_eq!(ws, before);
        assert!(ws.contains_panel(&p1));
    }

    /// Root with panels a, b; one floating window holding panel f.
    fn workspace_with_floating() -> (WorkspaceModel, NodeIndex) {
        let mut ws = WorkspaceModel::new();
        let mut root_group = None;
        for id in ["a", "b", "f"] {
            assert!(ws
                .apply(DockCommand::DockPanel {
                    source_panel: PanelId::new(id),
                    target_group: root_group,
                    zone: DockZone::CenterTab,
                })
                .is_ok());
            root_group = ws.find_panel_group(&PanelId::new("a")).map(|g| g.id);
        }
        assert!(ws
            .apply(DockCommand::FloatPanel {
                panel: PanelId::new("f"),
                bounds: crate::docking::model::DockRect {
                    x: 40.0,
                    y: 40.0,
                    width: 320.0,
                    height: 240.0,
                },
            })
            .is_ok());
        assert_eq!(ws.floating.len(), 1);
        let floating_group = ws
            .find_panel_group(&PanelId::new("f"))
            .map(|g| g.id)
            .unwrap_or(NodeIndex(u32::MAX));
        (ws, floating_group)
    }

    /// DOC-01: edge zones of a group inside a floating window split that window.
    #[test]
    fn edge_zone_on_floating_group_splits_the_floating_window() {
        let (mut ws, target) = workspace_with_floating();
        let before = {
            let mut panels = ws.all_panels();
            panels.sort_by(|x, y| x.as_str().cmp(y.as_str()));
            panels
        };
        for zone in [DockZone::Left, DockZone::Bottom] {
            let source = if zone == DockZone::Left { "b" } else { "a" };
            let result = ws.apply(DockCommand::DockPanel {
                source_panel: PanelId::new(source),
                target_group: Some(target),
                zone,
            });
            assert!(result.is_ok(), "{zone:?}: {result:?}");
        }
        assert!(matches!(ws.floating[0].root, DockNode::Split { .. }));
        let mut after = ws.all_panels();
        after.sort_by(|x, y| x.as_str().cmp(y.as_str()));
        assert_eq!(after, before, "no panel may be lost or duplicated");
        assert!(ws.validate().is_ok());
    }

    /// DOC-02: with an empty root, a targeted dock goes to the floating group
    /// instead of silently recreating the panel in the root.
    #[test]
    fn empty_root_still_honours_a_floating_target() {
        let (mut ws, target) = workspace_with_floating();
        for id in ["a", "b"] {
            assert!(ws
                .apply(DockCommand::DockPanel {
                    source_panel: PanelId::new(id),
                    target_group: Some(target),
                    zone: DockZone::CenterTab,
                })
                .is_ok());
        }
        assert!(ws.root.is_none());
        let group = ws.find_tab_group(target).map(|g| g.tabs.len());
        assert_eq!(group, Some(3));
        assert!(ws.validate().is_ok());
    }

    /// A non-finite floating position is reported as a position error, before
    /// anything moves.
    #[test]
    fn float_panel_rejects_non_finite_position() {
        let (mut ws, _) = two_panels();
        let before = ws.clone();
        let res = ws.apply(DockCommand::FloatPanel {
            panel: PanelId::new("a"),
            bounds: crate::docking::model::DockRect::new(f32::NAN, 0.0, 300.0, 200.0),
        });
        assert_eq!(
            res,
            Err(InvariantError::InvalidGeometry(
                "Floating window position must be finite".to_string()
            ))
        );
        assert_eq!(ws, before);
    }

    /// A stale focus (panel no longer present) still cycles from the first panel.
    #[test]
    fn cycle_with_stale_focus_uses_first_panel() {
        let mut ws = WorkspaceModel::new();
        let gid = ws.next_id();
        let mut group = TabGroupModel::new(gid, PanelId::new("p1"));
        group.tabs.push(PanelId::new("p2"));
        ws.root = Some(DockNode::Tabs(group));
        ws.focused_panel = Some(PanelId::new("gone"));
        assert_eq!(ws.cycle_active_tab(true), Some(PanelId::new("p2")));
    }

    /// DOC-08: zones that need a target report a dedicated error.
    #[test]
    fn edge_zone_without_target_reports_target_required() {
        let (mut ws, _) = workspace_with_floating();
        let before = ws.clone();
        assert_eq!(
            ws.apply(DockCommand::DockPanel {
                source_panel: PanelId::new("a"),
                target_group: None,
                zone: DockZone::Left,
            }),
            Err(InvariantError::TargetGroupRequired)
        );
        assert_eq!(ws, before);
    }

    /// Closing the focused tab hands focus and the visible tab to its
    /// neighbour in the same group (right, or left when it was the last tab),
    /// not to the first panel of the whole workspace.
    #[test]
    fn closing_focused_tab_focuses_neighbour_in_same_group() {
        let mut ws = WorkspaceModel::new();
        let gid = ws.next_id();
        let mut group = TabGroupModel::new(gid, PanelId::new("other"));
        for id in ["a", "b", "c"] {
            group.tabs.push(PanelId::new(id));
        }
        ws.root = Some(DockNode::Tabs(group));

        ws.focused_panel = Some(PanelId::new("b"));
        ws.apply(DockCommand::ClosePanel {
            panel: PanelId::new("b"),
        })
        .expect("close b");
        assert_eq!(ws.focused_panel, Some(PanelId::new("c")));
        let active = ws
            .find_panel_group(&PanelId::new("c"))
            .and_then(|g| g.active_panel().cloned());
        assert_eq!(active, Some(PanelId::new("c")));

        ws.focused_panel = Some(PanelId::new("c"));
        ws.apply(DockCommand::ClosePanel {
            panel: PanelId::new("c"),
        })
        .expect("close c");
        assert_eq!(ws.focused_panel, Some(PanelId::new("a")));
    }

    /// `close_active_tab` keeps the neighbour focus that `ClosePanel` chose.
    #[test]
    fn close_active_tab_focuses_neighbour_in_same_group() {
        let mut ws = WorkspaceModel::new();
        let gid = ws.next_id();
        let mut group = TabGroupModel::new(gid, PanelId::new("other"));
        for id in ["a", "b"] {
            group.tabs.push(PanelId::new(id));
        }
        ws.root = Some(DockNode::Tabs(group));
        ws.focused_panel = Some(PanelId::new("a"));
        assert_eq!(ws.close_active_tab().ok(), Some(PanelId::new("a")));
        assert_eq!(ws.focused_panel, Some(PanelId::new("b")));
    }
}
