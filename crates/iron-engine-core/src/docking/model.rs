//! # Docking Data Model
//!
//! Pure mathematical representation of docking layouts, splits, tab groups, and floating windows.

#[cfg(feature = "docking-persistence")]
use serde::{Deserialize, Serialize};

/// Stable, persistable identifier of a user panel.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "docking-persistence", derive(Serialize, Deserialize))]
pub struct PanelId(pub String);

impl PanelId {
    /// Creates a panel identifier from any value convertible to a String.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the identifier as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for PanelId {
    fn from(s: &str) -> Self {
        Self(s.to_string())
    }
}

impl std::fmt::Display for PanelId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Internal numeric identifier of a node in the docking tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "docking-persistence", derive(Serialize, Deserialize))]
pub struct NodeIndex(pub u32);

/// Geometric split axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "docking-persistence", derive(Serialize, Deserialize))]
pub enum SplitAxis {
    /// Horizontal split: first on the left, second on the right.
    Horizontal,
    /// Vertical split: first above, second below.
    Vertical,
}

/// Rectangle in independent logical coordinates (dp).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "docking-persistence", derive(Serialize, Deserialize))]
pub struct DockRect {
    /// Horizontal coordinate of the top-left corner.
    pub x: f32,
    /// Vertical coordinate of the top-left corner.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl DockRect {
    /// Creates a rectangle from position and size.
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Tells whether point (px, py) is inside the rectangle, borders included.
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }
}

/// Anchoring zone (drop zone) for docking by drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockZone {
    /// Dock on the left of the target group (splits the group).
    Left,
    /// Dock on the right of the target group.
    Right,
    /// Dock above the target group.
    Top,
    /// Dock below the target group.
    Bottom,
    /// Dock as a tab in the center of the target group.
    CenterTab,
    /// Outer left edge of the whole workspace.
    OuterLeft,
    /// Outer right edge of the whole workspace.
    OuterRight,
    /// Outer top edge of the whole workspace.
    OuterTop,
    /// Outer bottom edge of the whole workspace.
    OuterBottom,
}

/// Model of a tab group.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "docking-persistence", derive(Serialize, Deserialize))]
pub struct TabGroupModel {
    /// Group identifier.
    pub id: NodeIndex,
    /// Panels in tab order.
    pub tabs: Vec<PanelId>,
    /// Index of the active tab.
    pub active_tab: usize,
    /// Minimum size (width, height) in dp.
    pub min_size: (f32, f32),
}

impl TabGroupModel {
    /// Creates a group with a single panel, active.
    pub fn new(id: NodeIndex, initial_panel: PanelId) -> Self {
        Self {
            id,
            tabs: vec![initial_panel],
            active_tab: 0,
            min_size: (120.0, 80.0),
        }
    }

    /// Panel of the active tab, if any.
    pub fn active_panel(&self) -> Option<&PanelId> {
        self.tabs.get(self.active_tab)
    }

    /// Activates the panel's tab; returns false if the panel is not in the group.
    pub fn select_panel(&mut self, panel: &PanelId) -> bool {
        if let Some(pos) = self.tabs.iter().position(|p| p == panel) {
            self.active_tab = pos;
            true
        } else {
            false
        }
    }

    /// Removes the panel from the group, adjusting the active tab; returns false if it was not present.
    pub fn remove_panel(&mut self, panel: &PanelId) -> bool {
        if let Some(pos) = self.tabs.iter().position(|p| p == panel) {
            let was_active = self.active_tab == pos;
            let active_id = self.tabs.get(self.active_tab).cloned();
            self.tabs.remove(pos);
            if self.tabs.is_empty() {
                self.active_tab = 0;
            } else if was_active {
                if self.active_tab >= self.tabs.len() {
                    self.active_tab = self.tabs.len() - 1;
                }
            } else if let Some(ref prev_active) = active_id {
                if let Some(new_pos) = self.tabs.iter().position(|p| p == prev_active) {
                    self.active_tab = new_pos;
                } else if self.active_tab >= self.tabs.len() {
                    self.active_tab = self.tabs.len() - 1;
                }
            }
            true
        } else {
            false
        }
    }
}

/// Node of the hierarchical docking tree.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "docking-persistence", derive(Serialize, Deserialize))]
pub enum DockNode {
    /// Split of the space between two children.
    Split {
        /// Splitter identifier.
        id: NodeIndex,
        /// Split axis.
        axis: SplitAxis,
        /// Ratio between 0.05 and 0.95 of the first child.
        ratio: f32,
        /// Subtree of the first child (left or above).
        first: Box<DockNode>,
        /// Subtree of the second child (right or below).
        second: Box<DockNode>,
        /// Minimum size of the first child in dp.
        min_first_dp: f32,
        /// Minimum size of the second child in dp.
        min_second_dp: f32,
    },
    /// Leaf tab group.
    Tabs(TabGroupModel),
}

