//! Telemetry of one run: every input event, frame, page change,
//! lifecycle milestone and warning of an application, kept in memory and
//! exported once as a versioned JSON document ([`TELEMETRY_SCHEMA`]) with a
//! derived `planning` section of improvement candidates.
//!
//! # Rules
//!
//! * **Opt-in.** Nothing exists until an application creates a
//!   [`TelemetryRecorder`] and hands it to its host
//!   (`WinitApp::with_telemetry`). Without it the host pays one `Option` test
//!   per event.
//! * **Zero work at rest.** The recorder has no timer and no per-frame hook of
//!   its own: it only runs when the host already handles an event or draws a
//!   frame. A still screen adds no record.
//! * **Bounded memory.** Raw events live in a ring buffer
//!   ([`DEFAULT_EVENT_CAPACITY`] by default); the oldest are dropped and
//!   counted. Slow frames, warnings, navigation and per-page samples have their
//!   own fixed caps. Frames are aggregated (histogram, per cause, per page);
//!   only frames slower than 16.7 ms are kept one by one.
//! * **Privacy.** No typed text, clipboard content, file path or field value is
//!   ever stored. Keys are reduced to a [`KeyCategory`] (the key code is never
//!   kept), an input method commit to its length in characters. A target is a
//!   widget id, its type name, its accessibility role and its label (the name
//!   of the control, truncated), never its value.
//!
//! The recorder is a cheap cloneable handle (`Arc<Mutex<..>>`, like
//! [`UiDiagnostics`](crate::core::diagnostics::UiDiagnostics)), so the host,
//! the application and a GPU worker can share it.
use crate::core::accessibility::AccessibilityRole;
use crate::core::diagnostics::FrameCounters;
use crate::core::keyboard::vk;
use crate::core::widget::{Widget, WidgetId};
use crate::time::{Duration, Instant};
use iron_engine_runtime::conductor::timer::{TimerFire, TimerStats};
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

mod evidence;
#[cfg(test)]
mod evidence_tests;
mod gpu;
#[cfg(test)]
mod gpu_tests;
mod json;
mod kinds;
pub mod motion;
mod planning;
mod samples;
mod store;
mod target;
#[cfg(test)]
mod tests;

pub use kinds::{
    Area, FrameCause, FrameFingerprint, FrameWait, InputKind, KeyCategory, Milestone, Severity,
};
pub(crate) use samples::{Issue, PageStats, Samples, SlowFrame};
pub(crate) use store::Store;
use store::{ms, HoverSpan, OpenFrame, PendingPress};
pub(crate) use target::short_type_name;
pub use target::TelemetryTarget;
use target::{truncate, truncate_label};

pub use evidence::{
    chain_key, ClickEvidence, EvidenceEntry, EvidenceKind, TelemetryHit, EVIDENCE_CAPACITY,
    EVIDENCE_CONTEXT_EVENTS, HIT_CHAIN_MAX,
};
pub use gpu::{
    GpuDeviceEventKind, PipelineSummary, RenderPath, TelemetryGpuMemory, TelemetryGpuProfiler,
    TelemetrySurface, SLOW_GPU_MS,
};
pub use planning::Finding;

/// Identifier of the JSON document produced by [`TelemetryRecorder::to_json`].
pub const TELEMETRY_SCHEMA: &str = "iron-telemetry/1";
/// Default size of the raw event ring buffer.
pub const DEFAULT_EVENT_CAPACITY: usize = 50_000;
/// A frame whose CPU time exceeds this budget (60 Hz) is kept individually.
pub const SLOW_FRAME_MS: f64 = 1000.0 / 60.0;

const SLOW_FRAME_CAPACITY: usize = 5_000;
const ISSUE_CAPACITY: usize = 1_000;
const NAVIGATION_CAPACITY: usize = 5_000;
const PAGE_SAMPLE_CAPACITY: usize = 5_000;
const GLOBAL_SAMPLE_CAPACITY: usize = 50_000;
const MAX_PAGES: usize = 512;
const FOCUS_SET_CAPACITY: usize = 1_024;
const LABEL_MAX_CHARS: usize = 64;
const MESSAGE_MAX_CHARS: usize = 240;
/// Three presses within this window and radius are a rage click.
const RAGE_WINDOW: Duration = Duration::from_millis(700);
const RAGE_RADIUS_DP: f32 = 24.0;
const RAGE_CLICKS: usize = 3;
/// Hovering an interactive control this long without clicking it is counted.
const HOVER_DWELL: Duration = Duration::from_millis(1_500);
/// Hover spans shorter than this are aggregated, not stored as events.
const HOVER_EVENT_MIN: Duration = Duration::from_millis(250);
/// A frame this long after the last input or navigation, not caused by input,
/// resize or theme, is a frame "at rest".
const REST_AFTER_INPUT: Duration = Duration::from_millis(1_000);
/// Handled input that waited longer than this for a frame never produced one.
const AWAIT_LIMIT: Duration = Duration::from_secs(2);
/// Frame CPU time histogram: upper bounds in ms of every bucket but the last.
pub(crate) const FRAME_BUCKETS_MS: [f64; 9] =
    [2.0, 4.0, 8.0, 12.0, SLOW_FRAME_MS, 25.0, 33.4, 50.0, 100.0];
/// Default distance (dp) a press may travel and still be a click; the host
/// replaces it with its own drag threshold ([`TelemetryRecorder::set_click_slop`]).
const DEFAULT_CLICK_SLOP_DP: f32 = 4.0;
/// Distinct widget types kept per page as owners of rest frames.
const REST_OWNER_CAPACITY: usize = 32;
/// Owners kept for the next frame (deepest active `tick` per host step).
const PENDING_OWNER_CAPACITY: usize = 16;

/// GPU adapter description, from the adapter info a host already has.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TelemetryGpu {
    /// Adapter name.
    pub adapter: String,
    /// PCI vendor id of the adapter.
    pub vendor_id: u32,
    /// PCI device id of the adapter.
    pub device_id: u32,
    /// Graphics backend in use.
    pub backend: String,
    /// Adapter type, such as discrete or integrated.
    pub device_type: String,
    /// Driver description.
    pub driver: String,
    /// Budget class the host derived (`Discrete`, `Integrated`, `Web`...).
    pub class: String,
    /// A short list of adapter limits (`max_texture_dimension_2d`...).
    pub limits: Vec<(String, u64)>,
    /// Interesting features the adapter offers (`TIMESTAMP_QUERY`...).
    pub adapter_features: Vec<String>,
    /// The subset the device was created with.
    pub features: Vec<String>,
    /// What the backend declares it may refuse to draw
    /// ([`Refusal`](crate::scene::backend_contract::Refusal) names:
    /// `vector_layers`, `gpu_texture`); empty for one that draws everything.
    pub refuses: Vec<String>,
}

/// One stored input event.
#[derive(Debug, Clone, PartialEq)]
pub struct TelemetryEvent {
    /// Sequence number within the session.
    pub seq: u64,
    /// Time since the start of the session.
    pub at: Duration,
    /// What happened.
    pub kind: InputKind,
    /// Page index into the session's page list.
    pub page: Option<usize>,
    /// Widget under the pointer or with focus, if any.
    pub target: Option<TelemetryTarget>,
    /// A widget handled or consumed it.
    pub handled: bool,
    /// A frame was presented after it (handled events only).
    pub frame: bool,
    /// Event → end of that frame, in ms.
    pub latency_ms: Option<f32>,
    /// Hover dwell, in ms.
    pub value_ms: Option<f32>,
    /// Wheel distance, in dp (merged steps add up).
    pub distance_dp: f32,
    /// No widget handled the click.
    pub dead_click: bool,
    /// Part of a rage burst.
    pub rage_click: bool,
    /// A click on a disabled widget.
    pub disabled_click: bool,
}

