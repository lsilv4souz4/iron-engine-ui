//! Feeds the unified observer ([`iron_engine_runtime::observe::global`]): frames, user
//! actions, conductor queues, GPU time, process CPU and guardian failures.
//!
//! Every entry point returns at once while the observer is off, so a host
//! that never turns it on pays one relaxed atomic load per call site.

use std::cell::Cell;

use iron_engine_runtime::observe::{
    global, ActionRecord, Area, FrameRecord, Issue, QueueSample, Severity,
};

use super::*;

/// Process and queue sampling period while observing.
const SAMPLE_PERIOD_MS: f64 = 250.0;

/// Host-side bookkeeping for the observer.
#[derive(Debug, Default)]
pub(crate) struct ObserveState {
    frame_start: Cell<Option<f64>>,
    /// A user action waiting for the frame that shows it: kind, received,
    /// handled.
    action: Cell<Option<(&'static str, f64, f64)>>,
    last_sample: Cell<f64>,
    /// The main window came back and its first frame is not out yet.
    shown_at: Cell<Option<f64>>,
    guardian_hooked: Cell<bool>,
    /// CPU phases of the frame being built, in ms (the tick runs
    /// before the redraw and adds up until the frame that shows it).
    layout_ms: Cell<f64>,
    paint_ms: Cell<f64>,
    tick_ms: Cell<f64>,
}

impl ObserveState {
    /// Layout and paint CPU time of the scene just built for the frame (two
    /// stores: cheaper than asking whether the observer is on). The frame has
    /// one main scene: a scene built for a frame that never ended (surface
    /// lost or outdated) is replaced, not added to the next one.
    pub(super) fn add_scene(&self, layout_ms: f64, paint_ms: f64) {
        self.layout_ms.set(layout_ms);
        self.paint_ms.set(paint_ms);
    }

    /// The main window is on screen again: its next frame ends
    /// `window.show`.
    pub(super) fn note_shown(&self) {
        if global().is_enabled() {
            self.shown_at
                .set(Some(iron_engine_runtime::observe::now_ms()));
        }
    }

    /// CPU time of an animation tick, counted in the next frame.
    pub(super) fn add_tick(&self, tick_ms: f64) {
        self.tick_ms.set(self.tick_ms.get() + tick_ms);
    }

    /// Takes the phases of the frame being built: (layout, paint, tick) in ms.
    pub(super) fn take_phases(&self) -> (f64, f64, f64) {
        (
            self.layout_ms.take(),
            self.paint_ms.take(),
            self.tick_ms.take(),
        )
    }
}

/// The user action an event is, if any: discrete presses only, not moves.
pub(super) fn action_kind(event: &WindowEvent) -> Option<&'static str> {
    use winit::event::ElementState::Pressed;
    match event {
        WindowEvent::MouseInput { state: Pressed, .. } => Some("click"),
        WindowEvent::KeyboardInput { event, .. } if event.state == Pressed => Some("key"),
        WindowEvent::MouseWheel { .. } => Some("scroll"),
        WindowEvent::Touch(t) if t.phase == winit::event::TouchPhase::Started => Some("touch"),
        _ => None,
    }
}

impl WinitApp {
    /// Records that a user action arrived and was handled.
    pub(super) fn observe_action(&self, kind: &'static str, received_ms: f64) {
        if !global().is_enabled() {
            return;
        }
        self.observe.action.set(Some((
            kind,
            received_ms,
            iron_engine_runtime::observe::now_ms(),
        )));
    }

    pub(super) fn observe_frame_begin(&self) {
        if global().is_enabled() {
            self.observe
                .frame_start
                .set(Some(iron_engine_runtime::observe::now_ms()));
        }
    }

    /// Ends the frame: frame record, the pending action, and the periodic
    /// process and queue samples.
    pub(super) fn observe_frame_end(&self, cause: &'static str) {
        self.observe_frame_end_of(cause, true);
    }

    /// Ends a frame; `main` is false for a secondary window, whose frame
    /// leaves the main window's phase times to the main frame.
    pub(super) fn observe_frame_end_of(&self, cause: &'static str, main: bool) {
        let observer = global();
        let (layout_ms, paint_ms, tick_ms) = if main {
            self.observe.take_phases()
        } else {
            (0.0, 0.0, 0.0)
        };
        if !observer.is_enabled() {
            self.observe.frame_start.set(None);
            return;
        }
        let now = iron_engine_runtime::observe::now_ms();
        if main {
            if let Some(shown) = self.observe.shown_at.take() {
                observer.duration("window.show", now - shown);
            }
        }
        if let Some(start) = self.observe.frame_start.take() {
            observer.frame(FrameRecord {
                start_ms: start,
                end_ms: now,
                cpu_layout_ms: layout_ms,
                cpu_paint_ms: paint_ms,
                cpu_tick_ms: tick_ms,
                submit_ms: Some(now),
                present_ms: None,
                cause,
            });
            observer.span("main", "frame", 0, start, now);
        }
        if let Some((kind, received_ms, handled_ms)) = self.observe.action.take() {
            observer.action(ActionRecord {
                kind,
                received_ms,
                handled_ms,
                frame_submitted_ms: Some(now),
                presented_ms: None,
            });
        }
        self.observe_hook_guardian();
        if now - self.observe.last_sample.get() >= SAMPLE_PERIOD_MS {
            self.observe.last_sample.set(now);
            self.observe_sample(now);
        }
    }

