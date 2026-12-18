//! Frame and scene: paint commands, main scene, frame step, ordered executor and frame admission.

use super::*;
use iron_engine_core::core::accessibility::AccessibilityTreeBuild;
// Four RGBA viewport payloads plus upload allowance; an admission heuristic,
// not a bound on arbitrary widget scenes or physical driver allocations.
pub(super) fn estimate_frame_bytes(width: u32, height: u32) -> u64 {
    u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(16)
        .saturating_add(1024 * 1024)
}

pub(super) fn admit_native_frame(
    governor: &iron_gpu_wgpu::GpuFrameGovernor,
    memory: &iron_gpu_wgpu::GpuMemoryTracker,
    id: WindowId,
    size: [u32; 2],
    diagnostics: &Option<UiDiagnostics>,
) -> Option<iron_gpu_wgpu::GpuFramePermit> {
    let permit = governor.try_acquire(
        id.into(),
        memory.snapshot().live_bytes,
        estimate_frame_bytes(size[0], size[1]),
    )?;
    if let Some(d) = diagnostics {
        d.frame_started(host_id(id));
    }
    Some(permit)
}

pub(super) fn text_bytes(commands: &[iron_engine_core::core::widget::TextDrawCommand]) -> usize {
    commands.iter().map(|command| command.text.len()).sum()
}

/// `#[track_caller]` so telemetry names the host path that asked
/// (`redraw:file:line` among the rest owners); one `Cell` read when off.
#[track_caller]
pub(super) fn request_redraw(window: &Window, diagnostics: &Option<UiDiagnostics>) {
    request_redraw_if(true, window, diagnostics);
}

/// [`request_redraw`] that names its caller only when `named`; a
/// redraw the test instrumentation asked for is no rest owner.
#[track_caller]
pub(super) fn request_redraw_if(named: bool, window: &Window, diagnostics: &Option<UiDiagnostics>) {
    if named {
        iron_engine_core::core::dirty::note_wake_site("redraw", std::panic::Location::caller());
    }
    if let Some(d) = diagnostics {
        d.redraw(host_id(window.id()));
    }
    note_host_redraw(window.id());
    window.request_redraw();
}

