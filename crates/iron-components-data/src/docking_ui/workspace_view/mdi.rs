//! Actions and controls of the MDI windows.

use super::*;

impl DockWorkspaceView {
    pub(super) fn poll_actions_recursive(
        w: &mut Box<dyn Widget>,
        actions: &mut Vec<crate::docking_ui::tab_group::TabAction>,
    ) {
        if let Some(tg) = w.downcast_mut::<DockTabGroup>() {
            if let Some(act) = tg.pending_action.take() {
                actions.push(act);
            }
            actions.extend(
                tg.pending_closes
                    .drain(..)
                    .map(crate::docking_ui::tab_group::TabAction::Close),
            );
        }
        for child in w.children_mut() {
            Self::poll_actions_recursive(child, actions);
        }
    }
    pub(super) fn poll_mdi_controls(&mut self) {
        for win in &mut self.floating_windows {
            if win.is_maximized
                && win.restore_bounds.is_none()
                && self.last_rect.width > 0.0
                && self.last_rect.height > 0.0
            {
                win.restore_bounds = Some((win.x, win.y, win.width, win.height));
                win.x = 0.0;
                win.y = 0.0;
                win.width = self.last_rect.width;
                win.height = self.last_rect.height;
            } else if !win.is_maximized {
                if let Some((x, y, w, h)) = win.restore_bounds.take() {
                    win.x = x;
                    win.y = y;
                    win.width = w;
                    win.height = h;
                }
            }
        }
        let mut closing = Vec::new();
        for (index, win) in self.floating_windows.iter_mut().enumerate() {
            if !std::mem::take(&mut win.close_requested) {
                continue;
            }
            let mut panels = std::collections::HashSet::new();
            if let Some(model) = win
                .floating_id
                .and_then(|id| self.model.floating.iter().find(|f| f.id == id))
            {
                Self::collect_node_panels_recursive(&model.root, &mut panels);
            }
            if panels.iter().all(|id| self.registry.can_close(id)) {
                closing.push((index, panels));
            }
        }
        if !closing.is_empty() {
            for (_, panels) in &closing {
                for panel in panels {
                    self.announce_panel_closed(
                        panel,
                        iron_engine_core::core::close::CloseReason::User,
                    );
                }
            }
            self.harvest_floating_widgets();
            for (index, _) in closing.into_iter().rev() {
                self.floating_windows.remove(index);
            }
            self.sync_state_to_model();
            self.rebuild_floating_windows();
        }
    }
}
