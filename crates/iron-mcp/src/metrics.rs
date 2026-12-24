//! `read_metrics` and `compare_metrics`: every number the app can tell about
//! itself, in the model of OpenTelemetry, and the comparison of two versions of
//! the app by it. A child module of `server`, like `automation`.
//!
//! Nothing here samples by itself: the numbers are read when a tool asks.

use super::metrics_stats::{change_range, fence, median, outliers, Outlier};
use super::operations::{Measurement, MOST_ROUNDS, ROUNDS, SLOW_SHARE};
use super::{McpHost, McpServer};
use crate::json::Json;
use iron_engine_core::time::Instant;
use iron_engine_runtime::observe::{
    guardian_metrics, Metric, MetricKind, MetricSet, MetricValue, Scalar,
};
use iron_platform::{CoreKind, ProcessSample};
use std::collections::BTreeMap;
use std::time::Duration;

/// Runs kept per name.
const MAX_RUNS: usize = 50;
/// Runs from which their own spread tells noise from change.
const ENOUGH_RUNS: usize = 4;
/// Difference in the share of slow cores from which times do not compare.
const CORE_MIX: f64 = 0.25;
/// A run is disturbed when one in this many of its times stands out.
const DISTURBED: usize = 4;

/// The values of one measured run, by name.
pub(super) type Run = BTreeMap<String, f64>;

/// The runs kept under a name.
#[derive(Clone, Debug, Default)]
struct SavedRuns {
    runs: Vec<Run>,
    /// Kept as they are to compare later versions with.
    reference: bool,
    /// The version, the build and the machine they came from.
    about: BTreeMap<String, String>,
}

impl SavedRuns {
    /// Runs measured here and now.
    fn now(runs: Vec<Run>) -> Self {
        let cpus = std::thread::available_parallelism().map_or(0, std::num::NonZero::get);
        let build = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        };
        let mut about = BTreeMap::from([
            ("build".to_owned(), build.to_owned()),
            ("host.cpu.count".to_owned(), cpus.to_string()),
            (SAVED_AT.to_owned(), (unix_ns() / 1_000_000_000).to_string()),
        ]);
        for (key, value) in resource() {
            if matches!(
                key,
                "service.name" | "telemetry.sdk.version" | "os.type" | "host.arch"
            ) {
                about.insert(key.to_owned(), value);
            }
        }
        Self {
            runs,
            reference: false,
            about,
        }
    }

    fn saved_at(&self) -> u64 {
        self.about
            .get(SAVED_AT)
            .and_then(|at| at.parse().ok())
            .unwrap_or(0)
    }

    fn json(&self) -> Json {
        let runs = self
            .runs
            .iter()
            .map(|run| Json::object(run.iter().map(|(k, v)| (k.clone(), Json::Number(*v)))));
        Json::object([
            ("schema", Json::str("iron-metric-runs/1")),
            ("reference", Json::Bool(self.reference)),
            ("about", self.about_json()),
            ("runs", Json::Array(runs.collect())),
        ])
    }

    fn about_json(&self) -> Json {
        Json::object(
            self.about
                .iter()
                .map(|(k, v)| (k.clone(), Json::str(v.as_str()))),
        )
    }

    /// What [`json`](Self::json) wrote; files of before it told where the runs
    /// came from have no `about`.
    fn parse(text: &str) -> Option<Self> {
        let json = Json::parse(text).ok()?;
        let fields = |json: &Json| match json {
            Json::Object(fields) => Some(fields.clone()),
            _ => None,
        };
        let run = |json: &Json| -> Option<Run> {
            Some(
                fields(json)?
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?)))
                    .collect(),
            )
        };
        Some(Self {
            runs: json
                .get("runs")?
                .as_array()?
                .iter()
                .map(run)
                .collect::<Option<_>>()?,
            reference: json.get("reference").and_then(Json::as_bool) == Some(true),
            about: json
                .get("about")
                .and_then(fields)
                .unwrap_or_default()
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect(),
        })
    }
}

/// When the runs were saved, in seconds since 1970.
const SAVED_AT: &str = "saved_at";
/// End of the name of a file of runs.
const RUNS_SUFFIX: &str = ".metrics.json";

/// Whether the call saves a reference.
fn as_reference(args: &Json) -> bool {
    args.get("reference").and_then(Json::as_bool) == Some(true)
}

/// What these tools keep between calls.
#[derive(Debug, Default)]
pub(super) struct MetricsState {
    /// CPU time at the previous reading, for the share since then.
    last_cpu: Option<(Instant, ProcessSample)>,
    /// Where the run being measured began.
    start: Option<RunStart>,
    /// The client that began it.
    pub(super) owner: u64,
    /// Runs saved without a folder to keep them.
    saved: BTreeMap<String, SavedRuns>,
    /// Frames of the run on slow cores, and those whose core is known.
    cores: (u64, u64),
}

impl MetricsState {
    /// Forgets the run being measured (its client went away).
    pub(super) fn forget_start(&mut self) {
        self.start = None;
    }

    /// A frame ended on this thread: notes the kind of core while measuring.
    pub(super) fn note_core(&mut self) {
        if self.start.is_none() {
            return;
        }
        if let Some(kind) = iron_platform_detect::shared().process.core_kind() {
            self.cores.0 += u64::from(kind == CoreKind::Slow);
            self.cores.1 += 1;
        }
    }
}

#[derive(Debug)]
struct RunStart {
    at: Instant,
    /// Every counter then.
    counters: BTreeMap<String, f64>,
    /// What the app held then ([`is_level`]): memory, graph nodes, caches.
    levels: BTreeMap<String, f64>,
}

/// Metrics of what the app holds, whose growth over a run is a trend to
/// watch (a leak grows slowly, visit after visit).
fn is_level(name: &str) -> bool {
    [
        "process.memory.usage",
        "iron.process.memory.private",
        "iron.alloc.live",
        "iron.gpu.process.memory.usage",
        "iron.reactive.nodes",
        "iron.cache.size",
    ]
    .iter()
    .any(|level| name.starts_with(level))
}

fn levels(set: &MetricSet) -> BTreeMap<String, f64> {
    set.scalars()
        .into_iter()
        .filter(|s| is_level(&s.name))
        .map(|s| (s.name, s.value))
        .collect()
}

/// What happened since the run began, for the rules of `diagnose`.
pub(super) struct Since {
    pub(super) seconds: f64,
    pub(super) frames: f64,
    pub(super) cpu_seconds: f64,
    pub(super) allocations: Option<f64>,
    /// Each level that changed: its name, at the start and now.
    pub(super) levels: Vec<(String, f64, f64)>,
}

fn unix_ns() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        (js_sys::Date::now() * 1.0e6) as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(0))
    }
}

/// `os.type` and `host.arch` as the standard spells them.
fn os_type() -> String {
    match std::env::consts::OS {
        "macos" | "ios" => "darwin".to_owned(),
        "android" => "linux".to_owned(),
        other => other.to_owned(),
    }
}

