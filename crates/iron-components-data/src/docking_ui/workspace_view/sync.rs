//! Synchronization of the visual state with the `WorkspaceModel` and tree projection.

use super::*;

impl DockWorkspaceView {
    /// Syncs the complete visual state (split proportions, active tabs, floating windows) back to the WorkspaceModel.
    ///
    /// Preserves the original `focused_panel` (without overwriting it with the last group scanned)
    /// and recursively projects the full hierarchical tree (splits and tab groups)
    /// of each floating window, ensuring an idempotent round-trip without throwaway synthetic IDs.
    pub fn sync_state_to_model(&mut self) {
        let _ = self.try_sync_state_to_model();
    }

    /// Fallible, transactional version of `sync_state_to_model`: validates and allocates IDs via `allocate_id()`,
    /// aborting without corrupting the model if the `NodeIndex` space is exhausted or invalid.
    pub fn try_sync_state_to_model(
        &mut self,
    ) -> Result<(), iron_engine_core::docking::InvariantError> {
        let mut candidate = self.model.clone();
        let original_focus = candidate.focused_panel.clone();

        // 1. Sync the ratios of the splits of the main tree and the floating windows
        let mut split_ratios = Vec::new();
        for root in &self.tree_widget {
            Self::collect_split_ratios_recursive(root.as_ref(), &mut split_ratios);
        }
        for win in &self.floating_windows {
            if let Some(child) = &win.child {
                Self::collect_split_ratios_recursive(child.as_ref(), &mut split_ratios);
            }
        }
        for (split_id, ratio) in split_ratios {
            let _ = candidate.apply(DockCommand::ResizeSplit {
                split_id,
                new_ratio: ratio,
            });
        }

        // 2. Sync the tab selection without distorting the app's global focus
        let mut active_tabs = Vec::new();
        for root in &self.tree_widget {
            Self::collect_active_tabs_recursive(root.as_ref(), &mut active_tabs);
        }
        for win in &self.floating_windows {
            if let Some(child) = &win.child {
                Self::collect_active_tabs_recursive(child.as_ref(), &mut active_tabs);
            }
        }
        for panel in active_tabs {
            let _ = candidate.apply(DockCommand::SelectTab { panel });
        }
        candidate.focused_panel = original_focus;

        // 3. Sync floating windows keeping stable ids and split subtrees
        let mut max_widget_id = 0u32;
        for root in &self.tree_widget {
            Self::collect_max_widget_id(root.as_ref(), &mut max_widget_id);
        }
        for win in &self.floating_windows {
            if let Some(id) = win.floating_id {
                max_widget_id = max_widget_id.max(id.0);
            }
            if let Some(child) = &win.child {
                Self::collect_max_widget_id(child.as_ref(), &mut max_widget_id);
            }
        }
        candidate.ensure_next_id_at_least(max_widget_id);

        let mut used_panels = std::collections::HashSet::new();
        if let Some(root) = &candidate.root {
            Self::collect_node_panels_recursive(root, &mut used_panels);
        }

        let mut updated_floating = Vec::new();
        let mut assigned_win_ids = Vec::with_capacity(self.floating_windows.len());

        for (idx, win) in self.floating_windows.iter().enumerate() {
            let win_id = match win.floating_id {
                Some(id) => id,
                None => candidate.allocate_id()?,
            };
            assigned_win_ids.push(win_id);

            // Look up the matching pre-existing root node in the model EXCLUSIVELY by id
            let existing_root = candidate
                .floating
                .iter()
                .find(|f| f.id == win_id)
                .map(|f| f.root.clone());

            let stable_direct = win.content_panel_id.as_ref().filter(|_| {
                win.child.as_ref().is_some_and(|child| {
                    child.downcast_ref::<DockTabGroup>().is_none()
                        && child.downcast_ref::<DockSplitView>().is_none()
                })
            });
            let win_node = if let Some(panel) = stable_direct {
                if !used_panels.insert(panel.clone()) {
                    return Err(
                        iron_engine_core::docking::InvariantError::PanelAlreadyExists(
                            panel.clone(),
                        ),
                    );
                }
                let group = match existing_root.as_ref() {
                    Some(DockNode::Tabs(group)) => group.id,
                    _ => candidate.allocate_id()?,
                };
                DockNode::Tabs(iron_engine_core::docking::TabGroupModel::new(
                    group,
                    panel.clone(),
                ))
            } else if let Some(child) = &win.child {
                Self::project_widget_to_dock_node(
                    child.as_ref(),
                    existing_root.as_ref(),
                    &mut candidate,
                    &mut used_panels,
                )?
            } else if let Some(existing) = existing_root {
                Self::collect_node_panels_recursive(&existing, &mut used_panels);
                existing
            } else {
                let group_id = candidate.allocate_id()?;
                let base_title = if win.title.is_empty() {
                    format!("floating_{}", group_id.0)
                } else {
                    win.title.clone()
                };
                let candidate_panel = iron_engine_core::docking::PanelId::new(&base_title);
                let panel_id = if used_panels.contains(&candidate_panel) {
                    iron_engine_core::docking::PanelId::new(format!(
                        "{}#{}",
                        base_title, group_id.0
                    ))
                } else {
                    candidate_panel
                };
                used_panels.insert(panel_id.clone());
                DockNode::Tabs(iron_engine_core::docking::TabGroupModel::new(
                    group_id, panel_id,
                ))
            };

            updated_floating.push(iron_engine_core::docking::FloatingWindowModel {
                id: win_id,
                title: win.title.clone(),
                root: win_node,
                bounds: iron_engine_core::docking::DockRect::new(
                    win.x, win.y, win.width, win.height,
                ),
                z_order: idx as u32,
                is_minimized: win.is_minimized,
                is_maximized: win.is_maximized,
                restore_bounds: win.restore_bounds.map(|(rx, ry, rw, rh)| {
                    iron_engine_core::docking::DockRect::new(rx, ry, rw, rh)
                }),
            });
        }

        candidate.floating = updated_floating;
        candidate.sync_next_id();
        // Closing a floating window removes its panels; a focus that
        // pointed into it must move to a surviving panel (or none) instead of
        // failing validation and resurrecting the window.
        if candidate
            .focused_panel
            .as_ref()
            .is_some_and(|panel| !candidate.contains_panel(panel))
        {
            candidate.focused_panel = candidate.all_panels().first().cloned();
        }
        candidate.validate()?;

        // A plain widget in an internal window is a real panel too. Register its
        // identity without replacing its direct content with a new tab container.
        for (win, model) in self.floating_windows.iter_mut().zip(&candidate.floating) {
            let raw = win.child.as_ref().is_some_and(|child| {
                child.downcast_ref::<DockTabGroup>().is_none()
                    && child.downcast_ref::<DockSplitView>().is_none()
            });
            if raw {
                if let DockNode::Tabs(group) = &model.root {
                    if let (Some(id), Some(content)) = (group.tabs.first(), win.child.take()) {
                        if self.registry.get_meta(id).is_some() {
                            self.registry.set_widget(id.clone(), content);
                        } else {
                            self.registry.register(
                                crate::docking_ui::PanelMetadata::new(
                                    id.clone(),
                                    win.title.clone(),
                                ),
                                content,
                            );
                        }
                        self.direct_floating_panels.insert(id.clone());
                        win.child = self.registry.pop_widget(id);
                    }
                }
            }
        }

        for (win, win_id) in self.floating_windows.iter_mut().zip(assigned_win_ids) {
            win.floating_id = Some(win_id);
        }
        self.model = candidate;

        if let Some(shared) = &self.shared_model {
            if let Ok(mut lock) = shared.lock() {
                *lock = self.model.clone();
            }
        }
        Ok(())
    }

