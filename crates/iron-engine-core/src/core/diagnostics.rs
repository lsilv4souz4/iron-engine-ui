//! Opt-in, bounded timings. No text, keys, file paths or widget values are stored.
//! `submitted` is a CPU queue-submit milestone, never physical presentation.
use crate::core::host_window::HostWindowId;
use crate::time::Instant;
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Class of an input event, used to group latency samples.
pub enum InputClass {
    /// Mouse or touch pointer events.
    Pointer,
    /// Key press and release events.
    Keyboard,
    /// IME composition and committed text.
    TextComposition,
    /// Scroll wheel events.
    Wheel,
    /// Focus change events.
    Focus,
}

#[derive(Debug, Clone)]
/// Milestones of one input event, from receipt to GPU submit.
pub struct InputTiming {
    /// Sequential id of the event.
    pub event_id: u64,
    /// Window that received the event.
    pub window: HostWindowId,
    /// Destination viewport for a cross-window interaction; source stays in `window`.
    pub rendered_window: HostWindowId,
    /// Input class of the event.
    pub class: InputClass,
    /// When the event was received.
    pub received: Instant,
    /// When the event was dispatched to the widgets.
    pub dispatched: Option<Instant>,
    /// When a redraw was requested for the event.
    pub redraw_requested: Option<Instant>,
    /// When the frame that shows the event started.
    pub frame_started: Option<Instant>,
    /// When the scene for that frame was built.
    pub scene_built: Option<Instant>,
    /// When the frame was submitted to the GPU queue.
    pub submitted: Option<Instant>,
}
impl InputTiming {
    /// Time from receipt to submit, if the event was submitted.
    pub fn receive_to_submit(&self) -> Option<Duration> {
        self.submitted
            .map(|s| s.saturating_duration_since(self.received))
    }
}

#[derive(Debug)]
struct Store {
    dispatching: Vec<u64>,
    pending: HashMap<HostWindowId, Vec<u64>>,
    frames: VecDeque<FrameTiming>,
    gpu: VecDeque<GpuFrameTiming>,
    waits: VecDeque<AcquireWait>,
    redraws: u64,
    frame_count: u64,
    submit_count: u64,
    unchanged_count: u64,
    work: WorkCounters,
    samples: VecDeque<InputTiming>,
    capacity: usize,
    next_id: u64,
    dropped: u64,
}

impl Store {
    fn sample_mut(&mut self, id: u64) -> Option<&mut InputTiming> {
        let first = self.samples.front()?.event_id;
        let offset = usize::try_from(id.checked_sub(first)?).ok()?;
        self.samples.get_mut(offset).filter(|e| e.event_id == id)
    }
    fn visit_pending(
        &mut self,
        window: HostWindowId,
        mut visit: impl FnMut(&mut InputTiming) -> bool,
    ) {
        if let Some(mut ids) = self.pending.remove(&window) {
            ids.retain(|id| self.sample_mut(*id).is_some_and(&mut visit));
            if !ids.is_empty() {
                self.pending.insert(window, ids);
            }
        }
    }
    fn evict_event(&mut self, event: InputTiming) {
        self.dispatching.retain(|id| *id != event.event_id);
        let empty = self
            .pending
            .get_mut(&event.rendered_window)
            .is_some_and(|ids| {
                ids.retain(|id| *id != event.event_id);
                ids.is_empty()
            });
        if empty {
            self.pending.remove(&event.rendered_window);
        }
    }
}

