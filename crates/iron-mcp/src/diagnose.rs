//! `diagnose`: what is wrong with the app now, written for a program that will
//! fix it. Each finding has the number that shows it, the limit it crossed,
//! where in the engine's source the cause usually is, the tools that narrow it
//! down and the check that proves the fix. A child module of `server`.

use super::{McpHost, McpServer};
use crate::json::Json;
use iron_engine_runtime::observe::MetricSet;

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
        look: &["inspect_idle {\"action\":\"start\"}", "inspect_idle {\"action\":\"stop\"}", "animation_list"],
        verify: "inspect_idle {\"action\":\"stop\",\"expect_rest\":true}",
    },
    Guide {
        prefix: "perf.hover",
        places: &["crates/iron-host-winit/src/app/input.rs", "crates/iron-engine-core/src/core/interaction"],
        look: &["hover", "inspect_idle {\"action\":\"stop\"}"],
        verify: "inspect_idle {\"action\":\"stop\",\"expect_rest\":true}",
    },
    Guide {
        prefix: "perf.layout",
        places: &["crates/iron-engine-core/src/layout/engine.rs"],
        look: &["read_metrics {\"filter\":\"iron.work\"}"],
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
        prefix: "stability.",
        places: &["crates/iron-host-winit/src/app/handler.rs"],
        look: &["read_logs", "read_faults"],
        verify: "diagnose",
    },
    Guide {
        prefix: "observe.queue",
        places: &["crates/iron-engine-runtime/src/conductor"],
        look: &["read_metrics {\"filter\":\"iron.queue\"}", "observe_trace"],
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
        look: &["guardian_report", "read_logs"],
        verify: "guardian_report",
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
/// Allocations of a frame from which reuse is worth a look.
const FRAME_ALLOCATIONS: f64 = 300.0;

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
            "A component panicked and was replaced by a fallback; guardian_report names it.".into(),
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
                metric: f.metric,
                value: f.value,
                unit: "",
                threshold: f.threshold,
                what: f.suggestion,
            });
        }
        observer_issues(&mut found);
        metric_rules(&set, self.since_start(&set).as_ref(), &mut found);
        if args.get("include_info").and_then(Json::as_bool) != Some(true) {
            found.retain(|f| rank(f.severity) < 3);
        }
        found.sort_by_key(|f| rank(f.severity));
        // What could not be judged is said: an empty list is not a pass then.
        let mut not_measured = Vec::new();
        if !iron_engine_runtime::observe::global().is_enabled() {
            not_measured.push(Json::str(
                "frames, input and queues: recording is off (compare_metrics action start, or observe_control enabled: true)",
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
    fn using_the_cpu_at_rest_is_a_finding_with_everything_to_fix_it() {
        let since = super::super::metrics::Since {
            seconds: 10.0,
            frames: 0.0,
            cpu_seconds: 1.0,
            allocations: None,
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