/// Browser family and major version from a user agent string
/// (`Edge 141`, `Chrome 141`, `Firefox 133`, `Safari 18`); `None` when
/// unknown. Nothing else of the user agent is kept.
pub fn browser_from_user_agent(user_agent: &str) -> Option<String> {
    let major = |token: &str| {
        let rest = user_agent.split(token).nth(1)?;
        let version: String = rest.chars().take_while(char::is_ascii_digit).collect();
        (!version.is_empty()).then_some(version)
    };
    for (token, name) in [
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("Firefox/", "Firefox"),
        ("Chrome/", "Chrome"),
    ] {
        if let Some(version) = major(token) {
            return Some(format!("{name} {version}"));
        }
    }
    if user_agent.contains("Safari/") {
        return Some(match major("Version/") {
            Some(version) => format!("Safari {version}"),
            None => "Safari".to_owned(),
        });
    }
    None
}

/// Cloneable telemetry handle. See the [module documentation](self).
#[derive(Debug, Clone)]
pub struct TelemetryRecorder(Arc<Mutex<Store>>);

impl TelemetryRecorder {
    /// A recorder for `app` at `version`, with the default event capacity.
    /// The session starts now: create it as early as possible.
    pub fn new(app: &str, version: &str) -> Self {
        Self::with_capacity(app, version, DEFAULT_EVENT_CAPACITY)
    }

    /// Same as [`new`](Self::new) with a ring buffer of `capacity` events.
    pub fn with_capacity(app: &str, version: &str, capacity: usize) -> Self {
        let started = Instant::now();
        let unix = crate::time::unix_time();
        let started_unix_ms = u64::try_from(unix.as_millis()).unwrap_or(u64::MAX);
        // Unique enough to name files: start time, its sub-millisecond part
        // and a per-process counter.
        static SESSIONS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let serial = SESSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let session_id = format!(
            "{started_unix_ms:x}-{:04x}",
            (unix.subsec_micros() ^ serial.wrapping_mul(0x9e37)) & 0xffff
        );
        Self(Arc::new(Mutex::new(Store {
            app: app.to_owned(),
            version: version.to_owned(),
            git_commit: None,
            runtime: "native".to_owned(),
            platform: String::new(),
            session_id,
            started_unix_ms,
            started,
            finished: None,
            window: [0, 0],
            scale_factor: 1.0,
            resizes: 0,
            text_scale: 1.0,
            density: "standard".to_owned(),
            dark: None,
            gpu: None,
            milestones: [None; 6],
            capacity: capacity.max(1),
            events: VecDeque::new(),
            next_seq: 1,
            dropped: 0,
            awaiting: Vec::new(),
            move_awaiting: None,
            last_input: None,
            navigated: None,
            pages: Vec::new(),
            current: None,
            page_entered: None,
            known_pages: Vec::new(),
            navigation: VecDeque::new(),
            navigation_dropped: 0,
            frame_open: None,
            pending_causes: 0,
            frames: 0,
            frames_aborted: 0,
            frame_histogram: [0; FRAME_BUCKETS_MS.len() + 1],
            frames_by_cause: [0; 7],
            slow_by_cause: [0; 7],
            cpu: Samples::new(GLOBAL_SAMPLE_CAPACITY),
            reactive: Samples::new(GLOBAL_SAMPLE_CAPACITY),
            interval: Samples::new(GLOBAL_SAMPLE_CAPACITY),
            acquire_wait: Samples::new(GLOBAL_SAMPLE_CAPACITY),
            present_wait: Samples::new(GLOBAL_SAMPLE_CAPACITY),
            last_fingerprint: None,
            frames_unchanged: 0,
            paint_culled: 0,
            paint_repainted: 0,
            paint_reused: 0,
            paint_repaint: crate::core::paint_cache::RepaintReasons::default(),
            measured_since: Duration::ZERO,
            resets: 0,
            pending_owners: Vec::new(),
            pending_instrumentation: false,
            rest_owner_totals: Vec::new(),
            #[cfg(feature = "inspector")]
            component_frames_seen: 0,
            click_slop: DEFAULT_CLICK_SLOP_DP,
            gpu_ms: Samples::new(GLOBAL_SAMPLE_CAPACITY),
            latency: Samples::new(GLOBAL_SAMPLE_CAPACITY),
            latency_until_frame: Samples::new(GLOBAL_SAMPLE_CAPACITY),
            latency_in_frame: Samples::new(GLOBAL_SAMPLE_CAPACITY),
            slow: VecDeque::new(),
            slow_dropped: 0,
            pointer_moves: 0,
            pointer_distance: 0.0,
            last_pointer: None,
            recent_presses: VecDeque::with_capacity(RAGE_CLICKS),
            pending_press: None,
            hover: None,
            hover_spans: 0,
            issues: VecDeque::new(),
            issues_dropped: 0,
            issue_counts: Vec::new(),
            on_finish: None,
            timers: TimerStats::new(),
            timer_wake_source: None,
            browser: None,
            page_hidden: Duration::ZERO,
            hidden_since: None,
            page_visible: None,
            evidence: evidence::Evidence::default(),
            render: gpu::RenderStore::new(),
        })))
    }

    fn with<R>(&self, f: impl FnOnce(&mut Store) -> R) -> Option<R> {
        self.0.lock().ok().map(|mut store| f(&mut store))
    }

    // ---- Session description -------------------------------------------

    /// Source revision the application was built from, when it knows it.
    pub fn set_git_commit(&self, commit: Option<&str>) {
        let commit = commit
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(|c| truncate(c, 64));
        self.with(|s| s.git_commit = commit);
    }
    /// `native` or `web`, and the platform family (`Windows`, `Web`...).
    pub fn set_runtime(&self, runtime: &str, platform: &str) {
        self.with(|s| {
            s.runtime = runtime.to_owned();
            s.platform = platform.to_owned();
        });
    }
    /// Records the GPU adapter description.
    pub fn set_gpu(&self, gpu: TelemetryGpu) {
        self.with(|s| s.gpu = Some(gpu));
    }
    /// The GPU adapter and the graphics backend in use, once the host opened
    /// one.
    pub fn gpu(&self) -> Option<TelemetryGpu> {
        self.with(|s| s.gpu.clone()).flatten()
    }
    /// Current window size in physical pixels and its scale factor. A change
    /// after the first report counts as a resize.
    pub fn set_window(&self, width: u32, height: u32, scale_factor: f32) {
        self.with(|s| {
            if s.window != [0, 0] && (s.window != [width, height] || s.scale_factor != scale_factor)
            {
                s.resizes += 1;
            }
            s.window = [width, height];
            s.scale_factor = scale_factor;
        });
    }
    /// Text scale, density name and dark mode in use.
    pub fn set_ui(&self, text_scale: f32, density: &str, dark: bool) {
        self.with(|s| {
            s.text_scale = text_scale;
            s.density = density.to_owned();
            s.dark = Some(dark);
        });
    }
    /// Every page the application can show, for the coverage finding.
    pub fn set_known_pages(&self, pages: &[&str]) {
        self.with(|s| s.known_pages = pages.iter().map(|p| (*p).to_owned()).collect());
    }
    /// Called once, with the JSON document, by the first [`finish`](Self::finish).
    pub fn set_on_finish(&self, hook: impl Fn(&str) + Send + Sync + 'static) {
        self.with(|s| s.on_finish = Some(Arc::new(hook)));
    }