/// CPU milestones for every frame, including animations without new input.
/// `present_called` means the presentation API returned, not pixels on screen.
#[derive(Debug, Clone)]
pub struct FrameTiming {
    /// Window of the frame.
    pub window: HostWindowId,
    /// When the frame started.
    pub started: Instant,
    /// When the scene was built.
    pub scene_built: Option<Instant>,
    /// When the frame was submitted to the GPU queue.
    pub submitted: Option<Instant>,
    /// When present was called; not the physical display time.
    pub present_called: Option<Instant>,
    /// Ordered compositor work, when this viewport uses the library compositor.
    pub composition: Option<crate::scene::CompositionStats>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
/// Frame-level counters since the diagnostics were created.
pub struct FrameCounters {
    /// Redraw requests received.
    pub redraw_requests: u64,
    /// Frames started.
    pub frames: u64,
    /// Frames submitted to the GPU queue.
    pub submits: u64,
    /// Frames not drawn because the window already showed the same.
    pub unchanged: u64,
    /// CPU work the engine performed, independent of GPU admission. A static
    /// screen with no visual change must leave every field unchanged.
    pub work: WorkCounters,
    /// Nanoseconds the reactive graph of the UI thread spent running
    /// effects (graph timing is on while frame diagnostics are attached). A
    /// time, not a count: kept out of `work`, whose fields are exact.
    pub reactive_ns: u64,
}

/// Engine work counters, recorded only while diagnostics are attached.
/// They measure what the host recomputed, not GPU or display activity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkCounters {
    /// Calls to the widget layout pipeline (one per rendered viewport frame).
    pub layout_calls: u64,
    /// layout solves inside those calls; stabilization may need several.
    pub layout_solves: u64,
    /// Root `tick` calls that reported an active animation.
    pub active_ticks: u64,
    /// Semantic tree rebuilds for accessibility.
    pub accessibility_rebuilds: u64,
    /// UTF-8 bytes carried by emitted text draw commands; a proxy for text
    /// copied per frame.
    pub text_bytes_emitted: u64,
    /// Whole-tree `set_wakeup_notifier` traversals. Bound at mount and after
    /// structural changes only, never per host iteration.
    pub wake_binds: u64,
    /// Retained-layout work (nodes synced, re-laid out, measured, painted
    /// and layout solves run or skipped), summed over the host's layout passes.
    pub layout: crate::layout::LayoutStats,
    /// Frames that painted without running layout at all (the retained
    /// tree was clean). Not counted in `layout_calls`.
    /// Retained paint (see `core::paint_cache`), summed over windows.
    pub paint: crate::core::paint_cache::PaintStats,
    /// Layout passes reused without being recomputed.
    pub layout_reused: u64,
    /// Scene builds (paint traversals of a window tree).
    pub scene_builds: u64,
    /// Host iterations that walked the tree with `tick`.
    pub host_ticks: u64,
    /// Widgets whose `tick` ran / were skipped as idle (scheduler).
    pub widget_ticks: u64,
    /// Widget ticks skipped because the widget was idle.
    pub widget_ticks_skipped: u64,
    /// Pointer moves resolved by hit-testing.
    pub pointer_moves: u64,
    /// Pointer moves that reached a widget through event dispatch.
    pub pointer_dispatches: u64,
    /// Tree walks that asked for an active pointer capture.
    pub capture_queries: u64,
    /// Work of the reactive graph of the UI thread.
    pub reactive: ReactiveWork,
}

/// What the reactive graph did ([`crate::core::graph::stats`]).
/// A static screen leaves it unchanged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReactiveWork {
    /// Writes that reached an observer or listener.
    pub writes: u64,
    /// Computed closures that ran.
    pub computed_runs: u64,
    /// Effect bodies that ran.
    pub effect_runs: u64,
}

impl ReactiveWork {
    /// The graph counters of the calling thread now.
    pub fn now() -> Self {
        let stats = crate::core::graph::stats();
        Self {
            writes: stats.writes,
            computed_runs: stats.computed_runs,
            effect_runs: stats.effect_runs,
        }
    }
    /// Field-wise difference.
    pub fn since(self, earlier: Self) -> Self {
        Self {
            writes: self.writes.saturating_sub(earlier.writes),
            computed_runs: self.computed_runs.saturating_sub(earlier.computed_runs),
            effect_runs: self.effect_runs.saturating_sub(earlier.effect_runs),
        }
    }
}

impl WorkCounters {
    /// The work actually done: the same counters with the "skipped" ones (work
    /// avoided) zeroed. A static screen must equal `Default` here.
    pub fn performed(self) -> Self {
        Self {
            widget_ticks_skipped: 0,
            paint: crate::core::paint_cache::PaintStats {
                widgets_reused: 0,
                instances_copied: 0,
                text_copied: 0,
                bytes_copied: 0,
                frames_skipped: 0,
                subtrees_reused: 0,
                widgets_culled: 0,
                ..self.paint
            },
            layout_reused: 0,
            layout: crate::layout::LayoutStats {
                frames_reused: 0,
                ..self.layout
            },
            ..self
        }
    }

