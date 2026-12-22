//! Hangs: the UI thread stopped answering.
//!
//! `long_task` says a piece of work took long, after it ended. A hang is
//! told while it happens, and from outside: the UI thread marks the start
//! of each turn of its loop ([`turn`]) and the moment it goes back to wait
//! for events ([`rest`]); a watch thread sees a turn that passed the limit,
//! takes the stack of the UI thread where the platform can give it, and
//! opens an incident. The UI thread closes it, with its duration, when it
//! answers again. A turn that passed the limit and ended before the watch
//! looked is an incident too, without a stack.
//!
//! Nothing runs until [`set_watching`] turns the watch on; off, a turn costs
//! one atomic load. There is no watch thread on wasm32: nothing is recorded
//! there.

use super::metrics::{Metric, MetricKind, TimeHistogram};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A turn of the UI loop longer than this is a hang, unless
/// [`set_limit`] says otherwise.
pub const DEFAULT_HANG_LIMIT: Duration = Duration::from_millis(250);
/// Incidents kept (the oldest goes first).
pub const HANG_CAPACITY: usize = 32;

/// Why a turn of the UI loop counts as a hang.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HangCause {
    /// An event handler, or other work of the loop, did not return.
    Stall,
    /// A frame took longer than the limit to build.
    LateFrame,
    /// Work posted to the UI thread (a task, a job's answer) blocked it.
    BlockingWork,
}

impl HangCause {
    /// Name used in reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stall => "stall",
            Self::LateFrame => "late_frame",
            Self::BlockingWork => "blocking_work",
        }
    }

    fn of(doing: &str) -> Self {
        match doing {
            "frame" => Self::LateFrame,
            "tasks" => Self::BlockingWork,
            _ => Self::Stall,
        }
    }
}

/// The stack of the UI thread during a hang.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HangStack {
    /// The frames, the innermost first.
    Frames(Vec<String>),
    /// No stack, and why.
    Unavailable(&'static str),
}

/// One hang of the UI thread.
#[derive(Clone, Debug, PartialEq)]
pub struct HangIncident {
    /// When the turn started, on [`now_ms`](crate::observe::now_ms).
    pub at_ms: f64,
    /// How long the UI thread did not answer; `None` while it still hangs.
    pub duration_ms: Option<f64>,
    /// The limit it passed.
    pub limit_ms: f64,
    /// Why it counts.
    pub cause: HangCause,
    /// What the loop was doing: `"event"`, `"frame"`, `"tasks"`, `"idle"`...
    pub doing: &'static str,
    /// More about it: for an event, which one.
    pub detail: Option<&'static str>,
    /// The operations started in the turn (an input, a job, a load), as
    /// `kind detail at file:line`, while a causality recording was on.
    pub operations: Vec<String>,
    /// The page shown, when the host knows it.
    pub page: Option<String>,
    /// The components that cost most in the turn, when their times were
    /// being recorded.
    pub components: Vec<String>,
    /// Where the UI thread was.
    pub stack: HangStack,
}

impl HangIncident {
    /// One line for a log.
    pub fn message(&self) -> String {
        let how_long = match self.duration_ms {
            Some(ms) => format!("for {ms:.0} ms"),
            None => format!("for over {:.0} ms and still does not", self.limit_ms),
        };
        let what = match self.detail {
            Some(detail) => format!("{} ({detail})", self.doing),
            None => self.doing.to_owned(),
        };
        let place = match &self.stack {
            HangStack::Frames(frames) => frames
                .iter()
                .find(|frame| !is_system_frame(frame))
                .or(frames.first())
                .map(|frame| format!("; it was in {frame}"))
                .unwrap_or_default(),
            HangStack::Unavailable(_) => String::new(),
        };
        format!(
            "the UI thread did not answer {how_long} during {what} ({}){place}",
            self.cause.as_str()
        )
    }
}

/// A frame of the system or of the language runtime: not where to look first.
fn is_system_frame(frame: &str) -> bool {
    let (module, function) = frame.split_once('!').unwrap_or(("", frame));
    let module = module.to_ascii_lowercase();
    let function = function.trim_start_matches('<');
    ["ntdll", "kernel", "win32u", "user32", "ucrtbase", "combase"]
        .iter()
        .any(|system| module.starts_with(system))
        || ["std::", "core::", "alloc::"]
            .iter()
            .any(|runtime| function.starts_with(runtime))
}