    // ---- Navigation and lifecycle --------------------------------------

    /// The application now shows page `page` (a stable id, e.g. `buttons`).
    /// Repeating the current page is ignored.
    pub fn record_navigation(&self, page: &str) {
        // A hang from now on is of this page.
        iron_engine_runtime::observe::set_hang_page(Some(page));
        let observer = iron_engine_runtime::observe::global();
        if observer.is_enabled() {
            observer.instant("app", "navigate", 0, iron_engine_runtime::observe::now_ms());
        }
        let now = Instant::now();
        self.with(|s| {
            let Some(index) = s.page_index(page) else {
                return;
            };
            if s.current == Some(index) {
                return;
            }
            s.close_hover(now);
            s.close_dwell(now);
            s.current = Some(index);
            s.page_entered = Some(now);
            s.navigated = Some(now);
            if let Some(stats) = s.pages.get_mut(index) {
                stats.visits += 1;
            }
            if s.navigation.len() >= NAVIGATION_CAPACITY {
                s.navigation.pop_front();
                s.navigation_dropped += 1;
            }
            let at = s.now_since_start(now);
            s.navigation.push_back((at, index));
        });
    }
    /// Starts a new measurement phase. Zeroes what accumulated from
    /// frames and input since the start (frame counters and histograms, cpu,
    /// reactive, interval, wait and GPU samples, latency, slow frames, paint
    /// totals, the per-page records, input events, evidence, pointer and
    /// hover counters, issues, the navigation log, timer statistics, and the
    /// renderer work aggregates with their pending GPU readbacks).
    ///
    /// KEPT: session identity (id, app, version, start time), the lifecycle
    /// milestones (so the next frame is not a `startup` frame), the window,
    /// UI and GPU descriptions, the page list and the current page (its dwell
    /// and visit count restart now), the last scene fingerprint, the pending
    /// causes and tick owners, the open frame, in-flight pointer gestures
    /// (hover, press, recent presses), hidden-page time, and the renderer's
    /// memory, pipeline, surface and device state. Frame deltas are taken
    /// from each frame's own begin and end counters, so no baseline is needed.
    /// `session.measured_since_ms` and `session.resets` tell the phase apart.
    pub fn reset_measurements(&self) {
        let now = Instant::now();
        self.with(|s| {
            let at = s.now_since_start(now);
            s.measured_since = at;
            s.resets += 1;
            s.resizes = 0;
            // Frames.
            s.frames = 0;
            s.frames_aborted = 0;
            s.frame_histogram = [0; FRAME_BUCKETS_MS.len() + 1];
            s.frames_by_cause = [0; 7];
            s.slow_by_cause = [0; 7];
            s.cpu = Samples::new(GLOBAL_SAMPLE_CAPACITY);
            s.reactive = Samples::new(GLOBAL_SAMPLE_CAPACITY);
            s.interval = Samples::new(GLOBAL_SAMPLE_CAPACITY);
            s.acquire_wait = Samples::new(GLOBAL_SAMPLE_CAPACITY);
            s.present_wait = Samples::new(GLOBAL_SAMPLE_CAPACITY);
            s.gpu_ms = Samples::new(GLOBAL_SAMPLE_CAPACITY);
            s.frames_unchanged = 0;
            s.paint_culled = 0;
            s.paint_repainted = 0;
            s.paint_reused = 0;
            s.paint_repaint = crate::core::paint_cache::RepaintReasons::default();
            s.slow.clear();
            s.slow_dropped = 0;
            // Input.
            s.latency = Samples::new(GLOBAL_SAMPLE_CAPACITY);
            s.latency_until_frame = Samples::new(GLOBAL_SAMPLE_CAPACITY);
            s.latency_in_frame = Samples::new(GLOBAL_SAMPLE_CAPACITY);
            s.events.clear();
            s.dropped = 0;
            s.awaiting.clear();
            s.move_awaiting = None;
            s.pointer_moves = 0;
            s.pointer_distance = 0.0;
            s.hover_spans = 0;
            s.evidence = evidence::Evidence::default();
            // Issues, timers.
            s.issues.clear();
            s.issues_dropped = 0;
            s.issue_counts.clear();
            s.timers = TimerStats::new();
            // Pages: same ids and order (indices stay valid), empty records.
            for page in &mut s.pages {
                *page = PageStats::new(&page.id);
            }
            s.navigation.clear();
            s.navigation_dropped = 0;
            if let Some(index) = s.current {
                s.page_entered = Some(now);
                if let Some(page) = s.pages.get_mut(index) {
                    page.visits = 1;
                }
                s.navigation.push_back((at, index));
            }
            // Renderer work; memory, pipelines, surface and device are kept.
            let r = &mut s.render;
            r.frames = 0;
            r.frames_by_path = [0; 2];
            r.frames_measured = 0;
            r.frames_with_gpu = 0;
            r.gpu_missing = 0;
            r.gpu_unattributed = 0;
            r.gpu_by_path = [
                Samples::new(GLOBAL_SAMPLE_CAPACITY),
                Samples::new(GLOBAL_SAMPLE_CAPACITY),
            ];
            r.totals = [0; gpu::WORK_FIELDS.len()];
            r.upload = Samples::new(GLOBAL_SAMPLE_CAPACITY);
            r.max_blur_pool_bytes = 0;
            r.pending.clear();
            r.slow.clear();
            r.slow_dropped = 0;
        });
    }
    /// First time the host reached `milestone`; later calls are ignored.
    pub fn mark(&self, milestone: Milestone) {
        let now = Instant::now();
        self.with(|s| {
            let at = s.now_since_start(now);
            if let Some(slot) = s.milestones.get_mut(milestone.index()) {
                slot.get_or_insert(at);
            }
        });
    }
    /// Time from the session start to `milestone`, once reached.
    pub fn milestone(&self, milestone: Milestone) -> Option<Duration> {
        self.with(|s| s.milestones.get(milestone.index()).copied().flatten())
            .flatten()
    }
    /// A warning, error or recovery step. `code` is stable (`gpu_init_failed`);
    /// `message` is truncated and must not carry user content.
    pub fn record_issue(&self, severity: Severity, area: Area, code: &'static str, message: &str) {
        self.with(|s| s.record_issue(severity, area, code, message));
        let observer = iron_engine_runtime::observe::global();
        if observer.is_enabled() {
            observer.issue(iron_engine_runtime::observe::Issue {
                at_ms: iron_engine_runtime::observe::now_ms(),
                severity: match severity {
                    Severity::Info => iron_engine_runtime::observe::Severity::Info,
                    Severity::Warn => iron_engine_runtime::observe::Severity::Warn,
                    Severity::Critical => iron_engine_runtime::observe::Severity::Critical,
                },
                area: match area {
                    Area::Performance => iron_engine_runtime::observe::Area::Frame,
                    Area::Usability => iron_engine_runtime::observe::Area::Input,
                    Area::Stability => iron_engine_runtime::observe::Area::Failure,
                },
                code,
                message: truncate(message, 200),
            });
        }
    }
    /// Ends the session: closes the page dwell and the hover span, and calls
    /// the hook of [`set_on_finish`](Self::set_on_finish) with the document.
    /// Only the first call does anything; it returns whether it was that one.
    pub fn finish(&self, reason: &str) -> bool {
        let now = Instant::now();
        let done = self.with(|s| {
            if s.finished.is_some() {
                return None;
            }
            s.close_hover(now);
            s.close_dwell(now);
            s.finished = Some((now, reason.to_owned()));
            Some(
                s.on_finish
                    .clone()
                    .map(|hook| (hook, json::render(s, true, None))),
            )
        });
        match done.flatten() {
            Some(Some((hook, document))) => {
                hook(&document);
                true
            }
            Some(None) => true,
            None => false,
        }
    }
    /// Whether the session has been finished.
    pub fn is_finished(&self) -> bool {
        self.with(|s| s.finished.is_some()).unwrap_or(false)
    }