fn host_arch() -> String {
    match std::env::consts::ARCH {
        "x86_64" => "amd64".to_owned(),
        "aarch64" => "arm64".to_owned(),
        "arm" => "arm32".to_owned(),
        other => other.to_owned(),
    }
}

fn resource() -> Vec<(&'static str, String)> {
    let program = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "iron-app".to_owned());
    let mut about = vec![
        ("service.name", program),
        ("telemetry.sdk.language", "rust".to_owned()),
        ("telemetry.sdk.name", "iron-engine-ui".to_owned()),
        (
            "telemetry.sdk.version",
            env!("CARGO_PKG_VERSION").to_owned(),
        ),
        ("os.type", os_type()),
        ("host.arch", host_arch()),
    ];
    // A page has no process id: asking for one stops the program.
    if !cfg!(target_arch = "wasm32") {
        about.push(("process.pid", std::process::id().to_string()));
    }
    about
}

/// The deferred blocks of the UI thread: how many in each state, how many
/// mounted, failed and were tried again, and how long each step took.
fn defer_metrics(set: &mut MetricSet) {
    use iron_engine_core::core::defer_stats::{self, DeferPhase};
    let seen = defer_stats::snapshot();
    let blocks = Metric::new(
        "iron.defer.blocks",
        "{block}",
        MetricKind::UpDownCounter,
        "Deferred blocks alive, by state",
    );
    set.metrics
        .push(DeferPhase::ALL.into_iter().fold(blocks, |m, phase| {
            m.point(
                [("iron.defer.state", phase.as_str().into())],
                Some(seen.count(phase) as f64),
            )
        }));
    for (name, what, value) in [
        ("iron.defer.mounts", "Deferred blocks mounted", seen.mounts),
        (
            "iron.defer.failures",
            "Background jobs of deferred blocks that failed",
            seen.failures,
        ),
        (
            "iron.defer.retries",
            "Jobs of deferred blocks sent again after a failure",
            seen.retries,
        ),
    ] {
        set.metrics.push(
            Metric::new(name, "{block}", MetricKind::Counter, what).value(Some(value as f64)),
        );
    }
    for (name, what, timing) in [
        (
            "iron.defer.wait.duration",
            "From the creation of a deferred block until its content was asked for",
            seen.wait,
        ),
        (
            "iron.defer.work.duration",
            "From the ask until the content could be built (the background job)",
            seen.work,
        ),
        (
            "iron.defer.mount.duration",
            "Building the content of a deferred block on the UI thread",
            seen.mount,
        ),
    ] {
        set.metrics.push(
            Metric::new(name, "s", MetricKind::Gauge, what)
                .point(
                    [("iron.defer.stat", "longest".into())],
                    Some(timing.longest.as_secs_f64()),
                )
                .point([("iron.defer.stat", "mean".into())], seconds(timing.mean())),
        );
    }
}

fn seconds(time: Option<Duration>) -> Option<f64> {
    time.map(|t| t.as_secs_f64())
}

fn number(value: Option<u64>) -> Option<f64> {
    value.map(|v| v as f64)
}

/// The process as the system counts it (`process.*` of the standard).
fn process_metrics(s: &ProcessSample, since: Option<(Duration, &ProcessSample)>) -> Vec<Metric> {
    use MetricKind::{Counter, Gauge, UpDownCounter};
    let mode = |m: &'static str| [("cpu.mode", m.into())];
    let share = |now: Option<Duration>, read: fn(&ProcessSample) -> Option<Duration>| {
        let (wall, before) = since?;
        let used = now?.saturating_sub(read(before)?);
        (wall > Duration::ZERO).then(|| used.as_secs_f64() / wall.as_secs_f64())
    };
    let faults = Metric::new(
        "process.paging.faults",
        "{fault}",
        Counter,
        "Page faults of the process",
    );
    // Without major ones apart, the number is the sum of both: no attribute.
    let faults = if s.major_faults.is_some() {
        let kind = |k: &'static str| [("system.paging.fault.type", k.into())];
        faults
            .point(kind("minor"), number(s.minor_faults))
            .point(kind("major"), number(s.major_faults))
    } else {
        faults.value(number(s.minor_faults))
    };
    let switch = |k: &'static str| [("process.context_switch.type", k.into())];
    vec![
        Metric::new(
            "process.cpu.time",
            "s",
            Counter,
            "CPU time of the process by mode",
        )
        .point(mode("user"), seconds(s.cpu_user))
        .point(mode("system"), seconds(s.cpu_system)),
        Metric::new(
            "process.cpu.utilization",
            "1",
            Gauge,
            "CPU time over the time since the previous reading, 1 is one core",
        )
        .point(mode("user"), share(s.cpu_user, |b| b.cpu_user))
        .point(mode("system"), share(s.cpu_system, |b| b.cpu_system)),
        Metric::new(
            "iron.process.cpu.cycles",
            "{cycle}",
            Counter,
            "CPU cycles used: exact where CPU time misses short work",
        )
        .value(number(s.cpu_cycles)),
        Metric::new(
            "process.memory.usage",
            "By",
            UpDownCounter,
            "Physical memory in use, shared pages included",
        )
        .value(number(s.resident_bytes)),
        Metric::new(
            "process.memory.virtual",
            "By",
            UpDownCounter,
            "Virtual memory in use",
        )
        .value(number(s.virtual_bytes)),
        Metric::new(
            "iron.process.memory.private",
            "By",
            UpDownCounter,
            "Physical memory only this process uses",
        )
        .value(number(s.private_resident_bytes)),
        Metric::new(
            "iron.process.memory.committed",
            "By",
            UpDownCounter,
            "Private memory promised to the process, in RAM or not",
        )
        .value(number(s.committed_bytes)),
        Metric::new(
            "iron.process.memory.peak",
            "By",
            UpDownCounter,
            "The most physical memory the process has had",
        )
        .value(number(s.peak_resident_bytes)),
        Metric::new(
            "process.thread.count",
            "{thread}",
            UpDownCounter,
            "Threads of the process",
        )
        .value(s.threads.map(f64::from)),
        Metric::new(
            "process.windows.handle.count",
            "{handle}",
            UpDownCounter,
            "Open handles",
        )
        .value(s.handles.map(f64::from)),
        Metric::new(
            "process.unix.file_descriptor.count",
            "{file_descriptor}",
            UpDownCounter,
            "Open file descriptors",
        )
        .value(s.file_descriptors.map(f64::from)),
        faults,
        Metric::new(
            "process.context_switches",
            "{context_switch}",
            Counter,
            "Times a thread left the CPU",
        )
        .point(switch("voluntary"), number(s.voluntary_switches))
        .point(switch("involuntary"), number(s.involuntary_switches)),
        Metric::new(
            "process.uptime",
            "s",
            Gauge,
            "Time the process has been running",
        )
        .value(seconds(s.uptime)),
    ]
}

