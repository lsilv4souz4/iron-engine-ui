//! Unified debug and telemetry component for Iron Engine UI.
//!
//! One [`Observer`] collects system load, frame and action latencies, conductor
//! pipeline health, issues and logs, runs a set of expert health checks and
//! exports everything as JSON or as Chrome Trace Event JSON (Perfetto).
//!
//! [`Observer::metrics`] gives the same numbers in the model of
//! OpenTelemetry, and [`MetricSet::to_otlp_json`] sends them in its protocol.
//!
//! Split by role: `types` (public data), `record` (write side), `snapshot`
//! (read side), `export` (JSON and trace), `metrics` (OpenTelemetry)
//! and `faults`. This file keeps the
//! shared state, the clock and the global instance.
//!
//! The observer spawns no threads. Entry points take
//! timestamps as `f64` milliseconds; [`now_ms`] provides a shared monotonic clock.
//! When disabled, every recording entry point returns after one relaxed atomic
//! load.

use crate::conductor::lock;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

mod export;
mod faults;
mod hang;
mod metrics;
mod record;
mod snapshot;
mod types;
pub use faults::{capture_panics, clear_faults, faults, record_fault, Fault, FAULT_CAPACITY};
pub use hang::{
    clear_hangs, doing as hang_doing, hang_metrics, hangs, limit as hang_limit, rest as hang_rest,
    set_active as set_hang_active, set_components_source as set_hang_components_source,
    set_limit as set_hang_limit, set_page as set_hang_page,
    set_stack_source as set_hang_stack_source, set_watching as watch_hangs, total as hangs_total,
    turn as hang_turn, watching as watching_hangs, HangCause, HangIncident, HangStack, StackSource,
    DEFAULT_HANG_LIMIT, HANG_CAPACITY,
};
pub use metrics::LAYOUT_PARTS;
pub use metrics::{
    guardian_metrics, Histogram, Metric, MetricKind, MetricSet, MetricValue, Point, Scalar,
};
pub use types::*;

const MAX_QUEUES: usize = 64;
const LOG_CAPACITY: usize = 512;
const ISSUE_CAPACITY: usize = 64;
const ISSUE_RATE_LIMIT_MS: f64 = 1000.0;

/// Handle returned by [`Observer::on_issue`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SubscriptionId(u64);