    // ---- Input ----------------------------------------------------------

    /// Distance (dp) a press may travel and still end as a click: the host's
    /// drag threshold. Non-finite or non-positive values are ignored.
    pub fn set_click_slop(&self, dp: f32) {
        if dp.is_finite() && dp > 0.0 {
            self.with(|s| s.click_slop = dp);
        }
    }

    /// A pointer press (`pressed`) or release at `position` (logical dp).
    ///
    /// A release that ends a press of the same button on the same target
    /// (both `None` counts: empty background) within the click slop is a
    /// **click**. Only whole clicks are judged (rules version 3):
    ///
    /// * dead click: neither the press, nor the release, nor the resulting
    ///   `Click` was handled (`handled` of a release is the merged response
    ///   of the up and the click events). A press ignored and a release
    ///   handled (a select that opens on release) is not dead;
    /// * rage click: the third click within 700 ms and 24 dp, marked on the
    ///   press of that click;
    /// * disabled click: the pressed target was disabled.
    ///
    /// A press released elsewhere (a drag, a press that opened a popup under
    /// the pointer) is not a click.
    pub fn pointer_button(
        &self,
        pressed: bool,
        button: u8,
        position: [f32; 2],
        target: Option<TelemetryTarget>,
        handled: bool,
    ) {
        self.pointer_button_with_chain(pressed, button, position, target, handled, Vec::new());
    }

    /// [`pointer_button`](Self::pointer_button) with the widgets under the
    /// pointer (topmost first, see [`TelemetryHit::chain`]). A dead click or
    /// a rage burst keeps them, with the press and release records and the
    /// events just before, in the `evidence` section.
    pub fn pointer_button_with_chain(
        &self,
        pressed: bool,
        button: u8,
        position: [f32; 2],
        target: Option<TelemetryTarget>,
        handled: bool,
        chain: Vec<TelemetryHit>,
    ) {
        let now = Instant::now();
        self.with(|s| {
            if pressed {
                let disabled = target.as_ref().is_some_and(|t| t.disabled);
                let target_id = target.as_ref().map(|t| t.id);
                if let (Some(span), Some(t)) = (&mut s.hover, &target) {
                    if span.target.id == t.id {
                        span.clicked = true;
                    }
                }
                let seq = s.push_event(now, InputKind::PointerDown { button }, target, handled);
                let down = s.event_mut(seq).map(|e| e.clone());
                s.pending_press = Some(PendingPress {
                    seq,
                    down,
                    chain,
                    button,
                    handled,
                    disabled,
                    target: target_id,
                    position,
                });
                return;
            }
            let target_id = target.as_ref().map(|t| t.id);
            let up_seq = s.push_event(now, InputKind::PointerUp { button }, target, handled);
            let Some(press) = s.pending_press.take() else {
                return;
            };
            let travel = (position[0] - press.position[0]).hypot(position[1] - press.position[1]);
            if press.button != button || press.target != target_id || travel >= s.click_slop {
                return;
            }
            let dead = !press.handled && !handled;
            let mut rage = false;
            if button == 0 {
                s.recent_presses.push_back((now, press.position));
                while s.recent_presses.len() > RAGE_CLICKS {
                    s.recent_presses.pop_front();
                }
                rage = s.recent_presses.len() == RAGE_CLICKS
                    && s.recent_presses.front().is_some_and(|(first, origin)| {
                        now.saturating_duration_since(*first) <= RAGE_WINDOW
                            && s.recent_presses.iter().all(|(_, p)| {
                                (p[0] - origin[0]).hypot(p[1] - origin[1]) <= RAGE_RADIUS_DP
                            })
                    });
                if rage {
                    s.recent_presses.clear();
                }
            }
            if let Some(event) = s.event_mut(press.seq) {
                event.dead_click = dead;
                event.disabled_click = press.disabled;
                event.rage_click = rage;
            }
            if let Some(page) = s.page_mut() {
                page.clicks += 1;
                page.dead_clicks += u64::from(dead);
                page.disabled_clicks += u64::from(press.disabled);
                page.rage_clicks += u64::from(rage);
            }
            if let Some(down) = press.down {
                s.note_click(evidence::ClickEnd {
                    down,
                    up_seq,
                    down_position: press.position,
                    up_position: position,
                    down_chain: press.chain,
                    up_chain: chain,
                    dead,
                    rage,
                    disabled: press.disabled,
                    primary: button == 0,
                    burst: RAGE_CLICKS,
                });
            }
        });
    }

    /// A pointer move to `position`. Only aggregated (count and distance);
    /// `changed` (hover or drag changed something) makes the next frame an
    /// input frame and gives a latency sample.
    pub fn pointer_moved(&self, position: [f32; 2], changed: bool) {
        let now = Instant::now();
        self.with(|s| {
            s.pointer_moves += 1;
            if let Some(last) = s.last_pointer {
                s.pointer_distance +=
                    f64::from((position[0] - last[0]).hypot(position[1] - last[1]));
            }
            s.last_pointer = Some(position);
            s.last_input = Some(now);
            if changed && s.move_awaiting.is_none() {
                s.move_awaiting = Some(now);
            }
        });
    }

    /// The hovered control changed (`None`: nothing interactive under the
    /// pointer). Closes the previous hover span.
    pub fn hover_changed(&self, target: Option<TelemetryTarget>) {
        let now = Instant::now();
        self.with(|s| {
            if s.hover.as_ref().map(|h| h.target.id) == target.as_ref().map(|t| t.id) {
                return;
            }
            s.close_hover(now);
            s.hover = target.map(|target| HoverSpan {
                started: now,
                target,
                clicked: false,
            });
        });
    }

    /// A wheel or touchpad scroll step of `dx`, `dy` dp.
    pub fn wheel(&self, dx: f32, dy: f32, target: Option<TelemetryTarget>, handled: bool) {
        let now = Instant::now();
        let distance = dx.hypot(dy);
        self.with(|s| {
            let at = s.now_since_start(now);
            if let Some(page) = s.page_mut() {
                page.scroll_distance += f64::from(distance);
            }
            let merge = s.events.back().is_some_and(|last| {
                last.kind == InputKind::Wheel
                    && at.saturating_sub(last.at) <= Duration::from_millis(300)
                    && last.target.as_ref().map(|t| t.id) == target.as_ref().map(|t| t.id)
            });
            if merge {
                s.last_input = Some(now);
                let mut wait_for_frame = None;
                if let Some(last) = s.events.back_mut() {
                    last.distance_dp += distance;
                    last.handled |= handled;
                    // A merged step keeps the latency of the first frame it got.
                    if handled && !last.frame {
                        wait_for_frame = Some(last.seq);
                    }
                }
                if let Some(seq) = wait_for_frame {
                    if !s.awaiting.contains(&seq) {
                        s.awaiting.push(seq);
                    }
                }
                return;
            }
            let seq = s.push_event(now, InputKind::Wheel, target, handled);
            if let Some(event) = s.event_mut(seq) {
                event.distance_dp = distance;
            }
            if let Some(page) = s.page_mut() {
                page.wheel_events += 1;
            }
        });
    }

