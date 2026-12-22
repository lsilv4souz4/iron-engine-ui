//! Secondary native windows: creation, own frame, re-docking and content recovery.

use super::window_material::WindowBackdrop;
use super::*;
/// Error from spawning a window: the widget that was not mounted and the underlying error.
pub type SpawnWindowError = (Box<dyn Widget>, Box<dyn std::error::Error>);

impl std::fmt::Display for NativeSpawnFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for NativeSpawnFailure {}

impl std::fmt::Debug for SecondaryNativeWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecondaryNativeWindow")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("panel_id", &self.panel_id)
            .finish()
    }
}

impl SecondaryNativeWindow {
    pub(super) fn take_panel_widget(&mut self) -> Box<dyn Widget> {
        iron_components::docking::find_docking_host_mut(self.root_widget.as_mut())
            .and_then(|host| host.take_native_panel_content())
            .unwrap_or_else(|| {
                std::mem::replace(
                    &mut self.root_widget,
                    Box::new(iron_engine_core::core::widget::FlexContainer::col()),
                )
            })
    }
    pub(super) fn restore_panel_widget(&mut self, widget: Box<dyn Widget>) {
        let restored =
            match iron_components::docking::find_docking_host_mut(self.root_widget.as_mut()) {
                Some(host) => host.replace_native_panel_content(widget),
                None => Err(widget),
            };
        if let Err(widget) = restored {
            self.root_widget = widget;
        }
        self.wake_bound = false;
    }
    pub(super) fn install_docking_handle(&mut self) {
        let widget = self.take_panel_widget();
        let frame = iron_components::docking::NativePanelFrame::new(&self.title, widget);
        self.docking_handle = Some(frame.handle_id());
        self.root_widget = Box::new(frame);
        self.wake_bound = false;
        request_redraw(&self.window, &self.diagnostics);
    }
    /// Returns true if the platform's primary action modifier is pressed.
    pub fn is_action_modifier_pressed(&self) -> bool {
        self.event_modifiers().ctrl
    }

    /// Modifiers held in this window, by the shared rule of [`super::input::event_modifiers`].
    pub(super) fn event_modifiers(&self) -> iron_engine_core::js::events::EventModifiers {
        super::input::platform_event_modifiers(
            self.ctrl_pressed,
            self.shift_pressed,
            self.alt_pressed,
            self.super_pressed,
        )
    }
    /// Draws and presents a complete frame of the window; the time it was
    /// blocked in the swapchain.
    pub(super) fn render_frame(
        &mut self,
        gpu: &mut RenderDevice,
        theme_manager: &ThemeManager,
    ) -> super::telemetry::FrameWaits {
        let none = super::telemetry::FrameWaits::default();
        let Some(size) = self.surface.size().filter(|_| self.surface.is_open()) else {
            return none;
        };
        if !self.lifecycle.is_active() {
            return none;
        }
        // After a failed acquisition, no new attempt before the
        // backoff; the skipped frame is redrawn at the gate's deadline.
        if !self.acquire_gate.may_acquire(crate::HostInstant::now()) {
            self.acquire_gate.note_skipped();
            return none;
        }
        let Some(permit) = self.admit() else {
            return none;
        };
        self.drawn_size = size;
        // Laid out before the image is taken, as the main window is.
        if !self.build_scene(size, theme_manager) {
            return none;
        }
        let (frame, scene, gate) = self.frame(gpu, theme_manager);
        let report = frame.present(permit, gate, "secondary frame", &scene);
        if report.redraw {
            request_redraw(&self.window, &self.diagnostics);
        }
        report.waits
    }

    /// The frame for a capture that waits while the window draws
    /// none (minimized or hidden), drawn into a texture of the window's
    /// size instead of its swapchain image: the capture gets what the
    /// window would show. Nothing runs without a capture waiting.
    pub(super) fn render_offscreen(
        &mut self,
        gpu: &mut RenderDevice,
        theme_manager: &ThemeManager,
    ) {
        let size = self.drawn_size;
        if !self.capture.waiting() || size.contains(&0) {
            return;
        }
        let Some(permit) = self.admit() else {
            return;
        };
        // Laid out at that size; the next frame on the surface lays it out
        // at its own again.
        if self.build_scene(size, theme_manager) {
            let (frame, scene, _) = self.frame(gpu, theme_manager);
            frame.draw_offscreen(permit, size, &scene);
        }
    }