/// Gives the stack of the UI thread, from another thread.
pub type StackSource = Arc<dyn Fn() -> Result<Vec<String>, &'static str> + Send + Sync>;

static WATCHING: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(true);
static LIMIT_US: AtomicU64 = AtomicU64::new(250_000);
/// Start of the turn the UI thread is in, in µs of [`clock_us`]; 0 at rest.
static BUSY_SINCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct Doing {
    what: &'static str,
    detail: Option<&'static str>,
    at_ms: f64,
    /// The last operation started before the turn.
    operations_before: u64,
}

struct Store {
    doing: Doing,
    /// The incident of the turn in course, opened by the watch.
    open: Option<(u64, HangIncident)>,
    kept: VecDeque<HangIncident>,
    count: u64,
    histogram: TimeHistogram,
    recent: VecDeque<f64>,
    stack: Option<StackSource>,
    page: Option<String>,
    components: Option<fn() -> Vec<String>>,
    #[cfg(not(target_arch = "wasm32"))]
    watch: Option<std::thread::Thread>,
}

static STORE: Mutex<Store> = Mutex::new(Store {
    doing: Doing {
        what: "idle",
        detail: None,
        at_ms: 0.0,
        operations_before: 0,
    },
    open: None,
    kept: VecDeque::new(),
    count: 0,
    histogram: TimeHistogram::new(),
    recent: VecDeque::new(),
    stack: None,
    page: None,
    components: None,
    #[cfg(not(target_arch = "wasm32"))]
    watch: None,
});

fn store() -> std::sync::MutexGuard<'static, Store> {
    super::lock(&STORE)
}

/// Real time, never frozen by a test clock: µs since the first call, from 1.
fn clock_us() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        #[allow(clippy::disallowed_types)]
        static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        #[allow(clippy::disallowed_types)]
        let elapsed = ORIGIN.get_or_init(std::time::Instant::now).elapsed();
        u64::try_from(elapsed.as_micros())
            .unwrap_or(u64::MAX - 1)
            .saturating_add(1)
    }
    #[cfg(target_arch = "wasm32")]
    {
        1
    }
}

/// Turns the watch on or off. The first time it is turned on, the watch
/// thread starts; off, it sleeps. Nothing happens on wasm32.
pub fn set_watching(on: bool) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        // A turn marked before is not judged by a watch turned on later.
        BUSY_SINCE.store(0, Ordering::SeqCst);
        WATCHING.store(on, Ordering::SeqCst);
        if !on {
            return;
        }
        let mut store = store();
        match &store.watch {
            Some(watch) => watch.unpark(),
            None => {
                let spawned = std::thread::Builder::new()
                    .name("iron-hang-watch".to_owned())
                    .spawn(watch);
                store.watch = spawned.ok().map(|handle| handle.thread().clone());
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = on;
    }
}

/// The watch is on.
pub fn watching() -> bool {
    WATCHING.load(Ordering::Relaxed)
}

/// How long a turn may take before it is a hang (at least 10 ms).
pub fn set_limit(limit: Duration) {
    let us = u64::try_from(limit.as_micros()).unwrap_or(u64::MAX);
    LIMIT_US.store(us.max(10_000), Ordering::Relaxed);
}

/// The limit in use.
pub fn limit() -> Duration {
    Duration::from_micros(LIMIT_US.load(Ordering::Relaxed))
}

/// Says whether the app is in use. While it is not (suspended, in the
/// background of a phone), a long turn is the system's doing and no hang.
pub fn set_active(active: bool) {
    ACTIVE.store(active, Ordering::Relaxed);
    if !active {
        BUSY_SINCE.store(0, Ordering::SeqCst);
    }
}

/// Installs what gives the stack of the UI thread to the watch. The platform
/// builds it on the UI thread.
pub fn set_stack_source(source: StackSource) {
    store().stack = Some(source);
}

/// The page the app shows, for the incidents from now on. Whoever knows it
/// says it (the telemetry does at each navigation).
pub fn set_page(page: Option<&str>) {
    if watching() {
        store().page = page.map(str::to_owned);
    }
}

/// Installs what names the components that cost most in the last frames,
/// asked on the UI thread when a hang ends.
pub fn set_components_source(source: fn() -> Vec<String>) {
    store().components = Some(source);
}

/// Hangs closed since the process started.
pub fn total() -> u64 {
    store().count
}