    /// A key press, by legacy key code. Only its [`KeyCategory`] is kept.
    /// `target` is the focused widget, if any.
    pub fn key_down(
        &self,
        key_code: u32,
        ctrl: bool,
        alt: bool,
        target: Option<TelemetryTarget>,
        handled: bool,
    ) {
        let now = Instant::now();
        let category = KeyCategory::from_key_code(key_code, ctrl, alt);
        let tab = key_code == vk::Tab && !ctrl && !alt;
        self.with(|s| {
            s.push_event(now, InputKind::Key(category), target, handled);
            if tab {
                if let Some(page) = s.page_mut() {
                    page.tab_presses += 1;
                }
            }
        });
    }

    /// Committed input-method or soft-keyboard text of `chars` characters.
    pub fn ime_commit(&self, chars: usize, target: Option<TelemetryTarget>, handled: bool) {
        let now = Instant::now();
        let chars = u32::try_from(chars).unwrap_or(u32::MAX);
        self.with(|s| {
            s.push_event(now, InputKind::ImeCommit { chars }, target, handled);
        });
    }

    /// Keyboard focus moved to `target` (`None`: no focus).
    pub fn focus_changed(&self, target: Option<TelemetryTarget>, by_keyboard: bool) {
        let now = Instant::now();
        self.with(|s| {
            let id = target.as_ref().map(|t| t.id);
            let last_input = s.last_input;
            s.push_event(now, InputKind::FocusChange { by_keyboard }, target, false);
            s.last_input = last_input;
            if let Some(page) = s.page_mut() {
                page.focus_changes += 1;
                if let Some(id) = id {
                    if page.focus_targets.len() < FOCUS_SET_CAPACITY {
                        page.focus_targets.insert(id);
                    }
                }
            }
        });
    }

    /// A component asked the host for feedback of `kind`
    /// ([`request_feedback`](crate::core::feedback::request_feedback)). The
    /// record is not user input: the time of the last input stays as it was.
    pub fn feedback(&self, kind: crate::core::feedback::FeedbackKind) {
        let now = Instant::now();
        self.with(|s| {
            let last_input = s.last_input;
            s.push_event(now, InputKind::Feedback { kind }, None, false);
            s.last_input = last_input;
        });
    }

    /// An action from an assistive technology (screen reader click, focus...).
    pub fn accessibility_action(&self, target: Option<TelemetryTarget>, handled: bool) {
        let now = Instant::now();
        self.with(|s| {
            s.push_event(now, InputKind::AccessibilityAction, target, handled);
            if let Some(page) = s.page_mut() {
                page.assistive_actions += 1;
            }
        });
    }

    // ---- Frames ---------------------------------------------------------

    /// Hint for the cause of the next frame (resize, theme, job, animation).
    /// Input needs no hint: handled events mark themselves.
    pub fn note_cause(&self, cause: FrameCause) {
        self.with(|s| s.pending_causes |= cause.bit());
    }

    /// A frame starts now; `counters` are the diagnostics counters, if the
    /// host has them, so the frame can report its engine work. Replaces a
    /// frame left open by an aborted draw.
    pub fn frame_begin(&self, counters: Option<FrameCounters>) {
        self.frame_begin_at(counters, Instant::now());
    }

    /// [`frame_begin`](Self::frame_begin) at an explicit instant (tests and
    /// hosts with their own frame clock).
    pub fn frame_begin_at(&self, counters: Option<FrameCounters>, started: Instant) {
        self.with(|s| {
            if s.frame_open.is_some() {
                s.frames_aborted += 1;
            }
            s.frame_open = Some(OpenFrame::new(started, counters));
        });
    }

    /// The open frame blocked for `waited` in `kind` (swapchain acquisition
    /// or present). The time is reported apart and subtracted from the
    /// frame's CPU time, so a vsync-paced frame does not look slow.
    pub fn frame_wait(&self, kind: FrameWait, waited: Duration) {
        self.with(|s| {
            if let Some(open) = &mut s.frame_open {
                match kind {
                    FrameWait::Acquire => open.acquire_wait += waited,
                    FrameWait::Present => open.present_wait += waited,
                }
            }
        });
    }

    /// Fingerprint of the open frame's scene buffers ([`FrameFingerprint`]).
    /// Equal to the previous frame's: the frame changed nothing visible.
    pub fn frame_fingerprint(&self, fingerprint: u64) {
        self.with(|s| {
            if let Some(open) = &mut s.frame_open {
                open.fingerprint = Some(fingerprint);
            }
        });
    }

