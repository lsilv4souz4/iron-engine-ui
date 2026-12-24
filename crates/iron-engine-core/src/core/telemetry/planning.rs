//! Planning rules: turn one session into ranked improvement candidates.
//! Every rule is a plain threshold over the aggregates; suggestions are in
//! Brazilian Portuguese because the planning documents of the project are.
use super::evidence::EvidenceKind;
use super::{Area, FrameCause, Milestone, Severity, Store, SLOW_FRAME_MS};
use crate::time::{Duration, Instant};

/// Version of the rule set; bump when thresholds or ids change.
pub(crate) const RULES_VERSION: u64 = 5;

// Since version 4: GPU and wgpu-level thresholds; ESQUEMA.md
// justifies each one.
/// Reactive cost p95 per page (ms): 5% of a 60 Hz frame.
pub(crate) const REACTIVE_SHARE_MS: f64 = super::SLOW_FRAME_MS * 0.05;
/// GPU time p95 per page (ms): half a 60 Hz frame warns, a whole frame is critical.
const GPU_P95_WARN_MS: f64 = 8.0;
const GPU_P95_CRITICAL_MS: f64 = 16.0;
/// GPU samples a page needs before its p95 is judged.
const GPU_MIN_SAMPLES: u64 = 10;
/// Upload bytes p95 per page over input and rest frames.
const UPLOAD_P95_WARN_BYTES: f64 = 1024.0 * 1024.0;
const UPLOAD_P95_CRITICAL_BYTES: f64 = 4.0 * 1024.0 * 1024.0;
const UPLOAD_MIN_SAMPLES: u64 = 5;
/// Blur pool lookups needed and miss rate above which the pool is too small.
const BLUR_MIN_LOOKUPS: u64 = 20;
const BLUR_MISS_RATE_WARN: f64 = 0.5;
/// OS budget share (peak usage / budget) that warns; above 1 is critical.
const BUDGET_SHARE_WARN: f64 = 0.8;
/// Pipeline creation: one pipeline, and the sum of all of them (ms).
const PIPELINE_WARN_MS: f64 = 100.0;
const PIPELINE_TOTAL_WARN_MS: f64 = 500.0;
/// Surface reconfigures in any one second, and lost/outdated reconfigures
/// in the session, that count as a storm.
const RECONFIGURE_PER_SECOND_WARN: u64 = 30;
const RECONFIGURE_LOST_WARN: u64 = 10;
/// Frames with renderer counters needed before low GPU timing coverage is noted.
const GPU_COVERAGE_MIN_FRAMES: u64 = 30;
const GPU_COVERAGE_INFO: f64 = 0.5;

const LATENCY_WARN_MS: f64 = 50.0;
const LATENCY_CRITICAL_MS: f64 = 100.0;
const FIRST_FRAME_WARN_MS: f64 = 1_500.0;
const FIRST_FRAME_CRITICAL_MS: f64 = 3_000.0;
const SOLVES_PER_FRAME_WARN: f64 = 2.0;
const MAX_SOLVES_WARN: f64 = 4.0;
const SHORT_DWELL_MS: f64 = 2_000.0;
const HOVER_WITHOUT_CLICK_INFO: u64 = 3;
/// Timer lateness p95 limits (ms), native and web; see ESQUEMA.md for why.
const TIMER_P95_NATIVE_WARN_MS: f64 = 4.0;
const TIMER_P95_NATIVE_CRITICAL_MS: f64 = 16.0;
const TIMER_P95_WEB_WARN_MS: f64 = 8.0;
const TIMER_P95_WEB_CRITICAL_MS: f64 = 33.0;
/// A (kind, period) pair needs this many fires before its p95 is judged.
const TIMER_MIN_FIRES: u64 = 10;
/// Share of interval ticks coalesced above which the host stalls too often.
const TIMER_COALESCED_WARN: f64 = 0.01;

/// One improvement candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    /// Stable id: `<rule>` or `<rule>:<page>`.
    pub id: String,
    /// Severity of the finding.
    pub severity: Severity,
    /// Area the finding is about.
    pub area: Area,
    /// Page the finding is about; `None` for the whole session.
    pub page: Option<String>,
    /// Name of the measured metric.
    pub metric: String,
    /// Measured value of the metric.
    pub value: f64,
    /// Limit the value crossed.
    pub threshold: f64,
    /// What to look at, in pt-BR.
    pub suggestion: String,
}

