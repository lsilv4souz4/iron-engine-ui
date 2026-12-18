//! Secondary native windows: creation, own frame, re-docking and content recovery.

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
    /// Renders a complete frame on the WGPU surface of the secondary window in a unified way.
    pub fn render_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &mut PrimitiveRenderer,
        text_renderer: &mut TextRenderer,
        theme_manager: &ThemeManager,
    ) {
        let mut waits = super::telemetry::FrameWaits::default();
        self.render_frame_timed(
            device,
            queue,
            renderer,
            text_renderer,
            theme_manager,
            &mut waits,
        );
    }

    /// [`render_frame`](Self::render_frame) that also reports the time spent
    /// blocked acquiring the swapchain image and presenting (telemetry).
    pub(super) fn render_frame_timed(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &mut PrimitiveRenderer,
        text_renderer: &mut TextRenderer,
        theme_manager: &ThemeManager,
        waits: &mut super::telemetry::FrameWaits,
    ) {
        if !self.lifecycle.is_active() {
            return;
        }
        let Some(surface) = &self.surface else {
            return;
        };
        if self.gpu_completion.is_none() {
            return;
        }
        let Some(permit) = admit_native_frame(
            &self.gpu_governor,
            &self.gpu_memory,
            self.id,
            [self.width, self.height],
            &self.diagnostics,
        ) else {
            return;
        };
        // After a failed acquisition, no new attempt before the
        // backoff; the skipped frame is redrawn at the gate's deadline.
        let now = crate::HostInstant::now();
        if !self.acquire_gate.may_acquire(now) {
            self.acquire_gate.note_skipped();
            return;
        }
        let (acquired, acquire_wait) = super::telemetry::timed(|| surface.get_current_texture());
        waits.acquire = acquire_wait;
        super::acquire_gate::log_slow_acquire("secondary frame", acquire_wait, &acquired);
        if let Some(outcome) = super::acquire_gate::outcome_of(&acquired) {
            self.acquire_gate.note(outcome, crate::HostInstant::now());
        }
        let surface_texture = match acquired {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                let _ = super::surface_config::configure_surface(device, surface, &self.config);
                if let Some(damage) = &mut self.flat_damage {
                    damage.invalidate();
                }
                request_redraw(&self.window, &self.diagnostics);
                return;
            }
            _ => return,
        };
        // The image of a configure that failed is not drawn (as in the
        // main window): configured again, the frame starts over.
        if !super::surface_config::surface_matches(&surface_texture.texture, &self.config) {
            drop(surface_texture);
            let configured =
                super::surface_config::configure_surface(device, surface, &self.config).is_ok();
            if let Some(damage) = &mut self.flat_damage {
                damage.invalidate();
            }
            if configured {
                request_redraw(&self.window, &self.diagnostics);
            }
            return;
        }

        let Some(mut encoder) = self.encode_frame(
            device,
            queue,
            renderer,
            text_renderer,
            theme_manager,
            &surface_texture.texture,
            true,
        ) else {
            return;
        };
        // The frame as drawn, before it is presented.
        self.capture
            .encode(device, &mut encoder, &surface_texture.texture);
        if let Some(completion) = &self.gpu_completion {
            if let Err(error) = completion.submit(permit, queue, encoder) {
                log_warn!("[iron-engine-ui] {error}");
            }
        }
        self.capture.after_submit();
        if let Some(d) = &self.diagnostics {
            d.submitted(host_id(self.id));
        }
        let (_, present_wait) = super::telemetry::timed(|| queue.present(surface_texture));
        waits.present = present_wait;
        if let Some(d) = &self.diagnostics {
            d.present_called(host_id(self.id));
        }
    }

    /// The frame for a capture that waits while the window draws
    /// none (minimized or hidden), drawn into a texture of the window's
    /// size instead of its swapchain image: the capture gets what the
    /// window would show. Nothing runs without a capture waiting.
    pub(super) fn render_offscreen(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &mut PrimitiveRenderer,
        text_renderer: &mut TextRenderer,
        theme_manager: &ThemeManager,
    ) {
        if !self.capture.waiting() || self.gpu_completion.is_none() {
            return;
        }
        let Some(permit) = admit_native_frame(
            &self.gpu_governor,
            &self.gpu_memory,
            self.id,
            [self.width, self.height],
            &self.diagnostics,
        ) else {
            return;
        };
        let [width, height] = self.drawn_size;
        if width == 0 || height == 0 {
            return;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Secondary Window Offscreen Frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        // Laid out at that size; the next frame on the surface lays it out
        // at its own again.
        let current = (self.width, self.height);
        (self.width, self.height) = (width, height);
        let encoder = self.encode_frame(
            device,
            queue,
            renderer,
            text_renderer,
            theme_manager,
            &texture,
            false,
        );
        (self.width, self.height) = current;
        let Some(mut encoder) = encoder else {
            return;
        };
        self.capture.encode(device, &mut encoder, &texture);
        if let Some(completion) = &self.gpu_completion {
            if let Err(error) = completion.submit(permit, queue, encoder) {
                log_warn!("[iron-engine-ui] {error}");
            }
        }
        self.capture.after_submit();
        // The swapchain image no longer holds the last frame painted.
        if let Some(damage) = &mut self.flat_damage {
            damage.invalidate();
        }
        if let Some(d) = &self.diagnostics {
            d.submitted(host_id(self.id));
        }
    }

    /// Lays the window out and records its frame into `target`:
    /// its swapchain image (`on_surface`) or an offscreen texture, which the
    /// flat path paints whole. `None` when the layout was rejected.
    #[allow(clippy::too_many_arguments)]
    fn encode_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &mut PrimitiveRenderer,
        text_renderer: &mut TextRenderer,
        theme_manager: &ThemeManager,
        target: &wgpu::Texture,
        on_surface: bool,
    ) -> Option<wgpu::CommandEncoder> {
        if on_surface {
            self.drawn_size = [self.width, self.height];
        }
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Secondary Window Command Encoder"),
        });

        let logical_width = self.width as f32 / self.scale_factor;
        let logical_height = self.height as f32 / self.scale_factor;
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
            return None;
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

        let bg = theme_manager.scheme().surface.to_linear_f32_rgba();
        let clear_color = wgpu::Color {
            r: bg[0] as f64,
            g: bg[1] as f64,
            b: bg[2] as f64,
            a: 1.0,
        };

        self.scene_split =
            super::window_frame::compose_scene(&mut self.scene_commands, &mut self.scene_overlays);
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
        let ordered = render_ordered_scene(
            &mut self.ordered_renderer,
            self.config.format,
            self.diagnostics.is_some(),
            self.ordered_all_scenes,
            self.intermediate_precision,
            &self.gpu_memory,
            iron_gpu_wgpu::OrderedFrame {
                device,
                queue,
                encoder: &mut encoder,
                output: &view,
                size: [self.width, self.height],
                scale: self.scale_factor,
                clear: clear_color,
                commands: &self.scene_commands,
            },
        );
        if !ordered {
            // Base primitives, base text, overlay primitives and overlay text;
            // Only the changed region when partial repaint is on.
            let flat = iron_gpu_wgpu::FlatFrame {
                device,
                queue,
                encoder: &mut encoder,
                view: &view,
                width: self.width,
                height: self.height,
                scale_factor: self.scale_factor,
                clear_color,
                instances: &self.instances_buf,
                text: &self.text_commands_buf,
                overlay_instances: &self.overlay_instances_buf,
                overlay_text: &self.overlay_text_buf,
            };
            // An offscreen frame paints everything.
            let stats = match self.flat_damage.as_mut().filter(|_| on_surface) {
                Some(damage) => iron_gpu_wgpu::encode_flat_frame_damaged(
                    flat,
                    target,
                    damage,
                    renderer,
                    Some(text_renderer),
                    None,
                ),
                None => {
                    let mut stats =
                        iron_gpu_wgpu::encode_flat_frame(flat, renderer, Some(text_renderer), None);
                    stats.flat_damage = iron_gpu_wgpu::FlatDamageState::Off;
                    stats
                }
            };
            if let Some(d) = &self.diagnostics {
                d.composition(host_id(self.id), stats);
            }
        }
        if ordered {
            if let (Some(d), Some(renderer)) = (&self.diagnostics, &self.ordered_renderer) {
                d.composition(host_id(self.id), renderer.last_frame_stats());
            }
        }
        Some(encoder)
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
        let (instance, adapter, device) = match (&self.instance, &self.adapter, &self.device) {
            (Some(i), Some(a), Some(d)) => (i, a, d),
            _ => return Err((root_widget, "WGPU not initialized yet".into())),
        };

        let win = match event_loop.create_window(attributes) {
            Ok(w) => w,
            Err(e) => return Err((root_widget, e.into())),
        };
        win.set_ime_allowed(false);
        let win_id = win.id();
        let scale_factor = super::window_input::system_scale(win.scale_factor());
        let win = Arc::new(win);
        #[cfg(native_adapter)]
        let native_accessibility = Some(crate::native_accessibility::NativeAccessibility::new(
            &win,
            self.main_handle.clone(),
        ));
        win.set_visible(true);

        let surface = match instance.create_surface(win.clone()) {
            Ok(s) => s,
            Err(e) => return Err((root_widget, e.into())),
        };
        let cap = surface.get_capabilities(adapter);
        let format = cap
            .formats
            .first()
            .copied()
            .unwrap_or(wgpu::TextureFormat::Bgra8UnormSrgb);

        let phys_size = super::gpu::surface_size(&win);
        let phys_width = phys_size.width.max(1);
        let phys_height = phys_size.height.max(1);

        // The window takes copies when partial repaint is on.
        let copies = self.flat_damage.is_some() && super::scene::takes_copies(&cap);
        let mut usage = if copies {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        };
        // Frames a test driver can copy, as the main window's.
        let mut capture = super::frame_capture::FrameCapture::default();
        if self.frame_capture.enabled && cap.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            usage |= wgpu::TextureUsages::COPY_SRC;
            capture.enabled = true;
        }
        let config = wgpu::SurfaceConfiguration {
            usage,
            format,
            width: phys_width,
            height: phys_height,
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: self.gpu_governor.policy().max_frames_in_flight.min(2),
            alpha_mode: cap
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        // A surface never configured is not kept: it comes back through
        // `restore_native_surfaces` on the window's next resize or visibility change.
        let configured =
            super::surface_config::configure_surface(device, &surface, &config).is_ok();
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
                surface: configured.then_some(surface),
                config,
                width: phys_width,
                height: phys_height,
                scale_factor,
                root_widget,
                title: title.to_string(),
                interaction_manager: self.window_interaction_manager(),
                layout_engine: LayoutEngine::new(),
                last_cursor_logical: LogicalPoint::new(0.0, 0.0),
                hit_boxes: Vec::with_capacity(128),
                box_map: HashMap::with_capacity(128),
                panel_id,
                instances_buf: Vec::with_capacity(256),
                text_commands_buf: Vec::with_capacity(128),
                overlay_instances_buf: Vec::with_capacity(64),
                overlay_text_buf: Vec::with_capacity(64),
                ordered_renderer: None,
                gpu_memory: self.gpu_memory.clone(),
                gpu_governor: self.gpu_governor.clone(),
                gpu_completion: self.gpu_completion.clone(),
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
                paint_cache: iron_engine_core::core::paint_cache::PaintCache::new(),
                paint_reported: Default::default(),
                applied_cursor: None,
                #[cfg(native_adapter)]
                semantics: Default::default(),
                acquire_gate: Default::default(),
                ordered_all_scenes: self.ordered_all_scenes,
                scene_split: (0, 0),
                intermediate_precision: self.intermediate_precision,
                flat_damage: self
                    .flat_damage
                    .is_some()
                    .then(super::scene::new_flat_damage),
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