    /// Widget types whose `tick` reported an active animation in a host step
    /// (`iron_engine_core::core::dirty::take_tick_owners`); the next frame is
    /// attributed to them. Bounded; nothing is recorded at rest.
    pub fn note_tick_owners(&self, owners: &[&'static str]) {
        if owners.is_empty() {
            return;
        }
        self.with(|s| {
            for owner in owners {
                if s.pending_owners.len() >= PENDING_OWNER_CAPACITY {
                    break;
                }
                if !s.pending_owners.contains(owner) {
                    s.pending_owners.push(owner);
                }
            }
        });
    }

    /// The test instrumentation (the MCP server answering a tool, its
    /// per-frame poll, a wait's paced frame) asked for the next frame. That
    /// frame is not a rest frame unless something of the app named itself
    /// as its owner or gave it another cause.
    pub fn note_instrumentation_frame(&self) {
        self.with(|s| s.pending_instrumentation = true);
    }

    /// Rest frames by owner over the whole run, `(owner, idle,
    /// visible)`; not cleared by [`reset_measurements`](Self::reset_measurements),
    /// so two reads give the owners of an interval.
    pub fn rest_owner_totals(&self) -> Vec<(&'static str, u64, u64)> {
        self.with(|s| s.rest_owner_totals.clone())
            .unwrap_or_default()
    }

    /// [`frame_begin`](Self::frame_begin) unless a frame is already open;
    /// returns whether it opened one (the caller then ends it). For scene
    /// builds that run inside a presented frame or on their own (tests).
    pub fn frame_begin_if_idle(&self, counters: Option<FrameCounters>) -> bool {
        let started = Instant::now();
        self.with(|s| {
            if s.frame_open.is_some() {
                return false;
            }
            s.frame_open = Some(OpenFrame::new(started, counters));
            true
        })
        .unwrap_or(false)
    }

    /// The open frame was abandoned (layout rejected, surface lost).
    pub fn frame_abort(&self) {
        self.with(|s| {
            if s.frame_open.take().is_some() {
                s.frames_aborted += 1;
            }
        });
    }

    /// The open frame ended (presented, or its scene was built headless).
    pub fn frame_end(&self, counters: Option<FrameCounters>) {
        self.frame_end_at(counters, Instant::now());
    }

    /// [`frame_end`](Self::frame_end) at an explicit instant. The frame's CPU
    /// time is `now - start` minus the waits reported with
    /// [`frame_wait`](Self::frame_wait); the full interval is kept apart.
    pub fn frame_end_at(&self, counters: Option<FrameCounters>, now: Instant) {
        self.with(|s| {
            let Some(open) = s.frame_open.take() else {
                return;
            };
            let interval = now.saturating_duration_since(open.started);
            let waits = open.acquire_wait + open.present_wait;
            let cpu_ms = ms(interval.saturating_sub(waits));
            s.interval.push(ms(interval));
            s.acquire_wait.push(ms(open.acquire_wait));
            s.present_wait.push(ms(open.present_wait));
            let owners = std::mem::take(&mut s.pending_owners);
            let instrumented = std::mem::take(&mut s.pending_instrumentation);
            let delta = counters
                .zip(open.counters)
                .map(|(end, begin)| end.since(begin));
            let reactive_ns = delta.map(|d| d.reactive_ns);
            let work = delta.map(|d| d.work).unwrap_or_default();
            let at = s.now_since_start(now);
            let frame_at = s.now_since_start(open.started);
            // Handled input that waited too long never caused a frame.
            let awaiting = std::mem::take(&mut s.awaiting);
            let mut input_events = 0usize;
            let page = s.page_for_record();
            for seq in awaiting {
                let Some(event) = s.event_mut(seq) else {
                    continue;
                };
                let event_at = event.at;
                let latency = at.saturating_sub(event_at);
                if latency > AWAIT_LIMIT {
                    continue;
                }
                event.frame = true;
                let latency_ms = ms(latency);
                event.latency_ms = Some(latency_ms as f32);
                input_events += 1;
                s.latency.push(latency_ms);
                // An event handled inside the frame waited nothing for it.
                let until_frame = ms(frame_at.saturating_sub(event_at));
                s.latency_until_frame.push(until_frame);
                s.latency_in_frame.push((latency_ms - until_frame).max(0.0));
                if let Some(stats) = page.and_then(|p| s.pages.get_mut(p)) {
                    stats.latency.push(latency_ms);
                }
            }
            let mut hover_only = false;
            if let Some(moved) = s.move_awaiting.take() {
                let latency = now.saturating_duration_since(moved);
                if latency <= AWAIT_LIMIT {
                    let latency_ms = ms(latency);
                    s.latency.push(latency_ms);
                    if let Some(stats) = page.and_then(|p| s.pages.get_mut(p)) {
                        stats.latency.push(latency_ms);
                    }
                    hover_only = input_events == 0;
                }
            }
            let cause = s.resolve_cause(input_events > 0 || hover_only);
            s.pending_causes = 0;
            if let Some(first_frame) = s.milestones.get_mut(Milestone::FirstFrame.index()) {
                if first_frame.is_none() {
                    *first_frame = Some(at);
                }
            }
            s.frames += 1;
            let bucket = FRAME_BUCKETS_MS
                .iter()
                .position(|bound| cpu_ms <= *bound)
                .unwrap_or(FRAME_BUCKETS_MS.len());
            if let Some(count) = s.frame_histogram.get_mut(bucket) {
                *count += 1;
            }
            let cause_index = cause as usize;
            if let Some(count) = s.frames_by_cause.get_mut(cause_index) {
                *count += 1;
            }
            s.cpu.push(cpu_ms);
            // The reactive part of the frame (graph timing is on
            // while the host reports counters).
            let reactive_ms = reactive_ns.unwrap_or(0) as f64 / 1_000_000.0;
            let timed = reactive_ns.is_some();
            if timed {
                s.reactive.push(reactive_ms);
            }
            let slow = cpu_ms > SLOW_FRAME_MS;
            if slow {
                if let Some(count) = s.slow_by_cause.get_mut(cause_index) {
                    *count += 1;
                }
            }
            // A frame woken by a posted job of the app (not the
            // test instrumentation's) is a rest frame too: nothing the user
            // did asked for it, and its owner names the job's post site.
            // A page that just opened builds, uploads and animates in, whoever
            // asked for it. The start of the frame decides: a long first frame
            // is still the opening.
            let opening = s
                .navigated
                .is_some_and(|at| open.started.saturating_duration_since(at) <= REST_AFTER_INPUT);
            let rest = matches!(
                cause,
                FrameCause::Animation | FrameCause::Other | FrameCause::Job
            ) && !opening
                && s.last_input
                    .is_none_or(|last| now.saturating_duration_since(last) > REST_AFTER_INPUT)
                // A frame only the test instrumentation asked for.
                && !(instrumented && owners.is_empty() && matches!(cause, FrameCause::Other));
            // Renderer work and GPU memory reported for this frame.
            let frame_no = s.frames;
            let mut render_summary = None;
            if let Some(render) = open.render {
                // What a page shows for the first time has to be sent once.
                let light = !opening && (cause == FrameCause::Input || rest);
                let page_render = match page {
                    Some(p) => s.pages.get_mut(p).map(|p| &mut p.render),
                    None => None,
                };
                render_summary = Some(s.render.record_frame(
                    render,
                    frame_no,
                    at,
                    page,
                    cause,
                    light,
                    page_render,
                ));
            }
            if let Some(memory) = open.memory {
                s.render.record_memory(memory, at);
            }
            // Every widget that ran `render` (retained or not, flat or
            // ordered frame), not only the retained ones the cache tracks.
            let repainted = work.paint.widgets_rendered;
            // Did the frame change the picture? Exact with the scene
            // fingerprint the host reports; without one, "some widget
            // rendered" is the fallback.
            let changed = match (open.fingerprint, s.last_fingerprint) {
                (Some(now_print), Some(last)) => now_print != last,
                (Some(_), None) => true,
                (None, _) => repainted > 0 || work.paint.text_generated > 0,
            };
            if open.fingerprint.is_some() {
                s.last_fingerprint = open.fingerprint;
                s.frames_unchanged += u64::from(!changed);
            }
            // Process-wide paint totals, with or without a page.
            s.paint_culled += work.paint.widgets_culled;
            s.paint_repainted += repainted;
            s.paint_reused += work.paint.widgets_reused;
            s.paint_repaint = s.paint_repaint.plus(work.paint.repaint);
            let no_paint = hover_only && !changed;
            #[cfg(feature = "inspector")]
            let component_times =
                crate::core::widget::timing::frame_since(&mut s.component_frames_seen);
            if let Some(stats) = page.and_then(|p| s.pages.get_mut(p)) {
                #[cfg(feature = "inspector")]
                for time in component_times.iter().flatten() {
                    let at = time.origin.map(crate::inspector::place).unwrap_or_default();
                    let phase = time.phase.as_str();
                    let room = stats.slow_components.len() < REST_OWNER_CAPACITY;
                    let known = stats.slow_components.iter_mut().find(|known| {
                        known.component == time.type_name && known.phase == phase && known.at == at
                    });
                    match known {
                        Some(known) => {
                            known.frames += 1;
                            known.own += time.own;
                            known.slowest = known.slowest.max(time.own);
                        }
                        None if room => {
                            stats.slow_components.push(samples::SlowComponent {
                                component: time.type_name,
                                at,
                                phase,
                                frames: 1,
                                own: time.own,
                                slowest: time.own,
                            });
                        }
                        None => stats.slow_components_dropped += 1,
                    }
                }
                stats.frames += 1;
                if let Some(count) = stats.frames_by_cause.get_mut(cause_index) {
                    *count += 1;
                }
                stats.cpu.push(cpu_ms);
                if timed {
                    stats.reactive.push(reactive_ms);
                }
                stats.slow_frames += u64::from(slow);
                stats.rest_frames += u64::from(rest);
                if rest {
                    stats.rest_frames_visible += u64::from(changed);
                    stats.rest_frames_idle += u64::from(!changed);
                    let fallback = [match cause {
                        FrameCause::Animation => "cause:animation",
                        FrameCause::Job => "cause:job",
                        _ => "cause:other",
                    }];
                    let names: &[&'static str] = if owners.is_empty() {
                        &fallback
                    } else {
                        &owners
                    };
                    for name in names {
                        let totals = &mut s.rest_owner_totals;
                        match totals.iter().position(|o| o.0 == *name) {
                            Some(at) => {
                                if let Some(entry) = totals.get_mut(at) {
                                    entry.1 += u64::from(!changed);
                                    entry.2 += u64::from(changed);
                                }
                            }
                            None if totals.len() < REST_OWNER_CAPACITY => {
                                totals.push((name, u64::from(!changed), u64::from(changed)));
                            }
                            None => {}
                        }
                        let full = stats.rest_owners.len() >= REST_OWNER_CAPACITY;
                        match stats.rest_owners.iter_mut().find(|o| o.0 == *name) {
                            Some(entry) => {
                                entry.1 += u64::from(!changed);
                                entry.2 += u64::from(changed);
                            }
                            None if !full => stats.rest_owners.push((
                                name,
                                u64::from(!changed),
                                u64::from(changed),
                            )),
                            None => stats.rest_owners_dropped += 1,
                        }
                    }
                }
                stats.hover_frames_without_paint += u64::from(no_paint);
                let solves = work.layout.solves.max(work.layout_solves);
                if solves > 0 {
                    stats.layout_frames += 1;
                    stats.layout_solves += solves;
                    stats.max_solves = stats.max_solves.max(solves);
                }
                stats.nodes_laid_out += work.layout.nodes_laid_out;
                stats.nodes_painted += work.layout.nodes_painted;
                stats.widgets_repainted += repainted;
                stats.widgets_reused += work.paint.widgets_reused;
                stats.widgets_culled += work.paint.widgets_culled;
                stats.repaint = stats.repaint.plus(work.paint.repaint);
                stats.text_bytes += work.text_bytes_emitted;
            }
            if slow {
                if s.slow.len() >= SLOW_FRAME_CAPACITY {
                    s.slow.pop_front();
                    s.slow_dropped += 1;
                }
                s.slow.push_back(SlowFrame {
                    at,
                    page,
                    cpu_ms,
                    interval_ms: ms(interval),
                    cause,
                    layout_solves: work.layout.solves.max(work.layout_solves),
                    nodes_laid_out: work.layout.nodes_laid_out,
                    nodes_painted: work.layout.nodes_painted,
                    widgets_repainted: repainted,
                    widgets_reused: work.paint.widgets_reused,
                    widgets_culled: work.paint.widgets_culled,
                    text_bytes: work.text_bytes_emitted,
                    frame: frame_no,
                    render: render_summary,
                    gpu_ms: None,
                });
            }
        });
    }

    /// GPU execution times (ms) read back from timestamp queries, without a
    /// frame tag: they count in `frames.gpu_ms` only. Prefer
    /// [`gpu_timings`](Self::gpu_timings).
    pub fn gpu_samples(&self, samples_ms: impl IntoIterator<Item = f64>) {
        let mut samples = samples_ms.into_iter().peekable();
        if samples.peek().is_none() {
            return;
        }
        self.with(|s| {
            for sample in samples {
                if sample.is_finite() && sample >= 0.0 {
                    s.gpu_ms.push(sample);
                    s.render.gpu_unattributed += 1;
                }
            }
        });
    }

    // ---- GPU and wgpu level ---------------------------------

    /// Whether the device measures GPU time: `source` names how
    /// (`timestamp_query`, `webgpu_timestamp_query`) and `reason` why not.
    pub fn set_gpu_timing(&self, supported: bool, source: &str, reason: Option<&str>) {
        let reason = reason.map(|r| truncate(r, MESSAGE_MAX_CHARS));
        let source = truncate(source, 64);
        self.with(|s| s.render.timing = Some((supported, source, reason)));
    }

    /// The open frame's renderer counters ([`CompositionStats`](crate::scene::CompositionStats))
    /// and the tag of its GPU timestamp scope, when one was encoded. Atlas
    /// resets and dropped glyphs are the renderer's cumulative counters; the
    /// recorder keeps the per-frame difference.
    pub fn frame_render(
        &self,
        path: RenderPath,
        stats: &crate::scene::CompositionStats,
        gpu_tag: Option<u64>,
    ) {
        let stats = *stats;
        self.with(|s| {
            if let Some(open) = &mut s.frame_open {
                open.render = Some(gpu::FrameRender {
                    path,
                    stats,
                    tag: gpu_tag,
                });
            }
        });
    }

    /// GPU memory seen by the open frame. Sampled only on frames: the
    /// series has as many points as frames (bounded, decimated).
    pub fn frame_gpu_memory(&self, memory: TelemetryGpuMemory) {
        self.with(|s| {
            if let Some(open) = &mut s.frame_open {
                open.memory = Some(memory);
            }
        });
    }

    /// GPU times `(tag, ms)` read back from timestamp queries, one or more
    /// frames after the frame that encoded them; each is attributed to the
    /// frame that reported the same tag in [`frame_render`](Self::frame_render).
    pub fn gpu_timings(&self, samples: impl IntoIterator<Item = (u64, f64)>) {
        let mut samples = samples.into_iter().peekable();
        if samples.peek().is_none() {
            return;
        }
        self.with(|s| {
            for (tag, sample) in samples {
                if !sample.is_finite() || sample < 0.0 {
                    continue;
                }
                s.gpu_ms.push(sample);
                let Some(frame) = s.render.take_pending(tag) else {
                    s.render.gpu_unattributed += 1;
                    continue;
                };
                s.render.frames_with_gpu += 1;
                s.render.gpu_samples_for(frame.path).push(sample);
                if let Some(page) = frame.page.and_then(|p| s.pages.get_mut(p)) {
                    page.render.gpu_ms.push(sample);
                }
                s.render.record_slow(frame, sample);
                if let Some(slow) = s.slow.iter_mut().rev().find(|f| f.frame == frame.frame) {
                    slow.gpu_ms = Some(sample);
                }
            }
        });
    }

    /// Current counters of the host's timestamp profilers.
    pub fn set_gpu_profiler(&self, counters: TelemetryGpuProfiler) {
        self.with(|s| s.render.profiler = counters);
    }

    /// Why the OS video-memory budget is not available, when it is not
    /// (for example the browser exposes no GPU memory counters).
    pub fn set_gpu_memory_note(&self, note: Option<&str>) {
        let note = note.map(|n| truncate(n, MESSAGE_MAX_CHARS));
        self.with(|s| s.render.memory_note = note);
    }

    /// A render pipeline (and its shader module) was created: `shader_ms` for
    /// the module plus `pipeline_ms` for the pipeline. `context`: `startup`,
    /// `recovery`, `ordered` (the effect executor created on demand),
    /// `first_use` (a renderer a scene needed for the first time) or
    /// `rebuild`.
    pub fn pipeline_created(
        &self,
        name: &str,
        context: &'static str,
        shader_ms: f64,
        pipeline_ms: f64,
    ) {
        let now = Instant::now();
        let name = truncate(name, 48);
        self.with(|s| {
            let at = s.now_since_start(now);
            s.render.record_pipeline(gpu::PipelineRecord {
                at,
                name,
                context,
                shader_ms: shader_ms.max(0.0),
                pipeline_ms: pipeline_ms.max(0.0),
            });
        });
    }

    /// Pipeline creation so far and the cache kept between runs, for a
    /// metrics reading.
    pub fn pipeline_summary(&self) -> Option<PipelineSummary> {
        self.with(|s| PipelineSummary {
            created: s.render.pipelines_total,
            created_ms: s.render.pipelines_total_ms,
            cache_stored: s.render.pipeline_cache_stored,
            cache_saves: s.render.pipeline_cache_saves,
            cache_saved_bytes: s.render.pipeline_cache_saved_bytes,
        })
    }

    /// What the pipeline cache kept from the last run was when the device
    /// was created: `missing` (first run or cleared storage), `refused`
    /// (another driver or adapter, or damaged) or `valid` with its `bytes`.
    /// With the creation times, it tells a slow start from a cold cache.
    pub fn pipeline_cache_loaded(&self, state: &'static str, bytes: u64) {
        self.with(|s| s.render.pipeline_cache_stored = Some((state, bytes)));
    }

    /// The pipeline cache was handed to storage with `bytes`; reading it
    /// out of the driver took `collect_ms` of the UI thread.
    pub fn pipeline_cache_saved(&self, bytes: u64, collect_ms: f64) {
        self.with(|s| {
            s.render.pipeline_cache_saves += 1;
            s.render.pipeline_cache_saved_bytes = bytes;
            s.render.pipeline_cache_collect_max_ms =
                s.render.pipeline_cache_collect_max_ms.max(collect_ms);
        });
    }

    /// The surface configuration in use (initial or after a change).
    pub fn set_surface(&self, surface: TelemetrySurface) {
        self.with(|s| s.render.surface = Some(surface));
    }

    /// The surface was configured again: `resize`, `lost`, `outdated` or
    /// `restore` (a new surface after a suspension).
    pub fn surface_reconfigured(&self, reason: &'static str) {
        let now = Instant::now();
        self.with(|s| {
            let at = s.now_since_start(now);
            s.render.record_reconfigure(reason, at);
        });
    }

    /// A device-level event (device lost, uncaptured error) of GPU
    /// generation `generation`. Callable from any thread (device callbacks).
    /// `message` comes from the graphics driver, never from user content.
    pub fn gpu_device_event(&self, kind: GpuDeviceEventKind, generation: u64, message: &str) {
        let now = Instant::now();
        let message = truncate(message, MESSAGE_MAX_CHARS);
        self.with(|s| {
            let at = s.now_since_start(now);
            s.render.record_device_event(gpu::DeviceEvent {
                at,
                kind,
                generation,
                message,
            });
        });
    }

    /// GPU generation `generation` became ready (1 at startup, more after
    /// each recovery).
    pub fn gpu_generation_ready(&self, generation: u64) {
        let now = Instant::now();
        self.with(|s| {
            let at = s.now_since_start(now);
            s.render.record_generation(generation, at);
        });
    }

    /// Frames with renderer counters, and of those how many got a GPU time.
    pub fn gpu_coverage(&self) -> (u64, u64) {
        self.with(|s| (s.render.frames, s.render.frames_with_gpu))
            .unwrap_or((0, 0))
    }

    // ---- Export ---------------------------------------------------------

    /// The whole session as an indented `iron-telemetry/1` JSON document,
    /// with the derived `planning` section. Call outside event handling.
    pub fn to_json(&self) -> String {
        self.with(|s| json::render(s, true, None))
            .unwrap_or_default()
    }
    /// Compact document keeping only the last `max_events` raw events and
    /// slow frames (for size-limited transports such as `sendBeacon`).
    pub fn to_json_compact(&self, max_events: Option<usize>) -> String {
        self.with(|s| json::render(s, false, max_events))
            .unwrap_or_default()
    }
    /// Compact document for a transport limited to `max_bytes` (the web
    /// beacon): trims raw events to `max_events`, then fewer, then the
    /// evidence context windows; the evidence click records are never trimmed.
    pub fn to_json_within(&self, max_events: Option<usize>, max_bytes: usize) -> String {
        self.with(|s| json::render_within(s, max_events, max_bytes))
            .unwrap_or_default()
    }
    /// Kept evidence of dead clicks and rage bursts, oldest first.
    pub fn evidence(&self) -> Vec<EvidenceEntry> {
        self.with(|s| s.evidence.entries.iter().cloned().collect())
            .unwrap_or_default()
    }
    /// Improvement candidates derived from the session so far.
    pub fn findings(&self) -> Vec<Finding> {
        self.with(|s| planning::findings(s, Instant::now()))
            .unwrap_or_default()
    }
    /// Stored raw events, oldest first.
    pub fn events(&self) -> Vec<TelemetryEvent> {
        self.with(|s| s.events.iter().cloned().collect())
            .unwrap_or_default()
    }
    /// Raw events dropped because the ring buffer was full.
    pub fn dropped_events(&self) -> u64 {
        self.with(|s| s.dropped).unwrap_or(0)
    }
    /// Frames recorded (presented or built), and their causes.
    pub fn frame_count(&self) -> u64 {
        self.with(|s| s.frames).unwrap_or(0)
    }
    /// Number of frames presented for `cause`.
    pub fn frames_by_cause(&self, cause: FrameCause) -> u64 {
        self.with(|s| s.frames_by_cause.get(cause as usize).copied().unwrap_or(0))
            .unwrap_or(0)
    }
    /// Everything ever recorded: events (including dropped ones), frames,
    /// warnings, navigations and pointer moves. Unchanged while the app rests.
    pub fn record_count(&self) -> u64 {
        self.with(|s| {
            s.next_seq - 1
                + s.frames
                + s.frames_aborted
                + s.issues.len() as u64
                + s.issues_dropped
                + s.navigation.len() as u64
                + s.navigation_dropped
                + s.pointer_moves
                + s.gpu_ms.count
                + s.timers.fires()
                + s.render.pipelines_total
                + s.render.reconfigures_total()
                + s.render.device_counts.iter().sum::<u64>()
        })
        .unwrap_or(0)
    }
    // ---- Timers ----------------------------------------------

    /// One fire of a UI timer (the host installs
    /// `MainConductor::set_timer_observer` with this). Fixed memory, no
    /// allocation; nothing is recorded while no timer fires.
    pub fn record_timer_fire(&self, fire: &TimerFire) {
        self.with(|s| s.timers.record(fire));
        let observer = iron_engine_runtime::observe::global();
        if observer.is_enabled() {
            observer.timer(fire.kind.as_str(), fire.lateness().as_secs_f64() * 1000.0);
        }
    }
    /// What wakes the host at a timer deadline: `wait_until` (winit
    /// `ControlFlow::WaitUntil`) or `set_timeout` (browser).
    pub fn set_timer_wake_source(&self, source: &'static str) {
        self.with(|s| s.timer_wake_source = Some(source));
    }
    /// Web: the browser as family and major version (`Chrome 141`); see
    /// [`browser_from_user_agent`]. Truncated to 64 characters.
    pub fn set_browser(&self, browser: Option<&str>) {
        let browser = browser.map(|b| truncate(b, 64));
        self.with(|s| s.browser = browser);
    }
    /// Web: the page became visible or hidden (`document.visibilityState`).
    /// Hidden pages get their timers throttled by the browser; the time
    /// hidden is reported in `timers.page_hidden_ms`.
    pub fn page_visibility(&self, visible: bool) {
        let observer = iron_engine_runtime::observe::global();
        if observer.is_enabled() {
            let name = if visible {
                "page_visible"
            } else {
                "page_hidden"
            };
            observer.instant("app", name, 0, iron_engine_runtime::observe::now_ms());
        }
        let now = Instant::now();
        self.with(|s| {
            match (visible, s.hidden_since) {
                (true, Some(since)) => {
                    s.page_hidden += now.saturating_duration_since(since);
                    s.hidden_since = None;
                }
                (false, None) => s.hidden_since = Some(now),
                _ => {}
            }
            s.page_visible = Some(visible);
        });
    }
    /// Timer statistics so far.
    pub fn timer_stats(&self) -> TimerStats {
        self.with(|s| s.timers).unwrap_or_default()
    }

    /// Id of the session (start time based), used in file names.
    pub fn session_id(&self) -> String {
        self.with(|s| s.session_id.clone()).unwrap_or_default()
    }
    /// Start of the session, in milliseconds since the Unix epoch.
    pub fn started_unix_ms(&self) -> u64 {
        self.with(|s| s.started_unix_ms).unwrap_or(0)
    }
}
