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
        if self.model.contains_panel(panel)
            || (self.id != origin && self.registry.get_meta(panel).is_some())
        {
            return None;
        }
        let candidate = crate::docking_ui::native_drag::native_drop_candidate(
            panel,
            point,
            self.last_rect,
            &self.group_rects,
        )?;
        let mut model = self.model.clone();
        model
            .apply(iron_engine_core::docking::DockCommand::DockPanel {
                source_panel: panel.clone(),
                target_group: candidate.target_group,
                zone: candidate.zone,
            })
            .ok()?;
        Some(crate::docking_ui::NativeDockTarget {
            workspace: self.id,
            candidate,
        })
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