/// The GPU as the system counts it for this process. The metrics `hw.gpu.*` of
/// the standard are about the whole card, so these have names of their own.
fn gpu_metrics(usage: &iron_platform::GpuProcessUsage) -> Vec<Metric> {
    let memory = |kind: &'static str| [("iron.gpu.memory.kind", kind.into())];
    let mut share = Metric::new(
        "iron.gpu.process.utilization",
        "1",
        MetricKind::Gauge,
        "Time the engines of the GPU worked for this process since the previous reading",
    )
    .value(usage.utilization);
    for (engine, value) in &usage.engines {
        share = share.point(
            [("iron.gpu.engine", engine.to_ascii_lowercase().into())],
            Some(*value),
        );
    }
    vec![
        share,
        Metric::new(
            "iron.gpu.process.memory.usage",
            "By",
            MetricKind::UpDownCounter,
            "GPU memory of this process as the system counts it",
        )
        .point(memory("dedicated"), number(usage.dedicated_bytes))
        .point(memory("shared"), number(usage.shared_bytes)),
    ]
}

/// The work the engine did, counted exactly: the same on every machine, as
/// instructions are for a compiler.
fn work_metric(c: &iron_engine_core::core::diagnostics::FrameCounters) -> Metric {
    let w = &c.work;
    [
        ("layout_passes", w.layout_calls),
        ("layout_solves", w.layout_solves),
        ("nodes_laid_out", w.layout.nodes_laid_out),
        ("text_measures", w.layout.measure_evals),
        ("scene_builds", w.scene_builds),
        ("widgets_painted", w.paint.widgets_rendered),
        ("instances_generated", w.paint.instances_generated),
        ("text_bytes", w.text_bytes_emitted),
        ("widget_ticks", w.widget_ticks),
        ("accessibility_rebuilds", w.accessibility_rebuilds),
    ]
    .into_iter()
    .fold(
        Metric::new(
            "iron.work",
            "{operation}",
            MetricKind::Counter,
            "Work of the engine, exact on every machine",
        ),
        |m, (kind, n)| m.point([("iron.work.kind", kind.into())], Some(n as f64)),
    )
}

fn alloc_metrics(a: &iron_platform_detect::alloc::AllocStats) -> Vec<Metric> {
    use MetricKind::{Counter, UpDownCounter};
    let n = |v: u64| Some(v as f64);
    vec![
        Metric::new(
            "iron.alloc.count",
            "{allocation}",
            Counter,
            "Heap allocations made",
        )
        .value(n(a.allocations)),
        Metric::new("iron.alloc.volume", "By", Counter, "Bytes allocated")
            .value(n(a.allocated_bytes)),
        Metric::new("iron.alloc.live", "By", UpDownCounter, "Heap bytes alive")
            .value(n(a.live_bytes)),
        Metric::new(
            "iron.alloc.peak",
            "By",
            UpDownCounter,
            "The most heap bytes alive at once",
        )
        .value(n(a.peak_bytes)),
    ]
}

impl McpServer {
    /// Every metric now.
    pub(super) fn collect_metrics(&mut self, host: &dyn McpHost) -> MetricSet {
        let platform = iron_platform_detect::shared();
        let sample = platform.process.sample();
        let now = Instant::now();
        let mut set = MetricSet::new(resource());
        set.time_unix_ns = unix_ns();
        set.start_unix_ns = sample.uptime.map_or(0, |up| {
            set.time_unix_ns
                .saturating_sub(u64::try_from(up.as_nanos()).unwrap_or(0))
        });
        let before = self.state.metrics.last_cpu.replace((now, sample));
        set.metrics = process_metrics(
            &sample,
            before
                .as_ref()
                .map(|(at, s)| (now.saturating_duration_since(*at), s)),
        );
        if let Some(usage) = platform.process.gpu_usage() {
            set.metrics.extend(gpu_metrics(&usage));
        }
        if let Some(stats) = iron_platform_detect::alloc::stats() {
            set.metrics.extend(alloc_metrics(&stats));
        }
        set.metrics.push(
            Metric::new(
                "iron.reactive.nodes",
                "{node}",
                MetricKind::UpDownCounter,
                "Signals, computeds and effects alive on the UI thread",
            )
            .value(Some(iron_engine_core::core::graph::live_node_count() as f64)),
        );
        defer_metrics(&mut set);
        let frames = host.frame_counters();
        set.metrics.push(
            Metric::new(
                "iron.frame.count",
                "{frame}",
                MetricKind::Counter,
                "Frames drawn",
            )
            .value(Some(frames.map_or(self.frame, |c| c.submits) as f64)),
        );
        if let Some(counters) = &frames {
            set.metrics.push(work_metric(counters));
        }
        if let Some(telemetry) = host.telemetry_recorder() {
            use iron_engine_core::core::telemetry::Milestone;
            let startup = Metric::new(
                "iron.startup.duration",
                "s",
                MetricKind::Gauge,
                "From the start of the session to each stage",
            );
            set.metrics
                .push(Milestone::ALL.into_iter().fold(startup, |m, stage| {
                    m.point(
                        [("iron.startup.stage", stage.as_str().into())],
                        seconds(telemetry.milestone(stage)),
                    )
                }));
            // A device that could not be opened leaves another in its place:
            // which one draws is not what was asked for.
            if let Some(gpu) = telemetry.gpu() {
                set.metrics.push(
                    Metric::new(
                        "iron.gpu.device",
                        "{device}",
                        MetricKind::UpDownCounter,
                        "The graphics API and the adapter in use",
                    )
                    .point(
                        [
                            ("iron.gpu.api", gpu.backend.into()),
                            ("iron.gpu.adapter", gpu.adapter.into()),
                            ("iron.gpu.driver", gpu.driver.into()),
                        ],
                        Some(1.0),
                    ),
                );
            }
            if let Some(pipelines) = telemetry.pipeline_summary() {
                set.metrics.push(
                    Metric::new(
                        "iron.gpu.pipeline.count",
                        "{pipeline}",
                        MetricKind::Counter,
                        "Render pipelines created",
                    )
                    .value(Some(pipelines.created as f64)),
                );
                set.metrics.push(
                    Metric::new(
                        "iron.gpu.pipeline.duration",
                        "s",
                        MetricKind::Counter,
                        "Time creating render pipelines, shader modules included",
                    )
                    .value(Some(pipelines.created_ms / 1e3)),
                );
                if let Some((state, bytes)) = pipelines.cache_stored {
                    set.metrics.push(
                        Metric::new(
                            "iron.gpu.pipeline_cache.stored",
                            "By",
                            MetricKind::Gauge,
                            "Pipeline cache found at start, by what it was: missing, refused or valid",
                        )
                        .point(
                            [("iron.gpu.pipeline_cache.state", state.into())],
                            Some(bytes as f64),
                        ),
                    );
                    set.metrics.push(
                        Metric::new(
                            "iron.gpu.pipeline_cache.saved",
                            "By",
                            MetricKind::Gauge,
                            "Pipeline cache last handed to storage in this run",
                        )
                        .value(Some(pipelines.cache_saved_bytes as f64)),
                    );
                    set.metrics.push(
                        Metric::new(
                            "iron.gpu.pipeline_cache.saves",
                            "{write}",
                            MetricKind::Counter,
                            "Times the pipeline cache was handed to storage",
                        )
                        .value(Some(pipelines.cache_saves as f64)),
                    );
                }
            }
        }
        set.metrics
            .extend(iron_engine_runtime::observe::global().metrics());
        set.metrics.extend(guardian_metrics());
        set.metrics
            .extend(iron_engine_runtime::observe::hang_metrics());
        let size = std::env::current_exe()
            .and_then(std::fs::metadata)
            .map(|m| m.len())
            .ok();
        set.metrics.push(
            Metric::new(
                "iron.app.executable.size",
                "By",
                MetricKind::UpDownCounter,
                "Size of the program's file",
            )
            .value(number(size)),
        );
        let (slow, known) = self.state.metrics.cores;
        set.metrics.push(
            Metric::new(
                SLOW_SHARE,
                "1",
                MetricKind::Gauge,
                "Share of the frames of the run being measured on the slow cores of the machine",
            )
            .value((known > 0).then(|| slow as f64 / known as f64)),
        );
        set.metrics.retain(|m| !m.points.is_empty());
        set
    }