/// The UI thread starts a turn of its loop: `what` it is about to do and,
/// for an event, which one. Returns the hang the turn before turned out to
/// be (already kept), if it was not closed with [`rest`].
pub fn turn(what: &'static str, detail: Option<&'static str>) -> Option<HangIncident> {
    if !watching() {
        return None;
    }
    let before = close();
    let operations_before = crate::conductor::operation::last();
    {
        let mut store = store();
        store.doing = Doing {
            what,
            detail,
            at_ms: super::now_ms(),
            operations_before,
        };
    }
    if ACTIVE.load(Ordering::Relaxed) {
        BUSY_SINCE.store(clock_us(), Ordering::SeqCst);
    }
    before
}

/// The turn in course is now doing `what` (a frame inside an event): the
/// clock keeps running.
pub fn doing(what: &'static str) {
    if watching() {
        store().doing.what = what;
    }
}

/// The turn ended: the UI thread goes back to the loop. Returns the hang
/// the turn turned out to be (already kept).
pub fn rest() -> Option<HangIncident> {
    if !watching() {
        return None;
    }
    close()
}

fn close() -> Option<HangIncident> {
    let since = BUSY_SINCE.swap(0, Ordering::SeqCst);
    if since == 0 {
        return None;
    }
    // Read after the swap: later than any look of the watch at this turn.
    let took_us = clock_us().saturating_sub(since);
    let limit_us = LIMIT_US.load(Ordering::Relaxed);
    if took_us < limit_us {
        return None;
    }
    let (mut incident, doing, components) = {
        let mut store = store();
        let incident = match store.open.take() {
            Some((turn, incident)) if turn == since => incident,
            _ => incident_of(
                store.doing,
                store.page.clone(),
                limit_us,
                HangStack::Unavailable("it ended before the watch looked"),
            ),
        };
        (incident, store.doing, store.components)
    };
    incident.duration_ms = Some(took_us as f64 / 1000.0);
    // Outside the lock: both ask other parts of the engine.
    incident.operations = crate::conductor::operation::operations(doing.operations_before)
        .iter()
        .take(4)
        .map(|op| {
            let what = match op.detail {
                Some(detail) => format!("{} {detail}", op.kind),
                None => op.kind.to_owned(),
            };
            format!("{what} at {}:{}", op.origin.file(), op.origin.line())
        })
        .collect();
    incident.components = components.map(|source| source()).unwrap_or_default();
    keep(incident.clone());
    Some(incident)
}

fn incident_of(
    doing: Doing,
    page: Option<String>,
    limit_us: u64,
    stack: HangStack,
) -> HangIncident {
    HangIncident {
        at_ms: doing.at_ms,
        duration_ms: None,
        limit_ms: limit_us as f64 / 1000.0,
        cause: HangCause::of(doing.what),
        doing: doing.what,
        detail: doing.detail,
        operations: Vec::new(),
        page,
        components: Vec::new(),
        stack,
    }
}

/// Keeps a closed incident: it counts in the metrics, is listed by
/// [`hangs`] and goes to the log of the global observer as a warning.
fn keep(incident: HangIncident) {
    let message = incident.message();
    let at_ms = incident.at_ms;
    {
        let mut store = store();
        store.count += 1;
        if let Some(ms) = incident.duration_ms {
            store.histogram.add(ms);
            if store.recent.len() >= HANG_CAPACITY {
                store.recent.pop_front();
            }
            store.recent.push_back(ms);
        }
        if store.kept.len() >= HANG_CAPACITY {
            store.kept.pop_front();
        }
        store.kept.push_back(incident);
    }
    super::global().log(at_ms, super::Severity::Warn, "hang", message);
}

/// The hangs kept, oldest first; the last one may still be open
/// (`duration_ms: None`) when another thread asks during a hang.
pub fn hangs() -> Vec<HangIncident> {
    let store = store();
    let open = store.open.as_ref().map(|(_, incident)| incident.clone());
    store.kept.iter().cloned().chain(open).collect()
}

/// Forgets the hangs kept and their metrics.
pub fn clear_hangs() {
    let mut store = store();
    store.kept.clear();
    store.count = 0;
    store.histogram = TimeHistogram::new();
    store.recent.clear();
}

