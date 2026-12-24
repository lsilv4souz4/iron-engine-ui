//! Host telemetry (stage 11): connects the `TelemetryRecorder` of `iron-engine-core`
//! to the points every event and every frame already pass through (input, frame,
//! GPU initialization, recovery, warnings). Without telemetry each point costs
//! an `Option` test; with it, nothing runs while the window is idle.

use super::*;
use iron_engine_core::core::diagnostics::FrameCounters;
use iron_engine_core::core::telemetry::{
    Area, FrameCause, FrameWait, Milestone, Severity, TelemetryHit, TelemetryRecorder,
    TelemetryTarget,
};

/// Time spent blocked in the swapchain by one presented frame. Measured
/// around `get_current_texture` and `present`; reported to the telemetry so
/// the frame's CPU time excludes them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct FrameWaits {
    pub(crate) acquire: std::time::Duration,
    pub(crate) present: std::time::Duration,
}

/// GPU memory as one frame sees it: the logical tracker and the OS budget
/// the completion worker last sampled (no query here).
pub(crate) fn gpu_memory_sample(
    memory: &iron_gpu_wgpu::GpuMemoryTracker,
    governor: &iron_gpu_wgpu::GpuFrameGovernor,
) -> iron_engine_core::core::telemetry::TelemetryGpuMemory {
    use iron_gpu_wgpu::OsBudgetStatus as Status;
    let snapshot = memory.snapshot();
    let os = governor.stats().os_budget;
    iron_engine_core::core::telemetry::TelemetryGpuMemory {
        tracking: snapshot.tracking_enabled,
        live_bytes: snapshot.live_bytes,
        retained_bytes: snapshot.retained_bytes,
        pending_bytes: snapshot.pending_bytes,
        texture_bytes: snapshot
            .live_bytes_by_kind
            .get(iron_gpu_wgpu::GpuMemoryKind::ImageTexture as usize)
            .copied()
            .unwrap_or_default(),
        by_kind: snapshot.live_bytes_by_kind,
        os_status: match os.status {
            Status::Disabled => "disabled",
            Status::Pending => "pending",
            Status::Available => "available",
            Status::Unavailable => "unavailable",
            Status::Stale => "stale",
            Status::Invalid => "invalid",
        },
        os_usage_bytes: os.observation.os_local_usage_bytes,
        os_budget_bytes: os.observation.os_local_budget_bytes,
        under_pressure: os.under_pressure,
    }
}

/// Runs `f` and returns its result with the wall time it took.
pub(crate) fn timed<R>(f: impl FnOnce() -> R) -> (R, std::time::Duration) {
    let start = crate::HostInstant::now();
    let result = f();
    (result, start.elapsed())
}

impl WinitApp {
    /// Records this run into `telemetry` (see `iron_engine_core::core::telemetry`):
    /// input events with their target widget, frames with cause and engine
    /// work, startup milestones, GPU information, recovery steps and host
    /// warnings. Attaches a bounded [`UiDiagnostics`] when none is attached,
    /// because frames report their work through its counters. The
    /// application ends the session with [`TelemetryRecorder::finish`] (the
    /// host calls it when the main window is closed).
    pub fn with_telemetry(mut self, telemetry: TelemetryRecorder) -> Self {
        let family = crate::platform::shared().family;
        let runtime = if cfg!(target_arch = "wasm32") {
            "web"
        } else {
            "native"
        };
        telemetry.set_runtime(runtime, &format!("{family:?}"));
        let metrics = self.theme_manager.ui_metrics();
        telemetry.set_ui(
            metrics.text_scale(),
            &format!("{:?}", metrics.density()).to_lowercase(),
            self.theme_manager.is_dark(),
        );
        if self.diagnostics.is_none() {
            self = self.with_diagnostics(UiDiagnostics::new(1024));
        }
        crate::log::set_telemetry_tap(Some(telemetry.clone()));
        // Every UI timer fire (deadline and start of its job on
        // the conductor clock) goes to the `timers` section. Called only
        // when a timer fires: nothing at rest.
        let timers = telemetry.clone();
        self.conductor.set_timer_observer(Some(Arc::new(
            move |fire: &iron_engine_runtime::conductor::timer::TimerFire| {
                timers.record_timer_fire(fire);
            },
        )));
        telemetry.set_timer_wake_source(self.timer_wake_source());
        // Rules version 3: a click is a press and release within the host's
        // drag threshold, and rest frames name the widgets whose tick asked
        // for them (one `Cell` read per tick when telemetry is off).
        telemetry.set_click_slop(self.interaction_manager.drag_threshold_dp);
        iron_engine_core::core::dirty::set_tick_owner_tracking(true);
        // And the posted job or host redraw request that woke them.
        iron_engine_runtime::conductor::set_job_origin_tracking(true);
        self.telemetry = Some(telemetry);
        // A run that is measured also says when the UI thread hung.
        iron_engine_runtime::observe::watch_hangs(true);
        self
    }