    /// `read_metrics`: the metrics as a list of numbers, or as the payload of
    /// OTLP/JSON.
    pub(super) fn read_metrics(
        &mut self,
        host: &dyn McpHost,
        args: &Json,
    ) -> Result<String, String> {
        let mut set = self.collect_metrics(host);
        if let Some(filter) = args.get("filter").and_then(Json::as_str) {
            set.metrics.retain(|m| m.name.contains(filter));
            if set.metrics.is_empty() {
                return Err(format!("no metric with {filter:?} in its name now"));
            }
        }
        match args.get("format").and_then(Json::as_str) {
            None | Some("summary") => Ok(summary(&set)),
            Some("otlp") => Ok(set.to_otlp_json()),
            Some(other) => Err(format!("format {other:?}: use summary or otlp")),
        }
    }

    /// `compare_metrics`: measures runs, keeps them by name and tells whether
    /// the app got better or worse from one name to the other.
    pub(super) fn compare_metrics(
        &mut self,
        host: &dyn McpHost,
        args: &Json,
    ) -> Result<String, String> {
        let name = |key: &str| {
            args.get(key)
                .and_then(Json::as_str)
                .ok_or_else(|| format!("give {key}: the name of a set of runs"))
        };
        match args.get("action").and_then(Json::as_str) {
            Some("start") => {
                self.start_run(host);
                Ok("measuring: do the steps, then call compare_metrics with action save and a name".to_owned())
            }
            Some("save") => {
                let name = name("name")?;
                self.check_save(name, args)?;
                let run = self.measured_run(host)?;
                let said = self.save_runs(name, args, vec![run])?;
                // The next run starts here, unless the caller starts it again.
                self.start_run(host);
                Ok(said)
            }
            Some("compare") => {
                let baseline = match args.get("baseline").and_then(Json::as_str) {
                    Some(name) => name.to_owned(),
                    None => self.last_reference()?,
                };
                let before = self
                    .load_runs(&baseline)?
                    .ok_or_else(|| format!("no runs saved as {baseline:?}"))?;
                let (label, after) = match args.get("candidate").and_then(Json::as_str) {
                    Some(c) => (
                        c.to_owned(),
                        self.load_runs(c)?
                            .ok_or_else(|| format!("no runs saved as {c:?}"))?,
                    ),
                    None => (
                        "this run".to_owned(),
                        SavedRuns::now(vec![self.measured_run(host)?]),
                    ),
                };
                let report = compare(&baseline, &before, &label, &after);
                let regressed = report.get("verdict").and_then(Json::as_str) == Some("regressed");
                if regressed && args.get("fail_on_regression").and_then(Json::as_bool) == Some(true)
                {
                    return Err(report.to_text());
                }
                Ok(report.to_text())
            }
            Some("list") => {
                let sets = self.saved_names()?.into_iter().filter_map(|name| {
                    let set = self.load_runs(&name).ok()??;
                    Some(Json::object([
                        ("name", Json::String(name)),
                        ("runs", Json::Number(set.runs.len() as f64)),
                        ("reference", Json::Bool(set.reference)),
                        ("about", set.about_json()),
                    ]))
                });
                Ok(Json::object([("sets", Json::Array(sets.collect()))]).to_text())
            }
            Some("delete") => {
                let name = name("name")?;
                let file = self.runs_file(name)?.filter(|f| f.exists());
                let held = self.state.metrics.saved.remove(name).is_some();
                if let Some(file) = &file {
                    std::fs::remove_file(file).map_err(|e| format!("{}: {e}", file.display()))?;
                }
                if held || file.is_some() {
                    Ok(format!("{name} deleted"))
                } else {
                    Err(format!("no runs saved as {name:?}"))
                }
            }
            _ => Err("give action: start, save, measure, compare, list or delete".to_owned()),
        }
    }

    /// One frame of `compare_metrics` with action `measure`: one operation.
    /// `None` until every round is done.
    pub(super) fn measure_step(
        &mut self,
        args: &Json,
        measurement: &mut Option<Box<Measurement>>,
    ) -> Option<Result<String, String>> {
        let name = args.get("name").and_then(Json::as_str);
        let doing = match measurement {
            Some(doing) => doing,
            None => {
                let rounds = args
                    .get("rounds")
                    .and_then(Json::as_u64)
                    .unwrap_or(ROUNDS)
                    .clamp(1, MOST_ROUNDS);
                let filter = args.get("filter").and_then(Json::as_str);
                let begun = name
                    .map_or(Ok(()), |name| self.check_save(name, args))
                    .and_then(|()| Measurement::new(filter, rounds as usize));
                match begun {
                    Ok(new) => measurement.insert(Box::new(new)),
                    Err(why) => return Some(Err(why)),
                }
            }
        };
        let runs = doing.step()?;
        let names: std::collections::BTreeSet<&String> = runs.iter().flat_map(Run::keys).collect();
        let values = names
            .into_iter()
            .map(|n| (n.clone(), rounded(median(&values_of(&runs, n)))))
            .collect::<Vec<_>>();
        let mut answer = vec![
            ("rounds", Json::Number(runs.len() as f64)),
            ("disturbed_runs", Json::Array(disturbed(&runs))),
            ("medians", Json::object(values)),
        ];
        if let Some(name) = name {
            match self.save_runs(name, args, runs) {
                Ok(said) => answer.push(("saved", Json::String(said))),
                Err(why) => return Some(Err(why)),
            }
        }
        Some(Ok(Json::object(answer).to_text()))
    }