    pub(super) fn collect_node_panels_recursive(
        node: &DockNode,
        out: &mut std::collections::HashSet<iron_engine_core::docking::PanelId>,
    ) {
        match node {
            DockNode::Tabs(g) => {
                for p in &g.tabs {
                    out.insert(p.clone());
                }
            }
            DockNode::Split { first, second, .. } => {
                Self::collect_node_panels_recursive(first, out);
                Self::collect_node_panels_recursive(second, out);
            }
        }
    }

    /// Recursively converts any widget (Split or TabGroup) to a DockNode preserving structure
    pub(super) fn build_floating_node(
        node: &DockNode,
        registry: &mut PanelRegistry,
        direct: &std::collections::HashSet<iron_engine_core::docking::PanelId>,
    ) -> Box<dyn Widget> {
        if let DockNode::Tabs(group) = node {
            if let [only] = group.tabs.as_slice() {
                if direct.contains(only) {
                    if let Some(content) = registry.pop_widget(only) {
                        return content;
                    }
                }
            }
        }
        Self::build_node(node, registry)
    }

    pub(super) fn project_widget_to_dock_node(
        w: &dyn Widget,
        existing: Option<&DockNode>,
        model: &mut WorkspaceModel,
        used_panels: &mut std::collections::HashSet<iron_engine_core::docking::PanelId>,
    ) -> Result<DockNode, iron_engine_core::docking::InvariantError> {
        if let Some(split) = w.downcast_ref::<DockSplitView>() {
            let split_id = match split.split_id {
                Some(id) => id,
                None => match existing {
                    Some(DockNode::Split { id, .. }) => *id,
                    _ => model.allocate_id()?,
                },
            };
            let children = split.children();
            let first_widget = children.first().map(|c| c.as_ref());
            let second_widget = children.get(1).map(|c| c.as_ref());

            let (ex_first, ex_second) = match existing {
                Some(DockNode::Split { first, second, .. }) => {
                    (Some(first.as_ref()), Some(second.as_ref()))
                }
                _ => (None, None),
            };

            let first_node = match (first_widget, ex_first) {
                (Some(w), ex) => Self::project_widget_to_dock_node(w, ex, model, used_panels)?,
                (None, Some(ex)) => {
                    Self::collect_node_panels_recursive(ex, used_panels);
                    ex.clone()
                }
                (None, None) => {
                    let id = model.allocate_id()?;
                    let pid = iron_engine_core::docking::PanelId::new(format!("panel_{}", id.0));
                    used_panels.insert(pid.clone());
                    DockNode::Tabs(iron_engine_core::docking::TabGroupModel::new(id, pid))
                }
            };

            let second_node = match (second_widget, ex_second) {
                (Some(w), ex) => Self::project_widget_to_dock_node(w, ex, model, used_panels)?,
                (None, Some(ex)) => {
                    Self::collect_node_panels_recursive(ex, used_panels);
                    ex.clone()
                }
                (None, None) => {
                    let id = model.allocate_id()?;
                    let pid = iron_engine_core::docking::PanelId::new(format!("panel_{}", id.0));
                    used_panels.insert(pid.clone());
                    DockNode::Tabs(iron_engine_core::docking::TabGroupModel::new(id, pid))
                }
            };

            Ok(DockNode::Split {
                id: split_id,
                axis: split.axis,
                ratio: split.ratio,
                first: Box::new(first_node),
                second: Box::new(second_node),
                min_first_dp: split.min_size_first,
                min_second_dp: split.min_size_second,
            })
        } else if let Some(tg) = w.downcast_ref::<DockTabGroup>() {
            let group_id = if tg.group_id.0 != 0 {
                tg.group_id
            } else {
                match existing {
                    Some(DockNode::Tabs(g)) => g.id,
                    _ => model.allocate_id()?,
                }
            };
            let mut min_w = 120.0f32;
            let mut min_h = 80.0f32;
            for meta in tg.metadata.values() {
                min_w = min_w.max(meta.min_width);
                min_h = min_h.max(meta.min_height);
            }
            for t in &tg.tabs {
                used_panels.insert(t.clone());
            }
            Ok(DockNode::Tabs(iron_engine_core::docking::TabGroupModel {
                id: group_id,
                tabs: tg.tabs.clone(),
                active_tab: tg
                    .active_tab
                    .as_ref()
                    .and_then(|a| tg.tabs.iter().position(|t| t == a))
                    .unwrap_or(0),
                min_size: (min_w, min_h),
            }))
        } else {
            let id = match existing {
                Some(DockNode::Tabs(g)) => g.id,
                _ => model.allocate_id()?,
            };
            let fallback_panel =
                || iron_engine_core::docking::PanelId::new(format!("panel_{}", id.0));
            let panel_id = match existing {
                Some(DockNode::Tabs(g)) => g.tabs.first().cloned().unwrap_or_else(fallback_panel),
                _ => fallback_panel(),
            };
            used_panels.insert(panel_id.clone());
            Ok(DockNode::Tabs(
                iron_engine_core::docking::TabGroupModel::new(id, panel_id),
            ))
        }
    }