impl DockNode {
    /// Recursively finds a node by index.
    pub fn find_node(&self, target: NodeIndex) -> Option<&DockNode> {
        match self {
            DockNode::Split {
                id, first, second, ..
            } => {
                if *id == target {
                    Some(self)
                } else {
                    first.find_node(target).or_else(|| second.find_node(target))
                }
            }
            DockNode::Tabs(group) => {
                if group.id == target {
                    Some(self)
                } else {
                    None
                }
            }
        }
    }

    /// Finds the TabGroup that contains a given PanelId.
    pub fn find_panel_group(&self, panel: &PanelId) -> Option<&TabGroupModel> {
        match self {
            DockNode::Split { first, second, .. } => first
                .find_panel_group(panel)
                .or_else(|| second.find_panel_group(panel)),
            DockNode::Tabs(group) => {
                if group.tabs.contains(panel) {
                    Some(group)
                } else {
                    None
                }
            }
        }
    }

    /// Returns all PanelIds contained in this subtree.
    pub fn collect_panels(&self) -> Vec<PanelId> {
        let mut out = Vec::new();
        self.collect_panels_recursive(&mut out);
        out
    }

    fn collect_panels_recursive(&self, out: &mut Vec<PanelId>) {
        match self {
            DockNode::Split { first, second, .. } => {
                first.collect_panels_recursive(out);
                second.collect_panels_recursive(out);
            }
            DockNode::Tabs(group) => {
                out.extend(group.tabs.iter().cloned());
            }
        }
    }

    /// Recursively computes the minimum size required by this subtree.
    pub fn min_size(&self) -> (f32, f32) {
        match self {
            DockNode::Tabs(group) => group.min_size,
            DockNode::Split {
                axis,
                first,
                second,
                min_first_dp,
                min_second_dp,
                ..
            } => {
                let (w1, h1) = first.min_size();
                let (w2, h2) = second.min_size();
                match axis {
                    SplitAxis::Horizontal => {
                        let w = w1.max(*min_first_dp) + w2.max(*min_second_dp) + 4.0;
                        let h = h1.max(h2);
                        (w, h)
                    }
                    SplitAxis::Vertical => {
                        let w = w1.max(w2);
                        let h = h1.max(*min_first_dp) + h2.max(*min_second_dp) + 4.0;
                        (w, h)
                    }
                }
            }
        }
    }
}

/// Floating window in the workspace.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "docking-persistence", derive(Serialize, Deserialize))]
pub struct FloatingWindowModel {
    /// Window identifier.
    pub id: NodeIndex,
    #[cfg_attr(feature = "docking-persistence", serde(default))]
    /// Window title.
    pub title: String,
    /// Docking tree contained in the window.
    pub root: DockNode,
    /// Position and size of the window.
    pub bounds: DockRect,
    /// Stacking order; the greater one is in front.
    pub z_order: u32,
    #[cfg_attr(feature = "docking-persistence", serde(default))]
    /// Tells whether the window is minimized.
    pub is_minimized: bool,
    /// Tells whether the window is maximized.
    pub is_maximized: bool,
    /// Rectangle to restore when leaving the maximized state.
    pub restore_bounds: Option<DockRect>,
}

impl FloatingWindowModel {
    /// Creates a floating window with title, root and rectangle.
    pub fn new(id: NodeIndex, title: impl Into<String>, root: DockNode, bounds: DockRect) -> Self {
        Self {
            id,
            title: title.into(),
            root,
            bounds,
            z_order: 10,
            is_minimized: false,
            is_maximized: false,
            restore_bounds: None,
        }
    }
}

/// Complete Workspace model.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "docking-persistence", derive(Serialize, Deserialize))]
pub struct WorkspaceModel {
    /// Main docking tree; None when there are no docked panels.
    pub root: Option<DockNode>,
    /// Floating windows of the workspace.
    pub floating: Vec<FloatingWindowModel>,
    /// Focused panel.
    pub focused_panel: Option<PanelId>,
    pub(crate) next_node_id: u32,
}

impl WorkspaceModel {
    /// Creates an empty workspace.
    pub fn new() -> Self {
        Self {
            root: None,
            floating: Vec::new(),
            focused_panel: None,
            next_node_id: 1,
        }
    }

    /// Returns the next node identifier that will be allocated.
    pub fn next_node_id(&self) -> u32 {
        self.next_node_id
    }