iron_thread_store::thread_store! {
    /// Windows with a redraw the host itself asked for and not yet served.
    static HOST_REDRAWS: std::cell::RefCell<Vec<WindowId>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The host asked `id` for a redraw (every host request goes through
/// [`request_redraw`]).
pub(super) fn note_host_redraw(id: WindowId) {
    HOST_REDRAWS.with(|pending| {
        let mut pending = pending.borrow_mut();
        if !pending.contains(&id) {
            pending.push(id);
        }
    });
}

/// Takes the host's pending request for `id`: `false` means this
/// `RedrawRequested` came from the system alone (Windows sends `WM_PAINT`
/// while a window is dragged by its title bar, for example).
pub(super) fn take_host_redraw(id: WindowId) -> bool {
    HOST_REDRAWS.with(|pending| {
        let mut pending = pending.borrow_mut();
        let before = pending.len();
        pending.retain(|w| *w != id);
        pending.len() != before
    })
}

/// What the last presented frame of a window showed, as far as a system
/// redraw can tell: surface size, scale and theme revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PresentedKey {
    pub(super) size: [u32; 2],
    pub(super) scale_bits: u32,
    pub(super) theme_revision: u64,
}

/// A system-only redraw (`host_requested == false`) of a window whose last
/// presented frame has the same size, scale and theme repeats that frame
/// exactly: the flip-model swapchain still holds it, so nothing is drawn.
/// Every change the host makes (input, tick, job, wake, resize, theme,
/// surface loss) asks for its own redraw and is never skipped.
pub(super) fn system_redraw_is_redundant(
    host_requested: bool,
    last_presented: Option<PresentedKey>,
    now: PresentedKey,
) -> bool {
    !host_requested && last_presented == Some(now)
}

/// Order-independent signature of the mounted widget ids of one layout.
pub(super) fn tree_signature(boxes: &HashMap<WidgetId, LayoutRect>) -> u64 {
    boxes.keys().fold(boxes.len() as u64, |acc, id| {
        acc.wrapping_add(id.0.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(17))
    })
}

pub(super) fn cached_refresh(cache: &mut Option<Option<u32>>, window: &Window) -> Option<u32> {
    *cache.get_or_insert_with(|| {
        window
            .current_monitor()
            .and_then(|monitor| monitor.refresh_rate_millihertz())
    })
}

/// Scenes with materials, transforms, effect groups or scoped paint need the ordered
/// executor; with `all_scenes` every non-empty scene uses it.
pub(super) fn uses_ordered_executor(
    commands: &[iron_gpu_wgpu::PaintCommand],
    all_scenes: bool,
) -> bool {
    (all_scenes && !commands.is_empty())
        || commands.iter().any(|c| {
            matches!(
                c,
                iron_gpu_wgpu::PaintCommand::Material { .. }
                    | iron_gpu_wgpu::PaintCommand::ExternalTexture { .. }
                    | iron_gpu_wgpu::PaintCommand::Vector { .. }
                    | iron_gpu_wgpu::PaintCommand::Transform { .. }
                    | iron_gpu_wgpu::PaintCommand::Effects { .. }
                    | iron_gpu_wgpu::PaintCommand::ScopedPaint { .. }
            )
        })
}

pub(super) fn render_ordered_scene(
    renderer: &mut Option<iron_gpu_wgpu::OrderedRenderer>,
    format: wgpu::TextureFormat,
    profiling: bool,
    all_scenes: bool,
    precision: iron_gpu_wgpu::IntermediatePrecision,
    memory: &iron_gpu_wgpu::GpuMemoryTracker,
    frame: iron_gpu_wgpu::OrderedFrame<'_>,
) -> bool {
    if !uses_ordered_executor(frame.commands, all_scenes) {
        // Keep the executor (pipelines, glyph atlas, scene digest)
        // for the next effect scene instead of rebuilding it. Effect scratch
        // is released; the composed scene still matches its digest because
        // the direct path never writes it.
        if let Some(renderer) = renderer {
            renderer.release_material_scratch();
        }
        return false;
    }
    if renderer
        .as_ref()
        // A parked executor comes back through `resize`; only a
        // new surface format needs a new one.
        .is_none_or(|r| {
            (r.is_direct() && r.viewport_size() != frame.size)
                || r.output_format() != format
                // The app chose another precision.
                || (!r.is_direct() && r.intermediate_precision() != precision)
        })
    {
        match iron_gpu_wgpu::OrderedRenderer::new_with_precision(
            frame.device,
            format,
            frame.size,
            256 * 1024 * 1024,
            memory.clone(),
            precision,
        ) {
            Ok(value) => *renderer = Some(value),
            Err(error) => {
                log_warn!("[iron-engine-ui] Material fallback: {error}");
                *renderer = Some(iron_gpu_wgpu::OrderedRenderer::new_direct_with_memory(
                    frame.device,
                    format,
                    memory.clone(),
                ));
            }
        }
    }
    if let Some(renderer) = renderer {
        if let Err(error) = renderer.resize(frame.device, frame.size) {
            log_warn!("[iron-engine-ui] Viewport material fallback: {error}");
            *renderer = iron_gpu_wgpu::OrderedRenderer::new_direct_with_memory(
                frame.device,
                format,
                memory.clone(),
            );
        }
        if profiling && renderer.gpu_profiling_supported().is_none() {
            // Eight query slots: with two frames in flight and the readback
            // one or more frames later, three slots skipped frames (etapa 13).
            if let Err(error) = renderer.enable_gpu_profiling(frame.device, frame.queue, 8) {
                log_warn!("[iron-engine-ui] GPU profiling unavailable: {error}");
            }
        }
        if let Err(error) = renderer.render(frame) {
            log_warn!("[iron-engine-ui] Ordered scene fallback: {error}");
            return false;
        }
    }
    true
}

impl WinitApp {
    /// Retained-paint counters of the main window.
    pub fn paint_stats(&self) -> iron_engine_core::core::paint_cache::PaintStats {
        self.paint_cache.stats()
    }

    /// The widgets whose paint the last frame of the main window
    /// generated again (empty for a skipped frame). What
    /// [`paint_stats`](Self::paint_stats) counts, by name: a page that does
    /// not rest says which widget keeps it busy.
    pub fn repainted_last_frame(&self) -> Vec<WidgetId> {
        self.paint_cache.regenerated_last_frame()
    }

    /// The commands the last frame of the main window produced: base instances,
    /// base text, overlay instances, overlay text. For tests and tools that
    /// compare frames.
    pub fn frame_commands(
        &self,
    ) -> (
        &[GpuPrimitiveInstance],
        &[TextDrawCommand],
        &[GpuPrimitiveInstance],
        &[TextDrawCommand],
    ) {
        (
            &self.instances,
            &self.text_commands,
            &self.overlay_instances,
            &self.overlay_text,
        )
    }

    /// Whether the last [`step_frame_with_now`](Self::step_frame_with_now)
    /// asked for the settle frame of an animation that just ended.
    pub fn settle_frame_requested(&self) -> bool {
        self.settle_requested
    }

    /// What the main window's last frame painted (fills, text, borders,
    /// icons), for the contrast rules of the accessibility audit.
    #[cfg(feature = "inspector")]
    pub fn frame_scene_samples(&self) -> iron_engine_core::inspector::SceneSamples {
        let base = self.theme_manager.scheme().surface.to_linear_f32_rgba();
        iron_engine_core::inspector::SceneSamples::from_scene(
            [&self.instances, &self.overlay_instances],
            [&self.text_commands, &self.overlay_text],
            [base[0], base[1], base[2]],
        )
    }

    /// The ordered paint commands of the main window's last frame (with the
    /// opacity and transform of each layer), for tests that compare frames.
    pub fn scene_commands(&self) -> &[iron_gpu_wgpu::PaintCommand] {
        &self.scene_commands
    }

    /// Where the main window's last frame put `id` (logical dp), if it drew it.
    pub fn widget_rect(&self, id: WidgetId) -> Option<LayoutRect> {
        self.box_map.get(&id).copied()
    }

    /// The widget a press at `point` (logical dp) would reach, from the hit
    /// boxes of the main window's last frame (the same hit test as input).
    pub fn hit_test_at(&self, point: LogicalPoint) -> Option<WidgetId> {
        InteractionManager::hit_test(&self.hit_boxes, point).map(|hit| hit.id)
    }

    /// Layout and paint traversal of the main window into the scene buffers,
    /// exactly as a redraw runs it before touching the GPU. A frame whose tree
    /// is retained and clean skips layout entirely (`layout_reused`); the paint
    /// traversal still runs. Returns `false` when the layout was rejected and
    /// the frame must be dropped. Public so headless tests exercise the real
    /// frame path.
    pub fn build_main_scene(&mut self, width_px: u32, height_px: u32) -> bool {
        // A scene built outside a presented frame (headless) is a
        // frame of its own for the telemetry.
        let own_frame = self.telemetry.as_ref().is_some_and(|t| {
            t.frame_begin_if_idle(self.diagnostics.as_ref().map(UiDiagnostics::frame_counters))
        });
        // Feedback asked while handling the events before this frame.
        self.drain_feedback();
        // Close notices announced while handling the last events climb to
        // their ancestors before the tree is laid out again.
        self.deliver_close_notices();
        let Some(root) = &mut self.root_widget else {
            return true;
        };
        // Whether the paint cache skips this frame (nothing changed).
        let skipped_before = self.paint_cache.stats().frames_skipped;
        // Guardian upkeep, only when there is something to do: deferred
        // releases spread over frames, and leases of leaked owners.
        if iron_engine_runtime::guardian::pending_deferred() > 0 {
            iron_engine_runtime::guardian::end_frame(GUARDIAN_FRAME_BUDGET);
        }
        if iron_engine_runtime::guardian::orphans_possible() {
            iron_engine_runtime::guardian::sweep_orphans();
        }
        let logical_width = width_px as f32 / self.scale_factor;
        let logical_height = height_px as f32 / self.scale_factor;
        let ctx =
            CssContext::new(logical_width, logical_height).with_scale_factor(self.scale_factor);
        let started = iron_engine_runtime::observe::now_ms();
        // One frame path for every window (see `window_frame`).
        let root_node = super::window_frame::traverse_window(
            super::window_frame::WindowTree {
                root,
                engine: &mut self.layout_engine,
                ctx: &ctx,
                theme: &self.theme_manager,
                width: logical_width,
                height: logical_height,
            },
            super::window_frame::WindowBuffers {
                ordered_all_scenes: self.ordered_all_scenes,
                scene: &mut self.scene_commands,
                overlays: &mut self.scene_overlays,
                split: self.scene_split,
                instances: &mut self.instances,
                text: &mut self.text_commands,
                overlay_instances: &mut self.overlay_instances,
                overlay_text: &mut self.overlay_text,
                hit_boxes: &mut self.hit_boxes,
                box_map: &mut self.box_map,
                paint_cache: &mut self.paint_cache,
            },
        );
        let scene_ms = iron_engine_runtime::observe::now_ms() - started;
        let layout_ms = self.layout_engine.last_layout_ms;
        self.observe
            .add_scene(layout_ms, (scene_ms - layout_ms).max(0.0));
        // Read right away: secondary windows paint on this thread too.
        let floating_overlay = iron_engine_core::core::widget::floating_overlay_painted();
        let layout_reused = self.layout_engine.stabilization.solves == 0;
        if let Some(d) = &self.diagnostics {
            d.layout_pass(
                self.layout_engine.stabilization.solves,
                text_bytes(&self.text_commands) + text_bytes(&self.overlay_text),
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
            if let Some(t) = &self.telemetry {
                t.frame_abort();
                t.record_issue(
                    iron_engine_core::core::telemetry::Severity::Warn,
                    iron_engine_core::core::telemetry::Area::Stability,
                    "layout_not_converged",
                    "layout rejected: did not converge",
                );
            }
            self.root_node = None;
            self.accessibility_tree = None;
            self.interaction_manager.reconcile_layout(&self.box_map);
            return false;
        }
        self.root_node = Some(root_node);
        // Also when a scroll moved boxes without a layout.
        if !layout_reused || self.paint_cache.boxes_moved() {
            root.update_layout_boxes(&self.box_map);
        }
        // The maximize button moved (snap layouts on Windows 11).
        Self::sync_title_bar_regions(
            self.custom_title_bar,
            self.window.as_deref(),
            self.scale_factor,
            &self.title_bar,
            &self.main_handle,
        );
        self.interaction_manager
            .reconcile_keyboard_focus(root, &self.hit_boxes, &self.box_map);
        self.interaction_manager.reconcile_layout(&self.box_map);
        // A drag past the window, not past the root's box, is outside it.
        self.interaction_manager.set_window_bounds(LayoutRect::new(
            0.0,
            0.0,
            logical_width,
            logical_height,
        ));
        // UIKit may close the keyboard on the Blur of PointerDown, the sheet moves before
        // PointerUp and the button click is lost. On iOS the keyboard only follows the focus
        // when the touch sequence ends. Comes from the earlier iOS port.
        let defer_ime = crate::platform::is_ios()
            && !matches!(
                self.interaction_manager.pointer_state,
                iron_engine_core::core::interaction::PointerState::Idle
            );
        if !defer_ime {
            sync_ime(
                self.window.as_deref(),
                root.as_ref(),
                self.interaction_manager.focused_widget,
                &self.box_map,
                &self.hit_boxes,
                &mut self.ime_area,
                Some(&mut self.page_bridge),
            );
        }
        let decoration_start = self.overlay_instances.len();
        self.interaction_manager.paint_focus_indicator(
            root.as_ref(),
            &self.hit_boxes,
            &self.box_map,
            &self.theme_manager,
            &mut self.overlay_instances,
        );
        // The preview of a drag in progress, over everything else.
        let drag_text_start = self.overlay_text.len();
        if iron_engine_core::core::drag_drop::drag_active() {
            InteractionManager::paint_drag_preview(
                root.as_ref(),
                &self.box_map,
                &self.theme_manager,
                LayoutRect::new(0.0, 0.0, logical_width, logical_height),
                &mut self.overlay_instances,
                &mut self.overlay_text,
            );
        }
        self.scene_split =
            super::window_frame::compose_scene(&mut self.scene_commands, &mut self.scene_overlays);
        self.interaction_manager.paint_transformed_focus_indicator(
            root.as_ref(),
            &self.hit_boxes,
            &self.theme_manager,
            &mut self.scene_commands,
        );
        iron_gpu_wgpu::scene::append_paint(
            &mut self.scene_commands,
            self.overlay_instances
                .get(decoration_start..)
                .unwrap_or(&[]),
            self.overlay_text.get(drag_text_start..).unwrap_or(&[]),
        );
        if let (Some(d), Some(id)) = (&self.diagnostics, self.main_window_id) {
            d.scene_built(host_id(id));
        }
        // New widget ids: rebind the wake notifier. With the layout
        // reused no widget can have appeared, so the signature is not recomputed.
        if !layout_reused {
            let signature = tree_signature(&self.box_map);
            if signature != self.main_tree_signature {
                self.main_tree_signature = signature;
                self.main_wake_bound = false;
            }
        }
        // The semantic tree is built only for an
        // assistive technology that is listening. Its first
        // request arrives through a wake and is answered here.
        #[cfg(native_adapter)]
        let listening = self
            .native_accessibility
            .as_ref()
            .is_some_and(|adapter| adapter.is_active());
        #[cfg(not(native_adapter))]
        let listening = false;
        // A page host (the browser) asks for the tree too.
        let listening = listening || self.page_bridge.semantics_wanted();
        // The platform asked for the whole tree again.
        #[cfg(native_adapter)]
        let wants_full = self
            .native_accessibility
            .as_ref()
            .is_some_and(|adapter| adapter.is_active() && adapter.needs_full());
        #[cfg(not(native_adapter))]
        let wants_full = false;
        #[cfg(feature = "inspector")]
        let inspecting = self.inspector.enabled;
        #[cfg(not(feature = "inspector"))]
        let inspecting = false;
        let listening = listening || inspecting;
        // Drained every frame (no allocation without a message), so a
        // message never waits for an assistive technology to appear.
        let announced = self.announcer.drain();
        // The tree published last is still the tree.
        let unchanged = self
            .semantics
            .unchanged(super::semantics_reuse::SemanticsFrame {
                listening,
                frame_skipped: self.paint_cache.stats().frames_skipped != skipped_before,
                other_change: announced
                    || inspecting
                    || wants_full
                    || self.accessibility_tree.is_none(),
                focus: self.interaction_manager.focused_widget,
            });
        if unchanged {
            // Nothing to rebuild; only an observer turned on since its last
            // tree is owed the tree as it is.
            if let Some(tree) = &self.accessibility_tree {
                self.page_bridge
                    .publish_to_new_listeners(tree, self.scale_factor as f64);
            }
        } else if listening {
            if let Some(d) = &self.diagnostics {
                d.accessibility_rebuilt();
            }
            self.accessibility_tree = Some(
                iron_engine_core::core::accessibility::AccessibilityTree::build_from_tree_with_hits(
                    root.as_ref(),
                    &self.box_map,
                    &self.hit_boxes,
                ),
            );
        } else {
            self.accessibility_tree = None;
        }
        if let Some(tree) = self.accessibility_tree.as_mut().filter(|_| !unchanged) {
            if let Some(scope) = root.keyboard_focus_scope() {
                tree.restrict_to_scope(&scope);
            }
            self.announcer.apply(tree);
            tree.apply_runtime_focus(self.interaction_manager.focused_widget);
            #[cfg(native_adapter)]
            if let Some(adapter) = &mut self.native_accessibility {
                adapter.publish(tree, self.scale_factor as f64);
            }
            self.page_bridge
                .publish_semantics(tree, self.scale_factor as f64);
            #[cfg(feature = "inspector")]
            if self.inspector.enabled {
                let repainted = self
                    .paint_cache
                    .regenerated_last_frame()
                    .into_iter()
                    .map(|id| id.0)
                    .collect();
                let base = self.theme_manager.scheme().surface.to_linear_f32_rgba();
                self.inspector.refresh(
                    tree,
                    root.as_ref(),
                    &self.box_map,
                    self.last_cursor_logical,
                    super::inspector::SceneView {
                        instances: [&self.instances, &self.overlay_instances],
                        texts: [&self.text_commands, &self.overlay_text],
                        repainted,
                    },
                    [base[0], base[1], base[2]],
                    self.diagnostics.as_ref(),
                );
                let start_instances = self.overlay_instances.len();
                let start_text = self.overlay_text.len();
                super::inspector::paint(
                    &self.inspector,
                    &self.theme_manager,
                    LayoutRect::new(0.0, 0.0, logical_width, logical_height),
                    self.last_cursor_logical,
                    &mut self.overlay_instances,
                    &mut self.overlay_text,
                );
                iron_gpu_wgpu::scene::append_paint(
                    &mut self.scene_commands,
                    self.overlay_instances.get(start_instances..).unwrap_or(&[]),
                    self.overlay_text.get(start_text..).unwrap_or(&[]),
                );
            }
        }
        // This scene is the frame a paced request waited for.
        self.last_scene_instant = crate::HostInstant::now();
        self.paced_frame = false;
        if !self.page_bridge.frame_observers.is_empty() {
            // Native child pages (WebView) hide while anything floats above them.
            let overlay_open =
                floating_overlay || root.has_open_popup() || root.keyboard_focus_scope().is_some();
            self.notify_frame_observers(overlay_open);
        }
        self.paint_observe_hud(logical_width, logical_height);
        self.telemetry_fingerprint();
        if own_frame {
            if let Some(t) = &self.telemetry {
                t.frame_end(self.diagnostics.as_ref().map(UiDiagnostics::frame_counters));
            }
        }
        self.settle_check_after_scene();
        true
    }

    /// Every tree gets one `tick` visit at the next host step (an event
    /// was handled, a job ran, a policy changed). The scheduler then skips what
    /// is idle, and the flag drops again when `tick` reports no animation.
    pub(super) fn request_tick_all(&mut self) {
        self.settle_check_note_input();
        self.main_tick_pending = true;
        for sec in self.secondary_windows.values_mut() {
            sec.tick_pending = true;
        }
    }

    /// Next animation timer. A frame denied by the governor resumes on
    /// the governor's wake, not on a timer; a timer here would spin the loop
    /// through about_to_wait and a RedrawRequested that cannot render.
    pub(super) fn animation_deadline(
        &self,
        now: crate::HostInstant,
        animating: bool,
        refresh: Option<u32>,
    ) -> Option<crate::HostInstant> {
        crate::pacing::next_animation_delay(
            animating && !self.animation_deferred,
            crate::pacing::refresh_interval(refresh),
        )
        // One refresh after the last tick (not after now): a visit that the
        // pacing gate skipped must not push the next tick a whole frame later.
        // A sixteenth early absorbs the timer's wake-up latency; the gate
        // accepts any visit after seven eighths of the interval.
        .map(|delay| (self.last_frame_instant + delay - delay / 16).max(now))
    }

    /// Asks for one frame of the main window on the display's clock:
    /// one refresh after the last scene, not at once. For whoever counts
    /// frames to wait (the MCP server's waits): an immediate redraw on a
    /// still screen skips its paint, presents nothing, and nothing paces the
    /// next one, so a wait that asked again after each frame spun the loop at
    /// thousands of frames a second. A scene built meanwhile for any other
    /// reason answers the request.
    /// Only the test instrumentation (an MCP wait) asks for it, so
    /// the frame that answers is the instrumentation's, not a rest frame.
    pub fn request_paced_frame(&mut self) {
        self.paced_frame = true;
        if let Some(t) = &self.telemetry {
            t.note_instrumentation_frame();
        }
    }

    /// A paced frame was asked for and no scene answered it yet.
    pub fn paced_frame_pending(&self) -> bool {
        self.paced_frame
    }

    /// When the loop must wake for the paced frame, or `None`. When
    /// its time came, asks for the redraw now and returns `None`.
    pub(super) fn paced_frame_deadline(
        &mut self,
        now: crate::HostInstant,
    ) -> Option<crate::HostInstant> {
        if !self.paced_frame {
            return None;
        }
        let interval = self.animation_interval();
        // A sixteenth early absorbs the timer's wake-up latency, as for
        // animations (`animation_deadline`).
        let due = self.last_scene_instant + interval - interval / 16;
        if now < due {
            return Some(due);
        }
        self.paced_frame = false;
        if let Some(win) = &self.window {
            request_redraw_if(false, win.as_ref(), &self.diagnostics);
        }
        None
    }

    /// Display refresh interval of the fastest active window (60 Hz unknown).
    pub(super) fn animation_interval(&self) -> std::time::Duration {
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
        crate::pacing::refresh_interval(refresh)
    }

    /// A window that was denied a GPU frame and waits for a release is not
    /// ticked or redrawn by the host loop; the governor's wake redraws it.
    /// Without frames in flight nothing could wake it, so it is not deferred.
    pub(super) fn frame_deferred(&self, id: Option<WindowId>) -> bool {
        id.is_some_and(|id| {
            self.gpu_governor.is_waiting(id.into())
                && self.gpu_governor.stats().frames_in_flight > 0
        })
    }

    /// Close notices go to the trees of every window of this thread:
    /// the queue is one per thread, and each notice climbs in the tree that
    /// holds its source (a component in a secondary window reaches its own
    /// ancestors, not none). Runs at each host step and before each frame.
    pub(super) fn deliver_close_notices(&mut self) {
        if !iron_engine_core::core::close::has_pending_close_notices() {
            return;
        }
        let mut roots: Vec<&mut (dyn Widget + 'static)> = self
            .root_widget
            .iter_mut()
            .map(|root| root.as_mut())
            .chain(
                self.secondary_windows
                    .values_mut()
                    .map(|sec| sec.root_widget.as_mut()),
            )
            .collect();
        iron_engine_core::core::close::deliver_close_notices_to(&mut roots);
    }

    /// The visit a frame owes its tree before it is painted. An event
    /// handled at rest asks for a redraw and for one visit of the tree
    /// (`request_tick_all`); the window used to
    /// paint first and visit afterwards (the redraw arrives before the loop
    /// goes idle), while every headless test visits and then paints. A frame
    /// painted from a tree that had not seen the event was then right only one
    /// frame later, and no test could see it. Now the redraw runs the
    /// pending visit first, here, so the two orders are one. While an
    /// animation runs the loop already ticks before each redraw, paced by the
    /// display, and this does nothing.
    pub fn tick_before_paint(&mut self, now: crate::HostInstant) {
        if self.main_tick_pending && !self.was_animating {
            let _ = self.step_frame_with_now(now);
        }
    }

    /// Advances one temporal cycle of the host with a controllable clock (`now`).
    /// If the host was at rest (`!was_animating`), resets the time reference without an abrupt jump.
    /// Returns `(applied_dt, animation_active)`.
    pub fn step_frame_with_now(&mut self, now: crate::HostInstant) -> (f32, bool) {
        self.sync_native_visibility();
        self.run_stress_rebuild();
        self.drain_pending_tasks();
        self.deliver_close_notices();
        self.settle_check_before_step();
        let rebound = self.bind_wakeups();
        // Frame pacing: while animating, one tick per display refresh. The
        // loop reaches here after every redraw and every event, so without
        // this gate an animation advances as fast as frames can be presented
        // (thousands per second when the swapchain does not block, as on an
        // occluded window or a compositor without vsync) and at uneven steps
        // whenever input arrives mid-animation. A skipped visit keeps the
        // animation alive; `animation_deadline` wakes the loop on time.
        // A window the GPU governor holds goes through the normal path, which
        // defers it without a timer; so does a visit after a
        // structural change, whose new widgets get the motion policy at once.
        // Every visit after an active tick is paced, the second tick of an
        // animation included: the first tick after rest advances a whole
        // refresh interval, and a second tick a millisecond later (the loop
        // comes back at once after that redraw) drew an almost identical
        // frame, so the first visible step of every animation stalled for
        // one refresh (motion trace: dt 31 ms then 1 ms, 13% then 0.7% of
        // the travel). A discrete change (one active tick) is checked one
        // refresh later instead of at once; it draws no extra frame.
        // A visit that ran jobs is paced as well: a job (a wake, a signal
        // write) that changes or starts an animation while the host is
        // already animating gets the next paced tick, with the real elapsed
        // time. Exempting it ticked again 1-3 ms after the last tick, up to
        // three times at the start of an animation and now and then in the
        // middle (motion trace), drawing near-duplicate frames; the job's
        // own redraw is unaffected. From rest the first tick is immediate.
        // With the clock frozen by a test, animations play only the
        // time it advanced by hand, in 1/60 s steps (no pacing by real time).
        let frozen = iron_engine_runtime::conductor::time_frozen();
        if !frozen
            && self.was_animating
            && self.active_streak >= 1
            && !rebound
            && !self.animation_deferred
            && !self.frame_deferred(self.main_window_id)
        {
            let interval = self.animation_interval();
            let elapsed = now.saturating_duration_since(self.last_frame_instant);
            if elapsed + interval / 8 < interval {
                return (0.0, true);
            }
        }
        let dt = if frozen {
            let step = self
                .virtual_animation
                .min(std::time::Duration::from_secs_f32(1.0 / 60.0));
            self.virtual_animation -= step;
            step.as_secs_f32()
        } else if !self.was_animating {
            1.0 / 60.0
        } else {
            now.saturating_duration_since(self.last_frame_instant)
                .as_secs_f32()
                .min(0.05)
        };
        self.last_frame_instant = now;

        let mut animating = false;
        let mut deferred = false;
        let reduced = self.theme_manager.reduced_motion();
        // The behavior under reduced motion (short fade or jump) goes
        // with the flag; a change in either makes every widget look again.
        let policy = self.theme_manager.reduced_motion_policy();
        if rebound || self.motion_applied != Some((reduced, policy)) {
            iron_engine_core::core::animation::set_reduced_motion_policy(policy);
            if let Some(root) = &mut self.root_widget {
                root.set_reduced_motion(reduced);
            }
            for sec in self.secondary_windows.values_mut() {
                sec.root_widget.set_reduced_motion(reduced);
            }
            self.motion_applied = Some((reduced, policy));
            // Global signal: every widget must look at the new policy once.
            iron_engine_core::core::dirty::invalidate_ticks();
            self.request_tick_all();
        }
        let ticks_before = iron_engine_core::core::dirty::tick_counters();
        let mut host_ticked = false;
        let main_refresh = match &self.window {
            Some(window) => cached_refresh(&mut self.main_refresh, window),
            None => None,
        };
        let main_dt = if self.main_tick_pending && (self.window.is_none() || self.surface.is_some())
        {
            self.lifecycle.animation_delta_at_refresh(
                if !self.was_animating {
                    crate::pacing::refresh_interval(main_refresh).as_secs_f32()
                } else {
                    dt
                },
                main_refresh,
            )
        } else {
            None
        };
        let main_deferred = self.frame_deferred(self.main_window_id);
        let mut tick_ms = 0.0;
        if let (Some(root), Some(dt)) = (&mut self.root_widget, main_dt) {
            if main_deferred {
                // Keep the time, skip the tick and the redraw request.
                self.main_pending_dt = (self.main_pending_dt + dt).min(0.05);
                deferred = true;
            } else {
                let dt = (dt + std::mem::take(&mut self.main_pending_dt)).min(0.05);
                iron_engine_core::core::telemetry::motion::begin_tick(dt, reduced);
                host_ticked = true;
                let started = iron_engine_runtime::observe::now_ms();
                let animating_now = iron_engine_core::core::widget::tick_child(root.as_mut(), dt);
                tick_ms = iron_engine_runtime::observe::now_ms() - started;
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(csv) = &mut self.motion_csv {
                    csv.frame();
                }
                if animating_now {
                    if let Some(d) = &self.diagnostics {
                        d.active_tick();
                    }
                    if let Some(t) = &self.telemetry {
                        t.note_cause(iron_engine_core::core::telemetry::FrameCause::Animation);
                    }
                    animating = true;
                    self.redraw_invalidated = true;
                    if let Some(win) = &self.window {
                        request_redraw(win.as_ref(), &self.diagnostics);
                    }
                } else {
                    // Settled: nothing to visit until an event, wake or job.
                    self.main_tick_pending = false;
                }
            }
        }

        self.observe.add_tick(tick_ms);
        if self.tick_observe_hud(dt) {
            animating = true;
            self.main_tick_pending = true;
            self.redraw_invalidated = true;
            if let Some(win) = &self.window {
                request_redraw(win.as_ref(), &self.diagnostics);
            }
        }

        let waiting: Vec<WindowId> = self
            .secondary_windows
            .keys()
            .copied()
            .filter(|id| self.frame_deferred(Some(*id)))
            .collect();
        for (id, sec) in self.secondary_windows.iter_mut() {
            let refresh = cached_refresh(&mut sec.refresh, &sec.window);
            if sec.surface.is_none() || !sec.tick_pending {
                continue;
            }
            let Some(dt) = sec.lifecycle.animation_delta_at_refresh(
                if !self.was_animating {
                    crate::pacing::refresh_interval(refresh).as_secs_f32()
                } else {
                    dt
                },
                refresh,
            ) else {
                continue;
            };
            if waiting.contains(id) {
                sec.pending_dt = (sec.pending_dt + dt).min(0.05);
                deferred = true;
                continue;
            }
            let dt = (dt + std::mem::take(&mut sec.pending_dt)).min(0.05);
            host_ticked = true;
            if iron_engine_core::core::widget::tick_child(sec.root_widget.as_mut(), dt) {
                if let Some(d) = &self.diagnostics {
                    d.active_tick();
                }
                if let Some(t) = &self.telemetry {
                    t.note_cause(iron_engine_core::core::telemetry::FrameCause::Animation);
                }
                animating = true;
                self.redraw_invalidated = true;
                request_redraw(&sec.window, &self.diagnostics);
            } else {
                sec.tick_pending = false;
            }
        }
        self.telemetry_tick_owners();
        if let Some(d) = &self.diagnostics {
            let after = iron_engine_core::core::dirty::tick_counters();
            d.host_tick(
                host_ticked,
                after.0.saturating_sub(ticks_before.0),
                after.1.saturating_sub(ticks_before.1),
            );
        }
        // A deferred window keeps its animation alive until it can tick again,
        // but schedules no timer: only the GPU governor's wake resumes it.
        self.animation_deferred = deferred && !animating && self.was_animating;
        let animating = animating || self.animation_deferred;

        // The settle frame shows what the last tick (the one that returned
        // false) changed: a spring snaps onto its target there. A
        // burst of a single active tick is a discrete change (a reactive value
        // applied, as when a timer updates a text) that the frame of that tick
        // already showed; its settle frame reproduced it exactly (one identical
        // `cause:other` frame per timer fire). Only bursts of two or more
        // active ticks, which are animations, get the settle frame.
        let settled = self.was_animating && !animating;
        self.settle_requested = settled && self.active_streak >= 2;
        self.active_streak = if animating {
            self.active_streak.saturating_add(1)
        } else {
            0
        };
        if self.settle_requested {
            self.redraw_invalidated = true;
            if let Some(win) = &self.window {
                request_redraw(win.as_ref(), &self.diagnostics);
            }
        }
        if settled {
            for sec in self.secondary_windows.values() {
                request_redraw(&sec.window, &self.diagnostics);
            }
        }
        self.was_animating = animating;
        (dt, animating)
    }

    /// Returns diagnostics from the embedded layout pass.
    pub fn embedded_layout_diagnostics(
        &self,
    ) -> &[(
        WidgetId,
        iron_engine_core::layout::engine::LayoutStabilization,
    )] {
        &self.layout_engine.embedded
    }

    /// Draw every frame through the retained ordered executor, so damage
    /// caching also covers screens without materials, transforms or scoped
    /// paint. Off by default: on effect-free screens it is cheaper on
    /// the GPU and when nothing changed, but costs more CPU per changed frame
    /// and composes through an intermediate texture. The executor is retained either way.
    /// Retained paint, on by default: clean widgets copy what they drew in
    /// the previous frame instead of drawing again, and a frame in which nothing
    /// was marked skips the paint traversal. Turn it off to compare with the
    /// previous behaviour (every frame paints every widget).
    pub fn with_retained_paint(mut self, enabled: bool) -> Self {
        self.paint_cache.set_enabled(enabled);
        for sec in self.secondary_windows.values_mut() {
            sec.paint_cache.set_enabled(enabled);
        }
        self
    }

    /// Flat frames of the main window repaint only the region that
    /// changed, into a texture of their own that persists between frames and
    /// is copied to the window (one more window-sized texture, 4 bytes per
    /// pixel). A whole frame is drawn on the first frame, on resize or a lost
    /// surface and every 600 frames; a change over 60% of the window goes
    /// straight to it, without the copy. Needs a surface that accepts copies;
    /// where it does not, frames stay whole (`CompositionStats::flat_damage`
    /// says why). It is on by default on Windows, where it was
    /// measured to save GPU time in every case, and off elsewhere (the web
    /// lost time; macOS, Linux, Android and iOS are not measured yet). With
    /// `IRON_SHOW_DAMAGE=1` the repainted region is tinted on screen; `IRON_FLAT_DAMAGE=0` or `=1` overrides
    /// the app's choice.
    pub fn with_flat_damage(mut self, enabled: bool) -> Self {
        self.flat_damage = flat_damage_for(enabled);
        self
    }

    /// Tints the region each flat frame repainted (debug), when
    /// [`with_flat_damage`](Self::with_flat_damage) is on.
    pub fn set_show_damage(&mut self, show: bool) {
        if let Some(damage) = &mut self.flat_damage {
            damage.set_show_damage(show);
        }
    }

    /// Applies `RenderDiagnostics::flat_damage` before a frame. Turning
    /// partial repaint on reconfigures the window surface to take copies,
    /// where the surface allows it (otherwise the report says why not).
    pub(super) fn apply_flat_damage_switch(&mut self) {
        let Some(want) = self
            .render_diagnostics
            .and_then(|d| d.flat_damage.get_untracked())
        else {
            return;
        };
        self.switch_flat_damage(want);
    }

    /// Turns partial repaint of flat frames on or off while the app
    /// runs, in every window, for a test driver that compares the frame built
    /// region by region with one drawn whole. The next frame is drawn whole.
    /// A [`RenderDiagnostics`](crate::render_diagnostics::RenderDiagnostics) given to
    /// [`with_render_diagnostics`](Self::with_render_diagnostics) follows.
    pub fn set_flat_damage(&mut self, on: bool) {
        if let Some(d) = self.render_diagnostics {
            d.flat_damage.set(Some(on));
        }
        self.switch_flat_damage(on);
        self.redraw_invalidated = true;
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
    }

    /// Whether flat frames of the main window repaint only what changed.
    pub fn flat_damage_enabled(&self) -> bool {
        self.flat_damage.is_some()
    }

    fn switch_flat_damage(&mut self, want: bool) {
        if want == self.flat_damage.is_some() {
            return;
        }
        self.flat_damage = want.then(new_flat_damage);
        // Secondary windows follow the main one.
        for secondary in self.secondary_windows.values_mut() {
            secondary.flat_damage = want.then(new_flat_damage);
        }
        if !want {
            return;
        }
        let (Some(adapter), Some(device)) = (&self.adapter, &self.device) else {
            return;
        };
        if let (Some(surface), Some(config)) = (&self.surface, &mut self.config) {
            // An image held from the surface is let go before the
            // surface is configured again (as on resize): configuring with it
            // still held stopped every later frame on DX12.
            if needs_copies(surface, adapter, config) {
                self.pre_acquired = None;
                accept_copies(surface, adapter, device, config);
            }
        }
        for secondary in self.secondary_windows.values_mut() {
            if let Some(surface) = &secondary.surface {
                accept_copies(surface, adapter, device, &mut secondary.config);
            }
        }
    }

    /// The main window reads `diagnostics.tiled_damage` on every
    /// frame (on: scenes go through the ordered executor with tiled damage)
    /// and writes `diagnostics.frame` after each rendered frame whose
    /// counters changed (glyph atlas grows, compactions and evictions,
    /// repainted regions). For a performance page; costs nothing at rest.
    pub fn with_render_diagnostics(
        mut self,
        diagnostics: crate::render_diagnostics::RenderDiagnostics,
    ) -> Self {
        self.render_diagnostics = Some(diagnostics);
        self
    }

    /// Precision of the intermediates that materials, blur and group
    /// opacity are composed in. `Compact` (the default) is half-float while
    /// it fits the 256 MiB material budget (up to about 2560 x 1600) and
    /// 8-bit sRGB above it, as in 4K; `High` keeps half-float at every size
    /// and lets the budget grow (about 400 MB of GPU memory in 4K). Dark
    /// shadows and blur measured within one screen step either way.
    pub fn with_intermediate_precision(
        mut self,
        precision: iron_gpu_wgpu::IntermediatePrecision,
    ) -> Self {
        self.set_intermediate_precision(precision);
        self
    }

    /// Changes the precision of every window's intermediates at run
    /// time (a setting the app shows its user); the executors are rebuilt on
    /// their next effect frame.
    pub fn set_intermediate_precision(&mut self, precision: iron_gpu_wgpu::IntermediatePrecision) {
        if self.intermediate_precision == precision {
            return;
        }
        self.intermediate_precision = precision;
        for sec in self.secondary_windows.values_mut() {
            sec.intermediate_precision = precision;
            request_redraw(&sec.window, &self.diagnostics);
        }
        self.redraw_invalidated = true;
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
    }

    /// The precision of the intermediates.
    pub fn intermediate_precision(&self) -> iron_gpu_wgpu::IntermediatePrecision {
        self.intermediate_precision
    }

    /// Enables or disables the ordered scene cache.
    pub fn with_ordered_scene_cache(mut self, enabled: bool) -> Self {
        self.ordered_all_scenes = enabled;
        for sec in self.secondary_windows.values_mut() {
            sec.ordered_all_scenes = enabled;
        }
        self
    }
}

/// The window surface can be configured to take copies (`COPY_DST`).
/// In the browser, wgpu 30 reports only `RENDER_ATTACHMENT` for the canvas
/// ("statically set ... for now", `backend/webgpu.rs`), but WebGPU lets a
/// canvas be configured with any texture usage and wgpu hands the requested
/// usage to the browser as it is, so it is asked for there.
pub(super) fn takes_copies(caps: &wgpu::SurfaceCapabilities) -> bool {
    caps.usages.contains(wgpu::TextureUsages::COPY_DST) || cfg!(target_arch = "wasm32")
}

/// Reconfigures `surface` to take copies when it can and does not
/// yet; true when it was reconfigured.
fn accept_copies(
    surface: &wgpu::Surface<'static>,
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    config: &mut wgpu::SurfaceConfiguration,
) -> bool {
    if !needs_copies(surface, adapter, config) {
        return false;
    }
    config.usage |= wgpu::TextureUsages::COPY_DST;
    // Kept in the config even when the configure fails: the frame then
    // refuses the image without copies and configures again.
    let _ = super::surface_config::configure_surface(device, surface, config);
    true
}

/// Whether the surface takes copies but is not configured for them yet.
fn needs_copies(
    surface: &wgpu::Surface<'static>,
    adapter: &wgpu::Adapter,
    config: &wgpu::SurfaceConfiguration,
) -> bool {
    !config.usage.contains(wgpu::TextureUsages::COPY_DST)
        && takes_copies(&surface.get_capabilities(adapter))
}

/// How the main window's frames were drawn, counted since the app
/// started ([`WinitApp::flat_damage_tally`]). It proves that partial repaint
/// really ran without telemetry (the MCP `set_system` reply shows it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlatDamageTally {
    /// Only the changed region was drawn (or nothing, when nothing changed).
    pub partial: u64,
    /// A whole frame on the flat path with partial repaint on.
    pub whole: u64,
    /// The surface takes no copies, so the frame was drawn whole into it.
    pub no_copy_surface: u64,
    /// Partial repaint was off.
    pub off: u64,
    /// The frame did not go through the flat path (ordered executor).
    pub not_flat: u64,
    /// Ordered frames that repainted only the changed region.
    pub ordered_partial: u64,
    /// Ordered frames that showed the retained scene again (nothing changed).
    pub ordered_reused: u64,
    /// Ordered frames drawn whole.
    pub ordered_whole: u64,
}

impl FlatDamageTally {
    pub(super) fn count(&mut self, state: iron_engine_core::scene::stats::FlatDamageState) {
        use iron_engine_core::scene::stats::FlatDamageState as S;
        let slot = match state {
            S::Partial => &mut self.partial,
            S::Whole(_) => &mut self.whole,
            S::NoCopySurface => &mut self.no_copy_surface,
            S::Off => &mut self.off,
            // NotUsed, and any state added later (the enum is non_exhaustive).
            _ => &mut self.not_flat,
        };
        *slot += 1;
    }

    /// One frame of the ordered executor, by what it did.
    pub(super) fn count_ordered(
        &mut self,
        stats: &iron_engine_core::scene::stats::CompositionStats,
    ) {
        self.not_flat += 1;
        if stats.scene_reused {
            self.ordered_reused += 1;
        } else if stats.partial_repaint {
            self.ordered_partial += 1;
        } else {
            self.ordered_whole += 1;
        }
    }
}

impl std::fmt::Display for FlatDamageTally {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "partial {}, whole {}, no-copy surface {}, off {}, not flat {}; ordered: partial {}, reused {}, whole {}",
            self.partial,
            self.whole,
            self.no_copy_surface,
            self.off,
            self.not_flat,
            self.ordered_partial,
            self.ordered_reused,
            self.ordered_whole
        )
    }
}