    /// Widget types whose tick kept animating in this host step, for the
    /// owner of the next frame (telemetry only).
    pub(super) fn telemetry_tick_owners(&mut self, host: &[&'static str], visited: bool) {
        if self.animation_holders.is_some() {
            let owners = iron_engine_core::core::dirty::take_tick_owners();
            #[cfg(feature = "inspector")]
            self.inspector_note_tick_owners(&owners);
            if let Some(t) = &self.telemetry {
                t.note_tick_owners(&owners);
            }
            let mut holders = owners;
            holders.extend_from_slice(host);
            // A step that only waits for its turn on the display visits
            // nobody: who asked in the last visit is still the answer.
            if visited {
                self.animation_holders = Some(holders);
            }
            return;
        }
        #[cfg(feature = "inspector")]
        if self.inspector_enabled() {
            let owners = iron_engine_core::core::dirty::take_tick_owners();
            self.inspector_note_tick_owners(&owners);
            if let Some(t) = &self.telemetry {
                t.note_tick_owners(&owners);
            }
            return;
        }
        if let Some(t) = &self.telemetry {
            t.note_tick_owners(&iron_engine_core::core::dirty::take_tick_owners());
        }
    }

    /// Fingerprint of the main window's scene buffers for the open frame
    /// (telemetry only): tells a frame that changed the picture from one
    /// that reproduced the previous frame.
    pub(super) fn telemetry_fingerprint(&self) {
        let Some(t) = &self.telemetry else {
            return;
        };
        let mut print = iron_engine_core::core::telemetry::FrameFingerprint::new();
        print.instances(&self.instances);
        print.text(&self.text_commands);
        print.instances(&self.overlay_instances);
        print.text(&self.overlay_text);
        // Opacity, effects, materials, textures and vectors are only in
        // the commands of the ordered scene.
        print.value(iron_engine_core::scene::digest::scene_hash(
            &self.scene_commands,
        ));
        print.value(u64::from(self.width) << 32 | u64::from(self.height));
        print.value(u64::from(self.scale_factor.to_bits()));
        print.value(self.theme_manager.revision());
        t.frame_fingerprint(print.finish());
    }

    /// The pointer left the main window: the hover span ends there.
    pub(super) fn telemetry_pointer_left(&mut self) {
        let Some(t) = &self.telemetry else {
            return;
        };
        self.telemetry_hover = None;
        t.hover_changed(None);
    }

    /// What wakes the loop at a timer deadline, for the telemetry.
    pub(super) fn timer_wake_source(&self) -> &'static str {
        if self.timer_arm.is_some() {
            "set_timeout"
        } else {
            "wait_until"
        }
    }

    /// The recorder attached with [`with_telemetry`](Self::with_telemetry).
    pub fn telemetry(&self) -> Option<&TelemetryRecorder> {
        self.telemetry.as_ref()
    }

    pub(super) fn telemetry_counters(&self) -> Option<FrameCounters> {
        self.diagnostics.as_ref().map(UiDiagnostics::frame_counters)
    }

    /// Describes a main-window widget (type, role, label) for a record.
    pub(super) fn telemetry_target(&self, id: Option<WidgetId>) -> Option<TelemetryTarget> {
        TelemetryTarget::resolve(self.root_widget.as_deref()?, id?, &self.box_map)
    }

    /// Keyboard focus moved since the last record: one focus event.
    fn telemetry_focus(&mut self, by_keyboard: bool) {
        let focused = self.interaction_manager.focused_widget;
        if self.telemetry.is_none() || focused == self.telemetry_focus {
            return;
        }
        self.telemetry_focus = focused;
        if let Some(t) = &self.telemetry {
            t.focus_changed(self.telemetry_target(focused), by_keyboard);
        }
    }

    /// A press or release in the main window, after the widgets handled it.
    pub(super) fn telemetry_pointer_button(
        &mut self,
        pressed: bool,
        button: u8,
        response: EventResponse,
    ) {
        let Some(t) = &self.telemetry else {
            return;
        };
        let pos = self.last_cursor_logical;
        let hit = InteractionManager::hit_test(&self.hit_boxes, pos).map(|h| h.id);
        // What was under the pointer, for the evidence of a dead
        // click or a rage burst (one tree walk per press or release).
        let chain = self
            .root_widget
            .as_deref()
            .map(|root| TelemetryHit::chain(root, &self.hit_boxes, &self.box_map, pos))
            .unwrap_or_default();
        t.pointer_button_with_chain(
            pressed,
            button,
            [pos.x, pos.y],
            self.telemetry_target(hit),
            response != EventResponse::Ignored,
            chain,
        );
        self.telemetry_focus(false);
    }