    /// Field-wise difference, for measuring an interval between two snapshots.
    pub fn since(self, earlier: Self) -> Self {
        Self {
            layout_calls: self.layout_calls.saturating_sub(earlier.layout_calls),
            layout_solves: self.layout_solves.saturating_sub(earlier.layout_solves),
            active_ticks: self.active_ticks.saturating_sub(earlier.active_ticks),
            accessibility_rebuilds: self
                .accessibility_rebuilds
                .saturating_sub(earlier.accessibility_rebuilds),
            text_bytes_emitted: self
                .text_bytes_emitted
                .saturating_sub(earlier.text_bytes_emitted),
            wake_binds: self.wake_binds.saturating_sub(earlier.wake_binds),
            layout: self.layout.since(earlier.layout),
            paint: self.paint.since(earlier.paint),
            layout_reused: self.layout_reused.saturating_sub(earlier.layout_reused),
            scene_builds: self.scene_builds.saturating_sub(earlier.scene_builds),
            host_ticks: self.host_ticks.saturating_sub(earlier.host_ticks),
            widget_ticks: self.widget_ticks.saturating_sub(earlier.widget_ticks),
            widget_ticks_skipped: self
                .widget_ticks_skipped
                .saturating_sub(earlier.widget_ticks_skipped),
            pointer_moves: self.pointer_moves.saturating_sub(earlier.pointer_moves),
            pointer_dispatches: self
                .pointer_dispatches
                .saturating_sub(earlier.pointer_dispatches),
            capture_queries: self.capture_queries.saturating_sub(earlier.capture_queries),
            reactive: self.reactive.since(earlier.reactive),
        }
    }
}

impl FrameCounters {
    /// Field-wise difference between two snapshots of the same handle.
    pub fn since(self, earlier: Self) -> Self {
        Self {
            redraw_requests: self.redraw_requests.saturating_sub(earlier.redraw_requests),
            frames: self.frames.saturating_sub(earlier.frames),
            submits: self.submits.saturating_sub(earlier.submits),
            unchanged: self.unchanged.saturating_sub(earlier.unchanged),
            work: self.work.since(earlier.work),
            reactive_ns: self.reactive_ns.saturating_sub(earlier.reactive_ns),
        }
    }
}

/// Delayed GPU result; match timing.tag to FrameTiming.composition.gpu_profile_tag.
#[derive(Debug, Clone, Copy)]
pub struct GpuFrameTiming {
    /// Window that rendered the frame.
    pub window: HostWindowId,
    /// GPU timing sample of the frame.
    pub timing: crate::scene::GpuTimingSample,
}
/// Time a frame spent blocked acquiring its surface texture (vsync or frame
/// latency). It sits between [`FrameTiming::scene_built`] and
/// [`FrameTiming::submitted`] but is waiting, not CPU work of the frame.
#[derive(Debug, Clone, Copy)]
pub struct AcquireWait {
    /// Window of the frame.
    pub window: HostWindowId,
    /// [`FrameTiming::started`] of the frame that waited.
    pub frame_started: Instant,
    /// How long the acquisition blocked.
    pub waited: Duration,
}
/// Cloneable diagnostics handle; disabled by default on WinitApp.
#[derive(Debug, Clone)]
pub struct UiDiagnostics(Arc<Mutex<Store>>);