/// Name of a trace counter; the `queue:` prefix is added when exporting, so
/// recording needs no allocation.
#[derive(Clone, Copy, Debug)]
enum CounterName {
    Fixed(&'static str),
    Queue(&'static str),
}

#[derive(Clone, Debug)]
enum TraceEvent {
    Slice {
        cat: &'static str,
        name: &'static str,
        thread: u64,
        start_ms: f64,
        end_ms: f64,
    },
    Instant {
        cat: &'static str,
        name: &'static str,
        thread: u64,
        at_ms: f64,
    },
    Counter {
        name: CounterName,
        at_ms: f64,
        value: f64,
    },
}

#[derive(Default)]
struct QueueState {
    name: &'static str,
    depth: usize,
    max_depth: usize,
    capacity: Option<usize>,
    completed: u64,
    dropped: u64,
    panicked: u64,
    active: u32,
    max_workers: u32,
    first: Option<(f64, u64)>,
    last_now: f64,
    last_progress: f64,
    last_completed: Option<u64>,
    stalled: bool,
    wait_p95: Option<f64>,
    jobs: VecDeque<f64>,
    waits: VecDeque<f64>,
}

#[derive(Default)]
struct State {
    // process
    last_cpu: Option<(f64, f64)>,
    cpu_one: Option<f64>,
    cpu_machine: Option<f64>,
    cpu_sat_run: u32,
    rss: Option<u64>,
    threads: Option<u32>,
    // gpu
    gpu_samples: VecDeque<(f64, f64)>,
    gpu_ms: VecDeque<f64>,
    gpu_mem: Option<u64>,
    gpu_budget: Option<u64>,
    gpu_parts: Option<GpuMemoryParts>,
    gpu_mem_hist: VecDeque<u64>,
    // frames
    frame_ms: VecDeque<f64>,
    layout_ms: VecDeque<f64>,
    paint_ms: VecDeque<f64>,
    tick_ms: VecDeque<f64>,
    /// Frames of continuous runs only (see `frame`), for `frame_pacing`.
    pace_ms: VecDeque<f64>,
    /// Reused buffer for `pace_p50_p99`, so the pacing check allocates nothing.
    scratch: Vec<f64>,
    last_frame_end: Option<f64>,
    frames: u64,
    jank: u64,
    // actions
    action_ms: VecDeque<f64>,
    between_ms: VecDeque<f64>,
    last_received: Option<f64>,
    actions: u64,
    /// The last actions by stage, and each stage since the start.
    inputs: VecDeque<InputLatency>,
    stage_ms: [VecDeque<f64>; 7],
    stage_hist: [metrics::TimeHistogram; 7],
    /// Latency by action kind.
    kinds: Vec<metrics::DurationState>,
    /// Actions that shared their frame with an earlier one.
    shared_frame: u64,
    /// Actions the system generated while a frame was being built.
    mid_frame: u64,
    /// Start and end of the last two frames, the newest first.
    last_frames: [Option<(f64, f64)>; 2],
    // pipeline
    queues: Vec<QueueState>,
    drains: DrainHealth,
    timers: VecDeque<f64>,
    // since the start, by range (the windows above keep only the last)
    frame_hist: metrics::TimeHistogram,
    layout_hist: metrics::TimeHistogram,
    layout_part_hists: [metrics::TimeHistogram; metrics::LAYOUT_PARTS.len()],
    layout_parts_ms: [VecDeque<f64>; metrics::LAYOUT_PARTS.len()],
    paint_hist: metrics::TimeHistogram,
    tick_hist: metrics::TimeHistogram,
    action_hist: metrics::TimeHistogram,
    gpu_hist: metrics::TimeHistogram,
    timer_hist: metrics::TimeHistogram,
    durations: Vec<metrics::DurationState>,
    // issues / logs / trace
    issues: VecDeque<Issue>,
    counts: [u64; 5],
    last_issue: Vec<(&'static str, f64)>,
    logs: VecDeque<LogEntry>,
    trace: VecDeque<TraceEvent>,
}

type Callback = Arc<dyn Fn(&Issue) + Send + Sync>;

struct Inner {
    enabled: AtomicBool,
    tracing: AtomicBool,
    cfg: ObserveConfig,
    cores: u32,
    next_sub: AtomicU64,
    state: Mutex<State>,
    /// Immutable list, replaced whole on (un)subscribe: a notification only
    /// clones the `Arc`.
    subs: Mutex<Arc<Vec<(u64, Callback)>>>,
}

/// Thread-safe, cheaply clonable observability hub.
#[derive(Clone)]
pub struct Observer(Arc<Inner>);

impl std::fmt::Debug for Observer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Observer")
            .field("enabled", &self.is_enabled())
            .finish()
    }
}

static CLOCK: OnceLock<fn() -> f64> = OnceLock::new();

/// Milliseconds on the process-wide monotonic clock.
///
/// Uses the clock installed by [`set_clock`] when there is one. Otherwise it
/// reads the process clock of the conductor (the one
/// [`set_clock`](crate::conductor::set_clock) of `conductor` installs, else
/// the std monotonic clock; zero on wasm32 with neither): the observer's
/// stamps then share one time base with the timers and follow
/// [`freeze_time`](crate::conductor::freeze_time) and
/// [`advance_time`](crate::conductor::advance_time).
pub fn now_ms() -> f64 {
    if let Some(clock) = CLOCK.get() {
        return clock();
    }
    crate::conductor::system_now().as_secs_f64() * 1000.0
}

/// Installs a custom clock used by [`now_ms`] on all targets.
///
/// The first call wins. Returns `true` if this call installed `clock`.
pub fn set_clock(clock: fn() -> f64) -> bool {
    CLOCK.set(clock).is_ok()
}

/// Process-wide default observer (disabled until [`Observer::set_enabled`]).
pub fn global() -> &'static Observer {
    static GLOBAL: OnceLock<Observer> = OnceLock::new();
    GLOBAL.get_or_init(|| Observer::new(ObserveConfig::default()))
}