impl WinitApp {
    /// How the main window's frames were drawn so far.
    pub fn flat_damage_tally(&self) -> FlatDamageTally {
        self.flat_damage_tally
    }
}

/// Partial repaint state, with the debug tint from `IRON_SHOW_DAMAGE`.
pub(super) fn new_flat_damage() -> iron_gpu_wgpu::FlatDamage {
    let mut damage = iron_gpu_wgpu::FlatDamage::new();
    damage.set_show_damage(std::env::var_os("IRON_SHOW_DAMAGE").is_some_and(|v| v == "1"));
    damage
}

/// Partial repaint is on by default; `IRON_FLAT_DAMAGE=0` turns it
/// off and `IRON_FLAT_DAMAGE=1` on, whatever the app chose (field diagnosis
/// without a rebuild). Any other value leaves the app's choice.
pub(super) fn flat_damage_wanted(app: bool, env: Option<&std::ffi::OsStr>) -> bool {
    match env.and_then(std::ffi::OsStr::to_str) {
        Some("0") => false,
        Some("1") => true,
        _ => app,
    }
}

/// Whether partial repaint is on, on `family`, when the app does
/// not choose. On Windows it is on, where it was measured to save GPU time in
/// every case (9% to 78% less per frame). Off on the web, where the copy to the canvas
/// costs more than it saves (GPU time per frame doubled in Chrome), and on
/// the systems not measured yet (macOS, Linux, Android, iOS).
pub(super) fn flat_damage_default(family: crate::platform::OsFamily) -> bool {
    family == crate::platform::OsFamily::Windows
}

