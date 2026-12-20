//! `read_metrics` and `compare_metrics`: every number the app can tell about
//! itself, in the model of OpenTelemetry, and the comparison of two versions of
//! the app by it. A child module of `server`, like `automation`.
//!
//! Nothing here samples by itself: the numbers are read when a tool asks.

use super::{McpHost, McpServer};
use crate::json::Json;
use iron_engine_core::time::Instant;
use iron_engine_runtime::observe::{
    guardian_metrics, Metric, MetricKind, MetricSet, MetricValue, Scalar,
};
use iron_platform::ProcessSample;
use std::collections::BTreeMap;
use std::time::Duration;

/// Runs kept per name.
const MAX_RUNS: usize = 50;
/// Runs from which their own spread tells noise from change.
const ENOUGH_RUNS: usize = 4;

/// The values of one measured run, by name.
type Run = BTreeMap<String, f64>;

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
    saved: BTreeMap<String, Vec<Run>>,
}

impl MetricsState {
    /// Forgets the run being measured (its client went away).
    pub(super) fn forget_start(&mut self) {
        self.start = None;
    }
}

#[derive(Debug)]
struct RunStart {
    at: Instant,
    /// Every counter then.
    counters: BTreeMap<String, f64>,
}

/// What happened since the run began, for the rules of `diagnose`.
pub(super) struct Since {
    pub(super) seconds: f64,
    pub(super) frames: f64,
    pub(super) cpu_seconds: f64,
    pub(super) allocations: Option<f64>,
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
        }
        set.metrics
            .extend(iron_engine_runtime::observe::global().metrics());
        set.metrics.extend(guardian_metrics());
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
                let run = self.measured_run(host)?;
                let mut runs = self.load_runs(name)?.unwrap_or_default();
                runs.push(run);
                let extra = runs.len().saturating_sub(MAX_RUNS);
                runs.drain(..extra);
                let n = runs.len();
                let kept = self.store_runs(name, runs)?;
                // The next run starts here, unless the caller starts it again.
                self.start_run(host);
                let more = if n < ENOUGH_RUNS {
                    format!("; {ENOUGH_RUNS} or more tell noise from change")
                } else {
                    String::new()
                };
                Ok(format!("{name}: {n} run(s) kept {kept}{more}"))
            }
            Some("compare") => {
                let baseline = name("baseline")?;
                let before = self
                    .load_runs(baseline)?
                    .ok_or_else(|| format!("no runs saved as {baseline:?}"))?;
                let (label, after) = match args.get("candidate").and_then(Json::as_str) {
                    Some(c) => (
                        c.to_owned(),
                        self.load_runs(c)?
                            .ok_or_else(|| format!("no runs saved as {c:?}"))?,
                    ),
                    None => ("this run".to_owned(), vec![self.measured_run(host)?]),
                };
                let report = compare(baseline, &before, &label, &after);
                let regressed = report.get("verdict").and_then(Json::as_str) == Some("regressed");
                if regressed && args.get("fail_on_regression").and_then(Json::as_bool) == Some(true)
                {
                    return Err(report.to_text());
                }
                Ok(report.to_text())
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
            _ => Err("give action: start, save, compare or delete".to_owned()),
        }
    }

    /// A run begins: recording on and empty, and the counters of now.
    fn start_run(&mut self, host: &dyn McpHost) {
        let observer = iron_engine_runtime::observe::global();
        observer.set_enabled(true);
        observer.reset();
        let counters = counters(&self.collect_metrics(host));
        self.state.metrics.owner = self.request_channel();
        self.state.metrics.start = Some(RunStart {
            at: Instant::now(),
            counters,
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
        Ok(run_values(
            &set.scalars(),
            &start.counters,
            start.at.elapsed().as_secs_f64(),
        ))
    }

    fn runs_file(&self, name: &str) -> Result<Option<std::path::PathBuf>, String> {
        Ok(self
            .baseline_file(name)?
            .map(|png| png.with_file_name(format!("{name}.metrics.json"))))
    }

    fn load_runs(&self, name: &str) -> Result<Option<Vec<Run>>, String> {
        let file = self.runs_file(name)?;
        if let Some(runs) = self.state.metrics.saved.get(name) {
            return Ok(Some(runs.clone()));
        }
        let Some(file) = file.filter(|f| f.exists()) else {
            return Ok(None);
        };
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let runs = Json::parse(&text)
            .ok()
            .and_then(|json| {
                json.get("runs")?
                    .as_array()?
                    .iter()
                    .map(|run| match run {
                        Json::Object(fields) => Some(
                            fields
                                .iter()
                                .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?)))
                                .collect(),
                        ),
                        _ => None,
                    })
                    .collect::<Option<Vec<Run>>>()
            })
            .ok_or_else(|| format!("{} is not a file of runs", file.display()))?;
        Ok(Some(runs))
    }

    /// Keeps the runs; says where.
    fn store_runs(&mut self, name: &str, runs: Vec<Run>) -> Result<&'static str, String> {
        let Some(file) = self.runs_file(name)? else {
            self.state.metrics.saved.insert(name.to_owned(), runs);
            return Ok("in memory, until the app closes");
        };
        let runs = runs
            .into_iter()
            .map(|run| Json::object(run.into_iter().map(|(k, v)| (k, Json::Number(v)))))
            .collect();
        let json = Json::object([
            ("schema", Json::str("iron-metric-runs/1")),
            ("runs", Json::Array(runs)),
        ]);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("baseline folder: {e}"))?;
        }
        std::fs::write(&file, json.to_text()).map_err(|e| format!("{}: {e}", file.display()))?;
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