/// Percentiles of stored samples only; no assertion about hardware input/display latency.
#[derive(Debug, Clone)]
pub struct LatencySummary {
    /// Input events currently stored.
    pub stored_events: usize,
    /// Stored events that reached a submit.
    pub submitted_events: usize,
    /// Events dropped because the store was full.
    pub dropped_events: u64,
    /// Median receive-to-submit latency.
    pub receive_to_submit_p50: Option<Duration>,
    /// 95th percentile of receive-to-submit latency.
    pub receive_to_submit_p95: Option<Duration>,
    /// 99th percentile of receive-to-submit latency.
    pub receive_to_submit_p99: Option<Duration>,
}
impl UiDiagnostics {
    /// Creates an empty diagnostics store with the given capacity.
    pub fn new(capacity: usize) -> Self {
        Self(Arc::new(Mutex::new(Store {
            dispatching: Vec::new(),
            pending: HashMap::new(),
            frames: VecDeque::new(),
            gpu: VecDeque::new(),
            waits: VecDeque::new(),
            redraws: 0,
            frame_count: 0,
            submit_count: 0,
            unchanged_count: 0,
            work: WorkCounters::default(),
            samples: VecDeque::new(),
            capacity: capacity.max(1),
            next_id: 1,
            dropped: 0,
        })))
    }
    /// Export outside event/frame handling. Storage uses the same bounded capacity
    /// as input samples, independently; counters survive sample eviction.
    pub fn frame_snapshot(&self) -> Vec<FrameTiming> {
        self.0
            .lock()
            .map(|store| store.frames.iter().cloned().collect())
            .unwrap_or_default()
    }
    /// GPU execution intervals, independently bounded by the diagnostics capacity.
    /// Absence means unavailable, pending or skipped; never zero-duration fallback.
    pub fn gpu_snapshot(&self) -> Vec<GpuFrameTiming> {
        self.0
            .lock()
            .map(|s| s.gpu.iter().copied().collect())
            .unwrap_or_default()
    }
    /// Records that the current frame of `window` (started, not submitted)
    /// blocked `waited` acquiring its surface texture.
    pub fn acquire_waited(&self, window: HostWindowId, waited: Duration) {
        if let Ok(mut store) = self.0.lock() {
            let started = store
                .frames
                .iter()
                .rev()
                .find(|frame| frame.window == window && frame.submitted.is_none())
                .map(|frame| frame.started);
            let Some(frame_started) = started else {
                return;
            };
            if store.waits.len() == store.capacity {
                store.waits.pop_front();
            }
            store.waits.push_back(AcquireWait {
                window,
                frame_started,
                waited,
            });
        }
    }
    /// Surface acquisition waits, bounded by the diagnostics capacity.
    pub fn acquire_wait_snapshot(&self) -> Vec<AcquireWait> {
        self.0
            .lock()
            .map(|s| s.waits.iter().copied().collect())
            .unwrap_or_default()
    }
    /// Stores the GPU timing samples of `window`.
    pub fn record_gpu(&self, window: HostWindowId, samples: Vec<crate::scene::GpuTimingSample>) {
        if let Ok(mut store) = self.0.lock() {
            for timing in samples {
                if store.gpu.len() == store.capacity {
                    store.gpu.pop_front();
                }
                store.gpu.push_back(GpuFrameTiming { window, timing });
            }
        }
    }
    /// Returns the frame-level counters. `work.reactive` and
    /// `reactive_ns` come from the reactive graph of the calling thread (the
    /// UI thread, where the host asks), and asking turns on the graph's flush
    /// timing there.
    pub fn frame_counters(&self) -> FrameCounters {
        crate::core::graph::set_timing(true);
        let reactive = ReactiveWork::now();
        let reactive_ns = crate::core::graph::stats().flush_ns;
        self.0
            .lock()
            .map(|store| FrameCounters {
                redraw_requests: store.redraws,
                frames: store.frame_count,
                submits: store.submit_count,
                unchanged: store.unchanged_count,
                work: WorkCounters {
                    reactive,
                    ..store.work
                },
                reactive_ns,
            })
            .unwrap_or_default()
    }
    /// Returns the stored input timings.
    pub fn snapshot(&self) -> Vec<InputTiming> {
        self.0
            .lock()
            .map(|s| s.samples.iter().cloned().collect())
            .unwrap_or_default()
    }
    /// Number of samples dropped because the store was full.
    pub fn dropped_samples(&self) -> u64 {
        self.0.lock().map(|s| s.dropped).unwrap_or(0)
    }
    /// Call outside the frame path. Unsubmitted/ignored input is counted, not assigned zero latency.
    pub fn latency_summary(&self) -> LatencySummary {
        let samples = self.snapshot();
        let mut durations: Vec<_> = samples
            .iter()
            .filter_map(InputTiming::receive_to_submit)
            .collect();
        durations.sort_unstable();
        let percentile = |percent: usize| {
            // E11 (A6): the shared nearest rank.
            iron_engine_runtime::common::stats::nearest_rank(&durations, percent as u32)
        };
        LatencySummary {
            stored_events: samples.len(),
            submitted_events: durations.len(),
            dropped_events: self.dropped_samples(),
            receive_to_submit_p50: percentile(50),
            receive_to_submit_p95: percentile(95),
            receive_to_submit_p99: percentile(99),
        }
    }
    #[doc(hidden)]
    pub fn begin_input(&self, window: HostWindowId, class: InputClass) -> DispatchGuard {
        let mut id = 0;
        if let Ok(mut s) = self.0.lock() {
            id = s.next_id;
            s.next_id += 1;
            if s.samples.len() == s.capacity {
                if let Some(old) = s.samples.pop_front() {
                    s.evict_event(old);
                }
                s.dropped += 1;
            }
            s.dispatching.push(id);
            s.samples.push_back(InputTiming {
                event_id: id,
                window,
                rendered_window: window,
                class,
                received: Instant::now(),
                dispatched: None,
                redraw_requested: None,
                frame_started: None,
                scene_built: None,
                submitted: None,
            });
        }
        DispatchGuard {
            diagnostics: self.clone(),
            id,
        }
    }
    #[doc(hidden)]
    pub fn redraw(&self, window: HostWindowId) {
        let now = Instant::now();
        if let Ok(mut s) = self.0.lock() {
            s.redraws = s.redraws.saturating_add(1);
            // Visit only dispatches active now, independent of retained history.
            let active = std::mem::take(&mut s.dispatching);
            for id in &active {
                let attach = s.sample_mut(*id).is_some_and(|e| {
                    if e.rendered_window == window
                        && e.dispatched.is_none()
                        && e.redraw_requested.is_none()
                    {
                        e.redraw_requested = Some(now);
                        true
                    } else {
                        false
                    }
                });
                if attach {
                    s.pending.entry(window).or_default().push(*id);
                }
            }
            s.dispatching = active;
        }
    }
    /// Associate only the currently dispatched source event with a destination.
    /// Background/ignored events never acquire another window's unrelated frame.
    pub fn redirect_active(&self, source: HostWindowId, destination: HostWindowId) {
        if let Ok(mut store) = self.0.lock() {
            let target = store.dispatching.iter().rev().copied().find(|id| {
                store
                    .samples
                    .front()
                    .and_then(|first| id.checked_sub(first.event_id))
                    .and_then(|offset| usize::try_from(offset).ok())
                    .and_then(|offset| store.samples.get(offset))
                    .is_some_and(|event| event.window == source && event.dispatched.is_none())
            });
            let previous = target
                .and_then(|id| store.sample_mut(id))
                .and_then(|event| {
                    if event.rendered_window == destination {
                        return None;
                    }
                    let previous = event.rendered_window;
                    event.rendered_window = destination;
                    // Preview cleanup may already have requested the old viewport.
                    // A new destination must receive its own actual redraw request.
                    event.redraw_requested = None;
                    event.frame_started = None;
                    event.scene_built = None;
                    event.submitted = None;
                    Some((previous, event.event_id))
                });
            if let Some((previous, id)) = previous {
                let empty = store.pending.get_mut(&previous).is_some_and(|ids| {
                    ids.retain(|pending| *pending != id);
                    ids.is_empty()
                });
                if empty {
                    store.pending.remove(&previous);
                }
            }
        }
    }
    /// One layout pipeline call: `solves` layout passes, `text_bytes` emitted.
    pub fn layout_pass(&self, solves: usize, text_bytes: usize) {
        if let Ok(mut s) = self.0.lock() {
            if solves == 0 {
                // The retained layout was reused whole; no layout ran.
                s.work.layout_reused = s.work.layout_reused.saturating_add(1);
                s.work.text_bytes_emitted =
                    s.work.text_bytes_emitted.saturating_add(text_bytes as u64);
                return;
            }
            s.work.layout_calls = s.work.layout_calls.saturating_add(1);
            s.work.layout_solves = s.work.layout_solves.saturating_add(solves as u64);
            s.work.text_bytes_emitted = s.work.text_bytes_emitted.saturating_add(text_bytes as u64);
        }
    }
    /// Retained-layout work done since the previous report of the same engine
    /// (`LayoutStats::since`).
    pub fn layout_stats(&self, delta: crate::layout::LayoutStats) {
        if let Ok(mut s) = self.0.lock() {
            s.work.layout = s.work.layout.plus(delta);
        }
    }
    /// Retained-paint work (widgets generated or copied, bytes), as the
    /// delta of one window's `PaintCache` since its previous report.
    pub fn paint_stats(&self, delta: crate::core::paint_cache::PaintStats) {
        if let Ok(mut s) = self.0.lock() {
            s.work.paint = s.work.paint.plus(delta);
        }
    }
    /// A window tree was painted into a scene.
    pub fn scene_build(&self) {
        if let Ok(mut s) = self.0.lock() {
            s.work.scene_builds = s.work.scene_builds.saturating_add(1);
        }
    }
    /// One host iteration; counts only when it walked a tree with `tick`
    /// (`ran`). The scheduler's widget counters are the deltas of
    /// `dirty::tick_counters`.
    pub fn host_tick(&self, ran: bool, widget_runs: u64, widget_skips: u64) {
        if !ran && widget_runs == 0 && widget_skips == 0 {
            return;
        }
        if let Ok(mut s) = self.0.lock() {
            if ran {
                s.work.host_ticks = s.work.host_ticks.saturating_add(1);
            }
            s.work.widget_ticks = s.work.widget_ticks.saturating_add(widget_runs);
            s.work.widget_ticks_skipped = s.work.widget_ticks_skipped.saturating_add(widget_skips);
        }
    }
    /// A pointer move was resolved. `dispatched` when it reached a widget,
    /// `capture_query` when it had to ask the tree for a capture owner.
    pub fn pointer_move(&self, dispatched: bool, capture_query: bool) {
        if let Ok(mut s) = self.0.lock() {
            s.work.pointer_moves = s.work.pointer_moves.saturating_add(1);
            if dispatched {
                s.work.pointer_dispatches = s.work.pointer_dispatches.saturating_add(1);
            }
            if capture_query {
                s.work.capture_queries = s.work.capture_queries.saturating_add(1);
            }
        }
    }
    /// Records an active tick of the event loop.
    pub fn active_tick(&self) {
        if let Ok(mut s) = self.0.lock() {
            s.work.active_ticks = s.work.active_ticks.saturating_add(1);
        }
    }
    /// Records a wake-up from a bound signal.
    pub fn wake_bound(&self) {
        if let Ok(mut s) = self.0.lock() {
            s.work.wake_binds = s.work.wake_binds.saturating_add(1);
        }
    }
    /// Records a rebuild of the accessibility tree.
    pub fn accessibility_rebuilt(&self) {
        if let Ok(mut s) = self.0.lock() {
            s.work.accessibility_rebuilds = s.work.accessibility_rebuilds.saturating_add(1);
        }
    }
    #[doc(hidden)]
    pub fn frame_started(&self, window: HostWindowId) {
        let now = Instant::now();
        if let Ok(mut s) = self.0.lock() {
            s.frame_count = s.frame_count.saturating_add(1);
            if s.frames.len() == s.capacity {
                s.frames.pop_front();
            }
            s.frames.push_back(FrameTiming {
                window,
                started: now,
                scene_built: None,
                submitted: None,
                present_called: None,
                composition: None,
            });
            s.visit_pending(window, |e| {
                if e.submitted.is_none() && e.frame_started.is_none() {
                    e.frame_started = Some(now);
                }
                e.submitted.is_none()
            });
        }
    }
    /// Records the compositor work of `window`.
    pub fn composition(&self, window: HostWindowId, stats: crate::scene::CompositionStats) {
        if let Ok(mut store) = self.0.lock() {
            if let Some(frame) = store
                .frames
                .iter_mut()
                .rev()
                .find(|f| f.window == window && f.submitted.is_none())
            {
                frame.composition = Some(stats);
            }
        }
    }
    /// Records a GPU submit for `window`.
    pub fn submitted(&self, window: HostWindowId) {
        let now = Instant::now();
        if let Ok(mut s) = self.0.lock() {
            s.submit_count = s.submit_count.saturating_add(1);
            if let Some(frame) = s
                .frames
                .iter_mut()
                .rev()
                .find(|frame| frame.window == window && frame.submitted.is_none())
            {
                frame.submitted = Some(now);
            }
            s.visit_pending(window, |e| {
                if e.frame_started.is_some() && e.submitted.is_none() {
                    e.submitted = Some(now);
                }
                e.submitted.is_none()
            });
        }
    }
    /// Records a frame of `window` that was not drawn: the window already
    /// showed it. The input that asked for it waits for no other.
    pub fn frame_unchanged(&self, window: HostWindowId) {
        if let Ok(mut s) = self.0.lock() {
            s.unchanged_count = s.unchanged_count.saturating_add(1);
            s.pending.remove(&window);
        }
    }
    /// Records a scene build for `window`.
    pub fn scene_built(&self, window: HostWindowId) {
        let now = Instant::now();
        if let Ok(mut s) = self.0.lock() {
            if let Some(frame) = s
                .frames
                .iter_mut()
                .rev()
                .find(|frame| frame.window == window && frame.submitted.is_none())
            {
                frame.scene_built = Some(now);
            }
            s.visit_pending(window, |e| {
                if e.frame_started.is_some() && e.submitted.is_none() {
                    e.scene_built = Some(now);
                }
                e.submitted.is_none()
            });
        }
    }
    /// Records a present call for `window`.
    pub fn present_called(&self, window: HostWindowId) {
        if let Ok(mut store) = self.0.lock() {
            if let Some(frame) = store.frames.iter_mut().rev().find(|frame| {
                frame.window == window
                    && frame.submitted.is_some()
                    && frame.present_called.is_none()
            }) {
                frame.present_called = Some(Instant::now());
            }
        }
    }
}

