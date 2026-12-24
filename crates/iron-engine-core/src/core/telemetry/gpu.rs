//! GPU and wgpu-level aggregates of the run (rules version 4):
//! GPU time per frame (timestamp queries read back asynchronously and
//! attributed to their frame by tag), the renderer's work counters
//! ([`CompositionStats`]), GPU memory and the OS budget sampled on frames,
//! pipeline creation, surface configuration and device events.
//!
//! Everything here is fed by the host on paths that already run (a frame, a
//! GPU initialization, a device callback): nothing is sampled at rest, and
//! every list is bounded.
use super::{FrameCause, Samples};
use crate::scene::CompositionStats;
use crate::time::Duration;
use std::collections::VecDeque;

/// Frames waiting for their GPU time. A result older than this many frames
/// (a stalled readback) is counted as missing.
pub(crate) const PENDING_GPU_CAPACITY: usize = 64;
/// GPU-slow frames kept one by one.
pub(crate) const SLOW_GPU_CAPACITY: usize = 1_000;
/// Points of the memory series; when full, every other point is dropped and
/// the sampling stride doubles (the series always covers the whole run).
pub(crate) const MEMORY_POINTS: usize = 256;
/// Pipeline records, reconfigures, device events, budget transitions and
/// GPU generations kept one by one.
pub(crate) const GPU_LIST_CAPACITY: usize = 64;
/// A frame whose GPU time passes this is listed in `gpu.slow_frames`.
pub const SLOW_GPU_MS: f64 = 1000.0 / 60.0;
const PAGE_SAMPLE_CAPACITY: usize = 5_000;
const GLOBAL_SAMPLE_CAPACITY: usize = 50_000;

/// Which executor drew the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderPath {
    /// The direct passes (base primitives, base text, overlays).
    Flat,
    /// The ordered executor (materials, transforms, scoped paint, damage cache).
    Ordered,
}

impl RenderPath {
    /// Stable name of the render path, used in the JSON export.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Ordered => "ordered",
        }
    }
    fn index(self) -> usize {
        match self {
            Self::Flat => 0,
            Self::Ordered => 1,
        }
    }
}

/// GPU memory as the host sees it on a frame: the logical payload tracker
/// and, where the platform has one, the OS video-memory budget.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TelemetryGpuMemory {
    /// The logical tracker is on (`GpuMemoryTracker::new`).
    pub tracking: bool,
    /// Bytes held by live GPU buffers and textures.
    pub live_bytes: u64,
    /// Bytes retained by the renderer.
    pub retained_bytes: u64,
    /// Bytes still waiting to be released.
    pub pending_bytes: u64,
    /// Live bytes of external (image) textures, part of `live_bytes`.
    pub texture_bytes: u64,
    /// Live bytes by what holds them (`GPU_MEMORY_KIND_NAMES` order): images,
    /// glyph atlas, buffers, the kept frame.
    pub by_kind: [u64; crate::scene::GPU_MEMORY_KINDS],
    /// OS budget status: `disabled`, `pending`, `available`, `unavailable`,
    /// `stale` or `invalid`.
    pub os_status: &'static str,
    /// Current-process local video memory usage and budget (OS numbers).
    pub os_usage_bytes: Option<u64>,
    /// Video memory budget reported by the OS, if known.
    pub os_budget_bytes: Option<u64>,
    /// The admission governor considers the OS budget under pressure.
    pub under_pressure: bool,
}

impl TelemetryGpuMemory {
    /// `within`, `pressure` (governor pressure or above 80 % of the budget),
    /// `over` (usage above the budget) or the OS status when there are no
    /// numbers (`disabled`, `pending`, `unavailable`, `stale`, `invalid`).
    pub fn budget_state(&self) -> &'static str {
        match (self.os_usage_bytes, self.os_budget_bytes) {
            (Some(usage), Some(budget)) if budget > 0 && self.os_status == "available" => {
                if usage > budget {
                    "over"
                } else if self.under_pressure
                    || u128::from(usage) * 100 > u128::from(budget) * BUDGET_WARN_PERCENT
                {
                    "pressure"
                } else {
                    "within"
                }
            }
            _ if self.os_status.is_empty() => "unknown",
            _ => self.os_status,
        }
    }
}

