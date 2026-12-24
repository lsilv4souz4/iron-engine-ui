//! `diagnose`: what is wrong with the app now, written for a program that will
//! fix it. Each finding has the number that shows it, the limit it crossed,
//! where in the engine's source the cause usually is, the tools that narrow it
//! down and the check that proves the fix. A child module of `server`.

use super::{McpHost, McpServer};
use crate::json::Json;
use iron_engine_runtime::observe::{InputStage, MetricSet};

/// Above this 95th percentile from an action to the screen, the slowest
/// stage is a finding.
const INPUT_P95_SECONDS: f64 = 0.05;

/// What to do about a family of findings. The first row whose prefix matches
/// the finding's id is used; a test keeps the files real.
struct Guide {
    prefix: &'static str,
    /// Files of the engine where the cause usually is. The app's own code comes
    /// first when the finding is about a page.
    places: &'static [&'static str],
    /// Tools that narrow it down, in order.
    look: &'static [&'static str],
    /// The call that fails while the problem is there.
    verify: &'static str,
}

const GUIDES: &[Guide] = &[
    Guide {
        prefix: "perf.time_to_first_frame",
        places: &[
            "crates/iron-host-winit/src/app/handler.rs",
            "crates/iron-host-winit/src/app/gpu.rs",
            "crates/iron-host-winit/src/app/renderer/device.rs",
        ],
        look: &["read_metrics {\"filter\":\"iron.startup\"}"],
        verify: "compare_metrics {\"action\":\"compare\",\"baseline\":\"before\",\"candidate\":\"after\",\"fail_on_regression\":true}",
    },
    Guide {
        prefix: "perf.no_first_frame",
        places: &["crates/iron-host-winit/src/app/gpu.rs"],
        look: &["read_faults", "read_logs"],
        verify: "wait_for_frame",
    },
    Guide {
        prefix: "perf.rest_",
        places: &[
            "crates/iron-host-winit/src/app/handler.rs",
            "crates/iron-engine-core/src/core/widget",
        ],
        look: &[
            "inspect_idle {\"action\":\"start\"}",
            "inspect_idle {\"action\":\"stop\"}",
            "animation_list",
            "observe_causality {\"action\":\"start\"}",
            "observe_causality {\"action\":\"stop\"}",
        ],
        verify: "inspect_idle {\"action\":\"stop\",\"expect_rest\":true}",
    },
    Guide {
        prefix: "perf.hover",
        places: &["crates/iron-host-winit/src/app/input.rs", "crates/iron-engine-core/src/core/interaction"],
        look: &["hover", "inspect_idle {\"action\":\"stop\"}"],
        verify: "inspect_idle {\"action\":\"stop\",\"expect_rest\":true}",
    },
    Guide {
        prefix: "paint.stale",
        places: &[
            "crates/iron-engine-core/src/core/dirty.rs",
            "crates/iron-engine-core/src/core/paint_cache.rs",
            "crates/iron-engine-core/src/core/widget/tree.rs",
        ],
        look: &["inspect_tree {\"view\":\"paint_check\"}", "read_faults"],
        verify: "inspect_tree {\"view\":\"paint_check\",\"action\":\"stop\",\"expect_clean\":true}",
    },
    Guide {
        prefix: "perf.layout",
        places: &["crates/iron-engine-core/src/layout/engine.rs"],
        look: &[
            "read_metrics {\"filter\":\"iron.layout.part\"}",
            "inspect_tree {\"view\":\"timing\"}",
            "read_metrics {\"filter\":\"iron.work\"}",
        ],
        verify: "compare_metrics {\"action\":\"compare\",\"baseline\":\"before\",\"candidate\":\"after\",\"fail_on_regression\":true}",
    },
    Guide {
        prefix: "perf.glyph",
        places: &["crates/iron-engine-core/src/text/atlas.rs"],
        look: &["read_metrics {\"filter\":\"iron.gpu.memory\"}"],
        verify: "diagnose",
    },
    Guide {
        prefix: "perf.gpu",
        places: &["crates/iron-gpu-d3d11/src/compose.rs", "crates/iron-gpu-wgpu/src/effects"],
        look: &["read_metrics {\"filter\":\"iron.gpu\"}", "observe_trace"],
        verify: "assert_perf {\"max_gpu_utilization_percent\":10}",
    },
    Guide {
        prefix: "perf.pipeline",
        places: &["crates/iron-gpu-wgpu/src/pipeline.rs", "crates/iron-host-winit/src/app/pipeline_cache.rs"],
        look: &["read_metrics {\"filter\":\"iron.startup\"}"],
        verify: "diagnose",
    },
    Guide {
        prefix: "perf.timer",
        places: &["crates/iron-engine-runtime/src/conductor"],
        look: &["read_metrics {\"filter\":\"iron.timer\"}"],
        verify: "diagnose",
    },
    Guide {
        prefix: "perf.",
        places: &["crates/iron-host-winit/src/app/scene.rs", "crates/iron-engine-core/src/core/paint_cache.rs"],
        look: &["read_metrics {\"filter\":\"iron.frame\"}", "observe_trace"],
        verify: "assert_perf {\"max_frame_ms_p95\":16.7,\"max_action_ms_p95\":100}",
    },
    Guide {
        prefix: "ux.",
        places: &["crates/iron-engine-core/src/core/interaction", "crates/iron-engine-core/src/core/accessibility.rs"],
        look: &["inspect_tree", "inspect_audit"],
        verify: "inspect_audit",
    },
    Guide {
        prefix: "stability.gpu",
        places: &["crates/iron-host-winit/src/app/gpu.rs", "crates/iron-host-winit/src/app/renderer"],
        look: &["read_faults", "read_logs"],
        verify: "read_faults",
    },
    Guide {
        prefix: "stability.layout",
        places: &["crates/iron-engine-core/src/layout/engine.rs"],
        look: &["inspect_tree", "read_logs"],
        verify: "diagnose",
    },
    Guide {
        prefix: "stability.growth",
        places: &["crates/iron-engine-core/src/core/graph/mod.rs", "crates/iron-engine-runtime/src/guardian/mod.rs"],
        look: &[
            "inspect_cleanup {\"action\":\"mark\"}",
            "inspect_cleanup {\"action\":\"verify\"}",
            "inspect_reactive {\"view\":\"owners\"}",
            "inspect_reactive {\"view\":\"nodes\",\"without_owner\":true}",
        ],
        verify: "inspect_cleanup {\"action\":\"verify\",\"expect_clean\":true}",
    },
    Guide {
        prefix: "stability.defer_stuck",
        places: &["crates/iron-components/src/widgets/deferred.rs", "crates/iron-engine-runtime/src/conductor/mod.rs"],
        look: &[
            "read_metrics {\"filter\":\"iron.defer\"}",
            "inspect_conductors",
            "inspect_tree",
        ],
        verify: "diagnose",
    },
    Guide {
        prefix: "stability.conductor",
        places: &["crates/iron-engine-runtime/src/conductor/conductor.rs", "crates/iron-engine-runtime/src/conductor/registry.rs"],
        look: &["inspect_conductors {\"view\":\"conductors\"}", "read_faults"],
        verify: "diagnose",
    },
    Guide {
        prefix: "stability.cancel",
        places: &["crates/iron-engine-runtime/src/conductor/cancel.rs", "crates/iron-engine-core/src/core/resource.rs"],
        look: &["inspect_conductors {\"view\":\"cancellation\"}"],
        verify: "inspect_conductors {\"view\":\"cancellation\"}",
    },
    Guide {
        prefix: "stability.",
        places: &["crates/iron-host-winit/src/app/handler.rs"],
        look: &["read_logs", "read_faults"],
        verify: "diagnose",
    },
    Guide {
        prefix: "hang.",
        places: &[
            "crates/iron-engine-runtime/src/observe/hang.rs",
            "crates/iron-host-winit/src/app/handler.rs",
        ],
        look: &[
            "read_faults",
            "inspect_tree {\"view\":\"timing\"}",
            "observe_causality {\"action\":\"read\",\"view\":\"input\"}",
        ],
        verify: "read_faults {\"max_hang_ms\":0}",
    },
    Guide {
        prefix: "input.",
        places: &[
            "crates/iron-host-winit/src/app/handler.rs",
            "crates/iron-host-winit/src/app/observe.rs",
        ],
        look: &[
            "observe_causality {\"action\":\"read\",\"view\":\"input\"}",
            "read_metrics {\"filter\":\"iron.input\"}",
            "observe_trace",
        ],
        verify: "assert_perf {\"max_action_ms_p95\":50}",
    },
    Guide {
        prefix: "observe.queue",
        places: &["crates/iron-engine-runtime/src/conductor"],
        look: &["inspect_conductors", "read_metrics {\"filter\":\"iron.queue\"}", "observe_trace"],
        verify: "diagnose",
    },
    Guide {
        prefix: "observe.gpu",
        places: &["crates/iron-gpu-wgpu/src/memory.rs", "crates/iron-host-winit/src/app/gpu.rs"],
        look: &["read_metrics {\"filter\":\"iron.gpu\"}"],
        verify: "assert_perf {\"max_gpu_mib\":128}",
    },
    Guide {
        prefix: "observe.",
        places: &["crates/iron-host-winit/src/app/observe.rs", "crates/iron-engine-runtime/src/observe/record.rs"],
        look: &["observe_snapshot", "observe_trace"],
        verify: "assert_perf {\"max_jank\":0,\"max_frame_ms_p95\":16.7}",
    },
    Guide {
        prefix: "cache.",
        places: &[
            "crates/iron-engine-core/src/text/layout.rs",
            "crates/iron-engine-core/src/text/font_system.rs",
            "crates/iron-engine-core/src/image/codecs.rs",
        ],
        look: &["read_metrics {\"filter\":\"iron.cache\"}"],
        verify: "diagnose",
    },
    Guide {
        prefix: "guardian.",
        places: &["crates/iron-engine-runtime/src/guardian/mod.rs"],
        look: &["inspect_cleanup", "read_logs"],
        verify: "inspect_cleanup {\"action\":\"verify\",\"expect_clean\":true}",
    },
    Guide {
        prefix: "rest.",
        places: &["crates/iron-host-winit/src/app/handler.rs", "crates/iron-engine-runtime/src/conductor"],
        look: &["inspect_idle {\"action\":\"stop\"}", "animation_list", "read_metrics {\"filter\":\"iron.timer\"}"],
        verify: "inspect_idle {\"action\":\"stop\",\"expect_rest\":true}",
    },
    Guide {
        prefix: "alloc.",
        places: &["crates/iron-host-winit/src/app/scene.rs", "crates/iron-engine-core/src/text/layout.rs"],
        look: &["read_metrics {\"filter\":\"iron.alloc\"}", "read_metrics {\"filter\":\"iron.work\"}"],
        verify: "assert_perf {\"max_allocs_per_frame\":300}",
    },
];