    /// One drain of the UI-thread queue.
    pub(super) fn observe_drain(&self, started_ms: f64, ran: usize, remaining: usize) {
        let observer = global();
        if !observer.is_enabled() {
            return;
        }
        let now = iron_engine_runtime::observe::now_ms();
        observer.drain(
            now,
            u32::try_from(ran).unwrap_or(u32::MAX),
            u32::try_from(remaining).unwrap_or(u32::MAX),
            now - started_ms,
        );
        if ran > 0 {
            observer.span("main", "drain", 0, started_ms, now);
        }
    }

    /// GPU time of the frames whose timestamps completed.
    pub(super) fn observe_gpu(&self, samples: &[iron_engine_core::scene::stats::GpuTimingSample]) {
        let observer = global();
        if !observer.is_enabled() {
            return;
        }
        let now = iron_engine_runtime::observe::now_ms();
        let snapshot = self.gpu_memory.snapshot();
        let os = self.gpu_governor.stats().os_budget;
        let budget = os.local_limit_bytes;
        for sample in samples {
            observer.sample_gpu(
                now,
                Some(sample.elapsed_ns / 1.0e6),
                Some(snapshot.live_bytes),
                budget,
            );
        }
        if samples.is_empty() {
            observer.sample_gpu(now, None, Some(snapshot.live_bytes), budget);
        }
        if snapshot.tracking_enabled {
            use iron_gpu_wgpu::GpuMemoryKind as K;
            let kind = |k: K| {
                snapshot
                    .live_bytes_by_kind
                    .get(k as usize)
                    .copied()
                    .unwrap_or(0)
            };
            observer.sample_gpu_memory_parts(iron_engine_runtime::observe::GpuMemoryParts {
                app_textures: kind(K::ImageTexture),
                // The persistent frame of partial repaint too.
                offscreen_targets: kind(K::MaterialTexture) + kind(K::FrameTexture),
                glyph_atlas: kind(K::GlyphAtlas),
                buffers: kind(K::VertexBuffer)
                    + kind(K::UniformBuffer)
                    + kind(K::UploadBuffer)
                    + kind(K::ProfilingBuffer),
            });
        }
    }

    fn observe_sample(&self, now: f64) {
        let observer = global();
        let process = &crate::platform::shared().process;
        let cpu = process.cpu_time().map(|d| d.as_secs_f64() * 1000.0);
        observer.sample_process(now, cpu, process.resident_bytes(), None);
        let stats = iron_engine_runtime::conductor::executor_stats();
        for (name, s) in [("io", stats.io), ("compute", stats.compute)] {
            observer.queue(QueueSample {
                name,
                now_ms: now,
                depth: s.queued,
                capacity: None,
                enqueued_total: s.submitted,
                completed_total: s.completed + s.cancelled,
                dropped_total: s.rejected,
                panicked_total: s.panicked,
                active_workers: u32::try_from(s.running).unwrap_or(u32::MAX),
                max_workers: u32::try_from(s.max_threads).unwrap_or(u32::MAX),
                wait_p95_ms: s
                    .queue_wait
                    .percentile(95.0)
                    .map(|d| d.as_secs_f64() * 1000.0),
            });
        }
    }

    /// Guardian failures become observer issues (once per UI thread).
    fn observe_hook_guardian(&self) {
        if self.observe.guardian_hooked.replace(true) {
            return;
        }
        iron_engine_runtime::guardian::on_failure(|failure| {
            global().issue(Issue {
                at_ms: iron_engine_runtime::observe::now_ms(),
                severity: Severity::Error,
                area: Area::Failure,
                code: "component_failure",
                message: format!("{}: {}", failure.label, failure.message),
            });
        });
    }
}

/// The host's monotonic clock for the observer, so every target (wasm32
/// included) stamps events on the same time base as the frames.
pub(super) fn clock_ms() -> f64 {
    static BASE: std::sync::OnceLock<iron_engine_core::time::Instant> = std::sync::OnceLock::new();
    BASE.get_or_init(iron_engine_core::time::Instant::now)
        .elapsed()
        .as_secs_f64()
        * 1000.0
}

