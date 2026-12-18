//! Native drag of panels between windows (native docking): the handle of a
//! panel window drags the whole window, as a drag session the host drives
//! (no source widget) with the panel as payload. Tabs dragged between the
//! windows are ordinary drag sessions routed by [`super::shared_drag`].

use super::shared_drag::{DragPlace, DragStep};
use super::*;
use iron_engine_core::core::drag_drop;
pub(super) fn client_geometry(
    window: &Window,
) -> Option<iron_components::docking::NativeClientGeometry> {
    let origin = window.inner_position().ok()?;
    let size = window.inner_size();
    Some(iron_components::docking::NativeClientGeometry {
        origin: [origin.x as f64, origin.y as f64],
        size: [size.width, size.height],
        scale: window.scale_factor(),
    })
}

pub(super) fn native_window_at(window: &Window, screen: [f64; 2]) -> bool {
    crate::native_queries::top_window_at(window, screen)
}

impl WinitApp {
    pub(super) fn native_owner_root_mut(
        &mut self,
        owner: WidgetId,
    ) -> Option<&mut (dyn Widget + '_)> {
        if let Some(root) = &mut self.root_widget {
            if iron_components::docking::find_workspace_mut(root.as_mut(), owner).is_some() {
                return Some(root.as_mut());
            }
        }
        for window in self.secondary_windows.values_mut() {
            if iron_components::docking::find_workspace_mut(window.root_widget.as_mut(), owner)
                .is_some()
            {
                return Some(window.root_widget.as_mut());
            }
        }
        None
    }

    /// Mount a live transfer from any workspace. Failure rolls back to its exact
    /// mounted owner or retains the complete payload in the recovery queue.
    pub fn spawn_native_panel_transfer(
        &mut self,
        event_loop: &ActiveEventLoop,
        mut transfer: iron_components::docking::NativePanelTransfer,
    ) -> Result<WindowId, PanelDockingError> {
        let panel = transfer.origin.metadata.id.clone();
        match self.try_spawn_secondary_window_with_panel(
            event_loop,
            &transfer.title,
            480,
            360,
            transfer.widget,
            Some(panel),
        ) {
            Ok(id) => {
                if let Some(window) = self.secondary_windows.get_mut(&id) {
                    window.origin = Some(transfer.origin);
                    if crate::native_queries::drag_supported() {
                        window.install_docking_handle();
                    }
                }
                Ok(id)
            }
            Err((widget, error)) => {
                let result = transfer.origin.try_redock(
                    self.native_owner_root_mut(transfer.origin.workspace),
                    transfer.title.clone(),
                    widget,
                );
                if let Err(widget) = result {
                    transfer.widget = widget;
                    self.recoverable_native_panels.push(transfer);
                }
                Err(PanelDockingError::WindowNotCreated(error))
            }
        }
    }

    /// Cancels the native panel drag in progress, if any: the session the
    /// host published for it ends and every target leaves.
    pub fn cancel_native_panel_drag(&mut self) {
        if let Some(drag) = self.native_drag.take() {
            if let Some(window) = self.secondary_windows.get_mut(&drag.source) {
                window.window.set_cursor(winit::window::CursorIcon::Default);
                window.applied_cursor = Some(winit::window::CursorIcon::Default);
            }
            if drag.published {
                self.route_drag(None, DragPlace::Outside, DragStep::Cancel);
                drag_drop::end_host_drag();
            }
        }
    }

    /// Routes the published panel drag to the window under its screen
    /// position (windows move under a still pointer too).
    pub(super) fn refresh_native_drag(&mut self) {
        let Some((source, screen)) = self
            .native_drag
            .as_ref()
            .filter(|drag| drag.published)
            .map(|drag| (drag.source, drag.screen))
        else {
            return;
        };
        let place = self.window_at_screen(Some(source), screen);
        if let (Some(diagnostics), DragPlace::Window(destination, _)) = (&self.diagnostics, place) {
            diagnostics.redirect_active(host_id(source), host_id(destination));
        }
        self.route_drag(None, place, DragStep::Move);
    }

    /// The gesture of the panel window became a drag: the host publishes a
    /// drag session with a [`DockPanelDrag`] payload, so the workspaces of
    /// every window answer it as they answer a tab.
    ///
    /// [`DockPanelDrag`]: iron_components::docking::DockPanelDrag
    fn publish_native_drag(&mut self) {
        let Some(drag) = self.native_drag.as_mut().filter(|drag| !drag.published) else {
            return;
        };
        let start = drag.drag.start;
        drag.published = drag_drop::start_host_drag(start, drag.drag.clone().drag_start());
    }