/// Linear interpolation between the two nearest ranks of a sorted list.
fn quantile(sorted: &[f64], q: f64) -> f64 {
    let at = q * sorted.len().saturating_sub(1) as f64;
    let low = sorted.get(at.floor() as usize).copied().unwrap_or(0.0);
    let high = sorted.get(at.ceil() as usize).copied().unwrap_or(low);
    low + (high - low) * at.fract()
}

fn sorted(mut values: Vec<f64>) -> Vec<f64> {
    values.sort_by(f64::total_cmp);
    values
}

/// How far a run strays from the median of its set before it stands out: the
/// third quartile of the distances plus three times their range, the rule the
/// Rust compiler's own benchmarks use.
fn fence(values: &[f64], median: f64) -> f64 {
    let distances = sorted(values.iter().map(|v| (v - median).abs()).collect());
    let (q1, q3) = (quantile(&distances, 0.25), quantile(&distances, 0.75));
    q3 + 3.0 * (q3 - q1)
}

/// Two sets of runs, metric by metric: what changed beyond the noise, the
/// largest change first.
fn compare(before_name: &str, before: &[Run], after_name: &str, after: &[Run]) -> Json {
    let of = |runs: &[Run], name: &str| -> Vec<f64> {
        sorted(runs.iter().filter_map(|r| r.get(name).copied()).collect())
    };
    let names: std::collections::BTreeSet<&String> = before.iter().flat_map(Run::keys).collect();
    let mut rows = Vec::new();
    let mut same = 0usize;
    let mut missing = Vec::new();
    for name in names {
        let (old, new) = (of(before, name), of(after, name));
        if new.is_empty() {
            missing.push(Json::str(name.as_str()));
            continue;
        }
        let (from, to) = (quantile(&old, 0.5), quantile(&new, 0.5));
        let (share, step) = floor(name);
        let mut noise = (from.abs() * share).max(step);
        for (values, median) in [(&old, from), (&new, to)] {
            if values.len() >= ENOUGH_RUNS {
                noise = noise.max(fence(values, median));
            }
        }
        let change = to - from;
        if change.abs() <= noise {
            same += 1;
            continue;
        }
        let verdict = match (better(name), change > 0.0) {
            (Better::Unknown, _) => "changed",
            (Better::Lower, true) => "regressed",
            (Better::Lower, false) => "improved",
        };
        rows.push((change.abs() / noise, verdict, name, from, to, noise));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let has = |v: &str| rows.iter().any(|r| r.1 == v);
    let verdict = match (has("regressed"), has("improved")) {
        (true, _) => "regressed",
        (false, true) => "improved",
        (false, false) => "unchanged",
    };
    let changes = rows
        .iter()
        .map(|(relevance, verdict, name, from, to, noise)| {
            Json::object([
                ("metric", Json::str(name.as_str())),
                ("verdict", Json::str(*verdict)),
                ("baseline", rounded(*from)),
                ("candidate", rounded(*to)),
                (
                    "change_percent",
                    if *from == 0.0 {
                        Json::Null
                    } else {
                        Json::Number(((to - from) / from.abs() * 1000.0).round() / 10.0)
                    },
                ),
                ("noise", rounded(*noise)),
                // Above 1 it is beyond the noise; the larger, the surer.
                ("relevance", Json::Number((relevance * 10.0).round() / 10.0)),
            ])
        })
        .collect();
    let few = before.len().min(after.len()) < ENOUGH_RUNS;
    Json::object([
        ("schema", Json::str("iron-metric-comparison/1")),
        ("verdict", Json::str(verdict)),
        ("baseline", Json::str(before_name)),
        ("baseline_runs", Json::Number(before.len() as f64)),
        ("candidate", Json::str(after_name)),
        ("candidate_runs", Json::Number(after.len() as f64)),
        (
            "confidence",
            Json::str(if few {
                "low: the noise is a default, not measured; save 4 or more runs of each"
            } else {
                "measured: the noise comes from the spread of the runs"
            }),
        ),
        ("changes", Json::Array(changes)),
        ("unchanged", Json::Number(same as f64)),
        ("missing_in_candidate", Json::Array(missing)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(name: &str, values: &[f64]) -> Vec<Run> {
        values
            .iter()
            .map(|v| Run::from([(name.to_owned(), *v)]))
            .collect()
    }

    fn verdict(name: &str, before: &[f64], after: &[f64]) -> String {
        compare("a", &runs(name, before), "b", &runs(name, after))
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
        let report = compare("a", &runs(name, &[10.0]), "b", &runs(name, &[90.0]));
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