/// Share of the OS budget above which the state is `pressure` and the
/// planning rule warns (see ESQUEMA.md).
pub(crate) const BUDGET_WARN_PERCENT: u128 = 80;

/// The surface configuration in use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TelemetrySurface {
    /// Pixel format of the surface.
    pub format: String,
    /// Present mode in use.
    pub present_mode: String,
    /// Alpha mode of the surface.
    pub alpha_mode: String,
    /// Maximum frame latency requested from the surface.
    pub desired_maximum_frame_latency: u32,
    /// Frames the admission governor lets in flight.
    pub max_frames_in_flight: u32,
    /// Present modes the surface offers (short debug names).
    pub present_modes_available: Vec<String>,
}

/// Counters of the GPU timestamp profilers (summed over the host's profilers).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TelemetryGpuProfiler {
    /// Scopes encoded with timestamps.
    pub encoded: u64,
    /// Frames not measured because every query slot was still in flight.
    pub capacity_dropped: u64,
    /// Readbacks of GPU timestamps that failed.
    pub readback_errors: u64,
    /// Timestamps discarded as invalid.
    pub invalid_timestamps: u64,
    /// Results discarded by the profiler's own bounded history.
    pub history_dropped: u64,
}

/// A device-level event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuDeviceEventKind {
    /// The device was lost.
    Lost,
    /// The device ran out of memory.
    OutOfMemory,
    /// A validation error reported by wgpu.
    Validation,
    /// An internal error reported by wgpu.
    Internal,
}

impl GpuDeviceEventKind {
    /// All event kinds, in declaration order.
    pub const ALL: [Self; 4] = [
        Self::Lost,
        Self::OutOfMemory,
        Self::Validation,
        Self::Internal,
    ];
    /// Stable name, used in the JSON export.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lost => "lost",
            Self::OutOfMemory => "out_of_memory",
            Self::Validation => "validation",
            Self::Internal => "internal",
        }
    }
    fn index(self) -> usize {
        self as usize
    }
}

/// Names of the per-frame work counters, in [`Work`] order.
pub(crate) const WORK_FIELDS: [&str; 37] = [
    "draw_passes",
    "primitive_batches",
    "text_batches",
    "primitive_instances",
    "glyph_instances",
    "upload_bytes",
    "primitive_upload_bytes",
    "glyph_upload_bytes",
    "uniform_upload_bytes",
    "material_uniform_upload_bytes",
    "atlas_upload_bytes",
    "material_texture_copy_bytes",
    "instance_upload_buffers",
    "atlas_uploads",
    "atlas_resets",
    "atlas_dropped_glyphs",
    "material_applications",
    "material_bind_groups",
    "opacity_snapshots",
    "opacity_texture_allocations",
    "blur_pool_hits",
    "blur_pool_misses",
    "blur_pool_evictions",
    "blur_texture_allocations",
    "commands_drawn",
    "commands_skipped",
    "scenes_reused",
    "partial_repaints",
    "repainted_pixels",
    "uniform_slots",
    "texture_draws",
    "texture_uploads",
    "texture_upload_bytes",
    "texture_allocations",
    "flat_damage_off_frames",
    "flat_damage_whole_frames",
    "window_copy_bytes",
];
pub(crate) const W_PASSES: usize = 0;
pub(crate) const W_PRIMITIVE_BATCHES: usize = 1;
pub(crate) const W_TEXT_BATCHES: usize = 2;
pub(crate) const W_PRIMITIVE_INSTANCES: usize = 3;
pub(crate) const W_GLYPH_INSTANCES: usize = 4;
pub(crate) const W_UPLOAD: usize = 5;
pub(crate) const W_ATLAS_UPLOADS: usize = 13;
pub(crate) const W_ATLAS_RESETS: usize = 14;
pub(crate) const W_ATLAS_DROPPED: usize = 15;
pub(crate) const W_MATERIALS: usize = 16;
pub(crate) const W_BLUR_HITS: usize = 20;
pub(crate) const W_BLUR_MISSES: usize = 21;
pub(crate) const W_SCENES_REUSED: usize = 26;
pub(crate) const W_PARTIAL: usize = 27;

/// Work counters of one frame (or their sums).
pub(crate) type Work = [u64; WORK_FIELDS.len()];