    /// Allocates and returns a new node identifier.
    pub fn next_id(&mut self) -> NodeIndex {
        let id = NodeIndex(self.next_node_id);
        self.next_node_id = self.next_node_id.saturating_add(1);
        id
    }

    /// Ensures the next node identifier is strictly greater than the given value.
    pub fn ensure_next_id_at_least(&mut self, min_id: u32) {
        if self.next_node_id <= min_id {
            self.next_node_id = min_id.saturating_add(1);
        }
    }

    /// Synchronizes the next node ID, guaranteeing it is greater than all existing nodes.
    pub fn sync_next_id(&mut self) {
        let mut max_id = 0u32;
        if let Some(root) = &self.root {
            Self::collect_max_id_recursive(root, &mut max_id);
        }
        for f in &self.floating {
            max_id = max_id.max(f.id.0);
            Self::collect_max_id_recursive(&f.root, &mut max_id);
        }
        if self.next_node_id <= max_id {
            self.next_node_id = max_id.saturating_add(1);
        }
    }

    fn collect_max_id_recursive(node: &DockNode, max_id: &mut u32) {
        match node {
            DockNode::Tabs(g) => {
                *max_id = (*max_id).max(g.id.0);
            }
            DockNode::Split {
                id, first, second, ..
            } => {
                *max_id = (*max_id).max(id.0);
                Self::collect_max_id_recursive(first, max_id);
                Self::collect_max_id_recursive(second, max_id);
            }
        }
    }

    /// Rigorously validates all mathematical and structural invariants of the model.
    pub fn validate(&self) -> Result<(), crate::docking::commands::InvariantError> {
        use crate::docking::commands::InvariantError;
        use std::collections::HashSet;

        let mut panels = HashSet::new();
        let mut node_ids = HashSet::new();

        if let Some(root) = &self.root {
            Self::validate_node_recursive(root, &mut panels, &mut node_ids)?;
        }

        for f in &self.floating {
            if !node_ids.insert(f.id) {
                return Err(InvariantError::DuplicateNodeIndex(f.id));
            }
            if !f.bounds.x.is_finite()
                || !f.bounds.y.is_finite()
                || !f.bounds.width.is_finite()
                || !f.bounds.height.is_finite()
                || f.bounds.width <= 0.0
                || f.bounds.height <= 0.0
            {
                return Err(InvariantError::InvalidGeometry(
                    "Floating window dimensions must be positive finite values".to_string(),
                ));
            }
            if let Some(r) = &f.restore_bounds {
                if !r.x.is_finite()
                    || !r.y.is_finite()
                    || !r.width.is_finite()
                    || !r.height.is_finite()
                    || r.width <= 0.0
                    || r.height <= 0.0
                {
                    return Err(InvariantError::InvalidGeometry(
                        "Floating window restore bounds must be positive finite values".to_string(),
                    ));
                }
            }
            Self::validate_node_recursive(&f.root, &mut panels, &mut node_ids)?;
        }

        if let Some(max_id) = node_ids.iter().map(|n| n.0).max() {
            if self.next_node_id <= max_id || (self.next_node_id == u32::MAX && max_id == u32::MAX)
            {
                return Err(InvariantError::InvalidNextNodeId {
                    next_id: self.next_node_id,
                    max_present: max_id,
                });
            }
        }

        if let Some(ref focused) = self.focused_panel {
            if !panels.contains(focused) {
                return Err(InvariantError::PanelNotFound(focused.clone()));
            }
        }

        Ok(())
    }

    fn validate_node_recursive(
        node: &DockNode,
        panels: &mut std::collections::HashSet<PanelId>,
        node_ids: &mut std::collections::HashSet<NodeIndex>,
    ) -> Result<(), crate::docking::commands::InvariantError> {
        use crate::docking::commands::InvariantError;

        match node {
            DockNode::Tabs(group) => {
                if !node_ids.insert(group.id) {
                    return Err(InvariantError::DuplicateNodeIndex(group.id));
                }
                if group.tabs.is_empty() {
                    return Err(InvariantError::EmptyTabGroup(group.id));
                }
                if group.active_tab >= group.tabs.len() {
                    return Err(InvariantError::InvalidActiveTab(group.id));
                }
                for tab in &group.tabs {
                    if !panels.insert(tab.clone()) {
                        return Err(InvariantError::PanelAlreadyExists(tab.clone()));
                    }
                }
                if !group.min_size.0.is_finite()
                    || !group.min_size.1.is_finite()
                    || group.min_size.0 <= 0.0
                    || group.min_size.1 <= 0.0
                {
                    return Err(InvariantError::InvalidGeometry(
                        "TabGroup minimum size must be positive finite values".to_string(),
                    ));
                }
            }
            DockNode::Split {
                id,
                ratio,
                first,
                second,
                min_first_dp,
                min_second_dp,
                ..
            } => {
                if !node_ids.insert(*id) {
                    return Err(InvariantError::DuplicateNodeIndex(*id));
                }
                if !ratio.is_finite() || *ratio <= 0.0 || *ratio >= 1.0 {
                    return Err(InvariantError::InvalidRatio(format!("{:.4}", ratio)));
                }
                if !min_first_dp.is_finite()
                    || !min_second_dp.is_finite()
                    || *min_first_dp < 0.0
                    || *min_second_dp < 0.0
                {
                    return Err(InvariantError::InvalidGeometry(
                        "Split minimum dimensions must be non-negative finite values".to_string(),
                    ));
                }
                Self::validate_node_recursive(first, panels, node_ids)?;
                Self::validate_node_recursive(second, panels, node_ids)?;
            }
        }
        Ok(())
    }