    fn admit(&self) -> Option<iron_gpu_wgpu::GpuFramePermit> {
        admit_native_frame(
            &self.gpu_governor,
            &self.gpu_memory,
            self.id,
            [self.width, self.height],
            &self.diagnostics,
        )
    }

    /// The window's parts as one frame needs them.
    fn frame<'a>(
        &'a mut self,
        gpu: &'a mut RenderDevice,
        theme_manager: &ThemeManager,
    ) -> (
        WindowFrame<'a>,
        FrameScene<'a>,
        &'a mut super::acquire_gate::AcquireGate,
    ) {
        let background = self
            .backdrop
            .color(&self.window, &self.surface, theme_manager);
        (
            WindowFrame {
                gpu,
                surface: &mut self.surface,
                capture: &mut self.capture,
                memory: &self.gpu_memory,
                diagnostics: &self.diagnostics,
                window: self.id,
                timed: false,
            },
            FrameScene {
                scale: self.scale_factor,
                background,
                commands: &self.scene_commands,
                instances: &self.instances_buf,
                text: &self.text_commands_buf,
                overlay_instances: &self.overlay_instances_buf,
                overlay_text: &self.overlay_text_buf,
                all_scenes: self.ordered_all_scenes,
                tiled: false,
                precision: self.intermediate_precision,
                profile_flat: false,
            },
            &mut self.acquire_gate,
        )
    }

    /// Lays the window out at `size` (pixels) and paints its tree into the
    /// frame's buffers. `false` when the layout was rejected.
    fn build_scene(&mut self, [width, height]: [u32; 2], theme_manager: &ThemeManager) -> bool {
        let logical_width = width as f32 / self.scale_factor;
        let logical_height = height as f32 / self.scale_factor;
        let ctx =
            CssContext::new(logical_width, logical_height).with_scale_factor(self.scale_factor);

        #[cfg(native_adapter)]
        let skipped_before = self.paint_cache.stats().frames_skipped;
        // The frame path the main window takes; the buffers are handed
        // back as the last frame left them, so a frame with no change is
        // presented as it was and retained widgets are copied from it.
        let _ = super::window_frame::traverse_window(
            super::window_frame::WindowTree {
                root: &mut self.root_widget,
                engine: &mut self.layout_engine,
                ctx: &ctx,
                theme: theme_manager,
                width: logical_width,
                height: logical_height,
            },
            super::window_frame::WindowBuffers {
                ordered_all_scenes: self.ordered_all_scenes,
                scene: &mut self.scene_commands,
                overlays: &mut self.scene_overlays,
                split: self.scene_split,
                instances: &mut self.instances_buf,
                text: &mut self.text_commands_buf,
                overlay_instances: &mut self.overlay_instances_buf,
                overlay_text: &mut self.overlay_text_buf,
                hit_boxes: &mut self.hit_boxes,
                box_map: &mut self.box_map,
                paint_cache: &mut self.paint_cache,
            },
        );
        let layout_reused = self.layout_engine.stabilization.solves == 0;
        if let Some(d) = &self.diagnostics {
            d.layout_pass(
                self.layout_engine.stabilization.solves,
                text_bytes(&self.text_commands_buf) + text_bytes(&self.overlay_text_buf),
            );
            d.layout_stats(self.layout_engine.take_stats_delta());
            d.scene_build();
            let paint = self.paint_cache.stats();
            d.paint_stats(paint.since(self.paint_reported));
            self.paint_reported = paint;
        }

        if !self.layout_engine.stabilization.converged {
            log_warn!(
                "[iron-engine-ui] Layout rejected: {:?}",
                self.layout_engine.stabilization
            );
            self.interaction_manager.reconcile_layout(&self.box_map);
            return false;
        }
        // Also when a scroll moved boxes without a layout.
        if !layout_reused || self.paint_cache.boxes_moved() {
            self.root_widget.update_layout_boxes(&self.box_map);
        }
        self.interaction_manager.reconcile_keyboard_focus(
            &mut self.root_widget,
            &self.hit_boxes,
            &self.box_map,
        );
        self.interaction_manager.reconcile_layout(&self.box_map);
        // A drag past the window, not past the root's box, is outside it.
        self.interaction_manager.set_window_bounds(LayoutRect::new(
            0.0,
            0.0,
            logical_width,
            logical_height,
        ));
        sync_ime(
            Some(&self.window),
            self.root_widget.as_ref(),
            self.interaction_manager.focused_widget,
            &self.box_map,
            &self.hit_boxes,
            &mut self.ime_area,
            None,
        );
        if !layout_reused {
            let signature = tree_signature(&self.box_map);
            if signature != self.tree_signature {
                self.tree_signature = signature;
                self.wake_bound = false;
            }
        }
        #[cfg(native_adapter)]
        let listening = self
            .native_accessibility
            .as_ref()
            .is_some_and(|adapter| adapter.is_active());
        // The main window's rule.
        #[cfg(native_adapter)]
        let unchanged = self
            .semantics
            .unchanged(super::semantics_reuse::SemanticsFrame {
                listening,
                frame_skipped: self.paint_cache.stats().frames_skipped != skipped_before,
                other_change: self
                    .native_accessibility
                    .as_ref()
                    .is_some_and(|adapter| adapter.needs_full()),
                focus: self.interaction_manager.focused_widget,
            });
        #[cfg(native_adapter)]
        if let Some(adapter) = self
            .native_accessibility
            .as_mut()
            .filter(|adapter| adapter.is_active() && !unchanged)
        {
            if let Some(d) = &self.diagnostics {
                d.accessibility_rebuilt();
            }
            let mut tree =
                <iron_engine_core::core::accessibility::AccessibilityTree as iron_engine_core::core::accessibility::AccessibilityTreeBuild>::build_from_tree_with_hits(
                    self.root_widget.as_ref(),
                    &self.box_map,
                    &self.hit_boxes,
                );
            if let Some(scope) = self.root_widget.keyboard_focus_scope() {
                iron_engine_core::core::accessibility::AccessibilityTreeBuild::restrict_to_scope(
                    &mut tree, &scope,
                );
            }
            tree.apply_runtime_focus(self.interaction_manager.focused_widget);
            adapter.publish(&tree, self.scale_factor as f64);
        }
        let decoration_start = self.overlay_instances_buf.len();
        self.interaction_manager.paint_focus_indicator(
            self.root_widget.as_ref(),
            &self.hit_boxes,
            &self.box_map,
            theme_manager,
            &mut self.overlay_instances_buf,
        );
        // The preview of a drag in progress, over everything else.
        let drag_text_start = self.overlay_text_buf.len();
        if iron_engine_core::core::drag_drop::drag_active() {
            InteractionManager::paint_drag_preview(
                self.root_widget.as_ref(),
                &self.box_map,
                theme_manager,
                LayoutRect::new(0.0, 0.0, logical_width, logical_height),
                &mut self.overlay_instances_buf,
                &mut self.overlay_text_buf,
            );
        }
        if let Some(d) = &self.diagnostics {
            d.scene_built(host_id(self.id));
        }

        self.scene_split = super::window_frame::compose_scene(
            &mut self.scene_commands,
            Vec::new(),
            &mut self.scene_overlays,
        );
        self.interaction_manager.paint_transformed_focus_indicator(
            self.root_widget.as_ref(),
            &self.hit_boxes,
            theme_manager,
            &mut self.scene_commands,
        );
        iron_gpu_wgpu::scene::append_paint(
            &mut self.scene_commands,
            self.overlay_instances_buf
                .get(decoration_start..)
                .unwrap_or(&[]),
            self.overlay_text_buf.get(drag_text_start..).unwrap_or(&[]),
        );
        true
    }
}

