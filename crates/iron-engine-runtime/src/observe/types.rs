//! Public data of the observer: configuration, thresholds, the records fed
//! to it and the snapshot it returns.

/// Thresholds used by the health checks.
#[derive(Clone, Debug)]
pub struct Thresholds {
    /// A job, drain or span on queue `"main"` longer than this is a long task.
    pub long_task_ms: f64,
    /// A frame longer than `jank_factor * frame_budget_ms` is jank.
    pub jank_factor: f64,
    /// A queue with pending work and no completion for this long is stalled.
    pub queue_stall_ms: f64,
    /// Action latency above this raises `input_latency`.
    pub input_latency_ms: f64,
    /// A timer firing later than this raises `timer_late`.
    pub timer_late_ms: f64,
    /// Number of GPU memory samples that must be non-decreasing to flag growth.
    pub gpu_memory_growth_frames: usize,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            long_task_ms: 50.0,
            jank_factor: 2.0,
            queue_stall_ms: 1000.0,
            input_latency_ms: 100.0,
            timer_late_ms: 8.0,
            gpu_memory_growth_frames: 120,
        }
    }
}

/// Observer configuration.
#[derive(Clone, Debug)]
pub struct ObserveConfig {
    /// Start enabled. Default `false`.
    pub enabled: bool,
    /// Record trace events (needed for [`Observer::to_chrome_trace`](super::Observer::to_chrome_trace)).
    pub tracing: bool,
    /// Frame budget in milliseconds (default 16.67).
    pub frame_budget_ms: f64,
    /// Capacity of the trace event ring.
    pub ring_capacity: usize,
    /// Number of samples kept for percentiles and histories.
    pub sample_history: usize,
    /// Health check thresholds.
    pub thresholds: Thresholds,
    /// Override of the logical core count; `0` means detect.
    pub logical_cores: u32,
}

impl Default for ObserveConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            tracing: false,
            frame_budget_ms: 16.67,
            ring_capacity: 4096,
            sample_history: 240,
            thresholds: Thresholds::default(),
            logical_cores: 0,
        }
    }
}

/// Issue severity, ordered from least to most severe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Diagnostic detail.
    Debug,
    /// Normal operation.
    Info,
    /// Degraded but working.
    Warn,
    /// Failure of one operation.
    Error,
    /// Severe, needs immediate attention.
    Critical,
}

impl Severity {
    pub(super) const ALL: [Severity; 5] = [
        Severity::Debug,
        Severity::Info,
        Severity::Warn,
        Severity::Error,
        Severity::Critical,
    ];

    /// Lowercase name.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Debug => "debug",
            Severity::Info => "info",
            Severity::Warn => "warn",
            Severity::Error => "error",
            Severity::Critical => "critical",
        }
    }

    pub(super) fn index(self) -> usize {
        self as usize
    }
}

/// Area an issue belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Area {
    /// Frame pacing and rendering.
    Frame,
    /// User input latency.
    Input,
    /// GPU time or memory.
    Gpu,
    /// Processor load.
    Cpu,
    /// Memory use.
    Memory,
    /// Conductor pipeline as a whole.
    Conductor,
    /// A conductor queue.
    Queue,
    /// Timer lateness.
    Timer,
    /// Reported failure, such as a worker panic.
    Failure,
    /// Logged message.
    Log,
    /// Anything else.
    Other,
}

impl Area {
    /// Lowercase name.
    pub fn as_str(self) -> &'static str {
        match self {
            Area::Frame => "frame",
            Area::Input => "input",
            Area::Gpu => "gpu",
            Area::Cpu => "cpu",
            Area::Memory => "memory",
            Area::Conductor => "conductor",
            Area::Queue => "queue",
            Area::Timer => "timer",
            Area::Failure => "failure",
            Area::Log => "log",
            Area::Other => "other",
        }
    }
}

/// Overall health, ordered `Ok < Warn < Bad`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Health {
    /// No problem detected.
    Ok,
    /// Degraded.
    Warn,
    /// Failing.
    Bad,
}

impl Health {
    /// Lowercase name.
    pub fn as_str(self) -> &'static str {
        match self {
            Health::Ok => "ok",
            Health::Warn => "warn",
            Health::Bad => "bad",
        }
    }
}

/// A detected problem or reported failure.
#[derive(Clone, Debug)]
pub struct Issue {
    /// Time of detection, in ms on the caller's clock.
    pub at_ms: f64,
    /// How serious the issue is.
    pub severity: Severity,
    /// Subsystem concerned.
    pub area: Area,
    /// Stable machine-readable identifier, such as `jank`.
    pub code: &'static str,
    /// Human-readable description.
    pub message: String,
}

/// A log ring entry.
#[derive(Clone, Debug)]
pub struct LogEntry {
    /// Time of the entry, in ms.
    pub at_ms: f64,
    /// Log level.
    pub severity: Severity,
    /// Module or component that logged the entry.
    pub target: &'static str,
    /// Log text.
    pub message: String,
}

