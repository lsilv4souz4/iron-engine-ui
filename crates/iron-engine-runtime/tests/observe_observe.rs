//! Integration tests for the observer.
#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]
// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_runtime::observe::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn on() -> Observer {
    Observer::new(ObserveConfig {
        enabled: true,
        tracing: true,
        logical_cores: 4,
        ..ObserveConfig::default()
    })
}

fn frame(start: f64, end: f64) -> FrameRecord {
    FrameRecord {
        start_ms: start,
        end_ms: end,
        cause: "input",
        ..FrameRecord::default()
    }
}

fn count(o: &Observer, code: &str) -> usize {
    o.snapshot()
        .issues
        .iter()
        .filter(|i| i.code == code)
        .count()
}

fn q(name: &'static str, now: f64) -> QueueSample {
    QueueSample {
        name,
        now_ms: now,
        ..QueueSample::default()
    }
}

#[test]
fn disabled_records_nothing() {
    let o = Observer::new(ObserveConfig::default());
    assert!(!o.is_enabled());
    o.frame(frame(0.0, 100.0));
    o.sample_process(0.0, Some(0.0), Some(1), Some(1));
    o.queue(q("main", 0.0));
    o.log(0.0, Severity::Critical, "t", "x".into());
    o.span("main", "s", 1, 0.0, 500.0);
    let s = o.snapshot();
    assert_eq!(s.frames, 0);
    assert!(s.queues.is_empty() && s.issues.is_empty() && s.logs.is_empty());
    assert!(s.rss_bytes.is_none());
    assert!(!o.to_chrome_trace().contains("\"ph\":\"X\""));
}

#[test]
fn cpu_math() {
    let o = on();
    o.sample_process(0.0, Some(0.0), Some(1000), Some(8));
    assert!(o.snapshot().cpu_percent_process.is_none());
    o.sample_process(100.0, Some(50.0), None, None);
    let s = o.snapshot();
    assert!((s.cpu_percent_of_one_core.unwrap() - 50.0).abs() < 1e-9);
    assert!((s.cpu_percent_process.unwrap() - 12.5).abs() < 1e-9);
    assert!((s.cores_in_use_estimate.unwrap() - 0.5).abs() < 1e-9);
    assert_eq!(
        (s.logical_cores, s.rss_bytes, s.threads),
        (4, Some(1000), Some(8))
    );
}

#[test]
fn gpu_busy_estimate() {
    let o = on();
    for i in 0..3 {
        o.sample_gpu(f64::from(i) * 100.0, Some(5.0), Some(10), Some(100));
    }
    let s = o.snapshot();
    assert!((s.gpu_busy_percent.unwrap() - 5.0).abs() < 1e-9);
    assert_eq!(s.gpu_frame_ms_p50, Some(5.0));
    assert_eq!(s.gpu_budget_bytes, Some(100));
}

#[test]
fn percentiles_values() {
    let o = on();
    for i in 1..=100 {
        o.timer("t", 0.0);
        o.frame(frame(0.0, f64::from(i)));
    }
    let p = o.snapshot().frame_ms;
    assert_eq!(p.count, 100);
    assert_eq!(p.p50, Some(50.0));
    assert_eq!(p.p95, Some(95.0));
    assert_eq!(p.p99, Some(99.0));
    assert_eq!(p.max, Some(100.0));
}

#[test]
fn history_is_bounded() {
    let o = Observer::new(ObserveConfig {
        enabled: true,
        sample_history: 10,
        ..ObserveConfig::default()
    });
    for i in 0..100 {
        o.frame(frame(0.0, f64::from(i)));
    }
    let s = o.snapshot();
    assert_eq!(s.frame_history.len(), 10);
    assert_eq!(s.frames, 100);
}

#[test]
fn jank_fires_and_is_rate_limited() {
    let o = on();
    o.frame(frame(0.0, 50.0));
    o.frame(frame(100.0, 150.0));
    assert_eq!(count(&o, "jank"), 1);
    o.frame(frame(1100.0, 1150.0));
    assert_eq!(count(&o, "jank"), 2);
    assert_eq!(o.snapshot().jank_frames, 3);
}

#[test]
fn long_task_on_main_only() {
    let o = on();
    o.job("io-job", "io", 2, 0.0, 200.0, 0.0);
    assert_eq!(count(&o, "long_task"), 0);
    o.job("layout", "main", 1, 0.0, 60.0, 1.0);
    assert_eq!(count(&o, "long_task"), 1);
    o.drain(5000.0, 3, 0, 80.0);
    o.span("main", "x", 1, 9000.0, 9100.0);
    assert_eq!(count(&o, "long_task"), 3);
    let d = o.snapshot().drains;
    assert_eq!((d.count, d.ran_total), (1, 3));
}