impl WinitApp {
    /// Spawn failures that could not roll back remain owned by the host.
    pub fn recoverable_native_panels(&self) -> &[iron_components::docking::NativePanelTransfer] {
        &self.recoverable_native_panels
    }

    /// Explicit docking command for a secondary native panel. Applications choose
    /// the target instance; native payload/resources remain intact on rejection.
    pub fn dock_secondary_into_workspace(
        &mut self,
        id: WindowId,
        target: WidgetId,
        group: Option<iron_engine_core::docking::NodeIndex>,
        zone: iron_engine_core::docking::DockZone,
    ) -> Result<(), PanelDockingError> {
        if self
            .native_drag
            .as_ref()
            .is_some_and(|drag| drag.source == id)
        {
            self.cancel_native_panel_drag();
        }
        let Some(mut secondary) = self.secondary_windows.remove(&id) else {
            return Err(PanelDockingError::SecondaryWindowMissing { window: id });
        };
        let Some(origin) = secondary.origin.clone() else {
            self.secondary_windows.insert(id, secondary);
            return Err(PanelDockingError::NoDockingOrigin { window: id });
        };
        secondary
            .interaction_manager
            .deactivate(&mut secondary.root_widget, &secondary.box_map);
        let widget = secondary.take_panel_widget();
        let mut pending = Some(iron_components::docking::NativePanelTransfer {
            origin,
            title: secondary.title.clone(),
            position: secondary.last_cursor_logical,
            widget,
        });
        if let Some(root) = &mut self.root_widget {
            if let Some(transfer) = pending.take() {
                pending = transfer
                    .dock_at(root.as_mut(), target, group, zone)
                    .err()
                    .map(|transfer| *transfer);
            }
        }
        for destination in self.secondary_windows.values_mut() {
            if let Some(transfer) = pending.take() {
                pending = transfer
                    .dock_at(destination.root_widget.as_mut(), target, group, zone)
                    .err()
                    .map(|transfer| *transfer);
            }
        }
        if let Some(transfer) = pending {
            secondary.restore_panel_widget(transfer.widget);
            self.secondary_windows.insert(id, secondary);
            return Err(PanelDockingError::DestinationRejected { window: id });
        }
        if let Some(origin) = secondary.origin {
            if let Some(root) = &mut self.root_widget {
                origin.release_reservation(root.as_mut());
            }
            for destination in self.secondary_windows.values_mut() {
                origin.release_reservation(destination.root_widget.as_mut());
            }
        }
        self.redraw_invalidated = true;
        if let Some(win) = &self.window {
            request_redraw(win, &self.diagnostics);
        }
        for destination in self.secondary_windows.values() {
            request_redraw(&destination.window, &self.diagnostics);
        }
        Ok(())
    }