/// The default state: [`flat_damage_default`] on this system, unless
/// `IRON_FLAT_DAMAGE`.
pub(super) fn flat_damage_from_env() -> Option<iron_gpu_wgpu::FlatDamage> {
    flat_damage_for(flat_damage_default(iron_platform_detect::detect_family()))
}

fn flat_damage_for(app: bool) -> Option<iron_gpu_wgpu::FlatDamage> {
    flat_damage_wanted(app, std::env::var_os("IRON_FLAT_DAMAGE").as_deref()).then(new_flat_damage)
}

/// Deferred guardian releases run per frame; the rest wait for the next one.
const GUARDIAN_FRAME_BUDGET: usize = 32;

#[cfg(test)]
mod flat_damage_default_tests {
    use super::flat_damage_wanted;
    use std::ffi::OsStr;

    /// On by default where measured (Windows), off on the web; the
    /// environment variable wins both ways.
    #[test]
    fn partial_repaint_is_on_unless_turned_off() {
        use crate::platform::OsFamily;
        assert!(super::flat_damage_default(OsFamily::Windows));
        for family in [
            OsFamily::Web,
            OsFamily::MacOs,
            OsFamily::Linux,
            OsFamily::Android,
            OsFamily::Ios,
        ] {
            assert!(!super::flat_damage_default(family), "{family:?}");
        }
        assert!(flat_damage_wanted(true, None));
        assert!(!flat_damage_wanted(false, None));
        assert!(!flat_damage_wanted(true, Some(OsStr::new("0"))));
        assert!(flat_damage_wanted(false, Some(OsStr::new("1"))));
        assert!(flat_damage_wanted(true, Some(OsStr::new("yes"))));
    }
}