#[test]
fn queue_stall_detection() {
    let o = on();
    let mut s = q("io", 0.0);
    s.depth = 5;
    s.completed_total = 10;
    o.queue(s.clone());
    s.now_ms = 500.0;
    o.queue(s.clone());
    assert_eq!(count(&o, "queue_stall"), 0);
    s.now_ms = 1500.0;
    o.queue(s.clone());
    assert_eq!(count(&o, "queue_stall"), 1);
    let snap = o.snapshot();
    assert!(snap.queues[0].stalled);
    assert_eq!(snap.queues[0].status, Health::Bad);
    assert_eq!(snap.health, Health::Bad);
    // progress clears it
    s.now_ms = 1600.0;
    s.completed_total = 11;
    o.queue(s);
    assert!(!o.snapshot().queues[0].stalled);
}

#[test]
fn queue_saturation_drops_and_panics() {
    let o = on();
    let mut s = q("compute", 0.0);
    s.depth = 9;
    s.capacity = Some(10);
    s.enqueued_total = 9;
    o.queue(s.clone());
    assert_eq!(count(&o, "queue_saturated"), 1);
    s.now_ms = 10.0;
    s.dropped_total = 2;
    s.panicked_total = 1;
    s.depth = 0;
    o.queue(s);
    assert_eq!(count(&o, "queue_drops"), 1);
    assert_eq!(count(&o, "worker_panic"), 1);
    assert_eq!(o.snapshot().queues[0].panicked, 1);
}

#[test]
fn input_latency_and_timer() {
    let o = on();
    o.action(ActionRecord {
        kind: "click",
        received_ms: 0.0,
        handled_ms: 5.0,
        frame_submitted_ms: Some(20.0),
        presented_ms: Some(150.0),
        ..ActionRecord::default()
    });
    o.action(ActionRecord {
        kind: "key",
        received_ms: 200.0,
        presented_ms: Some(210.0),
        ..ActionRecord::default()
    });
    assert_eq!(count(&o, "input_latency"), 1);
    let s = o.snapshot();
    assert_eq!(s.actions, 2);
    assert_eq!(s.time_between_actions_ms.p50, Some(200.0));
    assert_eq!(s.action_latency_ms.max, Some(150.0));
    o.timer("raf", 20.0);
    assert_eq!(count(&o, "timer_late"), 1);
    assert_eq!(o.snapshot().timers_late_ms.count, 1);
}

/// One action followed by stage: each stretch of the way is told apart, the
/// slowest is named in the issue, and the stages a host does not know stay
/// unknown instead of zero.
#[test]
fn an_action_is_followed_to_the_screen_by_stage() {
    let o = on();
    // A frame was being built from 80 to 96 when the system generated the
    // event at 90; the app received it at 100.
    o.frame(frame(80.0, 96.0));
    o.action(ActionRecord {
        kind: "click",
        system_ms: Some(90.0),
        received_ms: 100.0,
        handled_ms: 103.0,
        frame_start_ms: Some(110.0),
        cpu_layout_ms: 120.0,
        cpu_paint_ms: 5.0,
        frame_submitted_ms: Some(240.0),
        presented_ms: Some(250.0),
        present_source: PresentSource::RefreshEstimate,
        actions_in_frame: 3,
    });
    let all = o.input_latencies();
    let [click] = all.as_slice() else {
        panic!("{all:?}");
    };
    assert_eq!(
        click.stages_ms,
        [
            Some(10.0),
            Some(3.0),
            Some(7.0),
            Some(120.0),
            Some(5.0),
            Some(5.0),
            Some(10.0)
        ]
    );
    assert_eq!(click.latency_ms, 150.0);
    assert_eq!(click.slowest(), Some((InputStage::Layout, 120.0)));
    assert!(click.mid_frame);
    assert_eq!(click.present_source, PresentSource::RefreshEstimate);
    let issue = o.snapshot().issues;
    let said = issue.iter().find(|i| i.code == "input_latency");
    assert!(
        said.is_some_and(|i| i.message.contains("120.0 ms of it in layout")),
        "{said:?}"
    );

    // A host that knows only when it received the action and when the frame
    // went to the GPU: one stage, and the latency ends at the submit.
    o.action(ActionRecord {
        kind: "key",
        received_ms: 300.0,
        handled_ms: 301.0,
        frame_submitted_ms: Some(310.0),
        ..ActionRecord::default()
    });
    let all = o.input_latencies();
    let key = all.last().unwrap();
    assert_eq!(
        key.stages_ms,
        [None, Some(1.0), None, None, None, None, None]
    );
    assert_eq!(key.present_source, PresentSource::Submit);
    assert!(!key.mid_frame);
    assert_eq!(key.actions_in_frame, 1);

    let set = MetricSet {
        metrics: o.metrics(),
        ..MetricSet::default()
    };
    let scalars = set.scalars();
    let value = |name: &str| scalars.iter().find(|s| s.name == name).map(|s| s.value);
    assert_eq!(
        value("iron.input.stage.duration{iron.input.stage=layout}:max"),
        Some(0.12)
    );
    assert_eq!(
        value("iron.input.stage.duration{iron.input.stage=handle}:max"),
        Some(0.003)
    );
    assert_eq!(
        value("iron.input.kind.latency{iron.input.kind=click}:max"),
        Some(0.15)
    );
    assert_eq!(value("iron.input.shared_frame.count"), Some(2.0));
    assert_eq!(value("iron.input.mid_frame.count"), Some(1.0));
}