    /// Windows that can be recovered after an unexpected destruction.
    pub fn recoverable_native_windows(&self) -> &[NativeWindowRecovery] {
        &self.recoverable_native_windows
    }

    /// Keeps a window's content for later recovery.
    pub fn retain_native_window_for_recovery(&mut self, window: NativeWindowRecovery) {
        self.recoverable_native_windows.push(window);
    }

    /// Takes a recoverable window by index, if present.
    pub fn take_recoverable_native_window(&mut self, index: usize) -> Option<NativeWindowRecovery> {
        if index < self.recoverable_native_windows.len() {
            Some(self.recoverable_native_windows.remove(index))
        } else {
            None
        }
    }

    /// Evaluate vetoes before native shutdown; no content is destroyed by this check.
    pub fn approve_native_shutdown(&self) -> bool {
        self.recoverable_native_windows.is_empty()
            && self
                .secondary_windows
                .values()
                .all(|window| match &window.origin {
                    Some(origin) => origin.can_close_detached(),
                    None => window.panel_id.is_none(),
                })
            && self
                .recoverable_native_panels
                .iter()
                .all(|transfer| transfer.origin.can_close_detached())
    }

    /// Keeps a panel's content for later recovery.
    pub fn retain_native_panel_for_recovery(
        &mut self,
        transfer: iron_components::docking::NativePanelTransfer,
    ) {
        self.recoverable_native_panels.push(transfer);
    }

    /// Takes a recoverable panel by index, if present.
    pub fn take_recoverable_native_panel(
        &mut self,
        index: usize,
    ) -> Option<iron_components::docking::NativePanelTransfer> {
        if index < self.recoverable_native_panels.len() {
            Some(self.recoverable_native_panels.remove(index))
        } else {
            None
        }
    }

