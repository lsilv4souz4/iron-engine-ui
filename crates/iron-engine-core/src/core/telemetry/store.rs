//! In-memory store of the telemetry recorder: open frames, hover and press tracking.

use super::*;

#[derive(Debug, Clone, Copy)]
pub(super) struct OpenFrame {
    pub(super) started: Instant,
    pub(super) counters: Option<FrameCounters>,
    pub(super) acquire_wait: Duration,
    pub(super) present_wait: Duration,
    pub(super) fingerprint: Option<u64>,
    pub(super) render: Option<gpu::FrameRender>,
    pub(super) memory: Option<TelemetryGpuMemory>,
}

impl OpenFrame {
    pub(super) fn new(started: Instant, counters: Option<FrameCounters>) -> Self {
        Self {
            started,
            counters,
            acquire_wait: Duration::ZERO,
            present_wait: Duration::ZERO,
            fingerprint: None,
            render: None,
            memory: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct HoverSpan {
    pub(super) started: Instant,
    pub(super) target: TelemetryTarget,
    pub(super) clicked: bool,
}

#[derive(Debug, Clone)]
pub(super) struct PendingPress {
    pub(super) seq: u64,
    /// Copy of the press record and what was under it (evidence).
    pub(super) down: Option<TelemetryEvent>,
    pub(super) chain: Vec<TelemetryHit>,
    pub(super) button: u8,
    pub(super) handled: bool,
    pub(super) disabled: bool,
    /// Widget pressed (`None`: no widget under the pointer) and where.
    pub(super) target: Option<u64>,
    pub(super) position: [f32; 2],
}

pub(super) type FinishHook = Arc<dyn Fn(&str) + Send + Sync>;

pub(crate) struct Store {
    pub(crate) app: String,
    pub(crate) version: String,
    pub(crate) git_commit: Option<String>,
    pub(crate) runtime: String,
    pub(crate) platform: String,
    pub(crate) session_id: String,
    pub(crate) started_unix_ms: u64,
    pub(crate) started: Instant,
    pub(crate) finished: Option<(Instant, String)>,
    pub(crate) window: [u32; 2],
    pub(crate) scale_factor: f32,
    pub(crate) resizes: u64,
    pub(crate) text_scale: f32,
    pub(crate) density: String,
    pub(crate) dark: Option<bool>,
    pub(crate) gpu: Option<TelemetryGpu>,
    pub(crate) milestones: [Option<Duration>; 6],
    pub(crate) capacity: usize,
    pub(crate) events: VecDeque<TelemetryEvent>,
    pub(super) next_seq: u64,
    pub(crate) dropped: u64,
    pub(super) awaiting: Vec<u64>,
    pub(super) move_awaiting: Option<Instant>,
    pub(super) last_input: Option<Instant>,
    /// When the app last changed page: its opening is not rest.
    pub(super) navigated: Option<Instant>,
    pub(crate) pages: Vec<PageStats>,
    pub(crate) current: Option<usize>,
    pub(super) page_entered: Option<Instant>,
    pub(crate) known_pages: Vec<String>,
    pub(crate) navigation: VecDeque<(Duration, usize)>,
    pub(crate) navigation_dropped: u64,
    pub(super) frame_open: Option<OpenFrame>,
    pub(super) pending_causes: u8,
    pub(crate) frames: u64,
    pub(crate) frames_aborted: u64,
    pub(crate) frame_histogram: [u64; FRAME_BUCKETS_MS.len() + 1],
    pub(crate) frames_by_cause: [u64; 7],
    pub(crate) slow_by_cause: [u64; 7],
    pub(crate) cpu: Samples,
    /// Reactive cost of each frame (effect flushes), ms.
    pub(crate) reactive: Samples,
    /// Frame start → end wall time, waits included (rules version 3).
    pub(crate) interval: Samples,
    pub(crate) acquire_wait: Samples,
    pub(crate) present_wait: Samples,
    /// Fingerprint of the last frame that reported one.
    pub(super) last_fingerprint: Option<u64>,
    /// Frames whose fingerprint matched the previous frame.
    pub(crate) frames_unchanged: u64,
    /// Process-wide paint work of the measured frames (the sum of the
    /// per-page counters, kept apart so frames without a page count too).
    pub(crate) paint_culled: u64,
    pub(crate) paint_repainted: u64,
    pub(crate) paint_reused: u64,
    /// Why frames could not reuse the previous one whole.
    pub(crate) paint_repaint: crate::core::paint_cache::RepaintReasons,
    /// When the measurements were last reset (since the session
    /// start; zero when never) and how many times.
    pub(crate) measured_since: Duration,
    pub(crate) resets: u64,
    /// Deepest widget types whose `tick` kept animating since the last frame.
    pub(super) pending_owners: Vec<&'static str>,
    /// The next frame was asked for by the test instrumentation.
    pub(super) pending_instrumentation: bool,
    /// Rest frames by owner (idle, visible) over the process,
    /// across pages and resets; bounded like a page's.
    pub(super) rest_owner_totals: Vec<(&'static str, u64, u64)>,
    /// The last frame of the component times already added to a page.
    #[cfg(feature = "inspector")]
    pub(super) component_frames_seen: u64,
    pub(super) click_slop: f32,
    pub(crate) gpu_ms: Samples,
    pub(crate) latency: Samples,
    /// The two parts of `latency`: from the event to the start of the frame
    /// that shows it, and that frame.
    pub(crate) latency_until_frame: Samples,
    pub(crate) latency_in_frame: Samples,
    pub(crate) slow: VecDeque<SlowFrame>,
    pub(crate) slow_dropped: u64,
    pub(crate) pointer_moves: u64,
    pub(crate) pointer_distance: f64,
    pub(super) last_pointer: Option<[f32; 2]>,
    pub(super) recent_presses: VecDeque<(Instant, [f32; 2])>,
    pub(super) pending_press: Option<PendingPress>,
    pub(super) hover: Option<HoverSpan>,
    pub(crate) hover_spans: u64,
    pub(crate) issues: VecDeque<Issue>,
    pub(crate) issues_dropped: u64,
    pub(crate) issue_counts: Vec<(&'static str, Severity, Area, u64)>,
    pub(super) on_finish: Option<FinishHook>,
    /// Precision of the UI timers, fed by the host's observer.
    pub(crate) timers: TimerStats,
    /// `wait_until` (native) or `set_timeout` (web host).
    pub(crate) timer_wake_source: Option<&'static str>,
    /// Web: browser family and major version only.
    pub(crate) browser: Option<String>,
    /// Web: time the page spent hidden, and since when it is hidden.
    pub(crate) page_hidden: Duration,
    pub(crate) hidden_since: Option<Instant>,
    pub(crate) page_visible: Option<bool>,
    /// Full records of dead clicks and rage bursts.
    pub(crate) evidence: evidence::Evidence,
    /// GPU and wgpu-level aggregates.
    pub(crate) render: gpu::RenderStore,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TelemetryStore")
            .field("app", &self.app)
            .field("session_id", &self.session_id)
            .field("events", &self.events.len())
            .field("dropped", &self.dropped)
            .field("frames", &self.frames)
            .field("pages", &self.pages.len())
            .finish_non_exhaustive()
    }
}

impl Store {
    pub(super) fn now_since_start(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.started)
    }
    /// Page index for a new record: the current page, or a placeholder page
    /// `_` before the application reported any.
    pub(super) fn page_for_record(&mut self) -> Option<usize> {
        if self.current.is_none() {
            self.current = self.page_index("_");
            self.page_entered = Some(Instant::now());
            if let Some(index) = self.current {
                if let Some(page) = self.pages.get_mut(index) {
                    page.visits += 1;
                }
            }
        }
        self.current
    }
    pub(super) fn page_index(&mut self, id: &str) -> Option<usize> {
        if let Some(index) = self.pages.iter().position(|p| p.id == id) {
            return Some(index);
        }
        if self.pages.len() >= MAX_PAGES {
            return None;
        }
        self.pages.push(PageStats::new(id));
        Some(self.pages.len() - 1)
    }
    pub(super) fn page_mut(&mut self) -> Option<&mut PageStats> {
        let index = self.page_for_record()?;
        self.pages.get_mut(index)
    }
    pub(super) fn close_dwell(&mut self, now: Instant) {
        if let (Some(index), Some(entered)) = (self.current, self.page_entered.take()) {
            if let Some(page) = self.pages.get_mut(index) {
                page.dwell += now.saturating_duration_since(entered);
            }
        }
    }
    pub(super) fn push_event(
        &mut self,
        now: Instant,
        kind: InputKind,
        target: Option<TelemetryTarget>,
        handled: bool,
    ) -> u64 {
        let page = self.page_for_record();
        let seq = self.next_seq;
        self.next_seq += 1;
        if self.events.len() >= self.capacity {
            if let Some(old) = self.events.pop_front() {
                self.awaiting.retain(|s| *s != old.seq);
            }
            self.dropped += 1;
        }
        let at = self.now_since_start(now);
        self.events.push_back(TelemetryEvent {
            seq,
            at,
            kind,
            page,
            target,
            handled,
            frame: false,
            latency_ms: None,
            value_ms: None,
            distance_dp: 0.0,
            dead_click: false,
            rage_click: false,
            disabled_click: false,
        });
        if handled {
            self.awaiting.push(seq);
        }
        self.last_input = Some(now);
        if let Some(page) = page.and_then(|p| self.pages.get_mut(p)) {
            if kind.is_pointer() {
                page.pointer_events += 1;
            } else if kind.is_keyboard() {
                page.keyboard_events += 1;
            }
        }
        seq
    }
    pub(super) fn event_mut(&mut self, seq: u64) -> Option<&mut TelemetryEvent> {
        let first = self.events.front()?.seq;
        let offset = usize::try_from(seq.checked_sub(first)?).ok()?;
        self.events.get_mut(offset).filter(|e| e.seq == seq)
    }
    pub(super) fn close_hover(&mut self, now: Instant) {
        let Some(span) = self.hover.take() else {
            return;
        };
        let dwell = now.saturating_duration_since(span.started);
        self.hover_spans += 1;
        if dwell >= HOVER_DWELL && !span.clicked && span.target.is_interactive() {
            if let Some(page) = self.page_mut() {
                page.hover_without_click += 1;
            }
        }
        if dwell >= HOVER_EVENT_MIN {
            // The hover record does not count as a pointer event (share).
            let last_input = self.last_input;
            let seq = self.push_event(now, InputKind::Hover, Some(span.target), false);
            self.last_input = last_input;
            if let Some(event) = self.event_mut(seq) {
                event.value_ms = Some(ms(dwell) as f32);
            }
        }
    }
    pub(super) fn record_issue(
        &mut self,
        severity: Severity,
        area: Area,
        code: &'static str,
        message: &str,
    ) {
        let at = self.now_since_start(Instant::now());
        match self.issue_counts.iter_mut().find(|(c, ..)| *c == code) {
            Some(entry) => entry.3 += 1,
            None => self.issue_counts.push((code, severity, area, 1)),
        }
        if self.issues.len() >= ISSUE_CAPACITY {
            self.issues.pop_front();
            self.issues_dropped += 1;
        }
        let page = self.current;
        self.issues.push_back(Issue {
            at,
            severity,
            area,
            code,
            message: truncate(message, MESSAGE_MAX_CHARS),
            page,
        });
    }
    pub(super) fn resolve_cause(&self, awaiting_input: bool) -> FrameCause {
        if self
            .milestones
            .get(Milestone::FirstFrame.index())
            .copied()
            .flatten()
            .is_none()
        {
            return FrameCause::Startup;
        }
        if awaiting_input {
            return FrameCause::Input;
        }
        FrameCause::ALL
            .into_iter()
            .skip(2)
            .find(|cause| self.pending_causes & cause.bit() != 0)
            .unwrap_or(FrameCause::Other)
    }
}

pub(super) fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}