#[test]
fn gpu_memory_checks() {
    let o = Observer::new(ObserveConfig {
        enabled: true,
        thresholds: Thresholds {
            gpu_memory_growth_frames: 10,
            ..Thresholds::default()
        },
        ..ObserveConfig::default()
    });
    for i in 0..10u64 {
        o.sample_gpu(i as f64, None, Some(1000 + i * 30), None);
    }
    assert_eq!(count(&o, "gpu_memory_growth"), 1);
    o.sample_gpu(5000.0, None, Some(950), Some(1000));
    assert_eq!(count(&o, "gpu_over_budget"), 1);
}

#[test]
fn cpu_saturation_needs_three_samples() {
    let o = on();
    o.sample_process(0.0, Some(0.0), None, None);
    for i in 1..=3 {
        o.sample_process(f64::from(i) * 100.0, Some(f64::from(i) * 400.0), None, None);
        assert_eq!(count(&o, "cpu_saturation"), usize::from(i == 3));
    }
}

#[test]
fn frame_pacing() {
    let o = on();
    for i in 0..40 {
        o.frame(frame(f64::from(i) * 20.0, f64::from(i) * 20.0 + 10.0));
    }
    assert_eq!(count(&o, "frame_pacing"), 0);
    o.frame(frame(5000.0, 5040.0));
    o.frame(frame(5100.0, 5140.0));
    o.frame(frame(5200.0, 5240.0));
    assert!(count(&o, "frame_pacing") >= 1);
}

/// An app at rest draws only when something
/// changes, and the first frame after idle costs more than the frames of a
/// run. Those sparse frames are not a rhythm: no `frame_pacing`.
#[test]
fn frames_after_idle_do_not_count_as_uneven_pacing() {
    let o = on();
    // A run of cheap frames, then sparse frames a second apart, some heavy.
    for i in 0..40 {
        o.frame(frame(f64::from(i) * 16.0, f64::from(i) * 16.0 + 4.0));
    }
    for i in 0..60 {
        let start = 10_000.0 + f64::from(i) * 1000.0;
        let cost = if i % 3 == 0 { 40.0 } else { 3.0 };
        o.frame(frame(start, start + cost));
    }
    assert_eq!(count(&o, "frame_pacing"), 0);
    // A continuous run with spikes still is uneven.
    for i in 0..40 {
        let start = 100_000.0 + f64::from(i) * 16.0;
        let cost = if i % 10 == 0 { 15.0 } else { 3.0 };
        o.frame(frame(start, start + cost));
    }
    assert!(count(&o, "frame_pacing") >= 1);
}

#[test]
fn chrome_trace_shape() {
    let o = on();
    o.frame(frame(1.0, 11.0));
    o.job("work", "io", 7, 2.0, 12.0, 0.5);
    o.instant("ui", "click", 0, 3.0);
    o.sample_process(0.0, Some(0.0), None, None);
    o.sample_process(10.0, Some(5.0), None, None);
    let mut s = q("main", 4.0);
    s.depth = 3;
    o.queue(s);
    let t = o.to_chrome_trace();
    assert!(t.starts_with("{\"traceEvents\":["));
    for needle in [
        "\"ph\":\"X\"",
        "\"ph\":\"i\"",
        "\"ph\":\"C\"",
        "\"ph\":\"M\"",
        "\"dur\":10000",
        "\"ts\":2000",
        "\"tid\":7",
    ] {
        assert!(t.contains(needle), "missing {needle} in {t}");
    }
    assert_eq!(t.matches('{').count(), t.matches('}').count());
    assert_eq!(t.matches('[').count(), t.matches(']').count());
}

#[test]
fn json_schema_and_escaping() {
    let o = on();
    o.log(
        1.0,
        Severity::Info,
        "t",
        "quote \" backslash \\ newline \n".into(),
    );
    let j = o.to_json();
    assert!(j.contains("\"schema\":\"iron-observe/1\""));
    assert!(j.contains("quote \\\" backslash \\\\ newline \\n"));
    assert_eq!(j.matches('{').count(), j.matches('}').count());
}