/// One rendered frame.
#[derive(Clone, Debug, Default)]
pub struct FrameRecord {
    /// Frame start time, in ms.
    pub start_ms: f64,
    /// Frame end time, in ms.
    pub end_ms: f64,
    /// CPU time spent on layout.
    pub cpu_layout_ms: f64,
    /// CPU time spent on painting.
    pub cpu_paint_ms: f64,
    /// CPU time spent on the tick.
    pub cpu_tick_ms: f64,
    /// Time the frame was submitted to the GPU, if known.
    pub submit_ms: Option<f64>,
    /// Time the frame was presented, if known.
    pub present_ms: Option<f64>,
    /// Why the frame was produced (`"input"`, `"animation"`, ...).
    pub cause: &'static str,
}

/// One user action (click, key, scroll) followed to the screen.
#[derive(Clone, Debug, Default)]
pub struct ActionRecord {
    /// Action kind, such as `click`.
    pub kind: &'static str,
    /// Time the input event was received.
    pub received_ms: f64,
    /// Time the action handler finished.
    pub handled_ms: f64,
    /// Time the resulting frame was submitted, if any.
    pub frame_submitted_ms: Option<f64>,
    /// Time the resulting frame was presented, if any.
    pub presented_ms: Option<f64>,
    /// Time the system generated the event, on the same clock, where the
    /// system says it.
    pub system_ms: Option<f64>,
    /// Start of the frame that shows it, if any.
    pub frame_start_ms: Option<f64>,
    /// CPU time that frame spent on layout.
    pub cpu_layout_ms: f64,
    /// CPU time that frame spent on painting.
    pub cpu_paint_ms: f64,
    /// Where `presented_ms` comes from.
    pub present_source: PresentSource,
    /// Actions that waited for this same frame, this one included. Zero
    /// reads as one.
    pub actions_in_frame: u32,
}

/// Where the presentation time of a frame comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PresentSource {
    /// Not known: the latency ends when the frame was handed to the GPU.
    #[default]
    Submit,
    /// The first refresh of the screen after the frame was handed over, from
    /// the compositor's clock. The compositor may show it one refresh later.
    RefreshEstimate,
    /// The time the system reports for that frame.
    Reported,
}

impl PresentSource {
    /// Name used in reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Submit => "submit",
            Self::RefreshEstimate => "refresh_estimate",
            Self::Reported => "reported",
        }
    }
}

/// A stretch of the way from a user's action to the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputStage {
    /// In the system's queue, before the app received it.
    Queue,
    /// In the app's handlers.
    Handle,
    /// Handled, waiting for the frame to start.
    Wait,
    /// Layout of the frame.
    Layout,
    /// Painting of the frame.
    Paint,
    /// The rest of the frame on the CPU, up to handing it to the GPU.
    Submit,
    /// From the GPU to the screen.
    Present,
}

impl InputStage {
    /// Every stage, in order.
    pub const ALL: [Self; 7] = [
        Self::Queue,
        Self::Handle,
        Self::Wait,
        Self::Layout,
        Self::Paint,
        Self::Submit,
        Self::Present,
    ];

    /// Name used in reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queue => "queue",
            Self::Handle => "handle",
            Self::Wait => "wait",
            Self::Layout => "layout",
            Self::Paint => "paint",
            Self::Submit => "submit",
            Self::Present => "present",
        }
    }
}

/// One user action followed to the screen, by stage.
#[derive(Clone, Debug, PartialEq)]
pub struct InputLatency {
    /// Action kind, such as `click`.
    pub kind: &'static str,
    /// Time the app received it.
    pub received_ms: f64,
    /// Time of each stage in [`InputStage::ALL`] order; `None` where it was
    /// not measured.
    pub stages_ms: [Option<f64>; 7],
    /// From the app receiving it to the screen (or to the GPU, see
    /// `present_source`).
    pub latency_ms: f64,
    /// Where the end of the latency comes from.
    pub present_source: PresentSource,
    /// Actions that waited for the same frame, this one included.
    pub actions_in_frame: u32,
    /// The system generated it while the app was building a frame.
    pub mid_frame: bool,
}

impl InputLatency {
    /// The longest measured stage and its time.
    pub fn slowest(&self) -> Option<(InputStage, f64)> {
        InputStage::ALL
            .into_iter()
            .zip(self.stages_ms)
            .filter_map(|(stage, ms)| Some((stage, ms?)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }
}

/// A periodic sample of one conductor queue.
#[derive(Clone, Debug, Default)]
pub struct QueueSample {
    /// `"main"`, `"io"`, `"compute"`, `"mailbox:<x>"`, ...
    pub name: &'static str,
    /// Sample time, in ms.
    pub now_ms: f64,
    /// Pending jobs at sample time.
    pub depth: usize,
    /// Queue capacity, or `None` when unbounded.
    pub capacity: Option<usize>,
    /// Jobs enqueued since start.
    pub enqueued_total: u64,
    /// Jobs completed since start.
    pub completed_total: u64,
    /// Jobs dropped since start.
    pub dropped_total: u64,
    /// Jobs that panicked since start.
    pub panicked_total: u64,
    /// Workers currently running a job.
    pub active_workers: u32,
    /// Maximum workers the queue may use.
    pub max_workers: u32,
    /// 95th percentile time a job waited in the queue, in ms.
    pub wait_p95_ms: Option<f64>,
}

/// Split of the tracked GPU memory by what holds it (logical payload, not
/// physical VRAM); see [`Observer::sample_gpu_memory_parts`](super::Observer::sample_gpu_memory_parts).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuMemoryParts {
    /// Images the app gave the UI to draw.
    pub app_textures: u64,
    /// Off-screen targets: the scene, blur regions, opacity layers,
    /// canvas-effect layers and the persistent frame of partial repaint.
    pub offscreen_targets: u64,
    /// Glyph atlas pages.
    pub glyph_atlas: u64,
    /// Vertex, uniform, upload and profiling buffers.
    pub buffers: u64,
}

/// Percentile summary of a bounded sample window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Percentiles {
    /// Number of samples in the window.
    pub count: u64,
    /// Median.
    pub p50: Option<f64>,
    /// 95th percentile.
    pub p95: Option<f64>,
    /// 99th percentile.
    pub p99: Option<f64>,
    /// Largest sample.
    pub max: Option<f64>,
}