    /// The winit Windows backend captures on mouse-down and releases on mouse-up.
    /// All gesture events are intercepted before ordinary widget click dispatch.
    pub(super) fn native_drag_event(&mut self, id: WindowId, event: &WindowEvent) -> bool {
        if self
            .native_drag
            .as_ref()
            .is_some_and(|drag| drag.source == id)
            && (matches!(
                event,
                WindowEvent::Focused(false)
                    | WindowEvent::Destroyed
                    | WindowEvent::CloseRequested
                    | WindowEvent::Occluded(true)
            ) || matches!(event, WindowEvent::Resized(size) if size.width == 0 || size.height == 0))
        {
            self.cancel_native_panel_drag();
            return false;
        }
        if let WindowEvent::KeyboardInput { event, .. } = event {
            if self.native_drag_key(&event.logical_key, event.state) {
                return true;
            }
        }
        if self.native_drag.is_some() {
            match event {
                WindowEvent::CursorMoved { position, .. } => {
                    let source = self.native_drag.as_ref().map(|d| d.source);
                    if source != Some(id) {
                        return true;
                    }
                    let screen = self.secondary_windows.get(&id).and_then(|window| {
                        let geometry = client_geometry(&window.window)?;
                        // CursorMoved is already physical. Do not round through
                        // f32 logical coordinates before crossing native windows.
                        let screen = [
                            geometry.origin[0] + position.x,
                            geometry.origin[1] + position.y,
                        ];
                        screen.iter().all(|v| v.is_finite()).then_some(screen)
                    });
                    if let (Some(screen), Some(drag)) = (screen, &mut self.native_drag) {
                        drag.screen = screen;
                        if drag.gesture.update(screen) {
                            self.publish_native_drag();
                        }
                    }
                    self.refresh_native_drag();
                    return true;
                }
                WindowEvent::MouseInput {
                    state: ElementState::Released,
                    button: MouseButton::Left,
                    ..
                } => {
                    if let Some(mut drag) = self.native_drag.take() {
                        if let Some(point) = crate::native_queries::pointer_screen() {
                            drag.screen = point;
                        }
                        if let Some(source) = self.secondary_windows.get_mut(&drag.source) {
                            source.window.set_cursor(winit::window::CursorIcon::Default);
                            source.applied_cursor = Some(winit::window::CursorIcon::Default);
                        }
                        if drag.gesture.update(drag.screen) && !drag.published {
                            self.native_drag = Some(drag);
                            self.publish_native_drag();
                            let Some(published) = self.native_drag.take() else {
                                return true;
                            };
                            drag = published;
                        }
                        if drag.published {
                            // The drop reaches the target under the pointer,
                            // which records where it took the panel.
                            let place = self.window_at_screen(Some(drag.source), drag.screen);
                            self.route_drag(None, place, DragStep::Release);
                            drag_drop::end_host_drag();
                            if let Some(landing) = drag.drag.landing() {
                                if let Some(diagnostics) = &self.diagnostics {
                                    if let DragPlace::Window(destination, _) = place {
                                        diagnostics.redirect_active(
                                            host_id(drag.source),
                                            host_id(destination),
                                        );
                                    }
                                }
                                if let Err(error) = self.dock_secondary_into_workspace(
                                    drag.source,
                                    landing.workspace,
                                    landing.target_group,
                                    landing.zone,
                                ) {
                                    log_warn!("[iron-engine-ui] Docking cancelled: {error}");
                                }
                            }
                        }
                    }
                    return true;
                }
                WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::Ime(_) => return true,
                _ => {}
            }
        }
        if let Some(source) = self
            .secondary_windows
            .get_mut(&id)
            .filter(|_| crate::native_queries::drag_supported())
        {
            if let WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } = event
            {
                let pos = source.last_cursor_logical;
                let hit = InteractionManager::hit_test(&source.hit_boxes, pos);
                let origin = source.origin.as_ref().filter(|_| {
                    !iron_components::docking::host::native_docking_blocked(
                        source.root_widget.as_ref(),
                    ) && hit.is_some_and(|h| Some(h.id) == source.docking_handle)
                });
                if let Some(origin) = origin {
                    let drag = iron_components::docking::DockPanelDrag::new(
                        origin.metadata.id.clone(),
                        source.title.clone(),
                        origin.workspace,
                        pos,
                    );
                    if let Some(screen) =
                        client_geometry(&source.window).and_then(|g| g.logical_to_screen(pos))
                    {
                        if let Some(gesture) = iron_components::docking::NativeDockGesture::new(
                            screen,
                            source.window.scale_factor(),
                        ) {
                            source
                                .interaction_manager
                                .deactivate(&mut source.root_widget, &source.box_map);
                            source
                                .window
                                .set_cursor(winit::window::CursorIcon::Grabbing);
                            source.applied_cursor = Some(winit::window::CursorIcon::Grabbing);
                            self.native_drag = Some(ActiveNativeDrag {
                                source: id,
                                gesture,
                                screen,
                                drag,
                                published: false,
                            });
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    pub(super) fn native_drag_key(
        &mut self,
        key: &winit::keyboard::Key,
        state: ElementState,
    ) -> bool {
        if self.native_drag.is_some()
            && state == ElementState::Pressed
            && *key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape)
        {
            self.cancel_native_panel_drag();
            true
        } else {
            false
        }
    }
}