    /// A pointer move in the main window: aggregated, plus one hover record
    /// when the hovered widget changed.
    pub(super) fn telemetry_pointer_moved(&mut self, changed: bool) {
        let Some(t) = &self.telemetry else {
            return;
        };
        let pos = self.last_cursor_logical;
        t.pointer_moved([pos.x, pos.y], changed);
        let hovered = self.interaction_manager.hovered_widget;
        if hovered != self.telemetry_hover {
            self.telemetry_hover = hovered;
            t.hover_changed(self.telemetry_target(hovered));
        }
    }

    pub(super) fn telemetry_wheel(&self, dx: f32, dy: f32, target: WidgetId, handled: bool) {
        if let Some(t) = &self.telemetry {
            t.wheel(dx, dy, self.telemetry_target(Some(target)), handled);
        }
    }

    /// A key press (legacy key code; only its category is kept).
    pub(super) fn telemetry_key(&mut self, key_code: u32, ctrl: bool, alt: bool, handled: bool) {
        let Some(t) = &self.telemetry else {
            return;
        };
        let target = self.telemetry_target(self.interaction_manager.focused_widget);
        t.key_down(key_code, ctrl, alt, target, handled);
        self.telemetry_focus(true);
    }

    /// Committed text: only its length is recorded.
    pub(super) fn telemetry_text(&mut self, chars: usize, handled: bool) {
        let Some(t) = &self.telemetry else {
            return;
        };
        let target = self.telemetry_target(self.interaction_manager.focused_widget);
        t.ime_commit(chars, target, handled);
        self.telemetry_focus(true);
    }

    /// An assistive-technology action on `target`.
    pub(super) fn telemetry_accessibility(&mut self, target: Option<WidgetId>, handled: bool) {
        let Some(t) = &self.telemetry else {
            return;
        };
        t.accessibility_action(self.telemetry_target(target), handled);
        self.telemetry_focus(false);
    }

    pub(super) fn telemetry_cause(&self, cause: FrameCause) {
        if let Some(t) = &self.telemetry {
            t.note_cause(cause);
        }
    }

    pub(super) fn telemetry_issue(&self, severity: Severity, code: &'static str, message: &str) {
        if let Some(t) = &self.telemetry {
            t.record_issue(severity, Area::Stability, code, message);
        }
    }

    pub(super) fn telemetry_mark(&self, milestone: Milestone) {
        if let Some(t) = &self.telemetry {
            t.mark(milestone);
        }
    }

    /// Size and scale of the main window, as the recorder reports them.
    pub(super) fn telemetry_window(&self) {
        if let Some(t) = &self.telemetry {
            t.set_window(self.width, self.height, self.scale_factor);
        }
    }

    pub(super) fn telemetry_frame_begin(&self) {
        self.observe_frame_begin();
        if let Some(t) = &self.telemetry {
            t.frame_begin(self.telemetry_counters());
        }
    }

    pub(super) fn telemetry_frame_end(&self) {
        self.observe_frame_end("redraw");
        if let Some(t) = &self.telemetry {
            t.frame_end(self.telemetry_counters());
        }
    }

    /// Ends the frame of a secondary window drawn by `render_frame` if it reached the
    /// GPU (the submit counter moved since `submits_before`), aborts it otherwise.
    pub(super) fn telemetry_frame_settle(&self, submits_before: Option<u64>, waits: FrameWaits) {
        self.observe_frame_end_of("redraw", false);
        let Some(t) = &self.telemetry else {
            return;
        };
        let counters = self.telemetry_counters();
        if counters.map(|c| c.submits) > submits_before {
            t.frame_wait(FrameWait::Acquire, waits.acquire);
            t.frame_wait(FrameWait::Present, waits.present);
            t.frame_end(counters);
        } else {
            t.frame_abort();
        }
    }

    /// Adapter description for the session, once the device is open.
    pub(super) fn telemetry_gpu(&self, opened: &OpenedDevice) {
        if let Some(t) = &self.telemetry {
            let class = self.gpu_profile.map(|p| format!("{:?}", p.class));
            t.set_gpu(opened.describe(class.unwrap_or_default()));
        }
    }