struct Found {
    id: String,
    severity: &'static str,
    page: Option<String>,
    metric: String,
    value: f64,
    unit: &'static str,
    threshold: f64,
    what: String,
}

/// Look-ups before the hit ratio of a cache says anything.
const ENOUGH_LOOKUPS: f64 = 1000.0;
/// Share of one core an app at rest stays under.
const REST_CPU: f64 = 0.01;
/// Seconds at rest before the share says anything.
const REST_SECONDS: f64 = 2.0;
/// Time past its cancel from which a job is said to ignore it.
const LATE_CANCEL_MS: f64 = 100.0;
/// Allocations of a frame from which reuse is worth a look.
const FRAME_ALLOCATIONS: f64 = 300.0;
/// Share a level grows over a measured run from which it is a trend.
const GROWTH_SHARE: f64 = 0.10;
/// Smallest growth worth a finding: bytes, and graph nodes.
const GROWTH_BYTES: f64 = 8.0 * 1024.0 * 1024.0;
const GROWTH_NODES: f64 = 500.0;

/// The rules over the metrics: each is about something that is wrong in any
/// app, not about a size only its author can judge.
fn metric_rules(set: &MetricSet, since: Option<&super::metrics::Since>, out: &mut Vec<Found>) {
    let values = set.scalars();
    let get = |name: &str| values.iter().find(|s| s.name == name).map(|s| s.value);
    let mut push = |id: String, severity, metric: String, value, unit, threshold, what: String| {
        out.push(Found {
            id,
            severity,
            page: None,
            metric,
            value,
            unit,
            threshold,
            what,
        });
    };
    for cache in iron_engine_runtime::guardian::caches() {
        let (name, u) = (cache.name, cache.usage);
        if let Some(limit) = u.budget_bytes.filter(|limit| u.bytes > *limit) {
            push(
                format!("cache.over_limit:{name}"),
                "error",
                format!("iron.cache.size{{iron.cache.name={name}}}"),
                u.bytes as f64,
                "By",
                limit as f64,
                format!("The cache {name} holds more than its limit: an insertion does not evict."),
            );
        }
        let lookups = (u.hits.unwrap_or(0) + u.misses.unwrap_or(0)) as f64;
        let Some(ratio) = u.hit_ratio().filter(|_| lookups >= ENOUGH_LOOKUPS) else {
            continue;
        };
        if ratio < 0.5 {
            let full = u.evictions.unwrap_or(0) > 0;
            push(
                format!("cache.low_hit_ratio:{name}"),
                "warn",
                format!("iron.cache.requests{{iron.cache.name={name}}}"),
                ratio,
                "1",
                0.5,
                if full {
                    format!("Most look-ups of {name} miss and entries are evicted: the limit is too small for what the screen uses, or the key changes every frame.")
                } else {
                    format!("Most look-ups of {name} miss with room to spare: the key changes when the content does not.")
                },
            );
        }
    }
    if let Some(n) = get("iron.guardian.failures").filter(|n| *n > 0.0) {
        push(
            "guardian.failures".into(),
            "error",
            "iron.guardian.failures".into(),
            n,
            "{failure}",
            0.0,
            "A component panicked and was replaced by a fallback; inspect_cleanup names it.".into(),
        );
    }
    if let Some(n) = get("iron.guardian.orphans").filter(|n| *n > 0.0) {
        push(
            "guardian.orphans".into(),
            "warn",
            "iron.guardian.orphans".into(),
            n,
            "{lease}",
            0.0,
            "Resources outlived their owner and the sweep had to clean them: give them back in Drop.".into(),
        );
    }
    // A slow way from an action to the screen: the stage that takes most.
    if get("iron.input.latency:p95").is_some_and(|s| s > INPUT_P95_SECONDS) {
        let slowest = InputStage::ALL
            .into_iter()
            .filter_map(|stage| {
                let name = format!(
                    "iron.input.stage.duration{{iron.input.stage={}}}:p95",
                    stage.as_str()
                );
                Some((stage, get(&name)?, name))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((stage, seconds, name)) = slowest {
            push(
                format!("input.slow_stage:{}", stage.as_str()),
                "warn",
                name,
                seconds,
                "s",
                INPUT_P95_SECONDS,
                format!(
                    "Actions take long to reach the screen and most of it is in {}: {}",
                    stage.as_str(),
                    match stage {
                        InputStage::Queue => "the event waited in the system because the UI thread was busy; observe_trace shows what ran then.",
                        InputStage::Handle => "the handlers of the action are slow; move their work off the UI thread (a Resource or a spawned job).",
                        InputStage::Wait => "the action was handled and the frame started late; work queued on the UI thread ran between the two.",
                        InputStage::Layout => "the frame that answers it lays out too much; inspect_tree with view timing names the components and the lines that created them.",
                        InputStage::Paint => "the frame that answers it repaints too much; inspect_tree with view timing names the components, read_metrics iron.work why they were repainted.",
                        InputStage::Submit => "the frame is slow after painting: encoding the scene, waiting for the surface or handing it to the GPU.",
                        InputStage::Present => "the frame waits for the screen; that is the refresh period, and only a shorter one helps.",
                    }
                ),
            );
        }
    }
    if let Some(hang) = iron_engine_runtime::observe::hangs()
        .iter()
        .filter(|hang| hang.duration_ms.is_some())
        .max_by(|a, b| {
            a.duration_ms
                .unwrap_or(0.0)
                .total_cmp(&b.duration_ms.unwrap_or(0.0))
        })
    {
        push(
            format!("hang.{}", hang.cause.as_str()),
            "error",
            "iron.ui.hang.duration".to_owned(),
            hang.duration_ms.unwrap_or(0.0) / 1000.0,
            "s",
            hang.limit_ms / 1000.0,
            format!(
                "{} {}",
                hang.message(),
                match hang.cause {
                    iron_engine_runtime::observe::HangCause::Stall => "A handler ran long work on the UI thread: move it to a Resource or a spawned job and apply the answer when it comes.",
                    iron_engine_runtime::observe::HangCause::LateFrame => "One frame took that long to build: inspect_tree with view timing names the component and the line that created it.",
                    iron_engine_runtime::observe::HangCause::BlockingWork => "Work posted to the UI thread blocked it: do the slow part where it was started and post only the result.",
                }
            ),
        );
    }
    let Some(since) = since else { return };
    if since.frames == 0.0 && since.seconds >= REST_SECONDS {
        let share = since.cpu_seconds / since.seconds;
        if share > REST_CPU {
            push(
                "rest.cpu".into(),
                "warn",
                "process.cpu.time per second".into(),
                share,
                "1",
                REST_CPU,
                "The app drew nothing and still used the CPU: a timer, a poll or a thread that does not sleep.".into(),
            );
        }
    }
    for (name, then, now) in &since.levels {
        let grown = now - then;
        let least = if name.starts_with("iron.reactive.nodes") {
            GROWTH_NODES
        } else {
            GROWTH_BYTES
        };
        if grown >= least && grown >= then * GROWTH_SHARE {
            push(
                format!("stability.growth:{name}"),
                "warn",
                name.clone(),
                grown,
                if least == GROWTH_NODES { "{node}" } else { "By" },
                least,
                format!(
                    "{name} grew from {then:.0} to {now:.0} while measuring. If the steps came back to where they started and ran once before the start (a first visit fills caches), something is kept per visit: mark, repeat the steps, and verify the cleanup."
                ),
            );
        }
    }
    if let Some(allocations) = since.allocations.filter(|_| since.frames >= 30.0) {
        let each = allocations / since.frames;
        if each > FRAME_ALLOCATIONS {
            push(
                "alloc.per_frame".into(),
                "warn",
                "iron.alloc.count per frame".into(),
                each,
                "{allocation}",
                FRAME_ALLOCATIONS,
                "Each frame allocates a lot: keep the buffers between frames.".into(),
            );
        }
    }
}

/// Jobs that went on (or still go on) long after their cancel: their result
/// is thrown away, and at the end of the app they are cut in half.
fn cancel_issues(out: &mut Vec<Found>) {
    use iron_engine_runtime::conductor;
    let mut worst: Vec<(&'static str, f64, bool)> = Vec::new();
    let mut note = |origin: &'static str, ms: f64, running: bool| {
        if ms < LATE_CANCEL_MS {
            return;
        }
        match worst.iter_mut().find(|(o, _, _)| *o == origin) {
            Some(w) => {
                w.1 = w.1.max(ms);
                w.2 |= running;
            }
            None => worst.push((origin, ms, running)),
        }
    };
    for job in conductor::running_jobs() {
        if let Some(c) = job.cancelled_for {
            note(job.origin, c.as_secs_f64() * 1000.0, true);
        }
    }
    for kind in conductor::cancellation_stats().slowest {
        note(kind.origin, kind.longest.as_secs_f64() * 1000.0, false);
    }
    for (origin, ms, running) in worst {
        out.push(Found {
            id: "stability.cancel_ignored".into(),
            severity: "warn",
            page: None,
            metric: "iron.task.ran_past_cancel".into(),
            value: ms,
            unit: "ms",
            threshold: LATE_CANCEL_MS,
            what: format!(
                "{origin} {} {ms:.0} ms after its cancel: check the token between steps (token.is_cancelled()), or split the work so each piece checks it.",
                if running { "is still running" } else { "went on" }
            ),
        });
    }
}

/// Frames that kept something old, while the check that finds them is on.
fn stale_paint_issues(out: &mut Vec<Found>) {
    let report = iron_engine_core::core::widget::paint_check::report();
    for stale in &report.found {
        let at = stale.origin.map_or_else(String::new, |at| {
            format!(" (created at {}:{})", at.file(), at.line())
        });
        out.push(Found {
            id: format!("paint.stale:{}", stale.part.as_str()),
            severity: "error",
            page: None,
            metric: "inspect_tree view paint_check".into(),
            value: report.stale as f64,
            unit: "{frame}",
            threshold: 0.0,
            what: format!(
                "The screen kept an old {} of {}{at}: has {}, should have {}. What changed it did not mark it, or the mark did not reach the widgets above.",
                stale.part.as_str(),
                stale.type_name,
                stale.kept,
                stale.fresh
            ),
        });
    }
}

/// Conductors that sit in one message, and those a panic killed.
fn conductor_issues(out: &mut Vec<Found>) {
    use crate::server::structure::STUCK_MESSAGE;
    use iron_engine_runtime::conductor::{conductors, ended_conductors, EndReason};
    for c in conductors() {
        let Some(busy) = c.busy_for.filter(|b| *b >= STUCK_MESSAGE) else {
            continue;
        };
        let age = busy.as_secs_f64();
        out.push(Found {
            id: "stability.conductor_stuck".into(),
            severity: "warn",
            page: None,
            metric: "iron.conductor.busy".into(),
            value: age,
            unit: "s",
            threshold: STUCK_MESSAGE.as_secs_f64(),
            what: format!(
                "Conductor {:?} (state {}) has been in one message for {age:.0} s and {} more wait: give the slow call a time limit, or move it to a spawned job that sends its result back as a message.",
                c.name, c.state, c.mailbox.queued
            ),
        });
    }
    for end in ended_conductors() {
        if end.reason != EndReason::Panicked {
            continue;
        }
        out.push(Found {
            id: "stability.conductor_died".into(),
            severity: "error",
            page: None,
            metric: "iron.conductor.lost".into(),
            value: end.lost as f64,
            unit: "{message}",
            threshold: 0.0,
            what: format!(
                "Conductor {:?} (state {}) died by a panic in a message; {} message(s) never ran and its handles refuse new ones. Fix the panic, or start another one from ConductorHandle::on_end.",
                end.name, end.state, end.lost
            ),
        });
    }
}

/// A deferred block that has been loading for this long is stuck.
const DEFER_STUCK_SECONDS: f64 = 10.0;

/// Deferred blocks whose content was asked for long ago and never came:
/// the background job hangs, or nothing wakes the block when it ends.
fn defer_issues(out: &mut Vec<Found>) {
    use iron_engine_core::core::defer_stats::{self, DeferPhase};
    let now = iron_engine_core::core::conductor::Clock::current().now();
    for block in defer_stats::snapshot().blocks {
        let age = now.saturating_sub(block.since).as_secs_f64();
        if block.phase != DeferPhase::Loading || age < DEFER_STUCK_SECONDS {
            continue;
        }
        let place = block.widget.origin().map_or_else(
            || "a deferred block".to_owned(),
            |at| format!("the deferred block created at {}:{}", at.file(), at.line()),
        );
        out.push(Found {
            id: "stability.defer_stuck".into(),
            severity: "warn",
            page: None,
            metric: "iron.defer.loading.age".into(),
            value: age,
            unit: "s",
            threshold: DEFER_STUCK_SECONDS,
            what: format!(
                "{place} has been loading for {age:.0} s: its background job has not answered. Give the job a time limit and return an error (try_background shows it with a way to try again), or check that the job is not waiting for the UI thread."
            ),
        });
    }
}

/// Problems the observer raised, one finding per code.
fn observer_issues(out: &mut Vec<Found>) {
    let issues = iron_engine_runtime::observe::global().snapshot().issues;
    let mut seen: Vec<(&'static str, f64)> = Vec::new();
    for issue in &issues {
        match seen.iter_mut().find(|(code, _)| *code == issue.code) {
            Some((_, n)) => *n += 1.0,
            None => seen.push((issue.code, 1.0)),
        }
    }
    for (code, n) in seen {
        let Some(last) = issues.iter().rev().find(|i| i.code == code) else {
            continue;
        };
        out.push(Found {
            id: format!("observe.{code}"),
            severity: last.severity.as_str(),
            page: None,
            metric: "iron.issue.count".into(),
            value: n,
            unit: "{issue}",
            threshold: 0.0,
            what: last.message.clone(),
        });
    }
}

fn rank(severity: &str) -> u8 {
    match severity {
        "critical" => 0,
        "error" => 1,
        "warn" | "warning" => 2,
        _ => 3,
    }
}

/// Unit of a telemetry metric, read from its name (`pipeline_ms:sdf`).
fn unit_of(metric: &str) -> &'static str {
    let name = metric.split(':').next().unwrap_or(metric);
    let has = |word: &str| name.split('_').any(|part| part == word);
    if has("ms") {
        "ms"
    } else if has("bytes") {
        "By"
    } else if has("share") || has("rate") || has("coverage") {
        "1"
    } else if has("frames") {
        "{frame}"
    } else {
        ""
    }
}

impl McpServer {
    /// `diagnose`: every problem the numbers show now, the worst first.
    pub(super) fn diagnose(&mut self, host: &dyn McpHost, args: &Json) -> Result<String, String> {
        let set = self.collect_metrics(host);
        let mut found = Vec::new();
        let telemetry = host.telemetry_recorder();
        for f in telemetry.map(|t| t.findings()).unwrap_or_default() {
            found.push(Found {
                id: f.id,
                severity: f.severity.as_str(),
                page: f.page,
                unit: unit_of(&f.metric),
                metric: f.metric,
                value: f.value,
                threshold: f.threshold,
                what: f.suggestion,
            });
        }
        observer_issues(&mut found);
        cancel_issues(&mut found);
        defer_issues(&mut found);
        stale_paint_issues(&mut found);
        conductor_issues(&mut found);
        metric_rules(&set, self.since_start(&set).as_ref(), &mut found);
        if args.get("include_info").and_then(Json::as_bool) != Some(true) {
            found.retain(|f| rank(f.severity) < 3);
        }
        found.sort_by_key(|f| rank(f.severity));
        // What could not be judged is said: an empty list is not a pass then.
        let mut not_measured = Vec::new();
        if !iron_engine_runtime::observe::global().is_enabled() {
            not_measured.push(Json::str(
                "the observer's jank, input stages and queues: its recording is off (compare_metrics action start, or observe_control enabled: true); the findings about pages and frames come from the app's telemetry",
            ));
        }
        if telemetry.is_none() {
            not_measured.push(Json::str(
                "pages, startup and layout: the app runs without telemetry",
            ));
        }
        if iron_platform_detect::alloc::stats().is_none() {
            not_measured.push(Json::str(
                "allocations: the app does not declare iron_platform_detect::alloc::CountingAllocator",
            ));
        }
        if self.since_start(&set).is_none() {
            not_measured.push(Json::str(
                "CPU at rest and cost per frame: no run started (compare_metrics action start)",
            ));
        }
        let list: Vec<Json> = found.iter().map(finding_json).collect();
        Ok(Json::object([
            ("schema", Json::str("iron-diagnosis/1")),
            (
                "verdict",
                Json::str(if list.is_empty() { "clean" } else { "problems" }),
            ),
            ("findings", Json::Array(list)),
            ("not_measured", Json::Array(not_measured)),
            (
                "loop",
                Json::str("1. compare_metrics start, do the steps, save as \"before\" (4 times). 2. Fix the first finding at its places. 3. Rebuild, the same steps, save as \"after\" (4 times). 4. compare_metrics compare: keep the change only when its metric improved and nothing regressed. 5. Run the finding's verify."),
            ),
        ])
        .to_text())
    }
}

fn finding_json(f: &Found) -> Json {
    let guide = GUIDES.iter().find(|g| f.id.starts_with(g.prefix));
    let texts = |list: &[&str]| Json::Array(list.iter().map(|t| Json::str(*t)).collect());
    Json::object([
        ("id", Json::str(f.id.as_str())),
        ("severity", Json::str(f.severity)),
        (
            "page",
            f.page
                .as_ref()
                .map_or(Json::Null, |p| Json::str(p.as_str())),
        ),
        (
            "evidence",
            Json::object([
                ("metric", Json::str(f.metric.as_str())),
                ("value", Json::Number(f.value)),
                ("unit", Json::str(f.unit)),
                ("threshold", Json::Number(f.threshold)),
            ]),
        ),
        ("what", Json::str(f.what.as_str())),
        ("places", guide.map_or(Json::Null, |g| texts(g.places))),
        ("look", guide.map_or(Json::Null, |g| texts(g.look))),
        ("verify", guide.map_or(Json::Null, |g| Json::str(g.verify))),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A job that never looks at its token is a finding while it runs past
    /// its cancel, with the function that started it.
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "needs worker threads")]
    fn a_job_that_ignores_its_cancel_is_a_finding_while_it_runs() {
        use iron_engine_runtime::conductor::{spawn_with_token, CancellationToken, Traits};
        let token = CancellationToken::new();
        let (started, seen) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let reply = spawn_with_token(
            Traits::io(),
            token.clone(),
            move || {
                let _ = started.send(());
                let _ = gate.recv();
            },
            || {},
        );
        assert!(reply.is_ok());
        assert!(seen.recv_timeout(std::time::Duration::from_secs(5)).is_ok());
        token.cancel();
        std::thread::sleep(std::time::Duration::from_millis(120));
        let mut found = Vec::new();
        cancel_issues(&mut found);
        let _ = release.send(());
        let mine = found
            .iter()
            .find(|f| f.what.contains("diagnose::tests"))
            .map(finding_json)
            .unwrap_or(Json::Null);
        assert_eq!(
            mine.get("id").and_then(Json::as_str),
            Some("stability.cancel_ignored"),
            "{mine:?}"
        );
        assert!(mine.to_text().contains("is still running"), "{mine:?}");
        assert!(mine.to_text().contains("cancel.rs"), "{mine:?}");
    }

    /// A message that does not return and a death by panic are findings that
    /// name the conductor, in `diagnose` and in `inspect_conductors`.
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "needs worker threads")]
    #[allow(clippy::panic)]
    fn a_stuck_conductor_and_a_dead_one_are_findings() -> std::io::Result<()> {
        use iron_engine_runtime::conductor::{Conductor, Overflow, TestRuntime};
        use std::time::Duration;
        let rt = TestRuntime::new();
        let (dead, _dead_guard) = Conductor::spawn("diagnose-dead", 0u8, 4, Overflow::Fail)?;
        let (told, ended) = std::sync::mpsc::channel();
        dead.on_end(move |end| {
            let _ = told.send(end.lost);
        });
        let _ = dead.tell(|_| panic!("on purpose"));
        assert!(ended.recv_timeout(Duration::from_secs(5)).is_ok());

        let (stuck, _guard) = Conductor::spawn("diagnose-stuck", 0u8, 4, Overflow::Fail)?;
        let (started, seen) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let _ = stuck.tell(move |_| {
            let _ = started.send(());
            let _ = gate.recv();
        });
        assert!(seen.recv_timeout(Duration::from_secs(5)).is_ok());
        let find = |id: &str, name: &str| {
            let mut found = Vec::new();
            conductor_issues(&mut found);
            found.iter().any(|f| f.id == id && f.what.contains(name))
        };
        assert!(!find("stability.conductor_stuck", "diagnose-stuck"));
        rt.advance(Duration::from_secs(11));
        assert!(find("stability.conductor_stuck", "diagnose-stuck"));
        assert!(find("stability.conductor_died", "diagnose-dead"));
        let shown = crate::server::structure::call("inspect_conductors", &Json::Null, None)
            .unwrap_or_default();
        assert!(shown.contains("in one message for 11 s"), "{shown}");
        assert!(shown.contains("died by a panic"), "{shown}");
        let _ = release.send(());
        Ok(())
    }

    /// A slow way to the screen names the stage that takes most of it.
    #[test]
    fn slow_input_names_its_slowest_stage() {
        use iron_engine_runtime::observe::{ActionRecord, ObserveConfig, Observer, PresentSource};
        let observer = Observer::new(ObserveConfig {
            enabled: true,
            ..ObserveConfig::default()
        });
        let action = |handle_ms: f64| ActionRecord {
            kind: "click",
            received_ms: 0.0,
            handled_ms: handle_ms,
            frame_start_ms: Some(handle_ms + 1.0),
            cpu_layout_ms: 2.0,
            cpu_paint_ms: 2.0,
            frame_submitted_ms: Some(handle_ms + 6.0),
            presented_ms: Some(handle_ms + 10.0),
            present_source: PresentSource::RefreshEstimate,
            ..ActionRecord::default()
        };
        observer.action(action(2.0));
        let quick = MetricSet {
            metrics: observer.metrics(),
            ..MetricSet::default()
        };
        let mut out = Vec::new();
        metric_rules(&quick, None, &mut out);
        assert!(out.iter().all(|f| !f.id.starts_with("input.")));

        observer.action(action(70.0));
        let slow = MetricSet {
            metrics: observer.metrics(),
            ..MetricSet::default()
        };
        metric_rules(&slow, None, &mut out);
        let found = out
            .iter()
            .find(|f| f.id.starts_with("input."))
            .map(finding_json)
            .unwrap_or(Json::Null);
        assert_eq!(
            found.get("id").and_then(Json::as_str),
            Some("input.slow_stage:handle"),
            "{found:?}"
        );
        assert!(found.to_text().contains("view\\\":\\\"input"), "{found:?}");
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "reads the workspace's files")]
    fn every_place_exists_and_every_call_names_a_tool() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let is_tool = |call: &str| {
            let (name, args) = call.split_once(' ').unwrap_or((call, "{}"));
            assert!(
                super::super::all_tools().any(|(tool, _, _)| *tool == name),
                "{call}: no such tool"
            );
            assert!(Json::parse(args).is_ok(), "{call}: arguments are not JSON");
        };
        for guide in GUIDES {
            for place in guide.places {
                assert!(root.join(place).exists(), "{place} ({})", guide.prefix);
            }
            guide.look.iter().for_each(|call| is_tool(call));
            is_tool(guide.verify);
        }
    }

    #[test]
    fn a_deferred_block_that_loads_for_too_long_is_a_finding() {
        use iron_engine_core::core::defer_stats::{DeferPhase, Entry};
        use iron_engine_core::core::widget::WidgetId;
        let clock = iron_engine_runtime::conductor::VirtualClock::new();
        let _time = clock.enter();
        let (stuck, fresh, waiting) = (
            Entry::new(WidgetId::next(), clock.now()),
            Entry::new(WidgetId::next(), clock.now()),
            Entry::new(WidgetId::next(), clock.now()),
        );
        stuck.set(DeferPhase::Loading, clock.now());
        clock.advance(std::time::Duration::from_secs(12));
        fresh.set(DeferPhase::Loading, clock.now());
        let mut found = Vec::new();
        defer_issues(&mut found);
        // The one that just started and the one nothing asked for are fine.
        assert_eq!(
            found.len(),
            1,
            "{:?}",
            found.iter().map(|f| &f.what).collect::<Vec<_>>()
        );
        let Some(finding) = found.first() else {
            return;
        };
        assert_eq!(finding.id, "stability.defer_stuck");
        assert!(finding.value >= 12.0);
        assert!(GUIDES
            .iter()
            .find(|g| finding.id.starts_with(g.prefix))
            .is_some_and(|g| g.prefix == "stability.defer_stuck"));
        drop((stuck, fresh, waiting));
    }

    #[test]
    fn a_telemetry_metric_has_the_unit_its_name_says() {
        for (metric, unit) in [
            ("pipeline_ms:sdf", "ms"),
            ("timer_lateness_p95_ms:interval_16ms", "ms"),
            ("frame_cpu_p95_ms", "ms"),
            ("gpu_ms_p95", "ms"),
            ("upload_bytes_p95_light_frames", "By"),
            ("slow_frame_share:job", "1"),
            ("blur_pool_miss_rate", "1"),
            ("gpu_timing_coverage", "1"),
            ("rest_frames_idle", "{frame}"),
            ("layout_solves_per_layout_frame", ""),
            ("timer_early:interval_16ms", ""),
            ("dead_clicks", ""),
        ] {
            assert_eq!(unit_of(metric), unit, "{metric}");
        }
    }

    #[test]
    fn a_specific_row_comes_before_the_general_one() {
        for (at, guide) in GUIDES.iter().enumerate() {
            let hidden = GUIDES
                .iter()
                .take(at)
                .any(|earlier| guide.prefix.starts_with(earlier.prefix));
            assert!(!hidden, "{} is never reached", guide.prefix);
        }
    }

    #[test]
    fn what_keeps_growing_while_measuring_is_a_finding_and_noise_is_not() {
        let mib = 1024.0 * 1024.0;
        let since = super::super::metrics::Since {
            seconds: 30.0,
            frames: 300.0,
            cpu_seconds: 1.0,
            allocations: None,
            levels: vec![
                ("iron.reactive.nodes".to_owned(), 2000.0, 8000.0),
                ("iron.alloc.live".to_owned(), 100.0 * mib, 140.0 * mib),
                // Small next to what it was: noise.
                ("process.memory.usage".to_owned(), 900.0 * mib, 912.0 * mib),
                // Shrank.
                ("iron.cache.size".to_owned(), 50.0 * mib, 10.0 * mib),
            ],
        };
        let mut out = Vec::new();
        metric_rules(&MetricSet::default(), Some(&since), &mut out);
        let ids: Vec<&str> = out.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "stability.growth:iron.reactive.nodes",
                "stability.growth:iron.alloc.live"
            ]
        );
        let json = out
            .first()
            .map(finding_json)
            .unwrap_or(Json::Null)
            .to_text();
        assert!(json.contains("\"value\":6000"), "{json}");
        assert!(json.contains("expect_clean"), "{json}");
    }

    #[test]
    fn using_the_cpu_at_rest_is_a_finding_with_everything_to_fix_it() {
        let since = super::super::metrics::Since {
            seconds: 10.0,
            frames: 0.0,
            cpu_seconds: 1.0,
            allocations: None,
            levels: Vec::new(),
        };
        let mut out = Vec::new();
        metric_rules(&MetricSet::default(), Some(&since), &mut out);
        let found = out.iter().find(|f| f.id == "rest.cpu");
        let json = found.map(finding_json).unwrap_or(Json::Null).to_text();
        for part in [
            "\"value\":0.1",
            "\"threshold\":0.01",
            "handler.rs",
            "expect_rest",
        ] {
            assert!(json.contains(part), "{part} not in {json}");
        }
    }
}