    pub(super) fn collect_split_ratios_recursive(w: &dyn Widget, out: &mut Vec<(NodeIndex, f32)>) {
        if let Some(split) = w.downcast_ref::<DockSplitView>() {
            if let Some(id) = split.split_id {
                out.push((id, split.ratio));
            }
        }
        for child in w.children() {
            Self::collect_split_ratios_recursive(child.as_ref(), out);
        }
    }

    pub(super) fn collect_active_tabs_recursive(
        w: &dyn Widget,
        out: &mut Vec<iron_engine_core::docking::PanelId>,
    ) {
        if let Some(tg) = w.downcast_ref::<DockTabGroup>() {
            if let Some(active) = &tg.active_tab {
                out.push(active.clone());
            }
        }
        for child in w.children() {
            Self::collect_active_tabs_recursive(child.as_ref(), out);
        }
    }

    pub(super) fn collect_max_widget_id(w: &dyn Widget, max_id: &mut u32) {
        if let Some(tg) = w.downcast_ref::<DockTabGroup>() {
            *max_id = (*max_id).max(tg.group_id.0);
        } else if let Some(split) = w.downcast_ref::<DockSplitView>() {
            if let Some(id) = split.split_id {
                *max_id = (*max_id).max(id.0);
            }
        }
        for child in w.children() {
            Self::collect_max_widget_id(child.as_ref(), max_id);
        }
    }
}