fn work_of(stats: &CompositionStats, atlas_resets: u64, atlas_dropped: u64) -> Work {
    let n = |v: usize| v as u64;
    let upload = stats.primitive_upload_bytes
        + stats.glyph_upload_bytes
        + stats.uniform_upload_bytes
        + stats.material_uniform_upload_bytes
        + stats.atlas_upload_bytes
        + stats.texture_upload_bytes
        + stats.vector_upload_bytes;
    [
        n(stats.draw_passes),
        n(stats.primitive_batches),
        n(stats.text_batches),
        n(stats.primitive_instances),
        n(stats.glyph_instances),
        upload,
        stats.primitive_upload_bytes,
        stats.glyph_upload_bytes,
        stats.uniform_upload_bytes,
        stats.material_uniform_upload_bytes,
        stats.atlas_upload_bytes,
        stats.material_texture_copy_bytes,
        stats.instance_upload_buffers,
        stats.atlas_uploads,
        atlas_resets,
        atlas_dropped,
        n(stats.material_applications),
        stats.material_bind_groups,
        n(stats.opacity_snapshots),
        stats.opacity_texture_allocations,
        stats.blur_pool_hits,
        stats.blur_pool_misses,
        stats.blur_pool_evictions,
        stats.blur_texture_allocations,
        n(stats.commands_drawn),
        n(stats.commands_skipped),
        u64::from(stats.scene_reused),
        u64::from(stats.partial_repaint),
        stats.repainted_pixels,
        n(stats.uniform_slots),
        n(stats.texture_draws),
        stats.texture_uploads,
        stats.texture_upload_bytes,
        stats.texture_allocations,
        u64::from(matches!(
            stats.flat_damage,
            crate::scene::FlatDamageState::Off | crate::scene::FlatDamageState::NoCopySurface
        )),
        u64::from(matches!(
            stats.flat_damage,
            crate::scene::FlatDamageState::Whole(_)
        )),
        stats.window_copy_bytes,
    ]
}

fn add(total: &mut Work, frame: &Work) {
    for (t, f) in total.iter_mut().zip(frame) {
        *t = t.saturating_add(*f);
    }
}

/// The open frame's renderer report.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameRender {
    pub(crate) path: RenderPath,
    /// Raw stats; atlas resets/drops are cumulative there and become deltas
    /// when the frame ends.
    pub(crate) stats: CompositionStats,
    /// Correlation tag of the frame's timestamp scope, when it was measured.
    pub(crate) tag: Option<u64>,
}

/// Summary of a frame kept until its GPU time arrives.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingGpu {
    pub(crate) tag: u64,
    pub(crate) frame: u64,
    pub(crate) at: Duration,
    pub(crate) page: Option<usize>,
    pub(crate) cause: FrameCause,
    pub(crate) path: RenderPath,
    pub(crate) passes: u64,
    pub(crate) batches: u64,
    pub(crate) instances: u64,
    pub(crate) upload_bytes: u64,
}

/// A frame whose GPU time passed [`SLOW_GPU_MS`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct SlowGpuFrame {
    pub(crate) frame: PendingGpu,
    pub(crate) gpu_ms: f64,
}

/// One point of the memory series.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MemoryPoint {
    pub(crate) at: Duration,
    pub(crate) live: u64,
    pub(crate) retained: u64,
    pub(crate) pending: u64,
    pub(crate) os_usage: Option<u64>,
}