/// Time spent on page `index`, including the open visit (up to `end`).
pub(crate) fn page_dwell(s: &Store, index: usize, end: Instant) -> Duration {
    let base = s.pages.get(index).map_or(Duration::ZERO, |p| p.dwell);
    match (s.current, s.page_entered) {
        (Some(current), Some(entered)) if current == index => {
            base + end.saturating_duration_since(entered)
        }
        _ => base,
    }
}

struct Rules<'a> {
    store: &'a Store,
    out: Vec<Finding>,
}

impl Rules<'_> {
    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        rule: &str,
        severity: Severity,
        area: Area,
        page: Option<&str>,
        metric: &str,
        value: f64,
        threshold: f64,
        suggestion: String,
    ) {
        self.out.push(Finding {
            id: match page {
                Some(page) => format!("{rule}:{page}"),
                None => rule.to_owned(),
            },
            severity,
            area,
            page: page.map(str::to_owned),
            metric: metric.to_owned(),
            value,
            threshold,
            suggestion,
        });
    }
    fn issue_count(&self, codes: &[&str]) -> u64 {
        self.store
            .issue_counts
            .iter()
            .filter(|(code, ..)| codes.contains(code))
            .map(|c| c.3)
            .sum()
    }
}

fn cause_advice(cause: FrameCause) -> &'static str {
    match cause {
        FrameCause::Startup => "defer off-screen page construction and font/atlas warm-up until after the first frame",
        FrameCause::Input => "input handling redoes too much layout or painting; limit invalidation to the changed widget",
        FrameCause::Resize => "resizing relays out everything; reuse text measurements and stable subtrees",
        FrameCause::Theme => "theme/scale/density changes repaint everything; acceptable if rare, otherwise reuse the atlas and measurements",
        FrameCause::Job => "the frame a posted job woke (a page that opens, a signal the job wrote) redid too much layout, painting or upload; the job itself is not in this time. Limit what the job changes and build large content in parts; frames.slow has the work of each frame, gpu.pipelines.items a pipeline created in it",
        FrameCause::Animation => "animations drop frames; animate only paint properties and avoid relayout per tick",
        FrameCause::Other => "frames with no known cause (widget wake-up); check who requests redraws",
    }
}

/// Rules over the `timers` section (rules version 2).
fn timer_rules(r: &mut Rules<'_>, s: &Store) {
    let web = s.runtime == "web";
    let (warn, critical) = if web {
        (TIMER_P95_WEB_WARN_MS, TIMER_P95_WEB_CRITICAL_MS)
    } else {
        (TIMER_P95_NATIVE_WARN_MS, TIMER_P95_NATIVE_CRITICAL_MS)
    };
    let hidden_note = if web && (s.page_hidden > Duration::ZERO || s.hidden_since.is_some()) {
        " The tab was hidden for part of the session (timers.page_hidden_ms): the browser throttles timers in hidden tabs, so repeat with the tab visible before concluding."
    } else {
        ""
    };
    for slot in s.timers.slots() {
        let name = match slot.period {
            Some(period) => format!("{}_{}ms", slot.kind.as_str(), period.as_millis()),
            None => format!("{}_outros", slot.kind.as_str()),
        };
        if slot.early > 0 {
            r.push(
                "stability.timer_early",
                Severity::Critical,
                Area::Stability,
                None,
                &format!("timer_early:{name}"),
                slot.early as f64,
                0.0,
                format!(
                    "{} firings of '{name}' started before their deadline (up to {:.3} ms): the timer queue should only pop due timers. Check the conductor clock and TimerQueue::pop_due.",
                    slot.early,
                    slot.max_early.as_secs_f64() * 1000.0
                ),
            );
        }
        if slot.fires >= TIMER_MIN_FIRES {
            if let Some(p95) = slot.lateness.percentile(95.0) {
                let p95 = p95.as_secs_f64() * 1000.0;
                if p95 > warn {
                    let is_critical = p95 > critical;
                    r.push(
                        "perf.timer_lateness_p95",
                        if is_critical { Severity::Critical } else { Severity::Warn },
                        Area::Performance,
                        None,
                        &format!("timer_lateness_p95_ms:{name}"),
                        p95,
                        if is_critical { critical } else { warn },
                        format!(
                            "The p95 lateness of '{name}' was {p95:.2} ms over {} firings ({}). Check whether the host wakes on time (wake_source {}) and whether long jobs in the same drain push the timer back.{hidden_note}",
                            slot.fires,
                            s.runtime,
                            s.timer_wake_source.unwrap_or("unknown"),
                        ),
                    );
                }
            }
        }
        let share = slot.coalesced_share();
        if share > TIMER_COALESCED_WARN {
            r.push(
                "perf.timer_coalesced",
                Severity::Warn,
                Area::Performance,
                None,
                &format!("timer_coalesced_share:{name}"),
                share,
                TIMER_COALESCED_WARN,
                format!(
                    "{} ticks of '{name}' were coalesced ({:.1} % of ticks): the host stayed busy for more than one period several times. Look for long frames or jobs at that time.{hidden_note}",
                    slot.coalesced,
                    share * 100.0
                ),
            );
        }
    }
}