#[cfg(test)]
mod flat_damage_tally_tests {
    use super::FlatDamageTally;
    use iron_engine_core::scene::stats::{FlatDamageState, FlatWholeReason};

    /// The frames of each kind are counted, so a test can prove that
    /// partial repaint really ran (an app without telemetry, on Android).
    #[test]
    fn every_frame_kind_is_counted() {
        let mut tally = FlatDamageTally::default();
        tally.count(FlatDamageState::Partial);
        tally.count(FlatDamageState::Partial);
        tally.count(FlatDamageState::Whole(FlatWholeReason::NewTarget));
        tally.count(FlatDamageState::NoCopySurface);
        tally.count(FlatDamageState::Off);
        tally.count(FlatDamageState::NotUsed);
        assert_eq!(
            tally,
            FlatDamageTally {
                partial: 2,
                whole: 1,
                no_copy_surface: 1,
                off: 1,
                not_flat: 1,
                ..FlatDamageTally::default()
            }
        );
        assert_eq!(
            tally.to_string(),
            "partial 2, whole 1, no-copy surface 1, off 1, not flat 1; ordered: partial 0, reused 0, whole 0"
        );
    }

    /// Frames of the ordered executor are counted by what it did: only the
    /// changed region, the retained scene shown again, or the whole frame.
    #[test]
    fn ordered_frames_are_counted_by_outcome() {
        use iron_engine_core::scene::stats::CompositionStats;
        let mut tally = FlatDamageTally::default();
        let partial = CompositionStats {
            partial_repaint: true,
            ..CompositionStats::default()
        };
        let reused = CompositionStats {
            scene_reused: true,
            ..CompositionStats::default()
        };
        tally.count_ordered(&partial);
        tally.count_ordered(&reused);
        tally.count_ordered(&CompositionStats::default());
        tally.count_ordered(&CompositionStats::default());
        assert_eq!(
            (
                tally.ordered_partial,
                tally.ordered_reused,
                tally.ordered_whole
            ),
            (1, 1, 2)
        );
        assert_eq!(tally.not_flat, 4);
        assert!(tally
            .to_string()
            .ends_with("ordered: partial 1, reused 1, whole 2"));
    }
}