/// Pipeline creation of a session and its cache between runs
/// ([`TelemetryRecorder::pipeline_summary`](super::TelemetryRecorder::pipeline_summary)).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct PipelineSummary {
    /// Pipelines created.
    pub created: u64,
    /// Time creating them (shader module plus pipeline), in milliseconds.
    pub created_ms: f64,
    /// The stored cache at start, `missing`, `refused` or `valid`, and
    /// its data bytes; `None` when the device has no pipeline cache.
    pub cache_stored: Option<(&'static str, u64)>,
    /// Writes of the cache asked in this session.
    pub cache_saves: u64,
    /// Bytes of the last write.
    pub cache_saved_bytes: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct PipelineRecord {
    pub(crate) at: Duration,
    pub(crate) name: String,
    pub(crate) context: &'static str,
    pub(crate) shader_ms: f64,
    pub(crate) pipeline_ms: f64,
}

#[derive(Debug, Clone)]
pub(crate) struct DeviceEvent {
    pub(crate) at: Duration,
    pub(crate) kind: GpuDeviceEventKind,
    pub(crate) generation: u64,
    pub(crate) message: String,
}

/// Per-page GPU aggregates.
#[derive(Debug, Clone)]
pub(crate) struct PageRender {
    pub(crate) frames: u64,
    pub(crate) work: Work,
    pub(crate) gpu_ms: Samples,
    pub(crate) upload: Samples,
    /// Upload bytes of input and rest frames: frames that should be cheap.
    pub(crate) upload_light: Samples,
}

impl PageRender {
    pub(crate) fn new() -> Self {
        Self {
            frames: 0,
            work: [0; WORK_FIELDS.len()],
            gpu_ms: Samples::new(PAGE_SAMPLE_CAPACITY),
            upload: Samples::new(PAGE_SAMPLE_CAPACITY),
            upload_light: Samples::new(PAGE_SAMPLE_CAPACITY),
        }
    }
}

/// Session-wide GPU aggregates.
#[derive(Debug, Clone)]
pub(crate) struct RenderStore {
    /// `(supported, source, reason)` once the host knows.
    pub(crate) timing: Option<(bool, String, Option<String>)>,
    pub(crate) frames: u64,
    pub(crate) frames_by_path: [u64; 2],
    pub(crate) frames_measured: u64,
    pub(crate) frames_with_gpu: u64,
    pub(crate) gpu_missing: u64,
    pub(crate) gpu_unattributed: u64,
    pub(crate) gpu_by_path: [Samples; 2],
    pub(crate) profiler: TelemetryGpuProfiler,
    pub(crate) totals: Work,
    pub(crate) upload: Samples,
    pub(crate) max_blur_pool_bytes: u64,
    /// Last cumulative atlas `(resets, dropped)` per path (separate atlases).
    last_atlas: [Option<(u64, u64)>; 2],
    pub(crate) pending: VecDeque<PendingGpu>,
    pub(crate) slow: VecDeque<SlowGpuFrame>,
    pub(crate) slow_dropped: u64,
    // Memory.
    pub(crate) memory_tracking: bool,
    pub(crate) memory_samples: u64,
    pub(crate) memory_stride: u64,
    pub(crate) series: Vec<MemoryPoint>,
    pub(crate) last_memory: Option<TelemetryGpuMemory>,
    pub(crate) peak_live: u64,
    pub(crate) peak_retained: u64,
    /// Peak live bytes of external (image) textures.
    pub(crate) peak_texture: u64,
    /// Peak live bytes of each holder.
    pub(crate) peak_by_kind: [u64; crate::scene::GPU_MEMORY_KINDS],
    pub(crate) peak_os_usage: Option<u64>,
    /// Highest usage / budget share observed, with the budget at that time.
    pub(crate) peak_os_share: Option<(f64, u64)>,
    pub(crate) over_budget_frames: u64,
    pub(crate) memory_note: Option<String>,
    pub(crate) budget_state: Option<&'static str>,
    pub(crate) transitions: VecDeque<(Duration, &'static str, &'static str)>,
    pub(crate) transitions_dropped: u64,
    // Pipelines.
    pub(crate) pipelines: Vec<PipelineRecord>,
    pub(crate) pipelines_total: u64,
    pub(crate) pipelines_total_ms: f64,
    pub(crate) pipelines_max: Option<(String, f64)>,
    /// What the stored pipeline cache was at start (`missing`, `refused`,
    /// `valid`) and its data bytes; `None` when the device has no cache.
    pub(crate) pipeline_cache_stored: Option<(&'static str, u64)>,
    /// Writes of the pipeline cache asked in this run, and the bytes of
    /// the last one.
    pub(crate) pipeline_cache_saves: u64,
    pub(crate) pipeline_cache_saved_bytes: u64,
    /// Longest time the UI thread spent reading the cache out of the driver.
    pub(crate) pipeline_cache_collect_max_ms: f64,
    // Surface.
    pub(crate) surface: Option<TelemetrySurface>,
    pub(crate) reconfigures: Vec<(&'static str, u64)>,
    pub(crate) reconfigure_recent: VecDeque<(Duration, &'static str)>,
    reconfigure_window: VecDeque<Duration>,
    pub(crate) reconfigure_max_per_second: u64,
    // Device.
    pub(crate) device_counts: [u64; 4],
    pub(crate) device_events: VecDeque<DeviceEvent>,
    pub(crate) device_events_dropped: u64,
    pub(crate) generations: VecDeque<(Duration, u64)>,
}

impl RenderStore {
    pub(crate) fn new() -> Self {
        Self {
            timing: None,
            frames: 0,
            frames_by_path: [0; 2],
            frames_measured: 0,
            frames_with_gpu: 0,
            gpu_missing: 0,
            gpu_unattributed: 0,
            gpu_by_path: [
                Samples::new(GLOBAL_SAMPLE_CAPACITY),
                Samples::new(GLOBAL_SAMPLE_CAPACITY),
            ],
            profiler: TelemetryGpuProfiler::default(),
            totals: [0; WORK_FIELDS.len()],
            upload: Samples::new(GLOBAL_SAMPLE_CAPACITY),
            max_blur_pool_bytes: 0,
            last_atlas: [None; 2],
            pending: VecDeque::new(),
            slow: VecDeque::new(),
            slow_dropped: 0,
            memory_tracking: false,
            memory_samples: 0,
            memory_stride: 1,
            series: Vec::new(),
            last_memory: None,
            peak_live: 0,
            peak_retained: 0,
            peak_texture: 0,
            peak_by_kind: [0; crate::scene::GPU_MEMORY_KINDS],
            peak_os_usage: None,
            peak_os_share: None,
            over_budget_frames: 0,
            memory_note: None,
            budget_state: None,
            transitions: VecDeque::new(),
            transitions_dropped: 0,
            pipelines: Vec::new(),
            pipelines_total: 0,
            pipelines_total_ms: 0.0,
            pipelines_max: None,
            pipeline_cache_stored: None,
            pipeline_cache_saves: 0,
            pipeline_cache_saved_bytes: 0,
            pipeline_cache_collect_max_ms: 0.0,
            surface: None,
            reconfigures: Vec::new(),
            reconfigure_recent: VecDeque::new(),
            reconfigure_window: VecDeque::new(),
            reconfigure_max_per_second: 0,
            device_counts: [0; 4],
            device_events: VecDeque::new(),
            device_events_dropped: 0,
            generations: VecDeque::new(),
        }
    }

    /// A frame that reported renderer work ended. `light` frames (input or
    /// rest) feed the per-page upload rule.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_frame(
        &mut self,
        render: FrameRender,
        frame: u64,
        at: Duration,
        page: Option<usize>,
        cause: FrameCause,
        light: bool,
        page_render: Option<&mut PageRender>,
    ) -> PendingGpu {
        let path = render.path.index();
        let resets = render.stats.glyph_atlas_resets;
        let dropped = render.stats.glyph_atlas_dropped;
        // Cumulative per atlas; the first report of a path is its baseline
        // (an atlas created for this frame starts at zero).
        let (reset_delta, drop_delta) = match self.last_atlas.get(path).copied().flatten() {
            Some((r, d)) => (resets.saturating_sub(r), dropped.saturating_sub(d)),
            None => (resets, dropped),
        };
        if let Some(last) = self.last_atlas.get_mut(path) {
            *last = Some((resets, dropped));
        }
        let work = work_of(&render.stats, reset_delta, drop_delta);
        self.frames += 1;
        if let Some(frames) = self.frames_by_path.get_mut(path) {
            *frames += 1;
        }
        add(&mut self.totals, &work);
        self.upload.push(work[W_UPLOAD] as f64);
        self.max_blur_pool_bytes = self.max_blur_pool_bytes.max(render.stats.blur_pool_bytes);
        if let Some(stats) = page_render {
            stats.frames += 1;
            add(&mut stats.work, &work);
            stats.upload.push(work[W_UPLOAD] as f64);
            if light {
                stats.upload_light.push(work[W_UPLOAD] as f64);
            }
        }
        let summary = PendingGpu {
            tag: render.tag.unwrap_or_default(),
            frame,
            at,
            page,
            cause,
            path: render.path,
            passes: work[W_PASSES],
            batches: work[W_PRIMITIVE_BATCHES] + work[W_TEXT_BATCHES],
            instances: work[W_PRIMITIVE_INSTANCES] + work[W_GLYPH_INSTANCES],
            upload_bytes: work[W_UPLOAD],
        };
        if render.tag.is_some() {
            self.frames_measured += 1;
            if self.pending.len() >= PENDING_GPU_CAPACITY {
                self.pending.pop_front();
                self.gpu_missing += 1;
            }
            self.pending.push_back(summary);
        }
        summary
    }

    /// A GPU result for `tag`: the pending frame it belongs to, if known.
    pub(crate) fn take_pending(&mut self, tag: u64) -> Option<PendingGpu> {
        let index = self.pending.iter().position(|p| p.tag == tag)?;
        self.pending.remove(index)
    }

    pub(crate) fn record_slow(&mut self, frame: PendingGpu, gpu_ms: f64) {
        if gpu_ms <= SLOW_GPU_MS {
            return;
        }
        if self.slow.len() >= SLOW_GPU_CAPACITY {
            self.slow.pop_front();
            self.slow_dropped += 1;
        }
        self.slow.push_back(SlowGpuFrame { frame, gpu_ms });
    }

    pub(crate) fn record_memory(&mut self, memory: TelemetryGpuMemory, at: Duration) {
        self.memory_tracking |= memory.tracking;
        self.peak_live = self.peak_live.max(memory.live_bytes);
        self.peak_retained = self.peak_retained.max(memory.retained_bytes);
        self.peak_texture = self.peak_texture.max(memory.texture_bytes);
        for (peak, now) in self.peak_by_kind.iter_mut().zip(memory.by_kind) {
            *peak = (*peak).max(now);
        }
        if let Some(usage) = memory
            .os_usage_bytes
            .filter(|_| memory.os_status == "available")
        {
            self.peak_os_usage = Some(self.peak_os_usage.unwrap_or(0).max(usage));
            if let Some(budget) = memory.os_budget_bytes.filter(|b| *b > 0) {
                let share = usage as f64 / budget as f64;
                if self.peak_os_share.is_none_or(|(old, _)| share > old) {
                    self.peak_os_share = Some((share, budget));
                }
                if usage > budget {
                    self.over_budget_frames += 1;
                }
            }
        }
        let state = memory.budget_state();
        if self.budget_state != Some(state) {
            let from = self.budget_state.unwrap_or("none");
            if self.transitions.len() >= GPU_LIST_CAPACITY {
                self.transitions.pop_front();
                self.transitions_dropped += 1;
            }
            self.transitions.push_back((at, from, state));
            self.budget_state = Some(state);
        }
        self.last_memory = Some(memory);
        // Bounded series: one point every `stride` frames; when full, keep
        // every other point and double the stride.
        if self.memory_samples.is_multiple_of(self.memory_stride) {
            if self.series.len() >= MEMORY_POINTS {
                let mut keep = false;
                self.series.retain(|_| {
                    keep = !keep;
                    keep
                });
                self.memory_stride = self.memory_stride.saturating_mul(2);
            }
            if self.memory_samples.is_multiple_of(self.memory_stride) {
                self.series.push(MemoryPoint {
                    at,
                    live: memory.live_bytes,
                    retained: memory.retained_bytes,
                    pending: memory.pending_bytes,
                    os_usage: memory.os_usage_bytes,
                });
            }
        }
        self.memory_samples += 1;
    }

    pub(crate) fn record_pipeline(&mut self, record: PipelineRecord) {
        let total = record.shader_ms + record.pipeline_ms;
        self.pipelines_total += 1;
        self.pipelines_total_ms += total;
        if self.pipelines_max.as_ref().is_none_or(|(_, m)| total > *m) {
            self.pipelines_max = Some((record.name.clone(), total));
        }
        if self.pipelines.len() < GPU_LIST_CAPACITY {
            self.pipelines.push(record);
        }
    }

    pub(crate) fn record_reconfigure(&mut self, reason: &'static str, at: Duration) {
        match self.reconfigures.iter_mut().find(|(r, _)| *r == reason) {
            Some(entry) => entry.1 += 1,
            None => self.reconfigures.push((reason, 1)),
        }
        if self.reconfigure_recent.len() >= GPU_LIST_CAPACITY {
            self.reconfigure_recent.pop_front();
        }
        self.reconfigure_recent.push_back((at, reason));
        let second = Duration::from_secs(1);
        while self
            .reconfigure_window
            .front()
            .is_some_and(|first| at.saturating_sub(*first) >= second)
        {
            self.reconfigure_window.pop_front();
        }
        // Bounded: a window holds at most one second of reconfigures, and
        // more than 1024 in a second is already a storm.
        if self.reconfigure_window.len() < 1_024 {
            self.reconfigure_window.push_back(at);
        }
        self.reconfigure_max_per_second = self
            .reconfigure_max_per_second
            .max(self.reconfigure_window.len() as u64);
    }

    pub(crate) fn reconfigures_total(&self) -> u64 {
        self.reconfigures.iter().map(|(_, n)| n).sum()
    }

    pub(crate) fn reconfigures_for(&self, reasons: &[&str]) -> u64 {
        self.reconfigures
            .iter()
            .filter(|(r, _)| reasons.contains(r))
            .map(|(_, n)| n)
            .sum()
    }

    pub(crate) fn record_device_event(&mut self, event: DeviceEvent) {
        if let Some(count) = self.device_counts.get_mut(event.kind.index()) {
            *count += 1;
        }
        if self.device_events.len() >= GPU_LIST_CAPACITY {
            self.device_events.pop_front();
            self.device_events_dropped += 1;
        }
        self.device_events.push_back(event);
    }

    pub(crate) fn device_count(&self, kind: GpuDeviceEventKind) -> u64 {
        self.device_counts.get(kind.index()).copied().unwrap_or(0)
    }

    pub(crate) fn record_generation(&mut self, generation: u64, at: Duration) {
        if self.generations.len() >= GPU_LIST_CAPACITY {
            self.generations.pop_front();
        }
        self.generations.push_back((at, generation));
    }

    pub(crate) fn gpu_samples_for(&mut self, path: RenderPath) -> &mut Samples {
        match path {
            RenderPath::Flat => &mut self.gpu_by_path[0],
            RenderPath::Ordered => &mut self.gpu_by_path[1],
        }
    }
}

/// Leak suspicion over the retained-bytes series: split it in four quarters
/// (at least [`GROWTH_MIN_POINTS`] points); the minimum of every quarter must
/// be strictly above the previous one (the lows keep rising: nothing is ever
/// given back) and the last quarter's minimum must exceed the first one's by
/// [`GROWTH_MIN_BYTES`] and by [`GROWTH_MIN_SHARE`]. A one-time step (an
/// executor created once and kept) raises the minimum only once and does not
/// qualify. Returns `(first quarter minimum, last quarter minimum)`.
pub(crate) fn retained_growth(series: &[MemoryPoint]) -> Option<(u64, u64)> {
    if series.len() < GROWTH_MIN_POINTS {
        return None;
    }
    let quarter = series.len() / 4;
    let mins: Vec<u64> = (0..4)
        .map(|q| {
            let end = if q == 3 {
                series.len()
            } else {
                (q + 1) * quarter
            };
            series
                .get(q * quarter..end)
                .unwrap_or_default()
                .iter()
                .map(|p| p.retained)
                .min()
                .unwrap_or(0)
        })
        .collect();
    let rising = mins.windows(2).all(|w| matches!(w, [a, b] if b > a));
    let (Some(&first), Some(&last)) = (mins.first(), mins.last()) else {
        return None;
    };
    let growth = last.saturating_sub(first);
    (rising && growth >= GROWTH_MIN_BYTES && growth as f64 >= first as f64 * GROWTH_MIN_SHARE)
        .then_some((first, last))
}

/// Points needed before the growth rule judges the series.
pub(crate) const GROWTH_MIN_POINTS: usize = 32;
/// Growth (last quarter minimum − first quarter minimum) needed: 8 MiB …
pub(crate) const GROWTH_MIN_BYTES: u64 = 8 * 1024 * 1024;
/// … and 25 % of the first quarter's minimum.
pub(crate) const GROWTH_MIN_SHARE: f64 = 0.25;