fn mib(bytes: f64) -> f64 {
    bytes / (1024.0 * 1024.0)
}

/// Rules over the `gpu` section and `pages[].gpu` (rules version 4).
fn gpu_rules(r: &mut Rules<'_>, s: &Store) {
    use super::gpu::{self, GpuDeviceEventKind};
    let g = &s.render;
    for page in &s.pages {
        let id = page.id.as_str();
        let render = &page.render;
        if render.gpu_ms.count >= GPU_MIN_SAMPLES {
            if let Some(p95) = render.gpu_ms.percentiles(&[95]).first().copied().flatten() {
                if p95 > GPU_P95_WARN_MS {
                    let critical = p95 > GPU_P95_CRITICAL_MS;
                    r.push(
                        "perf.gpu_time_p95",
                        if critical { Severity::Critical } else { Severity::Warn },
                        Area::Performance,
                        Some(id),
                        "gpu_ms_p95",
                        p95,
                        if critical { GPU_P95_CRITICAL_MS } else { GPU_P95_WARN_MS },
                        format!(
                            "On page '{id}' the p95 GPU time was {p95:.2} ms over {} measured frames. See gpu.slow_frames (passes, instances, bytes uploaded) and reduce blur/materials, overdraw or the number of passes.",
                            render.gpu_ms.count
                        ),
                    );
                }
            }
        }
        if render.upload_light.count >= UPLOAD_MIN_SAMPLES {
            if let Some(p95) = render
                .upload_light
                .percentiles(&[95])
                .first()
                .copied()
                .flatten()
            {
                if p95 > UPLOAD_P95_WARN_BYTES {
                    let critical = p95 > UPLOAD_P95_CRITICAL_BYTES;
                    r.push(
                        "perf.upload_bytes_p95",
                        if critical { Severity::Critical } else { Severity::Warn },
                        Area::Performance,
                        Some(id),
                        "upload_bytes_p95_light_frames",
                        p95,
                        if critical { UPLOAD_P95_CRITICAL_BYTES } else { UPLOAD_P95_WARN_BYTES },
                        format!(
                            "On page '{id}' input/hover and rest frames, its opening left out, uploaded {:.2} MiB per frame at p95 ({} frames). These frames should change little: reuse instance buffers, avoid re-uploading the atlas and limit the scene to what changed (damage).",
                            mib(p95),
                            render.upload_light.count
                        ),
                    );
                }
            }
        }
    }
    let resets = g.totals[gpu::W_ATLAS_RESETS];
    if resets > 0 {
        r.push(
            "perf.glyph_atlas_resets",
            Severity::Warn,
            Area::Performance,
            None,
            "glyph_atlas_resets",
            resets as f64,
            0.0,
            format!("The glyph atlas was reset {resets} times: all text was rasterized and uploaded again. Enlarge the atlas or reduce distinct sizes/fonts per scene."),
        );
    }
    let dropped = g.totals[gpu::W_ATLAS_DROPPED];
    if dropped > 0 {
        r.push(
            "perf.glyph_atlas_dropped",
            Severity::Critical,
            Area::Performance,
            None,
            "glyph_atlas_dropped_glyphs",
            dropped as f64,
            0.0,
            format!("{dropped} glyphs were not drawn for lack of atlas space: text is missing on screen. Enlarge the atlas or split the scene."),
        );
    }
    let hits = g.totals[gpu::W_BLUR_HITS];
    let misses = g.totals[gpu::W_BLUR_MISSES];
    let lookups = hits + misses;
    if lookups >= BLUR_MIN_LOOKUPS {
        let rate = misses as f64 / lookups as f64;
        if rate > BLUR_MISS_RATE_WARN {
            r.push(
                "perf.blur_pool_miss_rate",
                Severity::Warn,
                Area::Performance,
                None,
                "blur_pool_miss_rate",
                rate,
                BLUR_MISS_RATE_WARN,
                format!(
                    "{misses} of {lookups} blur texture pool lookups missed ({:.0} %): each miss allocates an intermediate texture. Increase set_blur_pool_capacity or reduce distinct material sizes.",
                    rate * 100.0
                ),
            );
        }
    }
    if let Some((first, last)) = gpu::retained_growth(&g.series) {
        r.push(
            "stability.gpu_memory_growth",
            Severity::Warn,
            Area::Stability,
            None,
            "gpu_retained_growth_bytes",
            (last - first) as f64,
            gpu::GROWTH_MIN_BYTES as f64,
            format!(
                "Retained GPU memory rose without coming back over the session: the minimum of each quarter of the series only increased, from {:.1} MiB to {:.1} MiB. Suspected leak: see gpu.memory.series and who creates buffers/textures without releasing them (instances that only grow, unbounded pools).",
                mib(first as f64),
                mib(last as f64)
            ),
        );
    }
    if let Some((share, budget)) = g.peak_os_share {
        if g.over_budget_frames > 0 || share > 1.0 {
            r.push(
                "stability.gpu_memory_budget",
                Severity::Critical,
                Area::Stability,
                None,
                "gpu_os_budget_peak_share",
                share,
                1.0,
                format!(
                    "Video memory usage exceeded the system budget ({:.0} % of {:.0} MiB; {} frames above): the system may demote or page out resources. Release intermediates (release_material_scratch) and reduce textures.",
                    share * 100.0,
                    mib(budget as f64),
                    g.over_budget_frames
                ),
            );
        } else if share > BUDGET_SHARE_WARN {
            r.push(
                "stability.gpu_memory_budget",
                Severity::Warn,
                Area::Stability,
                None,
                "gpu_os_budget_peak_share",
                share,
                BUDGET_SHARE_WARN,
                format!(
                    "Peak video memory usage reached {:.0} % of the system budget ({:.0} MiB). Near the limit the admitter already serializes frames; reduce material intermediates.",
                    share * 100.0,
                    mib(budget as f64)
                ),
            );
        }
    }
    for p in &g.pipelines {
        let total = p.shader_ms + p.pipeline_ms;
        if total > PIPELINE_WARN_MS {
            r.push(
                "perf.pipeline_creation_slow",
                Severity::Warn,
                Area::Performance,
                None,
                &format!("pipeline_ms:{}", p.name),
                total,
                PIPELINE_WARN_MS,
                format!(
                    "Creating pipeline '{}' ({}) took {total:.0} ms (shader {:.0} ms). A slow pipeline stalls the frame it is created in: create it before first use or use a pipeline cache.",
                    p.name, p.context, p.shader_ms
                ),
            );
        }
    }
    if g.pipelines_total_ms > PIPELINE_TOTAL_WARN_MS {
        r.push(
            "perf.pipeline_creation_total",
            Severity::Warn,
            Area::Performance,
            None,
            "pipelines_total_ms",
            g.pipelines_total_ms,
            PIPELINE_TOTAL_WARN_MS,
            format!(
                "The {} pipelines created in the session added up to {:.0} ms. See gpu.pipelines.items: the 'ordered' and 'first_use' ones are created on the first frame that needs them.",
                g.pipelines_total, g.pipelines_total_ms
            ),
        );
    }
    let lost = g.reconfigures_for(&["lost", "outdated"]);
    if g.reconfigure_max_per_second > RECONFIGURE_PER_SECOND_WARN || lost >= RECONFIGURE_LOST_WARN {
        let by_second = g.reconfigure_max_per_second > RECONFIGURE_PER_SECOND_WARN;
        r.push(
            "stability.surface_reconfigure_storm",
            Severity::Warn,
            Area::Stability,
            None,
            if by_second {
                "surface_reconfigures_per_second"
            } else {
                "surface_reconfigures_lost_outdated"
            },
            if by_second {
                g.reconfigure_max_per_second as f64
            } else {
                lost as f64
            },
            if by_second {
                RECONFIGURE_PER_SECOND_WARN as f64
            } else {
                RECONFIGURE_LOST_WARN as f64
            },
            format!(
                "The surface was reconfigured {} times ({} from loss/outdated, up to {} in one second). Reconfiguring recreates the swapchain: batch resizes and check why the surface is lost.",
                g.reconfigures_total(),
                lost,
                g.reconfigure_max_per_second
            ),
        );
    }
    let lost_devices = g.device_count(GpuDeviceEventKind::Lost);
    if lost_devices > 0 {
        r.push(
            "stability.gpu_device_lost",
            Severity::Critical,
            Area::Stability,
            None,
            "gpu_device_lost",
            lost_devices as f64,
            0.0,
            format!("The GPU device was lost {lost_devices} times (driver reset, TDR or GPU removed); see gpu.device.recent and gpu.device.generations."),
        );
    }
    let errors = g.device_count(GpuDeviceEventKind::Validation)
        + g.device_count(GpuDeviceEventKind::OutOfMemory)
        + g.device_count(GpuDeviceEventKind::Internal);
    if errors > 0 {
        r.push(
            "stability.gpu_errors",
            Severity::Critical,
            Area::Stability,
            None,
            "gpu_uncaptured_errors",
            errors as f64,
            0.0,
            format!("{errors} uncaptured wgpu errors (validation, out of memory or internal): an invalid frame discards the GPU generation. See gpu.device.recent for the message."),
        );
    }
    match &g.timing {
        Some((false, _, reason)) => r.push(
            "perf.gpu_timing_unavailable",
            Severity::Info,
            Area::Performance,
            None,
            "gpu_timing_supported",
            0.0,
            1.0,
            format!(
                "GPU timing unavailable in this run ({}): the per-page GPU rules judge nothing.",
                reason.as_deref().unwrap_or("no timestamp queries")
            ),
        ),
        Some((true, ..)) if g.frames >= GPU_COVERAGE_MIN_FRAMES => {
            let coverage = g.frames_with_gpu as f64 / g.frames as f64;
            if coverage < GPU_COVERAGE_INFO {
                r.push(
                    "perf.gpu_timing_unavailable",
                    Severity::Info,
                    Area::Performance,
                    None,
                    "gpu_timing_coverage",
                    coverage,
                    GPU_COVERAGE_INFO,
                    format!(
                        "Only {} of {} frames received GPU timing ({:.0} %): the query ring filled up (gpu.timing.profiler.capacity_dropped) or the readbacks did not arrive before the end.",
                        g.frames_with_gpu,
                        g.frames,
                        coverage * 100.0
                    ),
                );
            }
        }
        _ => {}
    }
}

