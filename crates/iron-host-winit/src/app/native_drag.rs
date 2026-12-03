//! Native drag of panels between windows (native docking) and between tab groups.

use super::*;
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
    ) -> Result<WindowId, String> {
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
                Err(error.to_string())
            }
        }
    }

    pub(super) fn native_target_at(
        &self,
        source: WindowId,
        screen: [f64; 2],
    ) -> Option<(WindowId, iron_components::docking::NativeDockTarget)> {
        let origin = self.secondary_windows.get(&source)?.origin.as_ref()?;
        self.native_target_for_panel(source, screen, &origin.metadata.id, origin.workspace)
    }

    pub(super) fn native_target_for_panel(
        &self,
        source: WindowId,
        screen: [f64; 2],
        panel: &iron_engine_core::docking::PanelId,
        origin: WidgetId,
    ) -> Option<(WindowId, iron_components::docking::NativeDockTarget)> {
        let find = |window: &Window, root: &dyn Widget, hits: &[WidgetHitBox]| {
            if !native_window_at(window, screen) {
                return None;
            }
            let point = client_geometry(window)?.screen_to_logical(screen)?;
            iron_components::docking::native_drag::visible_native_dock_target(
                root, point, panel, origin, hits,
            )
            .map(|target| (window.id(), target))
        };
        if self.lifecycle.is_active()
            && self.surface.is_some()
            && self.layout_engine.stabilization.converged
        {
            if let (Some(win), Some(root)) = (&self.window, &self.root_widget) {
                if win.id() != source {
                    if let Some(target) = find(win, root.as_ref(), &self.hit_boxes) {
                        return Some(target);
                    }
                }
            }
        }
        self.secondary_windows
            .values()
            .filter(|window| {
                window.id != source
                    && window.lifecycle.is_active()
                    && window.surface.is_some()
                    && window.layout_engine.stabilization.converged
            })
            .find_map(|window| {
                find(
                    &window.window,
                    window.root_widget.as_ref(),
                    &window.hit_boxes,
                )
            })
    }

    pub(super) fn continuous_tab_drag_event(
        &mut self,
        source: WindowId,
        event: &WindowEvent,
    ) -> bool {
        if !crate::native_queries::drag_supported() || self.native_drag.is_some() {
            return false;
        }
        let cancel = matches!(
            event,
            WindowEvent::Focused(false)
                | WindowEvent::Destroyed
                | WindowEvent::CloseRequested
                | WindowEvent::Occluded(true)
        ) || matches!(event,WindowEvent::Resized(size) if size.width==0 || size.height==0)
            || matches!(event,WindowEvent::KeyboardInput{event,..} if event.state==ElementState::Pressed && event.logical_key==winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape));
        if cancel && self.continuous_tab_source == Some(source) {
            self.cancel_continuous_tab_drag();
            return false;
        }
        let is_release = matches!(
            event,
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            }
        );
        if !is_release && !matches!(event, WindowEvent::CursorMoved { .. }) {
            return false;
        }
        let (root, window) = if let Some(sec) = self.secondary_windows.get(&source) {
            (sec.root_widget.as_ref(), sec.window.as_ref())
        } else if let (Some(root), Some(window)) = (&self.root_widget, &self.window) {
            if window.id() != source {
                return false;
            }
            (root.as_ref(), window.as_ref())
        } else {
            return false;
        };
        let Some((origin, panel)) = iron_components::docking::host::active_tab_drag(root) else {
            if self.continuous_tab_source == Some(source) {
                self.cancel_continuous_tab_drag();
            }
            return false;
        };
        self.continuous_tab_source = Some(source);
        let screen = match event {
            WindowEvent::CursorMoved { position, .. } => client_geometry(window).map(|geometry| {
                [
                    geometry.origin[0] + position.x,
                    geometry.origin[1] + position.y,
                ]
            }),
            _ => crate::native_queries::pointer_screen(),
        };
        let target =
            screen.and_then(|screen| self.native_target_for_panel(source, screen, &panel, origin));
        if let (Some(d), Some((destination, _))) = (&self.diagnostics, &target) {
            d.redirect_active(host_id(source), host_id(*destination));
        }
        if !is_release {
            self.set_native_preview(target);
            return false;
        }
        self.continuous_tab_source = None;
        self.set_native_preview(None);
        let Some((_, target)) = target else {
            return false;
        };
        // Temporarily take the source root, so both workspace borrows remain
        // disjoint. The source window/capture stays alive throughout this event.
        let is_main = self
            .window
            .as_ref()
            .is_some_and(|window| window.id() == source);
        let Some(mut source_root) = (if is_main {
            self.root_widget.take()
        } else {
            self.secondary_windows.get_mut(&source).map(|window| {
                std::mem::replace(
                    &mut window.root_widget,
                    Box::new(iron_engine_core::core::widget::FlexContainer::col()),
                )
            })
        }) else {
            return false;
        };
        let result = self
            .native_owner_root_mut(target.workspace)
            .and_then(|root| iron_components::docking::find_workspace_mut(root, target.workspace))
            .zip(iron_components::docking::find_workspace_mut(
                source_root.as_mut(),
                origin,
            ))
            .ok_or_else(|| "Workspace missing".to_string())
            .and_then(|(destination, source)| {
                source.transfer_panel_to(
                    destination,
                    &panel,
                    target.candidate.target_group,
                    target.candidate.zone,
                )
            });
        if is_main {
            self.interaction_manager
                .deactivate(&mut source_root, &self.box_map);
            self.root_widget = Some(source_root);
        } else if let Some(window) = self.secondary_windows.get_mut(&source) {
            window
                .interaction_manager
                .deactivate(&mut source_root, &window.box_map);
            window.root_widget = source_root;
        }
        if let Err(error) = result {
            log_warn!("[iron-engine-ui] Continuous transfer: {error}");
        }
        self.redraw_invalidated = true;
        if let Some(window) = &self.window {
            request_redraw(window, &self.diagnostics);
        }
        for window in self.secondary_windows.values() {
            request_redraw(&window.window, &self.diagnostics);
        }
        true
    }

    pub(super) fn cancel_continuous_tab_drag(&mut self) {
        if let Some(source) = self.continuous_tab_source.take() {
            if let Some(window) = self.secondary_windows.get_mut(&source) {
                window
                    .interaction_manager
                    .deactivate(&mut window.root_widget, &window.box_map);
            } else if let Some(root) = &mut self.root_widget {
                self.interaction_manager.deactivate(root, &self.box_map);
            }
            self.set_native_preview(None);
        }
    }

    pub(super) fn set_native_preview(
        &mut self,
        target: Option<(WindowId, iron_components::docking::NativeDockTarget)>,
    ) {
        if let (Some(diagnostics), Some(drag), Some((destination, _))) =
            (&self.diagnostics, &self.native_drag, &target)
        {
            diagnostics.redirect_active(host_id(drag.source), host_id(*destination));
        }
        let main = self.window.as_ref().and_then(|w| {
            target
                .as_ref()
                .filter(|(id, _)| *id == w.id())
                .map(|(_, t)| t.candidate.preview_rect)
        });
        if self.docking_preview != main {
            self.docking_preview = main;
            if let Some(win) = &self.window {
                request_redraw(win, &self.diagnostics);
            }
        }
        for window in self.secondary_windows.values_mut() {
            let preview = target
                .as_ref()
                .filter(|(id, _)| *id == window.id)
                .map(|(_, t)| t.candidate.preview_rect);
            if window.docking_preview != preview {
                window.docking_preview = preview;
                request_redraw(&window.window, &self.diagnostics);
            }
        }
    }

    /// Cancels the native panel drag in progress, if any.
    pub fn cancel_native_panel_drag(&mut self) {
        self.cancel_continuous_tab_drag();
        if let Some(drag) = self.native_drag.take() {
            if let Some(window) = self.secondary_windows.get_mut(&drag.source) {
                window.window.set_cursor(winit::window::CursorIcon::Default);
                window.applied_cursor = Some(winit::window::CursorIcon::Default);
            }
        }
        self.set_native_preview(None);
    }

    pub(super) fn refresh_native_drag(&mut self) {
        let target = self
            .native_drag
            .as_ref()
            .filter(|drag| drag.gesture.is_dragging())
            .and_then(|drag| self.native_target_at(drag.source, drag.screen));
        self.set_native_preview(target);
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
                        drag.gesture.update(screen);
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
                        let target = drag
                            .gesture
                            .update(drag.screen)
                            .then(|| self.native_target_at(drag.source, drag.screen))
                            .flatten();
                        self.set_native_preview(None);
                        if let Some(source) = self.secondary_windows.get_mut(&drag.source) {
                            source.window.set_cursor(winit::window::CursorIcon::Default);
                            source.applied_cursor = Some(winit::window::CursorIcon::Default);
                        }
                        if let Some((destination, target)) = target {
                            if let Some(diagnostics) = &self.diagnostics {
                                diagnostics
                                    .redirect_active(host_id(drag.source), host_id(destination));
                            }
                            if let Err(error) = self.dock_secondary_into_workspace(
                                drag.source,
                                target.workspace,
                                target.candidate.target_group,
                                target.candidate.zone,
                            ) {
                                log_warn!("[iron-engine-ui] Docking cancelled: {error}");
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
                if source.origin.is_some()
                    && !iron_components::docking::host::native_docking_blocked(
                        source.root_widget.as_ref(),
                    )
                    && hit.is_some_and(|h| Some(h.id) == source.docking_handle)
                {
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