#[derive(Debug)]
#[doc(hidden)]
pub struct DispatchGuard {
    diagnostics: UiDiagnostics,
    id: u64,
}
impl Drop for DispatchGuard {
    fn drop(&mut self) {
        if let Ok(mut s) = self.diagnostics.0.lock() {
            s.dispatching.retain(|id| *id != self.id);
            if let Some(e) = s.sample_mut(self.id) {
                e.dispatched = Some(Instant::now());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn instrumentation_overhead_probe_is_bounded_and_reports_cpu_only() {
        use std::hint::black_box;
        for capacity in [256, 20_000] {
            for enabled in [false, true] {
                let diagnostics = enabled.then(|| UiDiagnostics::new(capacity));
                let window = HostWindowId::from(1);
                // Fill the history first so this reports steady-state overhead.
                if let Some(d) = &diagnostics {
                    for _ in 0..capacity {
                        let _input = d.begin_input(window, InputClass::Pointer);
                        d.redraw(window);
                        d.frame_started(window);
                        d.scene_built(window);
                        d.submitted(window);
                        d.present_called(window);
                    }
                }
                let mut samples = Vec::with_capacity(512);
                for _ in 0..512 {
                    let start = Instant::now();
                    {
                        let _guard = diagnostics
                            .as_ref()
                            .map(|d| d.begin_input(window, InputClass::Pointer));
                        black_box(window);
                        if let Some(d) = &diagnostics {
                            d.redraw(window);
                        }
                    }
                    if let Some(d) = &diagnostics {
                        d.frame_started(window);
                        d.scene_built(window);
                        d.submitted(window);
                        d.present_called(window);
                    }
                    samples.push(start.elapsed().as_secs_f64() * 1e6);
                }
                samples.sort_by(f64::total_cmp);
                println!("diagnostics_cpu_only,capacity,{capacity},enabled,{enabled},p50_us,{:.3},p95_us,{:.3},p99_us,{:.3}",samples[255],samples[486],samples[506]);
                if let Some(d) = diagnostics {
                    assert_eq!(d.snapshot().len(), capacity);
                    assert_eq!(d.frame_snapshot().len(), capacity);
                    assert_eq!(d.latency_summary().submitted_events, capacity);
                }
            }
        }
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads per-thread counters; every wasm test shares one thread"
    )]
    fn gpu_results_keep_window_tags_and_bounded_independent_history() {
        let diagnostics = UiDiagnostics::new(2);
        let a = HostWindowId::from(1);
        let b = HostWindowId::from(2);
        let sample = |tag| crate::scene::GpuTimingSample {
            tag,
            elapsed_ns: 1.0,
        };
        diagnostics.record_gpu(a, vec![sample(1), sample(2)]);
        diagnostics.record_gpu(b, vec![sample(3)]);
        let samples = diagnostics.gpu_snapshot();
        assert_eq!(samples.len(), 2);
        assert_eq!(samples[0].timing.tag, 2);
        assert_eq!(samples[1].window, b);
        assert_eq!(diagnostics.frame_counters(), Default::default());
        assert!(diagnostics.frame_snapshot().is_empty());
    }
    #[test]
    fn composition_counters_follow_only_the_active_window_frame() {
        let d = UiDiagnostics::new(2);
        let a = HostWindowId::from(1);
        let b = HostWindowId::from(2);
        let stats = crate::scene::CompositionStats {
            scene_reused: true,
            ..Default::default()
        };
        d.frame_started(a);
        d.frame_started(b);
        d.composition(a, stats);
        let frames = d.frame_snapshot();
        assert_eq!(frames[0].composition, Some(stats));
        assert_eq!(frames[1].composition, None);
        d.submitted(a);
        d.composition(a, Default::default());
        assert_eq!(d.frame_snapshot()[0].composition, Some(stats));
        d.frame_started(a);
        assert_eq!(d.frame_snapshot().len(), 2);
        assert_eq!(d.frame_snapshot()[1].composition, None);
    }
    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads per-thread counters; every wasm test shares one thread"
    )]
    fn frame_trace_is_bounded_and_counters_do_not_move_when_only_read() {
        let d = UiDiagnostics::new(2);
        let window = HostWindowId::from(1);
        for _ in 0..3 {
            d.redraw(window);
            d.frame_started(window);
            d.scene_built(window);
            d.submitted(window);
            d.present_called(window);
        }
        assert_eq!(d.frame_snapshot().len(), 2);
        assert!(d
            .frame_snapshot()
            .iter()
            .all(|frame| frame.present_called.is_some()));
        let counters = d.frame_counters();
        assert_eq!(
            counters,
            FrameCounters {
                redraw_requests: 3,
                frames: 3,
                submits: 3,
                unchanged: 0,
                work: WorkCounters::default(),
                reactive_ns: 0,
            }
        );
        let _ = d.frame_snapshot();
        assert_eq!(d.frame_counters(), counters);
    }
    #[test]
    fn work_counters_accumulate_and_interval_differences_are_exact() {
        let d = UiDiagnostics::new(4);
        d.layout_pass(2, 10);
        let before = d.frame_counters();
        d.layout_pass(1, 5);
        d.active_tick();
        d.accessibility_rebuilt();
        d.redraw(HostWindowId::from(1));
        let delta = d.frame_counters().since(before);
        assert_eq!(
            delta,
            FrameCounters {
                redraw_requests: 1,
                frames: 0,
                submits: 0,
                unchanged: 0,
                work: WorkCounters {
                    layout_calls: 1,
                    layout_solves: 1,
                    active_ticks: 1,
                    accessibility_rebuilds: 1,
                    text_bytes_emitted: 5,
                    ..Default::default()
                },
                reactive_ns: 0,
            }
        );
        assert_eq!(
            d.frame_counters().since(d.frame_counters()),
            FrameCounters::default()
        );
    }
    #[test]
    fn retained_layout_work_accumulates_per_host_report_and_subtracts_per_interval() {
        use crate::layout::LayoutStats;
        let d = UiDiagnostics::new(2);
        let mut engine = crate::layout::LayoutEngine::new();
        d.layout_stats(engine.take_stats_delta());
        let before = d.frame_counters();
        d.layout_stats(LayoutStats {
            solves: 1,
            nodes_laid_out: 3,
            ..Default::default()
        });
        d.layout_stats(LayoutStats {
            solves: 1,
            nodes_laid_out: 2,
            subtrees_reused: 7,
            ..Default::default()
        });
        let delta = d.frame_counters().since(before).work.layout;
        assert_eq!(delta.solves, 2);
        assert_eq!(delta.nodes_laid_out, 5);
        assert_eq!(delta.subtrees_reused, 7);
        assert_eq!(
            d.frame_counters().since(d.frame_counters()).work.layout,
            LayoutStats::default()
        );
    }
    #[test]
    fn pending_trace_indexes_survive_redirection_after_redraw_and_evict_closed_windows() {
        let d = UiDiagnostics::new(2);
        let a = HostWindowId::from(1);
        let b = HostWindowId::from(2);
        {
            let _guard = d.begin_input(a, InputClass::Pointer);
            d.redraw(a);
            d.redirect_active(a, b);
            d.redraw(b);
        }
        d.frame_started(a);
        d.submitted(a);
        assert!(d.snapshot()[0].submitted.is_none());
        d.frame_started(b);
        d.scene_built(b);
        d.submitted(b);
        assert!(d.snapshot()[0].submitted.is_some());
        for i in 10..110 {
            let window = HostWindowId::from(i);
            {
                let _guard = d.begin_input(window, InputClass::Pointer);
                d.redraw(window);
            }
            // These fake closed windows never submit; eviction must prune indexes.
            let store = d.0.lock().unwrap_or_else(|p| p.into_inner());
            assert!(store.dispatching.is_empty());
            assert!(store.pending.len() <= 2);
            assert!(store.pending.values().map(Vec::len).sum::<usize>() <= 2);
        }
    }