    /// Retries remounting retained panels; returns how many were restored.
    pub fn retry_native_panel_recovery(&mut self) -> usize {
        let pending = std::mem::take(&mut self.recoverable_native_panels);
        let mut returned = 0;
        for mut transfer in pending {
            let result = transfer.origin.try_redock(
                self.native_owner_root_mut(transfer.origin.workspace),
                transfer.title.clone(),
                transfer.widget,
            );
            match result {
                Ok(()) => returned += 1,
                Err(widget) => {
                    transfer.widget = widget;
                    self.recoverable_native_panels.push(transfer);
                }
            }
        }
        returned
    }

    /// Opens the windows asked for through
    /// `MainContext::open_window` and tells each request which window it got.
    pub(super) fn drain_window_open_requests(&mut self, event_loop: &ActiveEventLoop) {
        // The GPU given back while hidden is on its way: the requests wait
        // for it, unless it will not come.
        if self.gpu_resting
            && self.gpu_recovery.snapshot().status != crate::GpuRecoveryStatus::Exhausted
        {
            if !self.window_open_requests.is_empty() {
                self.start_gpu_initialization();
            }
            return;
        }
        for request in std::mem::take(&mut self.window_open_requests) {
            let (title, (width, height), root, on_open) = request.into_parts();
            let opened = self.try_spawn_secondary_window_with_panel(
                event_loop, &title, width, height, root, None,
            );
            let id = match opened {
                Ok(id) => Some(host_id(id)),
                Err((_root, error)) => {
                    eprintln!("[iron] could not open the window {title:?}: {error}");
                    None
                }
            };
            if let Some(on_open) = on_open {
                on_open(id);
            }
        }
    }