    /// Whether runs may be added to a name: what is there stays comparable.
    fn check_save(&self, name: &str, args: &Json) -> Result<(), String> {
        let Some(kept) = self.load_runs(name)? else {
            return Ok(());
        };
        if kept.reference && !as_reference(args) {
            return Err(format!(
                "{name} is a reference: save under another name, or delete it to record it again"
            ));
        }
        let now = SavedRuns::now(Vec::new());
        for key in ["build", "os.type", "host.arch", "host.cpu.count"] {
            if let (Some(then), Some(now)) = (kept.about.get(key), now.about.get(key)) {
                if then != now {
                    return Err(format!(
                        "the runs of {name} have {key} {then} and this one {now}: save under another name"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Adds runs to a name; says how many it has.
    fn save_runs(&mut self, name: &str, args: &Json, new: Vec<Run>) -> Result<String, String> {
        let kept = self.load_runs(name)?.unwrap_or_default();
        let mut set = SavedRuns::now(kept.runs);
        set.reference = kept.reference || as_reference(args);
        set.runs.extend(new);
        let extra = set.runs.len().saturating_sub(MAX_RUNS);
        set.runs.drain(..extra);
        let n = set.runs.len();
        let place = self.store_runs(name, set)?;
        let more = if n < ENOUGH_RUNS {
            format!("; {ENOUGH_RUNS} or more tell noise from change")
        } else {
            String::new()
        };
        Ok(format!("{name}: {n} run(s) kept {place}{more}"))
    }

    /// The names with runs, in memory and in the folder.
    fn saved_names(&self) -> Result<Vec<String>, String> {
        let mut names: std::collections::BTreeSet<String> =
            self.state.metrics.saved.keys().cloned().collect();
        // Any name gives the folder.
        let folder = self
            .runs_file("x")?
            .and_then(|file| file.parent().map(std::path::Path::to_path_buf));
        if let Some(files) = folder.and_then(|dir| std::fs::read_dir(dir).ok()) {
            names.extend(files.flatten().filter_map(|file| {
                let file = file.file_name().into_string().ok()?;
                Some(file.strip_suffix(RUNS_SUFFIX)?.to_owned())
            }));
        }
        Ok(names.into_iter().collect())
    }

    /// The reference saved last: what `compare` takes without a baseline.
    fn last_reference(&self) -> Result<String, String> {
        self.saved_names()?
            .into_iter()
            .filter_map(|name| {
                let set = self.load_runs(&name).ok()??;
                set.reference.then(|| (set.saved_at(), name))
            })
            .max()
            .map(|(_, name)| name)
            .ok_or_else(|| {
                "give baseline: the name of a set of runs (no reference was saved)".to_owned()
            })
    }

    /// A run begins: recording on and empty, and the counters of now.
    fn start_run(&mut self, host: &dyn McpHost) {
        let observer = iron_engine_runtime::observe::global();
        observer.set_enabled(true);
        observer.reset();
        self.state.metrics.cores = (0, 0);
        let set = self.collect_metrics(host);
        let (counters, levels) = (counters(&set), levels(&set));
        self.state.metrics.owner = self.request_channel();
        self.state.metrics.start = Some(RunStart {
            at: Instant::now(),
            counters,
            levels,
        });
    }

    /// What happened since `compare_metrics` started a run; `None` without one.
    pub(super) fn since_start(&self, set: &MetricSet) -> Option<Since> {
        let start = self.state.metrics.start.as_ref()?;
        let now = counters(set);
        let grown = |prefix: &str| -> Option<f64> {
            let sum = |of: &BTreeMap<String, f64>| {
                let found: Vec<f64> = of
                    .iter()
                    .filter(|(k, _)| k.starts_with(prefix))
                    .map(|(_, v)| *v)
                    .collect();
                (!found.is_empty()).then(|| found.iter().sum::<f64>())
            };
            Some(sum(&now)? - sum(&start.counters).unwrap_or(0.0))
        };
        Some(Since {
            seconds: start.at.elapsed().as_secs_f64(),
            frames: grown("iron.frame.count").unwrap_or(0.0),
            cpu_seconds: grown("process.cpu.time").unwrap_or(0.0),
            allocations: grown("iron.alloc.count"),
            levels: levels(set)
                .into_iter()
                .filter_map(|(name, now)| {
                    let then = *start.levels.get(&name)?;
                    (then != now).then_some((name, then, now))
                })
                .collect(),
        })
    }

    fn measured_run(&mut self, host: &dyn McpHost) -> Result<Run, String> {
        if self.state.metrics.start.is_none() {
            return Err(
                "no run started: call compare_metrics with action start before the steps"
                    .to_owned(),
            );
        }
        let set = self.collect_metrics(host);
        let Some(start) = &self.state.metrics.start else {
            return Err("no run started".to_owned());
        };
        let mut run = run_values(
            &set.scalars(),
            &start.counters,
            start.at.elapsed().as_secs_f64(),
        );
        // How much each level grew over the run: a trend to compare.
        for (name, now) in levels(&set) {
            if let Some(then) = start.levels.get(&name) {
                run.insert(format!("{name} growth"), now - then);
            }
        }
        Ok(run)
    }

    fn runs_file(&self, name: &str) -> Result<Option<std::path::PathBuf>, String> {
        Ok(self
            .baseline_file(name)?
            .map(|png| png.with_file_name(format!("{name}{RUNS_SUFFIX}"))))
    }

    fn load_runs(&self, name: &str) -> Result<Option<SavedRuns>, String> {
        let file = self.runs_file(name)?;
        if let Some(runs) = self.state.metrics.saved.get(name) {
            return Ok(Some(runs.clone()));
        }
        let Some(file) = file.filter(|f| f.exists()) else {
            return Ok(None);
        };
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        SavedRuns::parse(&text)
            .map(Some)
            .ok_or_else(|| format!("{} is not a file of runs", file.display()))
    }

    /// Keeps the runs; says where.
    fn store_runs(&mut self, name: &str, set: SavedRuns) -> Result<&'static str, String> {
        let Some(file) = self.runs_file(name)? else {
            self.state.metrics.saved.insert(name.to_owned(), set);
            return Ok("in memory, until the app closes");
        };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("baseline folder: {e}"))?;
        }
        std::fs::write(&file, set.json().to_text())
            .map_err(|e| format!("{}: {e}", file.display()))?;
        Ok("on disk")
    }
}

/// Seven significant digits: enough for any comparison, short to read.
fn rounded(value: f64) -> Json {
    if value == 0.0 || !value.is_finite() || value.fract() == 0.0 {
        return Json::Number(value);
    }
    let places = 6 - value.abs().log10().floor() as i32;
    let scale = 10f64.powi(places.clamp(0, 15));
    Json::Number((value * scale).round() / scale)
}

fn summary(set: &MetricSet) -> String {
    let metrics = set
        .metrics
        .iter()
        .map(|m| {
            let points = m
                .points
                .iter()
                .map(|p| {
                    let mut fields: Vec<(String, Json)> = Vec::new();
                    if !p.attributes.is_empty() {
                        let of = p
                            .attributes
                            .iter()
                            .map(|(k, v)| ((*k).to_owned(), Json::str(v.as_ref())));
                        fields.push(("attributes".to_owned(), Json::object(of)));
                    }
                    match &p.value {
                        MetricValue::Number(v) => fields.push(("value".to_owned(), rounded(*v))),
                        MetricValue::Histogram(h) => {
                            fields.push(("count".to_owned(), Json::Number(h.count as f64)));
                            for (key, v) in [
                                ("mean", (h.count > 0).then(|| h.sum / h.count as f64)),
                                ("p50", h.recent.p50),
                                ("p95", h.recent.p95),
                                ("p99", h.recent.p99),
                                ("max", h.max),
                            ] {
                                fields.push((key.to_owned(), v.map_or(Json::Null, rounded)));
                            }
                        }
                    }
                    Json::object(fields)
                })
                .collect();
            Json::object([
                ("name", Json::str(m.name)),
                ("unit", Json::str(m.unit)),
                ("kind", Json::str(m.kind.as_str())),
                ("points", Json::Array(points)),
            ])
        })
        .collect();
    Json::object([
        ("schema", Json::str("iron-metrics/1")),
        (
            "recording",
            Json::Bool(iron_engine_runtime::observe::global().is_enabled()),
        ),
        (
            "resource",
            Json::object(
                set.resource
                    .iter()
                    .map(|(k, v)| (*k, Json::str(v.as_str()))),
            ),
        ),
        ("metrics", Json::Array(metrics)),
    ])
    .to_text()
}

fn counters(set: &MetricSet) -> BTreeMap<String, f64> {
    set.scalars()
        .into_iter()
        .filter(|s| s.kind == MetricKind::Counter)
        .map(|s| (s.name, s.value))
        .collect()
}

/// Says what was measured, not how well: never in a comparison.
fn is_context(name: &str) -> bool {
    [
        "process.uptime",
        // The same as `process.cpu.time` per second, over the last reading only.
        "process.cpu.utilization",
        "iron.gpu.memory.limit",
        "iron.cache.limit",
        "iron.frame.count",
        // One measurement decides it.
        ":max",
    ]
    .iter()
    .any(|c| name.starts_with(c) || (c.starts_with(':') && name.ends_with(c)))
}

/// The values of a run. A counter becomes what each frame cost, or each second
/// when nothing was drawn: runs of different lengths then compare.
fn run_values(now: &[Scalar], start: &BTreeMap<String, f64>, elapsed_s: f64) -> Run {
    let grown = |s: &Scalar| (s.value - start.get(&s.name).copied().unwrap_or(0.0)).max(0.0);
    let frames = now
        .iter()
        .find(|s| s.name == "iron.frame.count")
        .map_or(0.0, grown);
    let mut run = Run::new();
    for s in now.iter().filter(|s| !is_context(&s.name)) {
        if s.kind != MetricKind::Counter {
            run.insert(s.name.clone(), s.value);
            continue;
        }
        if frames > 0.0 {
            run.insert(format!("{} per frame", s.name), grown(s) / frames);
        }
        let time = s.name.starts_with("process.cpu.") || s.name.starts_with("iron.process.cpu.");
        if (frames == 0.0 || time) && elapsed_s > 0.0 {
            run.insert(format!("{} per second", s.name), grown(s) / elapsed_s);
        }
    }
    run
}

/// Which way is better.
#[derive(Clone, Copy, PartialEq)]
enum Better {
    Lower,
    /// It depends on the app: told, never judged.
    Unknown,
}

fn better(name: &str) -> Better {
    let unknown = [
        "iron.cache.requests",
        "iron.cache.entries",
        "iron.queue.jobs.completed",
        "iron.guardian.reclaimed",
        "iron.guardian.pressure",
        "process.memory.virtual",
    ];
    if unknown.iter().any(|u| name.starts_with(u)) {
        Better::Unknown
    } else {
        Better::Lower
    }
}

/// The smallest change that can mean anything: a share of the value and an
/// absolute step, by what the number is.
fn floor(name: &str) -> (f64, f64) {
    let any = |list: &[&str]| list.iter().any(|p| name.starts_with(p));
    if any(&["iron.app.executable"]) {
        (0.001, 1024.0)
    } else if any(&["iron.operation.duration"]) {
        (0.03, 1.0e-9)
    } else if any(&["iron.operation.allocations"]) {
        (0.01, 0.5)
    } else if any(&["iron.work", "iron.alloc.count"]) {
        (0.02, 0.5)
    } else if any(&["iron.alloc.volume"]) {
        (0.02, 256.0)
    } else if any(&["iron.process.cpu.cycles"]) {
        (0.1, 50_000.0)
    } else if any(&["process.cpu.time"]) {
        (0.1, 0.0002)
    } else if any(&["iron.gpu.process.utilization"]) {
        (0.15, 0.005)
    } else if any(&["iron.startup"]) {
        (0.1, 0.01)
    } else if name.contains(".duration") || name.contains(".latency") || name.contains(".lateness")
    {
        (0.1, 0.0002)
    } else if any(&[
        "process.memory",
        "iron.process.memory",
        "iron.gpu",
        "iron.cache.size",
        "iron.alloc",
    ]) {
        (0.03, 256.0 * 1024.0)
    } else {
        (0.1, 1.0)
    }
}

/// Whether a metric is a time, which depends on the core and the build.
fn is_time(name: &str) -> bool {
    [
        ".duration",
        ".latency",
        ".lateness",
        "cpu.time",
        "cpu.utilization",
    ]
    .iter()
    .any(|part| name.contains(part))
}

/// The values of a metric in each run that has it.
fn values_of(runs: &[Run], name: &str) -> Vec<f64> {
    runs.iter().filter_map(|r| r.get(name).copied()).collect()
}

/// Why the times of the two sets do not compare; empty when they do.
fn time_warnings(before: &SavedRuns, after: &SavedRuns) -> Vec<String> {
    let mut why = Vec::new();
    for key in ["build", "os.type", "host.arch", "host.cpu.count"] {
        if let (Some(a), Some(b)) = (before.about.get(key), after.about.get(key)) {
            if a != b {
                why.push(format!("{key}: {a} in the baseline, {b} in the candidate"));
            }
        }
    }
    let slow = |set: &SavedRuns| {
        let shares = values_of(&set.runs, SLOW_SHARE);
        (!shares.is_empty()).then(|| median(&shares))
    };
    if let (Some(a), Some(b)) = (slow(before), slow(after)) {
        if (a - b).abs() >= CORE_MIX {
            why.push(format!(
                "{:.0}% of the baseline and {:.0}% of the candidate ran on the slow cores of this machine: measure both again",
                a * 100.0,
                b * 100.0
            ));
        }
    }
    why
}

/// Runs in which many times stand out severely: the machine was busy.
fn disturbed(set: &[Run]) -> Vec<Json> {
    if set.len() < ENOUGH_RUNS {
        return Vec::new();
    }
    let names: std::collections::BTreeSet<&String> = set
        .iter()
        .flat_map(Run::keys)
        .filter(|n| is_time(n))
        .collect();
    let mut severe = vec![0usize; set.len()];
    let mut judged = 0usize;
    for name in names {
        let values = values_of(set, name);
        if values.len() != set.len() {
            continue;
        }
        judged += 1;
        for (run, kind) in outliers(&values, least(name, median(&values))) {
            if let (Outlier::Severe, Some(count)) = (kind, severe.get_mut(run)) {
                *count += 1;
            }
        }
    }
    severe
        .iter()
        .enumerate()
        .filter(|(_, count)| **count > 0 && **count * DISTURBED >= judged)
        .map(|(run, _)| Json::Number(run as f64 + 1.0))
        .collect()
}

/// The smallest change of a metric around `value` that can mean anything.
fn least(name: &str, value: f64) -> f64 {
    let (share, step) = floor(name);
    (value.abs() * share).max(step)
}

/// A changed metric, before it is told.
struct Row<'a> {
    name: &'a str,
    verdict: &'static str,
    from: f64,
    to: f64,
    noise: f64,
    /// Between which values the change lies, with enough runs.
    range: Option<(f64, f64)>,
    /// Mild and severe outliers of both sets.
    outliers: (usize, usize),
}

impl Row<'_> {
    fn relevance(&self) -> f64 {
        (self.to - self.from).abs() / self.noise
    }

    fn json(&self) -> Json {
        let percent = |change: f64| {
            if self.from == 0.0 {
                Json::Null
            } else {
                Json::Number((change / self.from.abs() * 1000.0).round() / 10.0)
            }
        };
        let mut fields = vec![
            ("metric", Json::str(self.name)),
            ("verdict", Json::str(self.verdict)),
            ("baseline", rounded(self.from)),
            ("candidate", rounded(self.to)),
            ("change_percent", percent(self.to - self.from)),
        ];
        if let Some((low, high)) = self.range {
            fields.push((
                "change_range",
                Json::Array(vec![rounded(low), rounded(high)]),
            ));
            fields.push((
                "change_percent_range",
                Json::Array(vec![percent(low), percent(high)]),
            ));
        }
        fields.push(("noise", rounded(self.noise)));
        // Above 1 it is beyond the noise; the larger, the surer.
        fields.push((
            "relevance",
            Json::Number((self.relevance() * 10.0).round() / 10.0),
        ));
        if self.outliers != (0, 0) {
            fields.push((
                "outliers",
                Json::object([
                    ("mild", Json::Number(self.outliers.0 as f64)),
                    ("severe", Json::Number(self.outliers.1 as f64)),
                ]),
            ));
        }
        Json::object(fields)
    }
}

/// Two sets of runs, metric by metric: what changed beyond the noise, the
/// largest change first.
fn compare(before_name: &str, before: &SavedRuns, after_name: &str, after: &SavedRuns) -> Json {
    let warnings = time_warnings(before, after);
    let names: std::collections::BTreeSet<&String> =
        before.runs.iter().flat_map(Run::keys).collect();
    let mut rows = Vec::new();
    let mut same = 0usize;
    let mut missing = Vec::new();
    for name in names.into_iter().filter(|n| *n != SLOW_SHARE) {
        let (old, new) = (values_of(&before.runs, name), values_of(&after.runs, name));
        if new.is_empty() {
            missing.push(Json::str(name.as_str()));
            continue;
        }
        let (from, to) = (median(&old), median(&new));
        let mut noise = least(name, from);
        let mut counted = (0, 0);
        for (values, median) in [(&old, from), (&new, to)] {
            if values.len() >= ENOUGH_RUNS {
                noise = noise.max(fence(values, median));
                for (_, kind) in outliers(values, least(name, median)) {
                    match kind {
                        Outlier::Mild => counted.0 += 1,
                        Outlier::Severe => counted.1 += 1,
                    }
                }
            }
        }
        let change = to - from;
        if change.abs() <= noise {
            same += 1;
            continue;
        }
        let range = (old.len().min(new.len()) >= ENOUGH_RUNS).then(|| change_range(&old, &new));
        let may_be_none = range.is_some_and(|(low, high)| low <= 0.0 && high >= 0.0);
        let verdict = match (better(name), change > 0.0) {
            (Better::Unknown, _) => "changed",
            _ if may_be_none || (is_time(name) && !warnings.is_empty()) => "unsure",
            (Better::Lower, true) => "regressed",
            (Better::Lower, false) => "improved",
        };
        rows.push(Row {
            name,
            verdict,
            from,
            to,
            noise,
            range,
            outliers: counted,
        });
    }
    rows.sort_by(|a, b| b.relevance().total_cmp(&a.relevance()));
    let verdict = ["regressed", "improved", "unsure"]
        .into_iter()
        .find(|v| rows.iter().any(|r| r.verdict == *v))
        .unwrap_or("unchanged");
    let few = before.runs.len().min(after.runs.len()) < ENOUGH_RUNS;
    Json::object([
        ("schema", Json::str("iron-metric-comparison/1")),
        ("verdict", Json::str(verdict)),
        ("baseline", Json::str(before_name)),
        ("baseline_runs", Json::Number(before.runs.len() as f64)),
        ("candidate", Json::str(after_name)),
        ("candidate_runs", Json::Number(after.runs.len() as f64)),
        (
            "confidence",
            Json::str(if few {
                "low: the noise is a default, not measured; save 4 or more runs of each"
            } else {
                "measured: the noise comes from the spread of the runs"
            }),
        ),
        // Not empty: a change of time is `unsure`; counts still compare.
        (
            "times_do_not_compare",
            Json::Array(warnings.into_iter().map(Json::String).collect()),
        ),
        // Better measured again than explained.
        (
            "disturbed_runs",
            Json::object([
                ("baseline", Json::Array(disturbed(&before.runs))),
                ("candidate", Json::Array(disturbed(&after.runs))),
            ]),
        ),
        ("changes", Json::Array(rows.iter().map(Row::json).collect())),
        ("unchanged", Json::Number(same as f64)),
        ("missing_in_candidate", Json::Array(missing)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(name: &str, values: &[f64]) -> SavedRuns {
        SavedRuns::now(
            values
                .iter()
                .map(|v| Run::from([(name.to_owned(), *v)]))
                .collect(),
        )
    }

    #[test]
    fn a_change_comes_with_the_range_it_lies_in() {
        let name = "iron.operation.duration{iron.operation.name=signals.read_x1000}";
        let before = set(name, &[10e-6, 10.1e-6, 9.9e-6, 10e-6]);
        let after = set(name, &[10.6e-6, 10.7e-6, 10.6e-6, 10.7e-6]);
        let report = compare("a", &before, "b", &after);
        let row = report
            .get("changes")
            .and_then(Json::as_array)
            .and_then(|rows| rows.first().cloned())
            .unwrap_or(Json::Null);
        assert_eq!(row.get("verdict").and_then(Json::as_str), Some("regressed"));
        let ends: Vec<f64> = row
            .get("change_percent_range")
            .and_then(Json::as_array)
            .map(|ends| ends.iter().filter_map(Json::as_f64).collect())
            .unwrap_or_default();
        assert!(
            matches!(ends[..], [low, high] if low > 4.0 && low <= 6.5 && (6.5..9.0).contains(&high)),
            "{ends:?}"
        );
    }

    #[test]
    fn times_from_other_cores_or_builds_are_not_judged_and_counts_are() {
        let (time, count) = (
            "iron.operation.duration{iron.operation.name=x}",
            "iron.operation.allocations{iron.operation.name=x}",
        );
        let on = |slow: f64, seconds: f64, allocations: f64| {
            let run = Run::from([
                (time.to_owned(), seconds),
                (count.to_owned(), allocations),
                (SLOW_SHARE.to_owned(), slow),
            ]);
            SavedRuns::now(vec![run; 4])
        };
        let told = |before: &SavedRuns, after: &SavedRuns| {
            let report = compare("a", before, "b", after);
            let verdict = report.get("verdict").and_then(Json::as_str);
            (verdict.unwrap_or_default().to_owned(), report.to_text())
        };
        let before = on(0.0, 1.0, 10.0);
        assert_eq!(told(&before, &on(0.1, 1.32, 10.0)).0, "regressed");
        let (verdict, text) = told(&before, &on(1.0, 1.32, 10.0));
        assert_eq!(verdict, "unsure");
        assert!(text.contains("ran on the slow cores"), "{text}");
        assert_eq!(told(&before, &on(1.0, 1.32, 12.0)).0, "regressed");
        let mut other = on(0.0, 5.0, 10.0);
        other.about.insert("build".to_owned(), "other".to_owned());
        assert_eq!(told(&before, &other).0, "unsure");
    }

    #[test]
    fn a_run_on_a_busy_machine_is_named() {
        let run = |factor: f64| {
            Run::from(["a", "b", "c"].map(|op| {
                (
                    format!("iron.operation.duration{{iron.operation.name={op}}}"),
                    1.0e-5 * factor,
                )
            }))
        };
        let runs = [1.0, 1.01, 0.99, 1.8, 1.0].map(run);
        assert_eq!(disturbed(&runs), [Json::Number(4.0)]);
        assert_eq!(disturbed(&[1.0, 1.01, 0.99, 1.0].map(run)), []);
    }

    #[test]
    fn saved_runs_read_back_and_older_files_still_do() {
        let mut saved = set("x", &[1.5, 2.0]);
        saved.reference = true;
        let back = SavedRuns::parse(&saved.json().to_text()).unwrap_or_default();
        assert_eq!((&back.runs, back.reference), (&saved.runs, true));
        assert_eq!(back.about, saved.about);
        let old = SavedRuns::parse(r#"{"schema":"iron-metric-runs/1","runs":[{"x":1}]}"#);
        assert!(old.is_some_and(|o| o.about.is_empty() && !o.reference && o.runs.len() == 1));
        assert!(SavedRuns::parse("{}").is_none());
    }

    fn verdict(name: &str, before: &[f64], after: &[f64]) -> String {
        compare("a", &set(name, before), "b", &set(name, after))
            .get("verdict")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    #[test]
    fn exact_counts_tell_small_changes_and_times_do_not() {
        let work = "iron.work{iron.work.kind=layout_solves} per frame";
        assert_eq!(verdict(work, &[100.0], &[104.0]), "regressed");
        assert_eq!(verdict(work, &[100.0], &[96.0]), "improved");
        assert_eq!(
            verdict("iron.frame.duration:p50", &[0.0100], &[0.0104]),
            "unchanged"
        );
        assert_eq!(
            verdict("iron.frame.duration:p50", &[0.010], &[0.013]),
            "regressed"
        );
    }

    #[test]
    fn the_spread_of_the_runs_is_the_noise() {
        let name = "iron.process.memory.private";
        let mib = |v: &[f64]| v.iter().map(|m| m * 1024.0 * 1024.0).collect::<Vec<_>>();
        let steady = mib(&[16.0, 16.1, 15.9, 16.0, 16.1]);
        let jumpy = mib(&[16.0, 19.0, 13.5, 17.5, 14.0]);
        let more = mib(&[18.0, 18.1, 17.9, 18.0]);
        assert_eq!(verdict(name, &steady, &more), "regressed");
        assert_eq!(verdict(name, &jumpy, &more), "unchanged");
    }

    #[test]
    fn what_depends_on_the_app_is_told_and_not_judged() {
        let name =
            "iron.cache.requests{iron.cache.name=text.layout,iron.cache.result=hit} per frame";
        let report = compare("a", &set(name, &[10.0]), "b", &set(name, &[90.0]));
        assert!(report.to_text().contains("\"verdict\":\"changed\""));
        assert_eq!(verdict(name, &[10.0], &[90.0]), "unchanged");
    }

    #[test]
    fn counters_become_a_cost_per_frame_or_per_second() {
        let scalar = |name: &str, kind, value| Scalar {
            name: name.to_owned(),
            unit: "1",
            kind,
            value,
        };
        let now = [
            scalar("iron.frame.count", MetricKind::Counter, 30.0),
            scalar("iron.alloc.count", MetricKind::Counter, 700.0),
            scalar("iron.alloc.live", MetricKind::UpDownCounter, 5.0),
            scalar("process.uptime", MetricKind::Gauge, 99.0),
        ];
        let start = BTreeMap::from([
            ("iron.frame.count".to_owned(), 10.0),
            ("iron.alloc.count".to_owned(), 500.0),
        ]);
        let run = run_values(&now, &start, 2.0);
        assert_eq!(run.get("iron.alloc.count per frame"), Some(&10.0));
        assert_eq!(run.get("iron.alloc.live"), Some(&5.0));
        assert!(!run.contains_key("process.uptime"));
        let rest = BTreeMap::from([
            ("iron.frame.count".to_owned(), 30.0),
            ("iron.alloc.count".to_owned(), 500.0),
        ]);
        let run = run_values(&now, &rest, 2.0);
        assert_eq!(run.get("iron.alloc.count per second"), Some(&100.0));
        assert!(!run.contains_key("iron.alloc.count per frame"));
    }

    #[test]
    fn numbers_are_short_and_whole_ones_exact() {
        assert_eq!(rounded(0.012_345_678_9).to_text(), "0.01234568");
        assert_eq!(rounded(123_456_789.0).to_text(), "123456789");
        assert_eq!(rounded(0.0).to_text(), "0");
    }
}