    #[test]
    fn source_event_follows_destination_frame_but_not_ignored_input() {
        let d = UiDiagnostics::new(8);
        let source = HostWindowId::from(1);
        let target = HostWindowId::from(2);
        {
            let _ignored = d.begin_input(source, InputClass::Pointer);
        }
        {
            let _drag = d.begin_input(source, InputClass::Pointer);
            d.redirect_active(source, target);
            d.redraw(target);
        }
        d.frame_started(source);
        d.submitted(source);
        assert!(d.snapshot()[1].submitted.is_none());
        d.frame_started(target);
        d.scene_built(target);
        d.submitted(target);
        let samples = d.snapshot();
        assert!(samples[0].redraw_requested.is_none());
        assert_eq!(samples[1].window, source);
        assert_eq!(samples[1].rendered_window, target);
        assert!(samples[1].receive_to_submit().is_some());
    }
    #[test]
    fn trace_is_bounded_coalesced_and_window_scoped() {
        let d = UiDiagnostics::new(2);
        let first = HostWindowId::from(1);
        let second = HostWindowId::from(2);
        {
            let _input = d.begin_input(first, InputClass::Pointer);
            d.redraw(first);
        }
        {
            let _input = d.begin_input(second, InputClass::Keyboard);
            d.redraw(second);
        }
        d.frame_started(first);
        d.submitted(first);
        let s = d.snapshot();
        assert!(s[0].dispatched.is_some() && s[0].receive_to_submit().is_some());
        assert!(s[1].submitted.is_none());
        {
            let _input = d.begin_input(first, InputClass::Wheel);
        }
        assert_eq!(d.dropped_samples(), 1);
        assert_eq!(d.snapshot().len(), 2);
        d.frame_started(second);
        d.submitted(second);
        let s = d.snapshot();
        assert!(s[0].submitted.is_some());
        assert!(
            s[1].redraw_requested.is_none() && s[1].submitted.is_none(),
            "ignored input must not acquire an unrelated frame"
        );
    }
}