    /// What the GPU backend installation tells the telemetry:
    /// whether GPU time can be measured, the surface configuration, the
    /// creation time of the flat pipelines and, without OS numbers, why.
    pub(super) fn telemetry_gpu_install(&self, gpu: &RenderDevice) {
        let Some(t) = &self.telemetry else {
            return;
        };
        let web = cfg!(target_arch = "wasm32");
        let timing = gpu.timing_support();
        let source = if web {
            "webgpu_timestamp_query"
        } else {
            "timestamp_query"
        };
        t.set_gpu_timing(timing.supported, source, timing.reason.as_deref());
        let max_frames = self.gpu_governor.policy().max_frames_in_flight;
        if let Some(surface) = self.surface.describe(gpu, max_frames) {
            t.set_surface(surface);
        }
        let context = self.pipeline_context();
        for timing in gpu.creation_timings() {
            t.pipeline_created(timing.name, context, timing.shader_ms, timing.pipeline_ms);
        }
        let note = if web {
            Some("the browser does not expose GPU memory counters; only the tracker logical memory")
        } else if self.os_memory_policy.is_none() {
            Some("the system does not report a per-process video memory budget")
        } else {
            None
        };
        t.set_gpu_memory_note(note);
    }

    /// Collects the GPU timestamp results that completed since the last
    /// host step (both paths) and hands them to the telemetry, tagged, and
    /// to the diagnostics. Runs in `about_to_wait`, which only happens when
    /// an event (often the completion worker's wake) arrived: nothing at rest.
    pub(super) fn drain_gpu_timings(&self) {
        let Some(gpu) = self.gpu.as_ref().filter(|_| {
            self.telemetry.is_some()
                || self.diagnostics.is_some()
                || iron_engine_runtime::observe::global().is_enabled()
        }) else {
            return;
        };
        let mut samples = self.surface.drain_gpu_samples();
        samples.extend(gpu.drain_gpu_samples());
        self.observe_gpu(&samples);
        if let Some(t) = &self.telemetry {
            if !samples.is_empty() {
                t.gpu_timings(samples.iter().map(|s| (s.tag, s.elapsed_ns / 1.0e6)));
                let mut total = iron_engine_core::core::telemetry::TelemetryGpuProfiler::default();
                let counters = gpu
                    .gpu_profile_counters()
                    .into_iter()
                    .chain(self.surface.gpu_profile_counters());
                for c in counters {
                    total.encoded += c.encoded;
                    total.capacity_dropped += c.capacity_dropped;
                    total.readback_errors += c.readback_errors;
                    total.invalid_timestamps += c.invalid_timestamps;
                    total.history_dropped += c.history_dropped;
                }
                t.set_gpu_profiler(total);
            }
        }
        if let (Some(d), Some(window)) = (&self.diagnostics, &self.window) {
            d.record_gpu(host_id(window.id()), samples);
        }
        if let Some(d) = &self.diagnostics {
            for window in self.secondary_windows.values() {
                d.record_gpu(host_id(window.id), window.surface.drain_gpu_samples());
            }
        }
    }

    /// `startup` for the first GPU generation, `recovery` afterwards.
    pub(super) fn pipeline_context(&self) -> &'static str {
        if self.gpu_recovery.snapshot().generation > 1 {
            "recovery"
        } else {
            "startup"
        }
    }

    /// Theme, text scale or density changed: the recorder notes the new
    /// values and the next frame's cause.
    pub(super) fn telemetry_theme(&self) {
        if let Some(t) = &self.telemetry {
            let metrics = self.theme_manager.ui_metrics();
            t.set_ui(
                metrics.text_scale(),
                &format!("{:?}", metrics.density()).to_lowercase(),
                self.theme_manager.is_dark(),
            );
            t.note_cause(FrameCause::Theme);
        }
    }

    /// The main window was closed by the person: ends the session.
    pub(super) fn telemetry_finish(&self, reason: &str) {
        if let Some(t) = &self.telemetry {
            t.finish(reason);
        }
    }
}

/// Why the pipelines `names` were made while a frame was drawn. A rebuild
/// makes the shapes' pipeline again; without it, inside an executor that was
/// already there, a scene needed the renderer for the first time.
pub(super) fn executor_context(
    had_executor: bool,
    mut names: impl Iterator<Item = &'static str>,
) -> &'static str {
    if !had_executor {
        "ordered"
    } else if names.any(|name| name == "ordered_sdf") {
        "rebuild"
    } else {
        "first_use"
    }
}

#[cfg(test)]
mod tests {
    use super::executor_context;

    #[test]
    fn a_renderer_made_on_demand_is_not_a_rebuild() {
        let context = |had, names: &[&'static str]| executor_context(had, names.iter().copied());
        assert_eq!(context(false, &["ordered_sdf", "vector"]), "ordered");
        assert_eq!(context(true, &["vector"]), "first_use");
        assert_eq!(
            context(true, &["material_blur", "ordered_sdf", "ordered_text"]),
            "rebuild"
        );
    }
}
