//! Native docking protocol of `DockWorkspaceView`.

use super::*;

/// Native docking protocol (previously `Widget` trait methods).
/// To operate on a whole tree use the functions in [`super::super::host`].
impl DockWorkspaceView {
    /// Visible docking destination beneath a logical point, honoring MDI
    /// window occlusion and nested workspaces.
    pub fn native_dock_target(
        &self,
        point: LogicalPoint,
        panel: &PanelId,
        origin: WidgetId,
    ) -> Option<crate::docking_ui::NativeDockTarget> {
        if !self.last_rect.contains_point(point.x, point.y) || self.keyboard_focus_scope().is_some()
        {
            return None;
        }
        for window in self.floating_windows.iter().rev() {
            let bounds = LayoutRect::new(
                self.last_rect.x + window.x,
                self.last_rect.y + window.y,
                window.width,
                if window.is_minimized {
                    window.titlebar_height()
                } else {
                    window.height
                },
            );
            if bounds.contains_point(point.x, point.y) {
                return if window.is_minimized {
                    None
                } else {
                    super::super::host::native_dock_target(window, point, panel, origin)
                };
            }
        }
        if let Some(nested) = self.tree_widget.iter().rev().find_map(|child| {
            super::super::host::native_dock_target(child.as_ref(), point, panel, origin)
        }) {
            return Some(nested);
        }
        if !self.takes_foreign_panel(panel, origin) {
            return None;
        }
        let candidate = crate::docking_ui::native_drag::native_drop_candidate(
            panel,
            point,
            self.last_rect,
            &self.group_rects,
        )?;
        self.dock_trial(panel, origin, candidate.target_group, candidate.zone)
            .then_some(crate::docking_ui::NativeDockTarget {
                workspace: self.id,
                candidate,
            })
    }

    /// Whether `panel`, dragged out of the workspace `origin`, may dock
    /// here: not a panel this workspace already holds or knows.
    pub(super) fn takes_foreign_panel(&self, panel: &PanelId, origin: WidgetId) -> bool {
        !(self.model.contains_panel(panel)
            || (self.id != origin && self.registry.get_meta(panel).is_some()))
    }

    /// Whether docking `panel` at `zone` of `group` is accepted by the
    /// model: a dry run on a copy, made once per (group, zone) while the
    /// panel, its origin and the model stay the same (a drag asks on every
    /// pointer move).
    pub(super) fn dock_trial(
        &self,
        panel: &PanelId,
        origin: WidgetId,
        group: Option<NodeIndex>,
        zone: iron_engine_core::docking::DockZone,
    ) -> bool {
        let mut trials = self.dock_trials.borrow_mut();
        trials.follow(panel, origin, &self.model);
        if let Some(&(_, _, ok)) = trials
            .answers
            .iter()
            .find(|(g, z, _)| *g == group && *z == zone)
        {
            return ok;
        }
        #[cfg(test)]
        {
            trials.applies += 1;
        }
        let ok = self
            .model
            .clone()
            .apply(DockCommand::DockPanel {
                source_panel: panel.clone(),
                target_group: group,
                zone,
            })
            .is_ok();
        trials.answers.push((group, zone, ok));
        ok
    }

    /// Returns and consumes the pending request to undock into a secondary
    /// native window, carrying the panel's live widget.
    pub fn take_pending_native_undock(&mut self) -> Option<super::super::PendingNativeUndock> {
        if let Some((panel_id, title, pos)) = self.pending_undock_to_native.take() {
            self.harvest_live_widgets();
            let Some(widget) = self.registry.pop_widget(&panel_id) else {
                self.rebuild_widget_tree();
                return None;
            };
            if self
                .model
                .apply(DockCommand::ClosePanel {
                    panel: panel_id.clone(),
                })
                .is_err()
            {
                self.registry.set_widget(panel_id, widget);
                self.rebuild_widget_tree();
                return None;
            }
            self.rebuild_widget_tree();
            self.announce_panel(&panel_id, super::keyboard_move::PanelNotice::TornOff);
            Some((panel_id, title, pos, Some(widget)))
        } else {
            None
        }
    }
    /// Takes the pending transfer to a native window, if any.
    pub fn take_pending_native_transfer(&mut self) -> Option<super::super::NativePanelTransfer> {
        let (panel, _, _) = self.pending_undock_to_native.as_ref()?;
        // A panel without metadata clears the request too,
        // so it cannot stay pending and block restore and undo.
        let Some(metadata) = self.registry.get_meta(panel).cloned() else {
            self.pending_undock_to_native = None;
            return None;
        };
        let state = self.registry.get_state(panel).map(str::to_owned);
        let (_, title, position, widget) = self.take_pending_native_undock()?;
        Some(super::super::NativePanelTransfer {
            origin: super::super::NativePanelOrigin {
                workspace: self.id,
                metadata,
                state,
            },
            title,
            position,
            widget: widget?,
        })
    }

    /// Indicates whether the panel has affinity with this workspace.
    pub fn has_panel_affinity(&self, panel_id: &iron_engine_core::docking::PanelId) -> bool {
        self.registry.get_meta(panel_id).is_some() || self.model.contains_panel(panel_id)
    }

    /// Re-docks a panel from a native window into the workspace.
    pub fn redock_native_panel(
        &mut self,
        panel_id: iron_engine_core::docking::PanelId,
        title: String,
        widget: Box<dyn Widget>,
    ) -> bool {
        self.try_redock_native_panel(panel_id, title, widget)
            .is_ok()
    }