    /// Dynamically creates a new GPU-accelerated native window (Multi-Window Undocking).
    pub fn spawn_secondary_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        title: &str,
        width: u32,
        height: u32,
        root_widget: Box<dyn Widget>,
    ) -> Result<WindowId, Box<dyn std::error::Error>> {
        self.spawn_secondary_window_with_panel(event_loop, title, width, height, root_widget, None)
    }

    /// Dynamically creates a new GPU-accelerated native window, optionally bound to a `PanelId`.
    pub fn spawn_secondary_window_with_panel(
        &mut self,
        event_loop: &ActiveEventLoop,
        title: &str,
        width: u32,
        height: u32,
        root_widget: Box<dyn Widget>,
        panel_id: Option<iron_engine_core::docking::PanelId>,
    ) -> Result<WindowId, Box<dyn std::error::Error>> {
        self.try_spawn_secondary_window_with_panel(
            event_loop,
            title,
            width,
            height,
            root_widget,
            panel_id,
        )
        .map_err(|(widget, error)| {
            Box::new(NativeSpawnFailure {
                widget: Some(widget),
                error,
            }) as Box<dyn std::error::Error>
        })
    }

    /// Transactional version of secondary native window creation that returns the `Box<dyn Widget>` intact on failure.
    pub fn try_spawn_secondary_window_with_panel(
        &mut self,
        event_loop: &ActiveEventLoop,
        title: &str,
        width: u32,
        height: u32,
        root_widget: Box<dyn Widget>,
        panel_id: Option<iron_engine_core::docking::PanelId>,
    ) -> Result<WindowId, SpawnWindowError> {
        let attributes = Window::default_attributes()
            .with_title(title)
            .with_window_icon(self.window_icon.clone())
            .with_inner_size(winit::dpi::LogicalSize::new(width, height))
            .with_resizable(true)
            .with_visible(false);
        let attributes = WindowBackdrop::attributes(self.window_material, attributes);
        self.try_spawn_secondary_window_with_attributes(
            event_loop,
            title,
            attributes,
            root_widget,
            panel_id,
        )
    }

    /// Like [`Self::try_spawn_secondary_window_with_panel`] with the
    /// window attributes given (popup windows: undecorated, on top, inactive).
    pub(super) fn try_spawn_secondary_window_with_attributes(
        &mut self,
        event_loop: &ActiveEventLoop,
        title: &str,
        attributes: winit::window::WindowAttributes,
        root_widget: Box<dyn Widget>,
        panel_id: Option<iron_engine_core::docking::PanelId>,
    ) -> Result<WindowId, SpawnWindowError> {
        if self.lifecycle.is_suspended() {
            return Err((root_widget, "Host suspended".into()));
        }
        let Some(gpu) = &self.gpu else {
            return Err((root_widget, "the GPU is not ready yet".into()));
        };

        // Popups draw their own surface and are not created for a material.
        let material = if attributes.transparent {
            self.window_material
        } else {
            Default::default()
        };
        let win = match event_loop.create_window(attributes) {
            Ok(w) => w,
            Err(e) => return Err((root_widget, e.into())),
        };
        win.set_ime_allowed(false);
        let backdrop = WindowBackdrop::attach(material, &win, self.theme_manager.is_dark());
        let win_id = win.id();
        let scale_factor = super::window_input::system_scale(win.scale_factor());
        let win = Arc::new(win);
        #[cfg(native_adapter)]
        let native_accessibility = Some(crate::native_accessibility::NativeAccessibility::new(
            &win,
            self.main_handle.clone(),
        ));
        if !super::headless::is_headless() {
            win.set_visible(true);
        }

        let phys_size = super::gpu::surface_size(&win);
        let phys_width = phys_size.width.max(1);
        let phys_height = phys_size.height.max(1);

        let mut surface = WindowSurface::new(self.surface.partial_repaint());
        let request = SurfaceRequest {
            size: [phys_width, phys_height],
            extended_range: self.extended_dynamic_range,
            see_through: backdrop.is_see_through(),
            copy_frames: self.frame_capture.enabled,
            frames_in_flight: self.gpu_governor.policy().max_frames_in_flight,
            configure: true,
        };
        if let Err(e) = surface.open(gpu, win.clone(), &request) {
            return Err((root_widget, e));
        }
        // Frames a test driver can copy, as the main window's.
        let mut capture = super::frame_capture::FrameCapture::default();
        capture.enabled = surface.copies_frames();
        request_redraw(win.as_ref(), &self.diagnostics);

        self.secondary_windows.insert(
            win_id,
            SecondaryNativeWindow {
                ime_area: None,
                docking_handle: None,
                #[cfg(native_adapter)]
                native_accessibility,
                lifecycle: crate::lifecycle::NativeWindowLifecycle::new(
                    phys_size.width,
                    phys_size.height,
                ),
                origin: None,
                diagnostics: self.diagnostics.clone(),
                id: win_id,
                window: win,
                surface,
                backdrop,
                width: phys_width,
                height: phys_height,
                scale_factor,
                root_widget,
                title: title.to_string(),
                interaction_manager: self.window_interaction_manager(),
                layout_engine: LayoutEngine::new(),
                last_cursor_logical: LogicalPoint::new(0.0, 0.0),
                hit_boxes: Vec::with_capacity(128),
                box_map: LayoutBoxes::with_capacity_and_hasher(128, Default::default()),
                panel_id,
                instances_buf: Vec::with_capacity(256),
                text_commands_buf: Vec::with_capacity(128),
                overlay_instances_buf: Vec::with_capacity(64),
                overlay_text_buf: Vec::with_capacity(64),
                gpu_memory: self.gpu_memory.clone(),
                gpu_governor: self.gpu_governor.clone(),
                touch_router: Default::default(),
                scene_commands: Vec::new(),
                scene_overlays: Vec::new(),
                capture,
                drawn_size: [phys_width, phys_height],
                ctrl_pressed: false,
                shift_pressed: false,
                alt_pressed: false,
                super_pressed: false,
                wake: None,
                wake_bound: false,
                tree_signature: 0,
                refresh: None,
                pending_dt: 0.0,
                tick_pending: true,
                active_streak: 0,
                paint_cache: iron_engine_core::core::paint_cache::PaintCache::new(),
                paint_reported: Default::default(),
                applied_cursor: None,
                #[cfg(native_adapter)]
                semantics: Default::default(),
                acquire_gate: Default::default(),
                ordered_all_scenes: self.ordered_all_scenes,
                scene_split: Default::default(),
                intermediate_precision: self.intermediate_precision,
                hidden_since: None,
            },
        );
        self.bind_wakeups();

        log_info!(
            "🪟 [Multi-Window] New native window '{}' created successfully (ID: {:?})!",
            title,
            win_id
        );
        Ok(win_id)
    }
}