/// Every rule, ranked: severity first, then value.
pub(crate) fn findings(s: &Store, now: Instant) -> Vec<Finding> {
    let end = s.finished.as_ref().map_or(now, |(at, _)| *at);
    let mut r = Rules {
        store: s,
        out: Vec::new(),
    };
    let session_ms = end.saturating_duration_since(s.started).as_secs_f64() * 1000.0;

    // --- Performance -----------------------------------------------------
    match s.milestones.get(Milestone::FirstFrame.index()).copied().flatten() {
        Some(first) => {
            let value = first.as_secs_f64() * 1000.0;
            if value > FIRST_FRAME_WARN_MS {
                let critical = value > FIRST_FRAME_CRITICAL_MS;
                r.push(
                    "perf.time_to_first_frame",
                    if critical { Severity::Critical } else { Severity::Warn },
                    Area::Performance,
                    None,
                    "time_to_first_frame_ms",
                    value,
                    if critical { FIRST_FRAME_CRITICAL_MS } else { FIRST_FRAME_WARN_MS },
                    format!(
                        "The first frame took {value:.0} ms. See lifecycle_ms to find which stage (window, adapter, device, pipelines) dominates and defer whatever is not needed to open the window."
                    ),
                );
            }
        }
        None if session_ms > 5_000.0 => r.push(
            "perf.no_first_frame",
            Severity::Critical,
            Area::Performance,
            None,
            "time_to_first_frame_ms",
            session_ms,
            FIRST_FRAME_CRITICAL_MS,
            "No frame was presented in the whole run: the GPU did not initialize or the window never became visible. See issues.".to_owned(),
        ),
        None => {}
    }
    for cause in FrameCause::ALL {
        let slow = s.slow_by_cause.get(cause as usize).copied().unwrap_or(0);
        let total = s.frames_by_cause.get(cause as usize).copied().unwrap_or(0);
        if slow == 0 || total == 0 {
            continue;
        }
        let share = slow as f64 / total as f64;
        let severity = if share >= 0.25 && cause != FrameCause::Startup {
            Severity::Critical
        } else if share >= 0.05 && cause != FrameCause::Startup {
            Severity::Warn
        } else {
            Severity::Info
        };
        let slowest = s
            .slow
            .iter()
            .filter(|f| f.cause == cause)
            .max_by(|a, b| a.cpu_ms.total_cmp(&b.cpu_ms));
        let worst = slowest.map_or(0.0, |f| f.cpu_ms);
        let on_page = slowest
            .and_then(|f| f.page)
            .and_then(|p| s.pages.get(p))
            .map(|p| format!(" on page '{}'", p.id))
            .unwrap_or_default();
        r.push(
            &format!("perf.slow_frames.{}", cause.as_str()),
            severity,
            Area::Performance,
            None,
            &format!("slow_frame_share:{}", cause.as_str()),
            share,
            0.05,
            format!(
                "{slow} of {total} frames with cause '{}' went over {SLOW_FRAME_MS:.1} ms (worst {worst:.1} ms{on_page}): {}.",
                cause.as_str(),
                cause_advice(cause)
            ),
        );
    }
    for (index, page) in s.pages.iter().enumerate() {
        let id = page.id.as_str();
        // Version 3: only rest frames that changed nothing visible are waste;
        // a visible one is an animation still running (progress, demo).
        if page.rest_frames_idle > 0 {
            let mut owners: Vec<&(&'static str, u64, u64)> =
                page.rest_owners.iter().filter(|o| o.1 > 0).collect();
            owners.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            let owners = owners
                .iter()
                .take(6)
                .map(|(name, idle, _)| format!("{name} ({idle})"))
                .collect::<Vec<_>>()
                .join(", ");
            let owners = if owners.is_empty() {
                "unknown".to_owned()
            } else {
                owners
            };
            r.push(
                "perf.rest_frames_idle",
                Severity::Warn,
                Area::Performance,
                Some(id),
                "rest_frames_idle",
                page.rest_frames_idle as f64,
                0.0,
                format!(
                    "Page '{id}' drew {} rest frames (more than 1 s after the last interaction or navigation) that changed nothing on screen. Requested by: {owners}. Make those widgets' `tick` return false when nothing visible changes and use a timer (run_after) to wait for deadlines.",
                    page.rest_frames_idle
                ),
            );
        }
        if page.hover_frames_without_paint > 0 {
            r.push(
                "perf.hover_frames_without_paint",
                Severity::Warn,
                Area::Performance,
                Some(id),
                "hover_frames_without_paint",
                page.hover_frames_without_paint as f64,
                0.0,
                format!(
                    "On page '{id}', {} frames were requested by a hover change and came out identical to the previous one: do not request a frame when hover does not change the appearance.",
                    page.hover_frames_without_paint
                ),
            );
        }
        let latency = page.latency.percentiles(&[95]);
        if let Some(p95) = latency.first().copied().flatten() {
            if p95 > LATENCY_WARN_MS {
                let critical = p95 > LATENCY_CRITICAL_MS;
                r.push(
                    "perf.input_latency_p95",
                    if critical { Severity::Critical } else { Severity::Warn },
                    Area::Performance,
                    Some(id),
                    "input_to_frame_p95_ms",
                    p95,
                    if critical { LATENCY_CRITICAL_MS } else { LATENCY_WARN_MS },
                    format!(
                        "On page '{id}' the p95 from event to frame was {p95:.1} ms. Reduce synchronous work in handlers and the relayout triggered by each event."
                    ),
                );
            }
        }
        // The reactive graph may take at most 5% of a 60 Hz frame
        // at p95 (faster screens are judged by the same
        // share of their frame in the report).
        let reactive = page.reactive.percentiles(&[95]);
        if let Some(p95) = reactive.first().copied().flatten() {
            if p95 > REACTIVE_SHARE_MS && page.reactive.count >= 10 {
                r.push(
                    "perf.reactive_p95",
                    Severity::Warn,
                    Area::Performance,
                    Some(id),
                    "reactive_p95_ms",
                    p95,
                    REACTIVE_SHARE_MS,
                    format!(
                        "On page '{id}' the reactive graph (effects run by signal writes) took {p95:.2} ms per frame at p95, over 5% of a 60 Hz frame. Batch the writes of one event, and avoid effects that write signals other effects read."
                    ),
                );
            }
        }
        let cpu = page.cpu.percentiles(&[95]);
        if let Some(p95) = cpu.first().copied().flatten() {
            if p95 > SLOW_FRAME_MS && page.frames >= 10 {
                r.push(
                    "perf.frame_cpu_p95",
                    Severity::Warn,
                    Area::Performance,
                    Some(id),
                    "frame_cpu_p95_ms",
                    p95,
                    SLOW_FRAME_MS,
                    format!(
                        "On page '{id}' the p95 CPU time per frame was {p95:.1} ms ({} frames). See frames.slow for the cause and the layout/paint volume.",
                        page.frames
                    ),
                );
            }
        }
        if page.layout_frames > 0 {
            let average = page.layout_solves as f64 / page.layout_frames as f64;
            if average > SOLVES_PER_FRAME_WARN {
                r.push(
                    "perf.layout_solves_per_frame",
                    Severity::Warn,
                    Area::Performance,
                    Some(id),
                    "layout_solves_per_layout_frame",
                    average,
                    SOLVES_PER_FRAME_WARN,
                    format!(
                        "On page '{id}' each frame with layout needed {average:.1} layout solves on average: some widget invalidates layout in prepare_layout; stabilize the measurements."
                    ),
                );
            }
            if page.max_solves as f64 > MAX_SOLVES_WARN {
                r.push(
                    "perf.layout_max_solves",
                    Severity::Warn,
                    Area::Performance,
                    Some(id),
                    "max_layout_solves_in_frame",
                    page.max_solves as f64,
                    MAX_SOLVES_WARN,
                    format!(
                        "On page '{id}' one frame needed {} layout solves: look for measurement cycles (text whose width changes with its height).",
                        page.max_solves
                    ),
                );
            }
        }

        // --- Usability ---------------------------------------------------
        if page.dead_clicks > 0 {
            let chain = chain_hint(s, index, EvidenceKind::DeadClick);
            r.push(
                "ux.dead_clicks",
                if page.dead_clicks >= 3 { Severity::Warn } else { Severity::Info },
                Area::Usability,
                Some(id),
                "dead_clicks",
                page.dead_clicks as f64,
                0.0,
                format!(
                    "{} clicks on page '{id}' were not handled by any widget: does the element look clickable but is not?{chain} See evidence.entries (kind dead_click) for the full chain.",
                    page.dead_clicks
                ),
            );
        }
        if page.rage_clicks > 0 {
            let chain = chain_hint(s, index, EvidenceKind::RageBurst);
            r.push(
                "ux.rage_clicks",
                if page.rage_clicks >= 3 { Severity::Critical } else { Severity::Warn },
                Area::Usability,
                Some(id),
                "rage_clicks",
                page.rage_clicks as f64,
                0.0,
                format!(
                    "{} bursts of 3+ quick clicks at the same point on page '{id}': the visual response is slow or absent.{chain} See evidence.entries (kind rage_burst).",
                    page.rage_clicks
                ),
            );
        }
        if page.disabled_clicks > 0 {
            r.push(
                "ux.disabled_clicks",
                Severity::Warn,
                Area::Usability,
                Some(id),
                "disabled_clicks",
                page.disabled_clicks as f64,
                0.0,
                format!(
                    "{} clicks on disabled controls on page '{id}': explain why they are disabled (helper text, tooltip) or make them more distinguishable.",
                    page.disabled_clicks
                ),
            );
        }
        if page.hover_without_click >= HOVER_WITHOUT_CLICK_INFO {
            r.push(
                "ux.hover_without_click",
                Severity::Info,
                Area::Usability,
                Some(id),
                "hover_without_click",
                page.hover_without_click as f64,
                HOVER_WITHOUT_CLICK_INFO as f64,
                format!(
                    "{} times the pointer rested 1.5 s or more on a control on page '{id}' without clicking: unclear label or function?",
                    page.hover_without_click
                ),
            );
        }
        let distinct = page.focus_targets.len() as u64;
        if page.tab_presses >= 3 && distinct == 0 {
            r.push(
                "ux.keyboard_unreachable",
                Severity::Critical,
                Area::Usability,
                Some(id),
                "focus_targets_after_tab",
                0.0,
                1.0,
                format!(
                    "Tab was pressed {} times on page '{id}' and focus never reached a control: the page is not keyboard navigable.",
                    page.tab_presses
                ),
            );
        } else if page.tab_presses >= 5 && distinct <= 1 {
            r.push(
                "ux.keyboard_trap",
                Severity::Warn,
                Area::Usability,
                Some(id),
                "focus_targets_after_tab",
                distinct as f64,
                2.0,
                format!(
                    "Tab was pressed {} times on page '{id}' and focus stayed on a single control: possible focus trap.",
                    page.tab_presses
                ),
            );
        }
        let dwell_ms = page_dwell(s, index, end).as_secs_f64() * 1000.0;
        if page.id != "_" && page.visits > 0 && dwell_ms < SHORT_DWELL_MS && page.clicks == 0 {
            r.push(
                "ux.short_visit",
                Severity::Info,
                Area::Usability,
                Some(id),
                "dwell_ms",
                dwell_ms,
                SHORT_DWELL_MS,
                format!(
                    "Page '{id}' stayed open only {dwell_ms:.0} ms with no clicks: was the content not what was expected, or did navigation lead to the wrong place?"
                ),
            );
        }
    }
    let never: Vec<&str> = s
        .known_pages
        .iter()
        .map(String::as_str)
        .filter(|k| !s.pages.iter().any(|p| p.id == *k && p.visits > 0))
        .collect();
    if !never.is_empty() {
        let shown: Vec<&str> = never.iter().copied().take(12).collect();
        r.push(
            "ux.pages_never_visited",
            Severity::Info,
            Area::Usability,
            None,
            "pages_never_visited",
            never.len() as f64,
            0.0,
            format!(
                "{} of {} pages were not visited in this run ({}{}): include them in the test script.",
                never.len(),
                s.known_pages.len(),
                shown.join(", "),
                if never.len() > shown.len() { ", …" } else { "" }
            ),
        );
    }
    let pointer: u64 = s.pages.iter().map(|p| p.pointer_events).sum();
    let keyboard: u64 = s.pages.iter().map(|p| p.keyboard_events).sum();
    if pointer >= 20 && keyboard == 0 {
        r.push(
            "ux.keyboard_not_exercised",
            Severity::Info,
            Area::Usability,
            None,
            "keyboard_share",
            0.0,
            0.0,
            format!(
                "{pointer} pointer events and no keyboard events: also run a keyboard-only script (Tab, Enter, arrows) to validate access."
            ),
        );
    }

    timer_rules(&mut r, s);
    gpu_rules(&mut r, s);

    // --- Stability -------------------------------------------------------
    let failures = r.issue_count(&[
        "gpu_init_failed",
        "gpu_surface_failed",
        "gpu_init_no_reply",
        "window_create_failed",
    ]);
    if failures > 0 {
        r.push(
            "stability.gpu_init_failures",
            Severity::Critical,
            Area::Stability,
            None,
            "gpu_init_failures",
            failures as f64,
            0.0,
            format!("Window/GPU initialization failed {failures} times; see issues.recent for the reason and the adapter in session.gpu."),
        );
    }
    let retries = r.issue_count(&["gpu_init_retry"]);
    if retries > 0 {
        r.push(
            "stability.gpu_retries",
            Severity::Warn,
            Area::Stability,
            None,
            "gpu_init_retries",
            retries as f64,
            0.0,
            format!("The GPU needed {retries} new initialization attempts (recovery)."),
        );
    }
    let discarded = r.issue_count(&["gpu_generation_discarded"]);
    if discarded > 0 {
        r.push(
            "stability.gpu_recovery",
            Severity::Warn,
            Area::Stability,
            None,
            "gpu_generations_discarded",
            discarded as f64,
            0.0,
            format!(
                "{discarded} GPU generations were discarded (device lost, error or suspension)."
            ),
        );
    }
    let layout = r.issue_count(&["layout_not_converged"]);
    if layout > 0 {
        r.push(
            "stability.layout_not_converged",
            Severity::Warn,
            Area::Stability,
            None,
            "layout_not_converged",
            layout as f64,
            0.0,
            format!("{layout} frames had their layout rejected for not converging; see issues.recent and the page where it happened."),
        );
    }
    let warnings = r.issue_count(&["host_warning"]);
    if warnings > 0 {
        r.push(
            "stability.host_warnings",
            Severity::Info,
            Area::Stability,
            None,
            "host_warnings",
            warnings as f64,
            0.0,
            format!("The host emitted {warnings} warnings; see issues.recent."),
        );
    }
    if s.dropped > 0 {
        r.push(
            "stability.telemetry_dropped",
            Severity::Warn,
            Area::Stability,
            None,
            "events_dropped",
            s.dropped as f64,
            0.0,
            format!(
                "{} older events left the ring buffer of {}: the aggregates remain complete, but the event list does not. Increase the capacity if you need them.",
                s.dropped, s.capacity
            ),
        );
    }
    let other_drops = s.slow_dropped + s.issues_dropped + s.navigation_dropped;
    if other_drops > 0 {
        r.push(
            "stability.telemetry_truncated",
            Severity::Info,
            Area::Stability,
            None,
            "records_dropped",
            other_drops as f64,
            0.0,
            "Limited lists (slow frames, warnings or navigation) discarded old records.".to_owned(),
        );
    }

    r.out.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then(b.value.total_cmp(&a.value))
            .then(a.id.cmp(&b.id))
    });
    r.out
}

/// " Most common chain under the pointer: `A > B` (n of m)." for a page's
/// evidence of `kind`, or an empty string without evidence.
fn chain_hint(s: &Store, page: usize, kind: EvidenceKind) -> String {
    let total = s
        .evidence
        .entries
        .iter()
        .filter(|e| e.kind == kind && e.page == Some(page))
        .count();
    match s.top_chain(page, kind) {
        Some((chain, count)) => {
            format!(" Most common chain under the pointer: `{chain}` ({count} of {total}).")
        }
        None => String::new(),
    }
}