    /// Tells whether the workspace has neither a root nor floating windows.
    pub fn is_empty(&self) -> bool {
        self.root.is_none() && self.floating.is_empty()
    }

    /// Returns all panels of the root and of the floating windows.
    pub fn all_panels(&self) -> Vec<PanelId> {
        let mut panels = Vec::new();
        if let Some(root) = &self.root {
            panels.extend(root.collect_panels());
        }
        for f in &self.floating {
            panels.extend(f.root.collect_panels());
        }
        panels
    }

    /// Tells whether the panel is present in the workspace.
    pub fn contains_panel(&self, panel: &PanelId) -> bool {
        // Without building the list of all panels.
        self.root
            .iter()
            .chain(self.floating.iter().map(|f| &f.root))
            .any(|root| root.find_panel_group(panel).is_some())
    }

    /// Cycles the active tab in the group where the focused panel is (or in the first group with tabs).
    pub fn cycle_active_tab(&mut self, forward: bool) -> Option<PanelId> {
        // A focus that is no longer in the workspace falls back to the first panel.
        let focused = self
            .focused_panel
            .clone()
            .filter(|p| self.contains_panel(p));
        let target_panel = focused.or_else(|| self.all_panels().first().cloned())?;

        // 1. Tenta ciclar no root
        if let Some(root) = &mut self.root {
            if let Some(next_panel) = Self::cycle_tab_in_node(root, &target_panel, forward) {
                self.focused_panel = Some(next_panel.clone());
                return Some(next_panel);
            }
        }

        // 2. Try to cycle in the floating windows
        for fl in &mut self.floating {
            if let Some(next_panel) = Self::cycle_tab_in_node(&mut fl.root, &target_panel, forward)
            {
                self.focused_panel = Some(next_panel.clone());
                return Some(next_panel);
            }
        }

        None
    }

    fn cycle_tab_in_node(
        node: &mut DockNode,
        target_panel: &PanelId,
        forward: bool,
    ) -> Option<PanelId> {
        match node {
            DockNode::Split { first, second, .. } => {
                Self::cycle_tab_in_node(first, target_panel, forward)
                    .or_else(|| Self::cycle_tab_in_node(second, target_panel, forward))
            }
            DockNode::Tabs(group) => {
                if group.tabs.contains(target_panel) && !group.tabs.is_empty() {
                    let current_idx = group
                        .tabs
                        .iter()
                        .position(|p| p == target_panel)
                        .unwrap_or(group.active_tab);
                    let n = group.tabs.len();
                    let next_idx = if forward {
                        (current_idx + 1) % n
                    } else if current_idx == 0 {
                        n - 1
                    } else {
                        current_idx - 1
                    };
                    group.active_tab = next_idx;
                    group.tabs.get(next_idx).cloned()
                } else {
                    None
                }
            }
        }
    }

    /// Returns the identifier of the panel currently focused or active in the workspace.
    pub fn active_panel_id(&self) -> Option<PanelId> {
        self.focused_panel
            .clone()
            .or_else(|| self.all_panels().first().cloned())
    }

    /// Closes the current active tab and selects the next available tab.
    pub fn close_active_tab(
        &mut self,
    ) -> Result<PanelId, crate::docking::commands::InvariantError> {
        let to_close = self
            .active_panel_id()
            .ok_or(crate::docking::commands::InvariantError::EmptyWorkspace)?;

        self.apply(crate::docking::commands::DockCommand::ClosePanel {
            panel: to_close.clone(),
        })?;
        // `ClosePanel` already moved focus to the closed tab's neighbour when
        // it held focus; only a focus left pointing at nothing falls back.
        if self
            .focused_panel
            .as_ref()
            .is_none_or(|p| !self.contains_panel(p))
        {
            self.focused_panel = self.all_panels().first().cloned();
        }
        Ok(to_close)
    }
}
