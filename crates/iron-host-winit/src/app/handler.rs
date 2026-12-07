//! winit event loop: the host's `ApplicationHandler`.

use super::*;

/// Key of the system preferences subscription for a window: the HWND on
/// Windows; elsewhere the platform ignores it (`Some(0)`). The browser
/// listens on `matchMedia`, Linux and macOS on the system (portal,
/// defaults), and Android and iOS are woken by `notify_system_changed` and
/// `notify_insets_changed`. Android was missing, so those
/// calls woke nobody there (the app's insets bridge changed nothing).
pub(crate) fn preferences_key(raw: raw_window_handle::RawWindowHandle) -> Option<isize> {
    use raw_window_handle::RawWindowHandle as Raw;
    match raw {
        Raw::Win32(handle) => Some(handle.hwnd.get()),
        Raw::Web(_)
        | Raw::Xlib(_)
        | Raw::Xcb(_)
        | Raw::Wayland(_)
        | Raw::AppKit(_)
        | Raw::UiKit(_)
        | Raw::AndroidNdk(_) => Some(0),
        _ => None,
    }
}

impl ApplicationHandler for WinitApp {
    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        // Dropping the initialization cancels its worker between steps.
        if let Some(init) = self.gpu_initializing.take() {
            self.gpu_recovery.report_fault(
                init.generation,
                crate::GpuFault::DeviceLost,
                iron_engine_core::time::Instant::now(),
            );
        }
        self.suspend_native_windows();
        // Mobile suspend / web page hide: release everything that can be rebuilt.
        self.note_phase(iron_engine_runtime::guardian::AppPhase::Suspending);
        // Correlate with the native app and scene states.
        self.log_lifecycle("winit Suspended", super::lifecycle_sync::native_activity());
    }

    fn memory_warning(&mut self, _event_loop: &ActiveEventLoop) {
        // iOS didReceiveMemoryWarning, Android onTrimMemory.
        iron_engine_runtime::guardian::memory_pressure(
            iron_engine_runtime::guardian::Pressure::Critical,
        );
        self.release_gpu_scratch(true);
    }
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, _event: ()) {
        self.service_gpu_recovery();
        self.service_title_bar_hover();
        if self
            .preferences_dirty
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            self.refresh_system_preferences();
        }
        // The app's own insets listener called notify_insets_changed
        // (the bars or the keyboard moved): look at both again. The host's
        // own notices leave no mark, so rereading the areas cannot loop.
        if crate::platform::take_insets_notice() {
            self.safe_area_stale = true;
            self.watch_keyboard();
        }
        self.drain_native_menu_actions();
        // URLs handed over by a later run of the app.
        self.drain_incoming_urls();
        self.drain_pending_tasks();
        self.retry_gpu_waiter();
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // Correlate with the native app and scene states.
        self.log_lifecycle("winit Resumed", super::lifecycle_sync::native_activity());
        self.note_phase(iron_engine_runtime::guardian::AppPhase::Foreground);
        // An Md3MenuBar with `with_native_menu` goes to the system menu bar.
        iron_components::widgets::menus::native_menu::set_native_menu_supported(
            crate::platform::shared().menu.is_supported(),
        );
        // Editing map and shortcut display of the platform (Cmd, Option
        // and Ctrl in the macOS style), on the UI thread.
        iron_engine_core::core::keyboard::set_key_platform(
            if crate::platform::shared()
                .family
                .uses_command_as_action_modifier()
            {
                iron_engine_core::core::keyboard::KeyPlatform::Mac
            } else {
                iron_engine_core::core::keyboard::KeyPlatform::Other
            },
        );
        if matches!(
            self.gpu_recovery.snapshot().status,
            crate::GpuRecoveryStatus::Faulted | crate::GpuRecoveryStatus::Exhausted
        ) && self.device.is_some()
        {
            self.discard_gpu_generation();
        }
        self.resume_native_windows();
        if let Some(service) = &self.gpu_completion {
            service.refresh_memory_budget();
        }
        if self.device.is_some() {
            return;
        }

        log_info!("[WinitApp::resumed] EventLoop called resumed");

        let attributes = Window::default_attributes()
            .with_title(self.title.as_str())
            .with_window_icon(self.window_icon.clone())
            .with_inner_size(winit::dpi::LogicalSize::new(self.width, self.height))
            .with_resizable(true)
            .with_visible(false);
        let attributes = if self.start_maximized {
            attributes.with_maximized(true)
        } else {
            attributes
        };
        let attributes = match self.dev_geometry.take() {
            Some([x, y, w, h]) if w > 0 && h > 0 => attributes
                .with_position(winit::dpi::PhysicalPosition::new(x, y))
                .with_inner_size(winit::dpi::PhysicalSize::new(
                    w.unsigned_abs(),
                    h.unsigned_abs(),
                )),
            _ => attributes,
        };
        let attributes = match self.min_size {
            Some((w, h)) => attributes.with_min_inner_size(winit::dpi::LogicalSize::new(w, h)),
            None => attributes,
        };
        // The app draws the title bar.
        let attributes = self.title_bar_attributes(attributes);
        // On iOS the window is the screen. winit applies a requested
        // size to the UIWindow frame (1280x800 pt left it larger than the
        // screen), so neither size, position nor minimum is passed there.
        let attributes = if crate::platform::is_ios() {
            Window::default_attributes()
                .with_title(self.title.as_str())
                .with_visible(false)
        } else {
            attributes
        };
        // The canvas joins the page; its size follows the page's CSS (a
        // ResizeObserver inside winit reports it), not the nominal size above.
        #[cfg(target_arch = "wasm32")]
        let attributes = {
            use winit::platform::web::WindowAttributesExtWebSys;
            attributes.with_append(true)
        };
        // The app's last word (the web host hands over the page's canvas).
        let attributes = match self.window_attributes_hook.take() {
            Some(hook) => hook(attributes),
            None => attributes,
        };

        let win = if let Some(win) = &self.window {
            win.clone()
        } else {
            match event_loop.create_window(attributes) {
                Ok(w) => {
                    log_info!("[WinitApp::resumed] native window created");
                    w.set_ime_allowed(false);
                    self.telemetry_mark(
                        iron_engine_core::core::telemetry::Milestone::WindowCreated,
                    );
                    Arc::new(w)
                }
                Err(e) => {
                    self.telemetry_issue(
                        iron_engine_core::core::telemetry::Severity::Critical,
                        "window_create_failed",
                        &e.to_string(),
                    );
                    log_warn!("[WinitApp::resumed] failed to create the window: {:?}", e);
                    return;
                }
            }
        };
        self.scale_factor = self
            .scale_override
            .unwrap_or(super::window_input::system_scale(win.scale_factor()));
        if let Some(t) = &self.telemetry {
            let size = super::gpu::surface_size(&win);
            t.set_window(size.width, size.height, self.scale_factor);
        }
        self.window = Some(win.clone());
        self.main_window_id = Some(win.id());
        self.init_window_chrome();
        // Native dialogs without an owner are parented to this window.
        iron_platform::set_main_window(crate::native_queries::window_handle(&win));
        self.main_refresh = None;
        if self.preferences_listener.is_none() {
            use raw_window_handle::HasWindowHandle;
            if let Ok(handle) = win.window_handle() {
                if let Some(key) = preferences_key(handle.as_raw()) {
                    let dirty = self.preferences_dirty.clone();
                    let wake = self.main_handle.clone();
                    // Stubs answer Unsupported: no subscription, preferences
                    // are read once per activation.
                    self.preferences_listener = crate::platform::shared()
                        .preferences
                        .subscribe(
                            key,
                            Arc::new(move || {
                                if !dirty.swap(true, std::sync::atomic::Ordering::AcqRel) {
                                    wake.wake();
                                }
                            }),
                        )
                        .ok();
                }
            }
        }
        self.refresh_system_preferences();
        // The activity (re)started: its system areas may be new.
        self.safe_area_stale = true;
        #[cfg(native_adapter)]
        if self.native_accessibility.is_none() {
            self.native_accessibility =
                Some(crate::native_accessibility::NativeAccessibility::new(
                    &win,
                    self.main_handle.clone(),
                ));
        }
        if self.gpu_recovery.snapshot().generation == 0 {
            win.set_visible(true);
            win.focus_window();
        }

        self.start_gpu_initialization();
        // URLs of the command line, once the window exists and
        // before the first frame.
        self.drain_incoming_urls();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        // Input is the high-frequency path (CursorMoved can arrive at
        // 1000 Hz). GPU recovery and visibility sampling run for window and
        // redraw events here, and once per loop iteration in about_to_wait.
        let input = matches!(
            event,
            WindowEvent::CursorMoved { .. }
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::CursorLeft { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::ModifiersChanged(_)
                | WindowEvent::Ime(_)
                | WindowEvent::Touch(_)
                | WindowEvent::PinchGesture { .. }
                | WindowEvent::PanGesture { .. }
                | WindowEvent::RotationGesture { .. }
                | WindowEvent::DoubleTapGesture { .. }
                | WindowEvent::TouchpadPressure { .. }
                | WindowEvent::AxisMotion { .. }
        );
        // Pointer motion decides for itself (hover changes tick the tree,
        // motion over content that does not react does not); redraws and window
        // moves never start animations. Anything else may have, so the next host
        // step visits the tree once.
        if !matches!(
            event,
            WindowEvent::CursorMoved { .. }
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::RedrawRequested
                | WindowEvent::Moved(_)
                | WindowEvent::AxisMotion { .. }
                | WindowEvent::TouchpadPressure { .. }
        ) {
            self.request_tick_all();
        }
        if input {
            // Input ends idleness (and calls `on_wake` once).
            self.note_activity(crate::HostInstant::now());
        } else {
            self.service_gpu_recovery();
        }
        self.forget_refresh_rate(id, &event);
        if matches!(
            event,
            WindowEvent::Focused(true) | WindowEvent::ThemeChanged(_)
        ) {
            self.refresh_system_preferences();
        }
        // Focus back, a new size or scale may carry new
        // system areas (rotation, split screen, bars) and preferences.
        if Some(id) == self.main_window_id
            && matches!(
                event,
                WindowEvent::Focused(true)
                    | WindowEvent::Resized(_)
                    | WindowEvent::ScaleFactorChanged { .. }
            )
        {
            self.safe_area_stale = true;
            self.watch_keyboard();
        }
        // With the keyboard up, a touch or a key may close it (Back,
        // the keyboard's own button): its height is read again for a moment.
        if Some(id) == self.main_window_id
            && (self.keyboard_ime_open || self.keyboard_inset() > 0.0)
            && matches!(
                event,
                WindowEvent::Touch(_)
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::KeyboardInput { .. }
            )
        {
            self.watch_keyboard();
        }
        let input_class = match &event {
            WindowEvent::MouseInput { .. }
            | WindowEvent::CursorMoved { .. }
            | WindowEvent::Touch(_)
            | WindowEvent::PinchGesture { .. } => Some(InputClass::Pointer),
            WindowEvent::KeyboardInput { .. } => Some(InputClass::Keyboard),
            WindowEvent::Ime(_) => Some(InputClass::TextComposition),
            WindowEvent::MouseWheel { .. } => Some(InputClass::Wheel),
            WindowEvent::Focused(_) => Some(InputClass::Focus),
            _ => None,
        };
        if let Some(kind) = observe::action_kind(&event) {
            self.observe_action(kind, iron_engine_runtime::observe::now_ms());
        }
        let _dispatch = self
            .diagnostics
            .as_ref()
            .and_then(|d| input_class.map(|c| d.begin_input(host_id(id), c)));
        #[cfg(native_adapter)]
        if let Some(sec) = self.secondary_windows.get_mut(&id) {
            if let Some(adapter) = &mut sec.native_accessibility {
                adapter.adapter.process_event(&sec.window, &event);
            }
        } else if let (Some(win), Some(adapter)) = (&self.window, &mut self.native_accessibility) {
            if win.id() == id {
                adapter.adapter.process_event(win, &event);
            }
        }
        if !input {
            self.sync_native_visibility();
        }
        if self.continuous_tab_drag_event(id, &event) {
            return;
        }
        if self.native_drag_event(id, &event) {
            return;
        }
        if let WindowEvent::Occluded(occluded) = &event {
            self.set_native_occluded(id, *occluded);
            return;
        }
        if let WindowEvent::Resized(size) = &event {
            if let Some(sec) = self.secondary_windows.get_mut(&id) {
                sec.lifecycle.resize(size.width, size.height);
                sec.width = size.width;
                sec.height = size.height;
                if size.width == 0 || size.height == 0 {
                    sec.touch_router.clear();
                    visibility::park_ordered(&mut sec.ordered_renderer, self.device.as_ref());
                    sec.interaction_manager
                        .deactivate(&mut sec.root_widget, &sec.box_map);
                }
            } else if self.window.as_ref().is_some_and(|w| w.id() == id) {
                self.lifecycle.resize(size.width, size.height);
                self.width = size.width;
                self.height = size.height;
                self.telemetry_window();
                self.telemetry_cause(iron_engine_core::core::telemetry::FrameCause::Resize);
                if size.width == 0 || size.height == 0 {
                    self.touch_router.clear();
                    visibility::park_ordered(&mut self.ordered_renderer, self.device.as_ref());
                    if let Some(root) = &mut self.root_widget {
                        self.interaction_manager.deactivate(root, &self.box_map);
                    }
                }
            }
            self.restore_native_surfaces_of(Some(id));
        }
        let active = self.secondary_windows.get(&id).map_or_else(
            || self.window.as_ref().is_some_and(|w| w.id() == id) && self.lifecycle.is_active(),
            |s| s.lifecycle.is_active(),
        );
        if !active
            && matches!(
                event,
                WindowEvent::RedrawRequested
                    | WindowEvent::KeyboardInput { .. }
                    | WindowEvent::Ime(_)
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::CursorMoved { .. }
                    | WindowEvent::DroppedFile(_)
                    | WindowEvent::HoveredFile(_)
                    | WindowEvent::Touch(_)
                    | WindowEvent::PinchGesture { .. }
            )
        {
            self.gpu_governor.cancel_waiter(id.into());
            return;
        }
        // The GPU cannot be recovered: the error screen draws the
        // window and takes its input; the widget tree sees none of it.
        if Some(id) == self.main_window_id
            && self.failure_screen_event(&event, crate::platform::shared().window.as_ref())
        {
            return;
        }
        if let WindowEvent::Touch(t) = &event {
            if self.input_recorder.is_some() && !self.secondary_windows.contains_key(&id) {
                let phase = match t.phase {
                    winit::event::TouchPhase::Started => super::UserTouch::Down,
                    winit::event::TouchPhase::Moved => super::UserTouch::Move,
                    winit::event::TouchPhase::Ended => super::UserTouch::Up,
                    winit::event::TouchPhase::Cancelled => super::UserTouch::Cancel,
                };
                self.report_user_input(super::UserInput::Touch {
                    finger: t.id,
                    phase,
                    x: t.location.x as f32 / self.scale_factor,
                    y: t.location.y as f32 / self.scale_factor,
                });
            }
        }
        if self.native_gesture_event(id, &event) {
            return;
        }
        let touch_active = self.secondary_windows.get(&id).map_or_else(
            || self.touch_router.is_active(),
            |s| s.touch_router.is_active(),
        );
        if touch_active
            && matches!(
                event,
                WindowEvent::MouseInput { .. } | WindowEvent::CursorMoved { .. }
            )
        {
            return;
        }
        if matches!(event, WindowEvent::RedrawRequested) {
            let (width, height) = self
                .secondary_windows
                .get(&id)
                .map_or((self.width, self.height), |w| (w.width, w.height));
            self.trim_gpu_pressure(width, height);
        }
        // Native file events carry metadata only; consumers choose whether to read a file.
        let file_kind = match &event {
            WindowEvent::HoveredFile(_) => Some(DomEventKind::FileDragEnter),
            WindowEvent::HoveredFileCancelled => Some(DomEventKind::FileDragLeave),
            WindowEvent::DroppedFile(path) => {
                Some(DomEventKind::FileDrop(path.to_string_lossy().into_owned()))
            }
            _ => None,
        };
        if let Some(kind) = file_kind {
            self.deliver_file_event(Some(id), kind);
            return;
        }

        // Focus bookkeeping of popup windows; a closed popup window
        // is already gone here.
        if self.note_popup_window_event(id, &event) {
            return;
        }
        // 1. Handle native secondary windows (Multi-Window Undocking)
        if self.secondary_windows.contains_key(&id) {
            match event {
                WindowEvent::CloseRequested => {
                    self.close_secondary(id);
                    return;
                }
                WindowEvent::Destroyed => {
                    if let Some(mut secondary) = self.secondary_windows.remove(&id) {
                        secondary
                            .interaction_manager
                            .deactivate(&mut secondary.root_widget, &secondary.box_map);
                        if let Some(origin) = secondary.origin.take() {
                            let result = origin.try_redock(
                                self.native_owner_root_mut(origin.workspace),
                                secondary.title.clone(),
                                secondary.take_panel_widget(),
                            );
                            if let Err(widget) = result {
                                self.retain_native_panel_for_recovery(
                                    iron_components::docking::NativePanelTransfer {
                                        origin,
                                        title: secondary.title,
                                        position: secondary.last_cursor_logical,
                                        widget,
                                    },
                                );
                            }
                        } else {
                            self.retain_native_window_for_recovery(NativeWindowRecovery {
                                title: secondary.title,
                                panel_id: secondary.panel_id,
                                widget: secondary.root_widget,
                            });
                        }
                    }
                    return;
                }
                WindowEvent::Resized(_) => return,
                WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                    if let (Some(device), Some(sec)) =
                        (&self.device, self.secondary_windows.get_mut(&id))
                    {
                        sec.scale_factor = super::window_input::system_scale(scale_factor);
                        if sec.lifecycle.is_active() {
                            if let Some(surface) = &sec.surface {
                                // A failure is caught by the frame, which
                                // refuses an image the config does not describe.
                                let _ = super::surface_config::configure_surface(
                                    device,
                                    surface,
                                    &sec.config,
                                );
                            }
                        }
                        request_redraw(&sec.window, &self.diagnostics);
                    }
                    return;
                }
                WindowEvent::CursorMoved { position, .. } => {
                    if let Some(sec) = self.secondary_windows.get_mut(&id) {
                        let scale = sec.scale_factor;
                        let pos =
                            LogicalPoint::new(position.x as f32 / scale, position.y as f32 / scale);
                        if sec.input(self.diagnostics.as_ref()).cursor_moved(pos) {
                            sec.tick_pending = true;
                            request_redraw(&sec.window, &self.diagnostics);
                        }
                        sec.sync_cursor();
                    }
                    return;
                }
                WindowEvent::CursorLeft { .. } => {
                    if let Some(sec) = self.secondary_windows.get_mut(&id) {
                        if sec.input(self.diagnostics.as_ref()).cursor_left() {
                            request_redraw(&sec.window, &self.diagnostics);
                        }
                        sec.sync_cursor();
                    }
                    return;
                }
                WindowEvent::MouseInput { state, button, .. } => {
                    let pressed = state == ElementState::Pressed;
                    let mut pending = None;
                    if let Some(sec) = self.secondary_windows.get_mut(&id) {
                        let mut input = sec.input(self.diagnostics.as_ref());
                        let res = input.pointer_button(pressed, mouse_button_code(button));
                        if !pressed {
                            pending = input.take_native_transfer();
                        }
                        if res != EventResponse::Ignored {
                            request_redraw(&sec.window, &self.diagnostics);
                        }
                        sec.sync_cursor();
                    }
                    if let Some(transfer) = pending {
                        if let Err(error) = self.spawn_native_panel_transfer(event_loop, transfer) {
                            log_warn!("[iron-engine-ui] Undocking did not complete: {error}");
                        }
                    }
                    return;
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    if let Some(sec) = self.secondary_windows.get_mut(&id) {
                        let (dx, dy) = super::window_input::wheel_delta(delta);
                        let mods = sec.event_modifiers();
                        let (_, res) = sec.input(self.diagnostics.as_ref()).wheel(dx, dy, mods);
                        if res != EventResponse::Ignored {
                            request_redraw(&sec.window, &self.diagnostics);
                        }
                    }
                    return;
                }
                WindowEvent::ModifiersChanged(modifiers) => {
                    if let Some(sec) = self.secondary_windows.get_mut(&id) {
                        sec.held_keys().changed(modifiers.state());
                    }
                    return;
                }
                WindowEvent::Focused(focused) => {
                    if !focused {
                        if let Some(sec) = self.secondary_windows.get_mut(&id) {
                            sec.held_keys().release_all();
                            if sec.input(self.diagnostics.as_ref()).cancel()
                                != EventResponse::Ignored
                            {
                                request_redraw(&sec.window, &self.diagnostics);
                            }
                        }
                    }
                    return;
                }
                WindowEvent::KeyboardInput {
                    event: key_event, ..
                } => {
                    if key_event.state == ElementState::Pressed {
                        if let Some(sec) = self.secondary_windows.get_mut(&id) {
                            let keys = sec.held_keys();
                            let text = super::window_input::typed_text(
                                key_event.text.as_deref(),
                                keys.types_text(),
                            );
                            let key_ev = keys
                                .key_down(super::window_input::key_code(&key_event.logical_key));
                            iron_engine_core::js::events::set_key_repeat(key_event.repeat);
                            let handled = sec
                                .input(self.diagnostics.as_ref())
                                .key_press(&key_ev, text);
                            iron_engine_core::js::events::set_key_repeat(false);
                            if handled {
                                request_redraw(&sec.window, &self.diagnostics);
                            }
                        }
                    }
                    return;
                }
                WindowEvent::Ime(winit::event::Ime::Commit(text)) => {
                    if let Some(sec) = self.secondary_windows.get_mut(&id) {
                        let event = crate::web_bridge::text_commit(text);
                        if sec.input(self.diagnostics.as_ref()).keyboard(&event)
                            != EventResponse::Ignored
                        {
                            request_redraw(&sec.window, &self.diagnostics);
                        }
                    }
                    return;
                }
                WindowEvent::Ime(winit::event::Ime::Preedit(text, cursor)) => {
                    if let Some(sec) = self.secondary_windows.get_mut(&id) {
                        let event = crate::web_bridge::preedit(text, cursor);
                        if sec.input(self.diagnostics.as_ref()).keyboard(&event)
                            != EventResponse::Ignored
                        {
                            request_redraw(&sec.window, &self.diagnostics);
                        }
                    }
                    return;
                }
                WindowEvent::RedrawRequested => {
                    // As on the main window, the tree sees the event
                    // before the frame is painted.
                    let pending = self
                        .secondary_windows
                        .get(&id)
                        .is_some_and(|sec| sec.tick_pending);
                    if pending && !self.was_animating {
                        let _ = self.step_frame_with_now(crate::HostInstant::now());
                    }
                    let submits = self.telemetry_counters().map(|c| c.submits);
                    self.telemetry_frame_begin();
                    let mut waits = super::telemetry::FrameWaits::default();
                    if let (
                        Some(device),
                        Some(queue),
                        Some(renderer),
                        Some(text_renderer),
                        Some(sec),
                    ) = (
                        &self.device,
                        &self.queue,
                        &mut self.renderer,
                        &mut self.text_renderer,
                        self.secondary_windows.get_mut(&id),
                    ) {
                        sec.render_frame_timed(
                            device,
                            queue,
                            renderer,
                            text_renderer,
                            &self.theme_manager,
                            &mut waits,
                        );
                    }
                    self.telemetry_frame_settle(submits, waits);
                    return;
                }
                _ => return,
            }
        }

        // 2. Handle events of the main native window
        match event {
            WindowEvent::CloseRequested => {
                if self.request_close() == super::MainCloseOutcome::Closing {
                    event_loop.exit();
                }
            }
            WindowEvent::Resized(_) => {
                // Maximize and restore arrive as resizes.
                self.sync_window_chrome();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale_factor = self
                    .scale_override
                    .unwrap_or(super::window_input::system_scale(scale_factor));
                // The same physical point is another logical point now: the next
                // move must be reported even if it repeats the last position.
                self.last_os_cursor = None;
                self.telemetry_window();
                self.telemetry_cause(iron_engine_core::core::telemetry::FrameCause::Resize);
                if let Some(win) = &self.window {
                    request_redraw(win.as_ref(), &self.diagnostics);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let phys = PhysicalPoint::new(position.x as f32, position.y as f32);
                if self.os_cursor_moved(phys) {
                    if let Some(win) = &self.window {
                        request_redraw(win.as_ref(), &self.diagnostics);
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.last_os_cursor = None;
                self.pointer_left();
            }

            WindowEvent::MouseInput { state, button, .. } => {
                // A button of the real mouse takes the pointer back
                // from an automated press.
                self.automation_hold = false;
                if self.apply_pointer_hint() {
                    self.redraw_main();
                }
                let pressed = state == ElementState::Pressed;
                let btn_code = mouse_button_code(button);
                self.report_user_input(super::UserInput::PointerButton {
                    pressed,
                    button: btn_code,
                    x: self.last_cursor_logical.x,
                    y: self.last_cursor_logical.y,
                });
                // A press on a resize edge belongs to the system.
                if pressed && self.title_bar_pointer_pressed(self.last_cursor_logical, btn_code) {
                    return;
                }
                let (res, pending_undock) = self.main_pointer_button(pressed, btn_code);
                if let Some(transfer) = pending_undock {
                    if let Err(error) = self.spawn_native_panel_transfer(event_loop, transfer) {
                        log_warn!("[iron-engine-ui] Undocking did not complete: {error}");
                    }
                }
                // A drag must start while the button is still down.
                self.drain_window_requests(event_loop);
                self.telemetry_pointer_button(pressed, btn_code, res);
                if res != EventResponse::Ignored {
                    self.redraw_main();
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if self.apply_pointer_hint() {
                    self.redraw_main();
                }
                // A trackpad gesture (pixel deltas with phases, macOS)
                // holds an overscroll stretch until the fingers lift.
                let gesture = matches!(delta, winit::event::MouseScrollDelta::PixelDelta(_));
                if gesture && phase == winit::event::TouchPhase::Started {
                    iron_engine_core::js::events::set_scroll_gesture_active(true);
                }
                let (dx, dy) = super::window_input::wheel_delta(delta);
                self.main_wheel(dx, dy);
                if gesture
                    && matches!(
                        phase,
                        winit::event::TouchPhase::Ended | winit::event::TouchPhase::Cancelled
                    )
                    && iron_engine_core::js::events::scroll_gesture_active()
                {
                    self.main_scroll_end();
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.main_held_keys().changed(modifiers.state());
            }
            WindowEvent::Focused(focused) => {
                // An inactive title bar dims its text.
                self.window_chrome_focused(focused);
                if !focused {
                    self.last_os_cursor = None;
                    self.main_focus_lost();
                }
            }
            WindowEvent::Ime(winit::event::Ime::Commit(text)) => {
                self.main_ime_commit(text);
            }
            WindowEvent::Ime(winit::event::Ime::Preedit(text, cursor)) => {
                self.main_ime_preedit(text, cursor);
            }
            WindowEvent::KeyboardInput {
                event: key_event, ..
            } => {
                if key_event.state == ElementState::Pressed {
                    if self.observe_shortcut(&key_event.logical_key) {
                        return;
                    }
                    #[cfg(feature = "inspector")]
                    if self.inspector_shortcut(&key_event.logical_key) {
                        return;
                    }
                    // Optional dark mode shortcut (F2) the application can configure
                    if self.enable_f2_theme_toggle {
                        if let winit::keyboard::Key::Named(winit::keyboard::NamedKey::F2) =
                            key_event.logical_key
                        {
                            let dark = self.theme_manager.toggle_dark_mode();
                            self.telemetry_key(113, false, false, true);
                            self.telemetry_theme();
                            log_info!(
                                "🌓 [MD3 theme] dark mode toggled: {}",
                                if dark { "Dark" } else { "Light" }
                            );
                            self.redraw_main();
                            return;
                        }
                    }

                    // System back (Android Back is `BrowserBack`): the open
                    // modal, then the root (a router's view: modal route,
                    // embedded page, stack). What nothing takes goes to
                    // the platform on Android (the activity finishes or moves
                    // to the background), on to the widgets elsewhere.
                    if is_system_back_key(&key_event.logical_key) {
                        match self.system_back_key() {
                            super::SystemBackKey::Handled => return,
                            super::SystemBackKey::ToPlatform => {
                                self.back_press_to_platform = true;
                                leave_key_to_platform(event_loop);
                                return;
                            }
                            super::SystemBackKey::ToWidgets => {}
                        }
                    }

                    // Atalho global de cancelamento (Escape)
                    if key_event.logical_key
                        == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape)
                    {
                        self.main_escape();
                        return;
                    }

                    // 1. KeyDown (navigation and control keys); 2. typed text,
                    // if applicable (direct characters or via AltGr);
                    // 3. what nobody took goes to on_unhandled_key.
                    // The widgets can tell a held key's repeat.
                    iron_engine_core::js::events::set_key_repeat(key_event.repeat);
                    self.main_key_press(
                        super::window_input::key_code(&key_event.logical_key),
                        key_event.text.as_deref(),
                    );
                    iron_engine_core::js::events::set_key_repeat(false);
                } else if is_system_back_key(&key_event.logical_key) {
                    // Android acts on the release of a Back press it
                    // was given.
                    if std::mem::take(&mut self.back_press_to_platform) {
                        leave_key_to_platform(event_loop);
                    }
                } else if key_event.logical_key
                    == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Alt)
                {
                    self.main_alt_released();
                }
            }

            WindowEvent::RedrawRequested => {
                let host_requested = super::scene::take_host_redraw(id);
                if !host_requested {
                    iron_engine_core::core::dirty::note_wake_owner("redraw:system");
                }
                if self.gpu_completion.is_none() {
                    return;
                }
                // Windows sends WM_PAINT while the window is dragged
                // by its title bar; with nothing changed since the last
                // presented frame, that frame is still on screen.
                let presented_key = super::scene::PresentedKey {
                    size: [self.width, self.height],
                    scale_bits: self.scale_factor.to_bits(),
                    theme_revision: self.theme_manager.revision(),
                };
                if super::scene::system_redraw_is_redundant(
                    host_requested,
                    self.main_presented,
                    presented_key,
                ) {
                    return;
                }
                self.main_presented = None;
                // No blocking `nextDrawable` while the view is
                // out of its window or a failed acquisition's backoff runs;
                // the frame comes back at the gate's deadline.
                if self.pre_acquired.is_none() && self.surface.is_some() {
                    let now = crate::HostInstant::now();
                    if !self.acquire_gate.may_acquire(now) {
                        self.acquire_gate.note_skipped();
                        return;
                    }
                    if super::acquire_gate::main_view_hidden() {
                        self.acquire_gate
                            .note(super::acquire_gate::AcquireOutcome::Hidden, now);
                        return;
                    }
                    if self.acquire_gate.take_shown() {
                        // Back from a full-screen modal without a resume.
                        self.accessibility_screen_changed();
                    }
                }
                let Some(permit) = admit_native_frame(
                    &self.gpu_governor,
                    &self.gpu_memory,
                    id,
                    [self.width, self.height],
                    &self.diagnostics,
                ) else {
                    return;
                };
                // The tree sees the event before the frame is painted.
                self.tick_before_paint(crate::HostInstant::now());
                self.telemetry_frame_begin();
                let Some((config_width, config_height)) =
                    self.config.as_ref().map(|c| (c.width, c.height))
                else {
                    return;
                };
                if self.surface.is_none()
                    || self.device.is_none()
                    || self.queue.is_none()
                    || self.renderer.is_none()
                {
                    return;
                }
                // Layout and paint first (layout is skipped when the
                // retained tree is clean), then the swapchain image.
                if !self.build_main_scene(config_width, config_height) {
                    return;
                }
                self.sync_native_menu();
                // The app submits its own render on the shared queue
                // before the UI records this frame (queue order = ordering).
                self.run_gpu_frame_hook();
                // The diagnostics page may switch partial repaint.
                self.apply_flat_damage_switch();
                let Some(completion) = &self.gpu_completion else {
                    return;
                };
                let mut presented = false;
                let mut frame_report = None;
                if let (Some(surface), Some(device), Some(queue), Some(renderer), Some(config)) = (
                    &self.surface,
                    &self.device,
                    &self.queue,
                    &mut self.renderer,
                    &self.config,
                ) {
                    // Rules version 3: the blocking acquisition (vsync /
                    // frame latency) is not CPU work of the frame.
                    let held = self.pre_acquired.take().filter(|t| {
                        t.texture.width() == config.width && t.texture.height() == config.height
                    });
                    let (acquired, acquire_wait) = match held {
                        Some(t) => (wgpu::CurrentSurfaceTexture::Success(t), Default::default()),
                        None => super::telemetry::timed(|| surface.get_current_texture()),
                    };
                    if let Some(t) = &self.telemetry {
                        t.frame_wait(
                            iron_engine_core::core::telemetry::FrameWait::Acquire,
                            acquire_wait,
                        );
                    }
                    if let Some(d) = &self.diagnostics {
                        d.acquire_waited(host_id(id), acquire_wait);
                    }
                    super::acquire_gate::log_slow_acquire("frame", acquire_wait, &acquired);
                    if let Some(outcome) = super::acquire_gate::outcome_of(&acquired) {
                        self.acquire_gate.note(outcome, crate::HostInstant::now());
                    }
                    let surface_texture = match acquired {
                        wgpu::CurrentSurfaceTexture::Success(t)
                        | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
                        status @ (wgpu::CurrentSurfaceTexture::Outdated
                        | wgpu::CurrentSurfaceTexture::Lost) => {
                            let _ =
                                super::surface_config::configure_surface(device, surface, config);
                            if let Some(damage) = &mut self.flat_damage {
                                damage.invalidate();
                            }
                            if let Some(t) = &self.telemetry {
                                t.surface_reconfigured(
                                    if matches!(status, wgpu::CurrentSurfaceTexture::Lost) {
                                        "lost"
                                    } else {
                                        "outdated"
                                    },
                                );
                            }
                            if let Some(win) = &self.window {
                                request_redraw(win.as_ref(), &self.diagnostics);
                            }
                            return;
                        }
                        _ => return,
                    };
                    // The image of a configure that failed (or of the size
                    // before it) is not drawn: configured again, the frame
                    // starts over.
                    if !super::surface_config::surface_matches(&surface_texture.texture, config) {
                        drop(surface_texture);
                        let configured =
                            super::surface_config::configure_surface(device, surface, config)
                                .is_ok();
                        if let Some(damage) = &mut self.flat_damage {
                            damage.invalidate();
                        }
                        if let Some(t) = &self.telemetry {
                            t.surface_reconfigured("mismatch");
                        }
                        if configured {
                            if let Some(win) = &self.window {
                                request_redraw(win.as_ref(), &self.diagnostics);
                            }
                        }
                        return;
                    }

                    let view = surface_texture
                        .texture
                        .create_view(&wgpu::TextureViewDescriptor::default());
                    let mut encoder =
                        device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("Primitive Command Encoder"),
                        });

                    let bg = self.theme_manager.scheme().surface.to_linear_f32_rgba();
                    let clear_color = wgpu::Color {
                        r: bg[0] as f64,
                        g: bg[1] as f64,
                        b: bg[2] as f64,
                        a: 1.0,
                    };

                    let had_ordered = self.ordered_renderer.is_some();
                    let tiled = self
                        .render_diagnostics
                        .is_some_and(|d| d.tiled_damage.get_untracked());
                    if let Some(r) = &mut self.ordered_renderer {
                        if r.tiled_damage() != tiled {
                            r.set_tiled_damage(tiled);
                        }
                    }
                    let ordered = render_ordered_scene(
                        &mut self.ordered_renderer,
                        config.format,
                        self.diagnostics.is_some(),
                        self.ordered_all_scenes || tiled,
                        self.intermediate_precision,
                        &self.gpu_memory,
                        iron_gpu_wgpu::OrderedFrame {
                            device,
                            queue,
                            encoder: &mut encoder,
                            output: &view,
                            size: [config.width, config.height],
                            scale: self.scale_factor,
                            clear: clear_color,
                            commands: &self.scene_commands,
                        },
                    );
                    // An executor created by this frame gets the switch for the next one.
                    if let Some(r) = &mut self.ordered_renderer {
                        if r.tiled_damage() != tiled {
                            r.set_tiled_damage(tiled);
                        }
                    }
                    if !ordered {
                        // Base primitives, base text, overlay primitives and
                        // overlay text, each in its own pass; with a timestamp
                        // scope around them when the device measures (etapa 13).
                        let flat = iron_gpu_wgpu::FlatFrame {
                            device,
                            queue,
                            encoder: &mut encoder,
                            view: &view,
                            width: config.width,
                            height: config.height,
                            scale_factor: self.scale_factor,
                            clear_color,
                            instances: &self.instances,
                            text: &self.text_commands,
                            overlay_instances: &self.overlay_instances,
                            overlay_text: &self.overlay_text,
                        };
                        // Only the changed region, when partial repaint is on.
                        let stats = match &mut self.flat_damage {
                            Some(damage) => iron_gpu_wgpu::encode_flat_frame_damaged(
                                flat,
                                &surface_texture.texture,
                                damage,
                                renderer,
                                self.text_renderer.as_mut(),
                                self.flat_profiler.as_ref(),
                            ),
                            None => {
                                let mut stats = iron_gpu_wgpu::encode_flat_frame(
                                    flat,
                                    renderer,
                                    self.text_renderer.as_mut(),
                                    self.flat_profiler.as_ref(),
                                );
                                // The report says partial repaint is off.
                                stats.flat_damage = iron_gpu_wgpu::FlatDamageState::Off;
                                stats
                            }
                        };
                        frame_report =
                            Some((iron_engine_core::core::telemetry::RenderPath::Flat, stats));
                    }
                    if ordered {
                        if let Some(renderer) = &mut self.ordered_renderer {
                            let stats = renderer.last_frame_stats();
                            if let Some(d) = &self.diagnostics {
                                d.composition(host_id(id), stats);
                            }
                            frame_report = Some((
                                iron_engine_core::core::telemetry::RenderPath::Ordered,
                                stats,
                            ));
                        }
                    }
                    // Pipelines of an executor created (or rebuilt) for this frame.
                    if let (Some(t), Some(renderer)) = (&self.telemetry, &mut self.ordered_renderer)
                    {
                        let context = if had_ordered { "rebuild" } else { "ordered" };
                        for timing in renderer.take_creation_timings() {
                            t.pipeline_created(
                                timing.name,
                                context,
                                timing.shader_ms,
                                timing.pipeline_ms,
                            );
                        }
                    }
                    self.frame_capture
                        .encode(device, &mut encoder, &surface_texture.texture);
                    let submitted = match completion.submit(permit, queue, encoder) {
                        Ok(_) => true,
                        Err(error) => {
                            log_warn!("[iron-engine-ui] {error}");
                            false
                        }
                    };
                    self.frame_capture.after_submit();
                    if let Some(d) = &self.diagnostics {
                        d.submitted(host_id(id));
                    }
                    let (_, present_wait) =
                        super::telemetry::timed(|| queue.present(surface_texture));
                    self.frame_capture.after_present();
                    if let Some(t) = &self.telemetry {
                        t.frame_wait(
                            iron_engine_core::core::telemetry::FrameWait::Present,
                            present_wait,
                        );
                    }
                    if let Some(d) = &self.diagnostics {
                        d.present_called(host_id(id));
                    }
                    presented = submitted;
                }
                if presented {
                    crate::dev::after_present();
                    iron_engine_core::core::telemetry::motion::mark_present();
                    self.main_presented = Some(presented_key);
                    self.pre_acquire_next();
                }
                match &frame_report {
                    Some((iron_engine_core::core::telemetry::RenderPath::Ordered, stats)) => {
                        self.flat_damage_tally.count_ordered(stats);
                    }
                    Some((_, stats)) => self.flat_damage_tally.count(stats.flat_damage),
                    None => {}
                }
                // A frame that drew nothing keeps the last drawn one shown.
                let published = frame_report.as_ref().filter(|(_, stats)| {
                    crate::render_diagnostics::RenderDiagnostics::publishes(stats)
                });
                if let (Some(d), Some((path, stats))) = (&self.render_diagnostics, published) {
                    let ordered = *path == iron_engine_core::core::telemetry::RenderPath::Ordered;
                    d.frame.set_if_changed(
                        crate::render_diagnostics::RenderDiagnostics::frame_stats(ordered, stats),
                    );
                }
                if let Some(t) = &self.telemetry {
                    if let Some((path, stats)) = frame_report {
                        t.frame_render(path, &stats, stats.gpu_profile_tag);
                        t.frame_gpu_memory(super::telemetry::gpu_memory_sample(
                            &self.gpu_memory,
                            &self.gpu_governor,
                        ));
                    }
                }
                self.telemetry_frame_end();
            }
            _ => (),
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // Every way out (`request_exit`, the close above, the
        // system) passes here; unchanged state is not written twice.
        self.save_state_now();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.exit_requested {
            event_loop.exit();
            return;
        }
        // Suspended, but the system says the app is active
        // again (the `Resumed` never came): resume here. Only read while
        // suspended, on a wake that happened anyway.
        if self.lifecycle.is_suspended() && self.device.is_some() {
            self.resync_lifecycle(super::lifecycle_sync::native_activity());
        }
        self.service_gpu_recovery();
        // The error screen, when the GPU cannot be recovered.
        self.watch_failure_screen(crate::platform::shared().window.as_ref());
        self.service_safe_area();
        self.service_keyboard();
        // Requests posted outside a press (keyboard, screen reader).
        self.drain_window_requests(event_loop);
        // Popups that left the window.
        self.drain_popup_windows(event_loop);
        // Windows the app asked for.
        self.drain_window_open_requests(event_loop);
        // The pipelines of the first frames, saved once per device.
        if !self.pipeline_cache_saved && self.device.is_some() && self.renderer.is_some() {
            self.pipeline_cache_saved = true;
            self.save_pipeline_cache();
        }
        // The files of one drop gesture reach the app together.
        self.flush_file_drop();
        // Completion callbacks are serviced by the device worker (native) or
        // the browser (web), never by a GPU wait here.
        self.drain_gpu_timings();
        if let Some(source) = self.continuous_tab_source {
            let window = self
                .secondary_windows
                .get(&source)
                .map(|window| &window.window)
                .or_else(|| self.window.as_ref().filter(|window| window.id() == source));
            if !window.is_some_and(|window| crate::native_queries::capture_ok(window)) {
                self.cancel_continuous_tab_drag();
            }
        }
        if let Some(drag) = &self.native_drag {
            let eligible = self
                .secondary_windows
                .get(&drag.source)
                .is_some_and(|source| {
                    source.lifecycle.is_active()
                        && crate::native_queries::capture_ok(&source.window)
                });
            if !eligible {
                self.cancel_native_panel_drag();
            } else {
                self.refresh_native_drag();
            }
        }
        let (_dt, animating) = self.step_frame_with_now(crate::HostInstant::now());

        // Refresh rates cached by step_frame_with_now.
        let refresh = self
            .main_refresh
            .flatten()
            .into_iter()
            .chain(
                self.secondary_windows
                    .values()
                    .filter(|w| w.lifecycle.is_active())
                    .filter_map(|w| w.refresh.flatten()),
            )
            .max();
        let std_now = crate::HostInstant::now();
        let animation_deadline = self.animation_deadline(std_now, animating, refresh);
        if animation_deadline.is_none() {
            // No frame scheduled: release once per rest (a repeat finds no
            // new frame and does nothing), even with timers pending.
            self.release_gpu_scratch(false);
        }
        // Recovery speaks the portable clock; winit's `WaitUntil` wants std time.
        let recovery_deadline = if self.lifecycle.is_suspended() {
            None
        } else {
            let core_now = iron_engine_core::time::Instant::now();
            self.gpu_recovery
                .snapshot()
                .deadline
                .map(|d| std_now + d.saturating_duration_since(core_now))
        };
        // UI timers (MainHandle::run_after/interval); none keeps plain Wait.
        let timer_deadline = self.timer_deadline(std_now);
        // The idle hook, when the app set one.
        let idle_deadline = self.poll_idle(std_now, animating);
        // A keyboard that is up is checked now and then.
        let keyboard_deadline = self.keyboard_check_deadline(std_now);
        // A frame skipped by the acquisition gate.
        let acquire_deadline = self.service_acquire_retry(std_now);
        // A frame asked for on the display's clock (an MCP wait).
        let paced_deadline = self.paced_frame_deadline(std_now);
        if let Some(deadline) = animation_deadline
            .into_iter()
            .chain(paced_deadline)
            .chain(recovery_deadline)
            .chain(acquire_deadline)
            .chain(timer_deadline)
            .chain(idle_deadline)
            .chain(keyboard_deadline)
            .min()
        {
            event_loop.set_control_flow(ControlFlow::WaitUntil(winit_deadline(deadline)));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

/// The system Back key: Android's Back arrives as `BrowserBack`.
fn is_system_back_key(key: &winit::keyboard::Key) -> bool {
    matches!(
        key,
        winit::keyboard::Key::Named(
            winit::keyboard::NamedKey::BrowserBack | winit::keyboard::NamedKey::GoBack
        )
    )
}

/// The key event being delivered is reported unhandled to Android,
/// so the activity does its own Back (finish, or move to the background).
#[cfg(target_os = "android")]
fn leave_key_to_platform(event_loop: &ActiveEventLoop) {
    use winit::platform::android::ActiveEventLoopExtAndroid;
    event_loop.leave_key_to_system();
}

/// Elsewhere the platform has no Back of its own to fall back to.
#[cfg(not(target_os = "android"))]
fn leave_key_to_platform(_event_loop: &ActiveEventLoop) {}

impl WinitApp {
    /// What the close button of secondary window `id` does (also
    /// [`close_secondary_window`](Self::close_secondary_window)): a panel
    /// window asks its workspace, which may keep it; any other closes.
    /// `true` when the window closed.
    pub(super) fn close_secondary(&mut self, id: WindowId) -> bool {
        let Some(mut secondary) = self.secondary_windows.remove(&id) else {
            return false;
        };
        secondary
            .interaction_manager
            .deactivate(&mut secondary.root_widget, &secondary.box_map);
        if let Some(origin) = secondary.origin.clone() {
            let widget = secondary.take_panel_widget();
            let result = origin.request_close(
                self.native_owner_root_mut(origin.workspace),
                secondary.title.clone(),
                widget,
            );
            if let Err(widget) = result {
                secondary.restore_panel_widget(widget);
                request_redraw(&secondary.window, &self.diagnostics);
                self.secondary_windows.insert(id, secondary);
                return false;
            }
        } else if secondary.panel_id.is_some() {
            self.secondary_windows.insert(id, secondary);
            return false;
        }
        if let Some(window) = &self.window {
            request_redraw(window.as_ref(), &self.diagnostics);
        }
        true
    }
}