/// The live observer panel (Ctrl/Cmd+Shift+D), kept outside the app's
/// tree: the root stays what the application gave the host.
pub(crate) struct HudSlot {
    widget: Box<dyn Widget>,
    handle: iron_components::widgets::ObserveHudHandle,
    engine: iron_engine_core::layout::LayoutEngine,
    /// The host turned the observer on for the panel (and turns it off again).
    enabled_by_hud: bool,
    instances: Vec<iron_engine_core::scene::instance::GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    overlay_instances: Vec<iron_engine_core::scene::instance::GpuPrimitiveInstance>,
    overlay_text: Vec<TextDrawCommand>,
    hits: Vec<iron_engine_core::core::interaction::WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
    raised: iron_engine_core::core::widget::RaisedStack,
}

impl std::fmt::Debug for HudSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HudSlot")
            .field("open", &self.handle.is_open())
            .finish_non_exhaustive()
    }
}

impl WinitApp {
    /// `true` while the observer panel is open.
    pub fn observe_hud_open(&self) -> bool {
        self.observe_hud
            .as_ref()
            .is_some_and(|h| h.handle.is_open())
    }

    /// Opens or closes the observer panel. Opening turns the observer on if
    /// it was off; closing turns it off again in that case.
    pub fn toggle_observe_hud(&mut self) {
        let slot = self.observe_hud.get_or_insert_with(|| {
            let hud = iron_components::widgets::ObserveHud::new(global().clone());
            let handle = hud.handle();
            HudSlot {
                widget: Box::new(hud),
                handle,
                engine: iron_engine_core::layout::LayoutEngine::new(),
                enabled_by_hud: false,
                instances: Vec::new(),
                text: Vec::new(),
                overlay_instances: Vec::new(),
                overlay_text: Vec::new(),
                hits: Vec::new(),
                boxes: HashMap::new(),
                raised: Default::default(),
            }
        });
        let open = !slot.handle.is_open();
        if open && !global().is_enabled() {
            global().set_enabled(true);
            slot.enabled_by_hud = true;
        }
        if !open && std::mem::take(&mut slot.enabled_by_hud) {
            global().set_enabled(false);
        }
        slot.handle.set_open(open);
        self.main_tick_pending = true;
        self.redraw_invalidated = true;
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
    }

    /// Ctrl/Cmd+Shift+D toggles the panel; Escape closes it.
    pub(super) fn observe_shortcut(&mut self, key: &winit::keyboard::Key) -> bool {
        use winit::keyboard::{Key, NamedKey};
        let mods = self.event_modifiers();
        let chord = mods.ctrl && mods.shift;
        match key {
            Key::Character(s) if chord && s.eq_ignore_ascii_case("d") => {
                self.toggle_observe_hud();
                true
            }
            Key::Named(NamedKey::Escape) if self.observe_hud_open() => {
                self.toggle_observe_hud();
                true
            }
            _ => false,
        }
    }

    /// Ticks the panel; `true` while it refreshes.
    pub(super) fn tick_observe_hud(&mut self, dt: f32) -> bool {
        match &mut self.observe_hud {
            Some(slot) if slot.handle.is_open() => {
                iron_engine_core::core::widget::tick_child(slot.widget.as_mut(), dt)
            }
            _ => false,
        }
    }

    /// Paints the open panel on top of the frame (its own layout, appended
    /// to the overlay like the inspector).
    pub(super) fn paint_observe_hud(&mut self, width: f32, height: f32) {
        let Some(slot) = &mut self.observe_hud else {
            return;
        };
        if !slot.handle.is_open() {
            return;
        }
        let ctx = CssContext::new(width, height).with_scale_factor(self.scale_factor);
        let mut output = iron_engine_core::core::widget::RenderOutput::new(
            &mut slot.instances,
            &mut slot.text,
            &mut slot.overlay_instances,
            &mut slot.overlay_text,
            &mut slot.hits,
            &mut slot.boxes,
        );
        output.swap_raised(&mut slot.raised);
        render_widget_tree(
            &mut slot.widget,
            &mut slot.engine,
            &ctx,
            &self.theme_manager,
            width,
            height,
            &mut output,
        );
        output.swap_raised(&mut slot.raised);
        let start_instances = self.overlay_instances.len();
        let start_text = self.overlay_text.len();
        for (instances, text) in [
            (&slot.instances, &slot.text),
            (&slot.overlay_instances, &slot.overlay_text),
        ] {
            self.overlay_instances.extend_from_slice(instances);
            self.overlay_text.extend_from_slice(text);
        }
        iron_gpu_wgpu::scene::append_paint(
            &mut self.scene_commands,
            self.overlay_instances.get(start_instances..).unwrap_or(&[]),
            self.overlay_text.get(start_text..).unwrap_or(&[]),
        );
    }
}