/// `iron.ui.hang.count` and `iron.ui.hang.duration`; nothing while the watch
/// never ran.
pub fn hang_metrics() -> Vec<Metric> {
    let store = store();
    if store.count == 0 && !watching() {
        return Vec::new();
    }
    vec![
        Metric::new(
            "iron.ui.hang.count",
            "{hang}",
            MetricKind::Counter,
            "Turns of the UI loop that passed the hang limit",
        )
        .value(Some(store.count as f64)),
        super::metrics::times(
            "iron.ui.hang.duration",
            "How long the UI thread did not answer in each hang",
            vec![store.histogram.point(Vec::new(), &store.recent)],
        ),
    ]
}

/// The watch: looks at the turn in course a few times per limit.
#[cfg(not(target_arch = "wasm32"))]
fn watch() {
    let mut opened = 0;
    loop {
        if !watching() {
            std::thread::park_timeout(Duration::from_secs(1));
            continue;
        }
        let limit_us = LIMIT_US.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_micros((limit_us / 5).clamp(5_000, 50_000)));
        let since = BUSY_SINCE.load(Ordering::SeqCst);
        if since == 0 || since == opened || !ACTIVE.load(Ordering::Relaxed) {
            continue;
        }
        if clock_us().saturating_sub(since) <= limit_us {
            continue;
        }
        // No lock is held while the UI thread is stopped for its stack.
        let (doing, page, source) = {
            let store = store();
            (store.doing, store.page.clone(), store.stack.clone())
        };
        let stack = match source {
            Some(source) => match source() {
                Ok(frames) => HangStack::Frames(frames),
                Err(why) => HangStack::Unavailable(why),
            },
            None => HangStack::Unavailable("this platform gives no stack of another thread"),
        };
        let mut store = store();
        // The turn ended meanwhile: the UI thread reports it by itself.
        if BUSY_SINCE.load(Ordering::SeqCst) != since {
            continue;
        }
        opened = since;
        let incident = incident_of(doing, page, limit_us, stack);
        // The app may never answer again: say it now.
        eprintln!("iron: {}", incident.message());
        store.open = Some((since, incident));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::panic, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// One test: the watch is of the whole process.
    #[test]
    fn a_turn_over_the_limit_is_a_hang_and_a_suspended_app_has_none() {
        set_limit(Duration::from_millis(100));
        set_stack_source(Arc::new(|| Ok(vec!["app::slow_handler".to_owned()])));
        set_watching(true);
        clear_hangs();
        set_page(Some("settings"));
        set_components_source(|| vec!["Chart at app.rs:10".to_owned()]);

        // A short turn is nothing.
        assert_eq!(turn("event", Some("press")), None);
        assert_eq!(rest(), None);

        // The watch opens the incident while the turn still runs.
        assert_eq!(turn("event", Some("key")), None);
        std::thread::sleep(Duration::from_millis(300));
        let open = hangs();
        assert_eq!(open.len(), 1, "{open:?}");
        assert_eq!(open[0].duration_ms, None);
        let hang = rest();
        let hang = hang.unwrap_or_else(|| panic!("the turn took 300 ms"));
        assert!(hang.duration_ms.is_some_and(|ms| ms >= 300.0), "{hang:?}");
        assert_eq!(hang.cause, HangCause::Stall);
        assert_eq!((hang.doing, hang.detail), ("event", Some("key")));
        assert_eq!(
            hang.stack,
            HangStack::Frames(vec!["app::slow_handler".to_owned()])
        );
        assert!(
            hang.message().contains("app::slow_handler"),
            "{}",
            hang.message()
        );
        assert_eq!(hang.page.as_deref(), Some("settings"));
        assert_eq!(hang.components, vec!["Chart at app.rs:10".to_owned()]);
        assert_eq!((hangs().len(), total()), (1, 1));
        let metrics = hang_metrics();
        assert_eq!(metrics.len(), 2);

        // A frame and posted work have their own causes.
        assert_eq!(turn("event", None), None);
        doing("frame");
        std::thread::sleep(Duration::from_millis(150));
        let late = turn("tasks", None);
        assert_eq!(late.map(|hang| hang.cause), Some(HangCause::LateFrame));
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(rest().map(|hang| hang.cause), Some(HangCause::BlockingWork));

        // Suspended: the same long turn is no hang.
        set_active(false);
        assert_eq!(turn("event", None), None);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(rest(), None);
        assert_eq!(hangs().len(), 3);
        set_active(true);

        // Off: nothing is marked.
        set_watching(false);
        assert_eq!(turn("event", None), None);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(rest(), None);
    }
}