/// Health of one queue.
#[derive(Clone, Debug)]
pub struct QueueHealth {
    /// Queue name.
    pub name: &'static str,
    /// Current depth.
    pub depth: usize,
    /// Largest depth seen.
    pub max_depth: usize,
    /// Queue capacity, if bounded.
    pub capacity: Option<usize>,
    /// Completed jobs per second over the sample window.
    pub throughput_per_s: Option<f64>,
    /// Total dropped jobs.
    pub dropped: u64,
    /// Total panicked jobs.
    pub panicked: u64,
    /// 95th percentile queue wait, in ms.
    pub wait_p95_ms: Option<f64>,
    /// Job duration percentiles.
    pub job_ms: Percentiles,
    /// True when work is pending and nothing has completed for `queue_stall_ms`.
    pub stalled: bool,
    /// Overall status of the queue.
    pub status: Health,
}

/// Summary of conductor drain passes.
#[derive(Clone, Debug, Default)]
pub struct DrainHealth {
    /// Number of drain passes.
    pub count: u64,
    /// Total jobs run across all drains.
    pub ran_total: u64,
    /// Longest drain pass, in ms.
    pub max_duration_ms: f64,
    /// Largest number of jobs left after a drain.
    pub longest_remaining: u32,
}

/// Point-in-time view of everything the observer knows.
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// CPU of the whole machine (0..100), `None` until two samples exist.
    pub cpu_percent_process: Option<f64>,
    /// CPU in percent of ONE core (can exceed 100).
    pub cpu_percent_of_one_core: Option<f64>,
    /// Logical cores detected or configured.
    pub logical_cores: u32,
    /// `cpu_percent_of_one_core / 100`.
    pub cores_in_use_estimate: Option<f64>,
    /// Workers currently busy across all queues.
    pub busy_workers: u32,
    /// Maximum workers across all queues.
    pub max_workers: u32,
    /// Resident set size of the process, in bytes.
    pub rss_bytes: Option<u64>,
    /// OS thread count of the process.
    pub threads: Option<u32>,
    /// Estimated time-on-GPU share; see [`Observer::sample_gpu`](super::Observer::sample_gpu).
    pub gpu_busy_percent: Option<f64>,
    /// Median GPU frame time, in ms.
    pub gpu_frame_ms_p50: Option<f64>,
    /// GPU memory in use, in bytes.
    pub gpu_memory_bytes: Option<u64>,
    /// GPU memory budget, in bytes.
    pub gpu_budget_bytes: Option<u64>,
    /// What `gpu_memory_bytes` is made of, when the host reports it.
    pub gpu_memory_parts: Option<GpuMemoryParts>,
    /// Frames per second over the frame window.
    pub fps: Option<f64>,
    /// Frame duration percentiles.
    pub frame_ms: Percentiles,
    /// Recent frame durations, in ms, oldest first.
    pub frame_history: Vec<f64>,
    /// CPU time of each frame spent laying out (0 when the layout was reused).
    pub layout_ms: Percentiles,
    /// CPU time of each frame spent painting (building the scene).
    pub paint_ms: Percentiles,
    /// CPU time of the animation tick before each frame.
    pub tick_ms: Percentiles,
    /// Frames flagged as jank.
    pub jank_frames: u64,
    /// Total frames recorded.
    pub frames: u64,
    /// Action latency percentiles, in ms.
    pub action_latency_ms: Percentiles,
    /// Total actions recorded.
    pub actions: u64,
    /// Gaps between consecutive actions, in ms.
    pub time_between_actions_ms: Percentiles,
    /// Health of each conductor queue.
    pub queues: Vec<QueueHealth>,
    /// Drain pass summary.
    pub drains: DrainHealth,
    /// Timer lateness percentiles, in ms.
    pub timers_late_ms: Percentiles,
    /// Most recent issues.
    pub issues: Vec<Issue>,
    /// Issue count per severity.
    pub issue_counts: Vec<(Severity, u64)>,
    /// Most recent log entries.
    pub logs: Vec<LogEntry>,
    /// Overall health.
    pub health: Health,
}