fn detect_cores() -> u32 {
    #[cfg(target_arch = "wasm32")]
    {
        1
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::available_parallelism()
            .map(|n| u32::try_from(n.get()).unwrap_or(1))
            .unwrap_or(1)
    }
}

/// A frame starting more than this many frame budgets after the last
/// one ended follows idle time: it does not count for `frame_pacing`.
const IDLE_GAP_BUDGETS: f64 = 4.0;

fn push_cap<T>(q: &mut VecDeque<T>, cap: usize, v: T) {
    if cap == 0 {
        return;
    }
    while q.len() >= cap {
        q.pop_front();
    }
    q.push_back(v);
}

/// GPU busy share over the sampled window, in percent.
fn gpu_busy(samples: &VecDeque<(f64, f64)>) -> Option<f64> {
    let (first, last) = (samples.front()?, samples.back()?);
    let wall = last.0 - first.0;
    if samples.len() < 2 || wall <= 0.0 {
        return None;
    }
    let sum: f64 = samples.iter().skip(1).map(|s| s.1).sum();
    Some((sum / wall * 100.0).clamp(0.0, 100.0))
}

fn percentiles<'a>(it: impl Iterator<Item = &'a f64>) -> Percentiles {
    let mut v: Vec<f64> = it.copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return Percentiles::default();
    }
    v.sort_by(f64::total_cmp);
    let at = |percent| crate::common::stats::nearest_rank(&v, percent);
    Percentiles {
        count: v.len() as u64,
        p50: at(50),
        p95: at(95),
        p99: at(99),
        max: v.last().copied(),
    }
}

impl State {
    /// `(p50, p99)` (nearest rank) of `pace_ms` when `p99 / p50` exceeds 3,
    /// else `None`. Same answer as sorting the window, without sorting it.
    fn uneven_pace(&mut self) -> Option<(f64, f64)> {
        // p50 >= min and p99 <= max, so max / min <= 3 rules out an uneven
        // run with one pass and no copy (the common case); otherwise select
        // the two ranks in a reused buffer (O(n), no allocation).
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for &x in &self.pace_ms {
            lo = lo.min(x);
            hi = hi.max(x);
        }
        if lo > 0.0 && hi.is_finite() && hi / lo <= 3.0 {
            return None;
        }
        self.scratch.clear();
        self.scratch
            .extend(self.pace_ms.iter().copied().filter(|x| x.is_finite()));
        let n = self.scratch.len();
        if n == 0 {
            return None;
        }
        let rank = |percent: usize| (n * percent).div_ceil(100).saturating_sub(1);
        let (r50, r99) = (rank(50), rank(99));
        let (low, p99, _) = self.scratch.select_nth_unstable_by(r99, f64::total_cmp);
        let p99 = *p99;
        let p50 = if r50 == r99 {
            p99
        } else {
            *low.select_nth_unstable_by(r50, f64::total_cmp).1
        };
        (p50 > 0.0 && p99 / p50 > 3.0).then_some((p50, p99))
    }

    fn raise_unlimited(&mut self, out: &mut Vec<Issue>, issue: Issue) {
        if let Some(c) = self.counts.get_mut(issue.severity.index()) {
            *c += 1;
        }
        push_cap(&mut self.issues, ISSUE_CAPACITY, issue.clone());
        out.push(issue);
    }

    /// Emits an issue unless the same code fired within the last second of fed time.
    fn raise(
        &mut self,
        out: &mut Vec<Issue>,
        code: &'static str,
        severity: Severity,
        area: Area,
        at_ms: f64,
        message: impl FnOnce() -> String,
    ) {
        if let Some(slot) = self.last_issue.iter_mut().find(|(c, _)| *c == code) {
            let dt = at_ms - slot.1;
            if (0.0..ISSUE_RATE_LIMIT_MS).contains(&dt) {
                return;
            }
            slot.1 = at_ms;
        } else {
            self.last_issue.push((code, at_ms));
        }
        self.raise_unlimited(
            out,
            Issue {
                at_ms,
                severity,
                area,
                code,
                message: message(),
            },
        );
    }

