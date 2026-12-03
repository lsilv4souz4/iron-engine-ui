//! Popups as OS windows. Widgets post requests to
//! [`iron_engine_core::core::popup_window`]; every frame the host opens, updates or
//! closes an undecorated, always-on-top, non-activating secondary window for
//! each one, positioned on screen from the main window's client origin. The
//! window's root is the widget's mirror, so pointer and key events there
//! take the ordinary secondary-window path and come back to the widget
//! through the same module. Losing focus to anything that is not one of
//! these windows dismisses them all.

use super::*;
use iron_engine_core::core::popup_window::{
    dismiss_all_popup_windows, dismiss_popup_window, take_popup_window_requests, PopupWindowId,
    PopupWindowRequest,
};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::window::WindowLevel;

impl WinitApp {
    /// Serves the popup-window requests posted since the last frame.
    pub(super) fn drain_popup_windows(&mut self, event_loop: &ActiveEventLoop) {
        if self.popup_dismiss_pending {
            self.popup_dismiss_pending = false;
            if self.popup_focused.is_none() && !self.popup_windows.is_empty() {
                let ids: Vec<PopupWindowId> = self.popup_windows.keys().copied().collect();
                dismiss_all_popup_windows(&ids);
            }
        }
        let requests = take_popup_window_requests();
        if requests.is_empty() {
            return;
        }
        let Some(main) = self.window.clone() else {
            for request in requests {
                dismiss_popup_window(request.id());
            }
            return;
        };
        let scale = self.scale_factor.max(0.01);
        let origin = main
            .inner_position()
            .map(|p| (p.x as f32, p.y as f32))
            .unwrap_or((0.0, 0.0));
        let screen = |position: (f32, f32)| {
            PhysicalPosition::new(
                (origin.0 + position.0 * scale).round() as i32,
                (origin.1 + position.1 * scale).round() as i32,
            )
        };
        for request in requests {
            match request {
                PopupWindowRequest::Open {
                    id,
                    root,
                    position,
                    size,
                } => {
                    let attributes = Window::default_attributes()
                        .with_title("popup")
                        .with_os_popup()
                        .with_window_level(WindowLevel::AlwaysOnTop)
                        .with_active(false)
                        .with_resizable(false)
                        .with_visible(false)
                        .with_inner_size(LogicalSize::new(
                            f64::from(size.0.max(1.0)),
                            f64::from(size.1.max(1.0)),
                        ))
                        .with_position(screen(position));
                    match self.try_spawn_secondary_window_with_attributes(
                        event_loop, "popup", attributes, root, None,
                    ) {
                        Ok(window_id) => {
                            self.popup_windows.insert(id, window_id);
                        }
                        Err((_, error)) => {
                            log_warn!("[popup window] could not open: {error}");
                            dismiss_popup_window(id);
                        }
                    }
                }
                PopupWindowRequest::Update {
                    id,
                    root,
                    position,
                    size,
                } => {
                    let Some(window_id) = self.popup_windows.get(&id).copied() else {
                        continue;
                    };
                    if let Some(secondary) = self.secondary_windows.get_mut(&window_id) {
                        secondary
                            .interaction_manager
                            .deactivate(&mut secondary.root_widget, &secondary.box_map);
                        secondary.root_widget = root;
                        secondary.tree_signature = 0;
                        secondary.window.set_outer_position(screen(position));
                        let _ = secondary.window.request_inner_size(LogicalSize::new(
                            f64::from(size.0.max(1.0)),
                            f64::from(size.1.max(1.0)),
                        ));
                        request_redraw(&secondary.window, &self.diagnostics);
                    }
                }
                PopupWindowRequest::Close { id } => {
                    self.close_popup_window(id);
                }
            }
        }
    }

    /// Destroys the secondary window of popup `id`, if it is open.
    pub(super) fn close_popup_window(&mut self, id: PopupWindowId) {
        let Some(window_id) = self.popup_windows.remove(&id) else {
            return;
        };
        if self.popup_focused == Some(window_id) {
            self.popup_focused = None;
        }
        if let Some(mut secondary) = self.secondary_windows.remove(&window_id) {
            secondary
                .interaction_manager
                .deactivate(&mut secondary.root_widget, &secondary.box_map);
        }
        if let Some(window) = &self.window {
            request_redraw(window.as_ref(), &self.diagnostics);
        }
    }

    /// The popup id of secondary window `window_id`, if it is a popup.
    pub(super) fn popup_of_window(&self, window_id: WindowId) -> Option<PopupWindowId> {
        self.popup_windows
            .iter()
            .find_map(|(id, w)| (*w == window_id).then_some(*id))
    }

    /// Focus bookkeeping for the dismissal rule: the main window losing
    /// focus to anything but a popup window closes the popups. Returns
    /// `true` when the event belonged to a popup window that is now gone.
    pub(super) fn note_popup_window_event(
        &mut self,
        window_id: WindowId,
        event: &WindowEvent,
    ) -> bool {
        if let Some(id) = self.popup_of_window(window_id) {
            match event {
                WindowEvent::Focused(true) => self.popup_focused = Some(window_id),
                WindowEvent::Focused(false) => {
                    if self.popup_focused == Some(window_id) {
                        self.popup_focused = None;
                        self.popup_dismiss_pending = true;
                    }
                }
                WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                    dismiss_popup_window(id);
                    self.close_popup_window(id);
                    return true;
                }
                _ => {}
            }
            return false;
        }
        if Some(window_id) == self.main_window_id {
            match event {
                WindowEvent::Focused(false) if !self.popup_windows.is_empty() => {
                    self.popup_dismiss_pending = true;
                }
                WindowEvent::Focused(true) => self.popup_dismiss_pending = false,
                _ => {}
            }
        }
        false
    }
}