    /// Tries to re-dock a panel from a native window into the workspace.
    pub fn try_redock_native_panel(
        &mut self,
        panel_id: iron_engine_core::docking::PanelId,
        title: String,
        widget: Box<dyn Widget>,
    ) -> Result<(), Box<dyn Widget>> {
        let meta = if let Some(mut existing) = self.registry.get_meta(&panel_id).cloned() {
            if !title.is_empty() {
                existing.title = title;
            }
            existing
        } else {
            crate::docking_ui::PanelMetadata::new(panel_id, title)
        };
        self.try_open_or_focus_panel(meta, widget)
    }

    /// Tries to close a native panel window.
    pub fn try_close_native_panel(
        &mut self,
        panel_id: iron_engine_core::docking::PanelId,
        title: String,
        widget: Box<dyn Widget>,
    ) -> Result<(), Box<dyn Widget>> {
        if !self.registry.can_close(&panel_id) {
            return Err(widget);
        }
        if let Some(existing) = self.registry.get_meta_mut(&panel_id) {
            if !title.is_empty() {
                existing.title = title;
            }
            self.registry.set_widget(panel_id, widget);
        } else {
            self.registry.register(
                crate::docking_ui::PanelMetadata::new(panel_id, title),
                widget,
            );
        }
        Ok(())
    }
}

/// The model's answers to "may this panel dock at (group, zone)" during one
/// drag ([`DockWorkspaceView::dock_trial`]). A drag asks on every pointer
/// move; each answer costs a copy of the model and a trial command, so it is
/// asked once per (group, zone) and kept while the dragged panel, the
/// workspace it comes from and this workspace's model stay the same. Any
/// change of the model, wherever it came from, is seen by comparing it with
/// the model the answers were given for.
#[derive(Debug, Default)]
pub(super) struct DockTrials {
    /// The dragged panel and its workspace the answers are for.
    key: Option<(PanelId, WidgetId)>,
    /// The model the answers were given for.
    model: Option<WorkspaceModel>,
    /// (group, zone, accepted).
    answers: Vec<(Option<NodeIndex>, iron_engine_core::docking::DockZone, bool)>,
    /// Test: trial commands run on a copy of the model.
    #[cfg(test)]
    pub(super) applies: usize,
}

impl DockTrials {
    /// Keeps the answers when they are for `panel` from `origin` on
    /// `model`; otherwise starts over.
    fn follow(&mut self, panel: &PanelId, origin: WidgetId, model: &WorkspaceModel) {
        let same_drag = self
            .key
            .as_ref()
            .is_some_and(|(p, o)| p == panel && *o == origin);
        if same_drag && self.model.as_ref() == Some(model) {
            return;
        }
        self.key = Some((panel.clone(), origin));
        self.model = Some(model.clone());
        self.answers.clear();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use iron_engine_core::docking::{DockZone, TabGroupModel};

    #[cfg_attr(feature = "inspector", track_caller)]
    fn workspace() -> DockWorkspaceView {
        let mut model = WorkspaceModel::new();
        model.root = Some(DockNode::Tabs(TabGroupModel::new(
            NodeIndex(1),
            PanelId::new("here"),
        )));
        model.ensure_next_id_at_least(10);
        let mut ws = DockWorkspaceView::new(model, PanelRegistry::new());
        ws.last_rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
        ws.group_rects = vec![(NodeIndex(1), LayoutRect::new(0.0, 0.0, 800.0, 600.0))];
        ws
    }

    /// A foreign panel dragged over a workspace: every move asks for the zone
    /// under the pointer, and the model is tried once per zone, until the
    /// model changes.
    #[test]
    fn a_drag_over_a_workspace_tries_each_zone_once_per_model() {
        let ws = workspace();
        let panel = PanelId::new("visitor");
        let origin = WidgetId::next();
        let trials = || ws.dock_trials.borrow().applies;
        let left = LogicalPoint::new(120.0, 300.0);
        for step in 0..50 {
            let at = LogicalPoint::new(left.x + (step % 5) as f32, left.y);
            let target = ws.native_dock_target(at, &panel, origin);
            assert_eq!(target.map(|t| t.candidate.zone), Some(DockZone::Left));
        }
        assert_eq!(trials(), 1, "one trial for the left zone");
        let center = LogicalPoint::new(400.0, 300.0);
        for _ in 0..50 {
            assert!(ws.native_dock_target(center, &panel, origin).is_some());
        }
        assert_eq!(trials(), 2, "one more for the center");
        for _ in 0..10 {
            assert!(ws.native_dock_target(left, &panel, origin).is_some());
        }
        assert_eq!(trials(), 2, "the left answer is kept");
        // Another panel is another drag.
        assert!(ws
            .native_dock_target(left, &PanelId::new("other"), origin)
            .is_some());
        assert_eq!(trials(), 3);
    }

    #[test]
    fn a_change_of_the_model_tries_again() {
        let mut ws = workspace();
        let panel = PanelId::new("visitor");
        let origin = WidgetId::next();
        let left = LogicalPoint::new(120.0, 300.0);
        assert!(ws.native_dock_target(left, &panel, origin).is_some());
        assert!(ws.native_dock_target(left, &panel, origin).is_some());
        assert_eq!(ws.dock_trials.borrow().applies, 1);
        // The app changes the model in place: the kept answers are stale.
        ws.model.focused_panel = Some(PanelId::new("here"));
        assert!(ws.native_dock_target(left, &panel, origin).is_some());
        assert_eq!(ws.dock_trials.borrow().applies, 2);
    }
}