    fn queue_index(&mut self, name: &'static str) -> Option<usize> {
        if let Some(i) = self.queues.iter().position(|q| q.name == name) {
            return Some(i);
        }
        if self.queues.len() >= MAX_QUEUES {
            return None;
        }
        self.queues.push(QueueState {
            name,
            ..QueueState::default()
        });
        Some(self.queues.len() - 1)
    }
}

impl Observer {
    /// Creates an independent observer (use [`global`] for the shared one).
    pub fn new(mut config: ObserveConfig) -> Self {
        config.sample_history = config.sample_history.max(1);
        config.ring_capacity = config.ring_capacity.max(1);
        let cores = if config.logical_cores > 0 {
            config.logical_cores
        } else {
            detect_cores()
        };
        Self(Arc::new(Inner {
            enabled: AtomicBool::new(config.enabled),
            tracing: AtomicBool::new(config.tracing),
            cores,
            cfg: config,
            next_sub: AtomicU64::new(1),
            state: Mutex::new(State::default()),
            subs: Mutex::new(Arc::new(Vec::new())),
        }))
    }

    /// Turns recording on or off.
    pub fn set_enabled(&self, on: bool) {
        self.0.enabled.store(on, Ordering::Relaxed);
    }

    /// Whether recording is on.
    pub fn is_enabled(&self) -> bool {
        self.0.enabled.load(Ordering::Relaxed)
    }

    /// Turns Chrome trace event recording on or off.
    pub fn set_tracing(&self, on: bool) {
        self.0.tracing.store(on, Ordering::Relaxed);
    }

    /// Logical cores used to normalise CPU percentages (1 on wasm32).
    pub fn logical_cores(&self) -> u32 {
        self.0.cores
    }

    fn hist(&self) -> usize {
        self.0.cfg.sample_history
    }

    fn trace(&self, s: &mut State, ev: TraceEvent) {
        if self.0.tracing.load(Ordering::Relaxed) {
            push_cap(&mut s.trace, self.0.cfg.ring_capacity, ev);
        }
    }

    /// Runs `f` under the state lock when enabled, then delivers raised issues
    /// to subscribers with no lock held.
    fn record(&self, f: impl FnOnce(&Observer, &mut State, &mut Vec<Issue>)) {
        if !self.0.enabled.load(Ordering::Relaxed) {
            return;
        }
        let mut raised = Vec::new();
        {
            let mut s = lock(&self.0.state);
            f(self, &mut s, &mut raised);
        }
        if raised.is_empty() {
            return;
        }
        let callbacks = lock(&self.0.subs).clone();
        for issue in &raised {
            for (_, cb) in callbacks.iter() {
                cb(issue);
            }
        }
    }

    /// Clears all recorded data (configuration, enabled flag and subscriptions stay).
    pub fn reset(&self) {
        *lock(&self.0.state) = State::default();
    }

    /// The last user actions followed to the screen, oldest first, by stage.
    pub fn input_latencies(&self) -> Vec<InputLatency> {
        lock(&self.0.state).inputs.iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uneven_pace_matches_sorting_the_window() {
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut s = State::default();
        for round in 0..400 {
            let len = 1 + (next() % 240) as usize;
            let spread = 1 + next() % 6;
            s.pace_ms = (0..len)
                .map(|_| (next() % 20) as f64 * spread as f64 * 0.5 + (round % 3) as f64)
                .collect();
            let p = percentiles(s.pace_ms.iter());
            let expect = match (p.p50, p.p99) {
                (Some(a), Some(b)) if a > 0.0 && b / a > 3.0 => Some((a, b)),
                _ => None,
            };
            assert_eq!(s.uneven_pace(), expect, "round {round}, len {len}");
        }
    }
}