#[test]
fn error_log_becomes_issue() {
    let o = on();
    o.log(1.0, Severity::Warn, "net", "meh".into());
    assert!(o.snapshot().issues.is_empty());
    o.log(2.0, Severity::Error, "net", "boom".into());
    let s = o.snapshot();
    assert_eq!(s.logs.len(), 2);
    assert_eq!(s.issues.len(), 1);
    assert_eq!(s.issues[0].area, Area::Log);
    assert!(s.issue_counts.contains(&(Severity::Error, 1)));
}

#[test]
fn callbacks_and_unsubscribe() {
    let o = on();
    let hits = Arc::new(AtomicUsize::new(0));
    let h = hits.clone();
    let id = o.on_issue(move |_| {
        h.fetch_add(1, Ordering::SeqCst);
    });
    let mk = |at| Issue {
        at_ms: at,
        severity: Severity::Warn,
        area: Area::Other,
        code: "x",
        message: String::new(),
    };
    o.issue(mk(0.0));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(o.unsubscribe(id));
    assert!(!o.unsubscribe(id));
    o.issue(mk(1.0));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[test]
fn callback_may_reenter_observer() {
    let o = on();
    let o2 = o.clone();
    o.on_issue(move |_| {
        let _ = o2.snapshot();
    });
    o.issue(Issue {
        at_ms: 0.0,
        severity: Severity::Error,
        area: Area::Other,
        code: "y",
        message: String::new(),
    });
}

#[test]
fn reset_clears() {
    let o = on();
    o.frame(frame(0.0, 100.0));
    o.reset();
    let s = o.snapshot();
    assert_eq!((s.frames, s.issues.len()), (0, 0));
    assert!(o.is_enabled());
}

#[test]
fn threads_record_concurrently() {
    let o = on();
    let handles: Vec<_> = (0..4)
        .map(|t| {
            let o = o.clone();
            std::thread::spawn(move || {
                for i in 0..250 {
                    let s = f64::from(i);
                    o.frame(frame(s, s + 5.0));
                    o.job("j", "io", t, s, s + 1.0, 0.0);
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    let s = o.snapshot();
    assert_eq!(s.frames, 1000);
    assert_eq!(s.queues[0].job_ms.count, 240);
}

#[test]
fn global_is_shared() {
    assert!(std::ptr::eq(global(), global()));
}

#[test]
fn now_ms_is_non_decreasing() {
    let a = iron_engine_runtime::observe::now_ms();
    let b = iron_engine_runtime::observe::now_ms();
    assert!(b >= a);
    assert!(a >= 0.0);
}

#[test]
fn gpu_memory_parts_reach_snapshot_and_json() {
    let o = on();
    assert_eq!(o.snapshot().gpu_memory_parts, None);
    let parts = iron_engine_runtime::observe::GpuMemoryParts {
        app_textures: 1,
        offscreen_targets: 2,
        glyph_atlas: 3,
        buffers: 4,
    };
    o.sample_gpu_memory_parts(parts);
    let s = o.snapshot();
    assert_eq!(s.gpu_memory_parts, Some(parts));
    assert!(o.to_json().contains(
        "\"gpu_memory_parts\":{\"app_textures\":1,\"offscreen_targets\":2,\"glyph_atlas\":3,\"buffers\":4}"
    ));
}

/// Each frame's CPU phases (layout, paint, tick) reach the snapshot as
/// percentiles and the JSON, so a profile says where a slow frame went.
#[test]
fn frame_phases_reach_the_snapshot() {
    let o = on();
    for i in 0..10 {
        let start = f64::from(i) * 20.0;
        o.frame(FrameRecord {
            cpu_layout_ms: 3.0,
            cpu_paint_ms: 2.0,
            cpu_tick_ms: 0.5,
            ..frame(start, start + 8.0)
        });
    }
    let s = o.snapshot();
    assert_eq!(s.layout_ms.p50, Some(3.0));
    assert_eq!(s.paint_ms.p50, Some(2.0));
    assert_eq!(s.tick_ms.p50, Some(0.5));
    let json = o.to_json();
    assert!(json.contains("\"layout_ms\":{"), "{json}");
    assert!(json.contains("\"paint_ms\":{"), "{json}");
}

#[test]
fn json_escapes_the_line_separators_that_break_javascript() {
    let o = on();
    o.log(0.0, Severity::Info, "t", "a\u{2028}b\u{2029}c\u{1}".into());
    let j = o.to_json();
    assert!(j.contains(r"a\u2028b\u2029c\u0001"), "{j}");
    assert!(!j.contains('\u{2028}') && !j.contains('\u{2029}'));
}
