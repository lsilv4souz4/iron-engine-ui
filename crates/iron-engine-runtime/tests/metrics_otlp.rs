//! The metrics in the model of OpenTelemetry: what is counted, and the
//! payload a collector takes.
#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_runtime::guardian::{self, Cache, CacheUsage, Pressure};
use iron_engine_runtime::observe::{
    guardian_metrics, FrameRecord, Metric, MetricKind, MetricSet, MetricValue, ObserveConfig,
    Observer,
};
use std::sync::atomic::{AtomicU64, Ordering};

fn observer(frames: &[f64]) -> Observer {
    let o = Observer::new(ObserveConfig {
        enabled: true,
        ..ObserveConfig::default()
    });
    let mut at = 0.0;
    for ms in frames {
        o.frame(FrameRecord {
            start_ms: at,
            end_ms: at + ms,
            cpu_layout_ms: ms / 2.0,
            cpu_paint_ms: ms / 4.0,
            cpu_tick_ms: 0.0,
            submit_ms: None,
            present_ms: None,
            cause: "test",
        });
        at += 1000.0;
    }
    o
}

fn find<'a>(list: &'a [Metric], name: &str) -> &'a Metric {
    list.iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("no metric {name}"))
}

#[test]
fn a_histogram_counts_every_frame_since_the_start_in_seconds() {
    // More frames than the window of the observer keeps.
    let frames: Vec<f64> = (0..600)
        .map(|i| if i % 100 == 0 { 40.0 } else { 3.0 })
        .collect();
    let list = observer(&frames).metrics();
    let m = find(&list, "iron.frame.duration");
    assert_eq!((m.unit, m.kind), ("s", MetricKind::Histogram));
    let MetricValue::Histogram(h) = &m.points.first().unwrap().value else {
        panic!("not a histogram");
    };
    assert_eq!(h.count, 600);
    assert_eq!(h.buckets.iter().sum::<u64>(), 600);
    assert_eq!(h.buckets.len(), h.bounds.len() + 1);
    assert!((h.sum - frames.iter().sum::<f64>() / 1000.0).abs() < 1e-9);
    assert_eq!((h.min, h.max), (Some(0.003), Some(0.04)));
    assert_eq!(h.recent.p50, Some(0.003));
    assert!(h.bounds.windows(2).all(|w| w.first() < w.last()));
}

#[test]
fn a_named_duration_has_its_own_point_and_nothing_is_kept_while_off() {
    let o = observer(&[]);
    o.duration("window.show", 12.0);
    o.duration("window.show", 14.0);
    let list = o.metrics();
    let m = find(&list, "iron.operation.duration");
    assert_eq!(m.points.len(), 1);
    let off = Observer::new(ObserveConfig::default());
    off.duration("window.show", 12.0);
    assert!(off.metrics().is_empty(), "{:?}", off.metrics());
}

#[test]
fn the_payload_is_the_one_of_the_protocol() {
    let mut set = MetricSet::new([("service.name", "my \"app\"".to_owned())]);
    set.start_unix_ns = 1_544_712_660_000_000_000;
    set.time_unix_ns = 1_544_712_661_000_000_000;
    set.metrics = vec![
        Metric::new(
            "process.thread.count",
            "{thread}",
            MetricKind::UpDownCounter,
            "Threads",
        )
        .value(Some(7.0)),
        Metric::new("process.cpu.utilization", "1", MetricKind::Gauge, "Share")
            .point([("cpu.mode", "user".into())], Some(0.25))
            .point([("cpu.mode", "system".into())], None),
    ];
    assert_eq!(
        set.to_otlp_json(),
        concat!(
            r#"{"resourceMetrics":[{"resource":{"attributes":[{"key":"service.name","value":{"stringValue":"my \"app\""}}]},"#,
            r#""scopeMetrics":[{"scope":{"name":"iron-engine-runtime","version":""#,
            env!("CARGO_PKG_VERSION"),
            r#""},"metrics":[{"name":"process.thread.count","unit":"{thread}","description":"Threads","#,
            r#""sum":{"aggregationTemporality":2,"isMonotonic":false,"dataPoints":[{"attributes":[],"#,
            r#""startTimeUnixNano":"1544712660000000000","timeUnixNano":"1544712661000000000","asInt":"7"}]}},"#,
            r#"{"name":"process.cpu.utilization","unit":"1","description":"Share","gauge":{"dataPoints":[{"attributes":"#,
            r#"[{"key":"cpu.mode","value":{"stringValue":"user"}}],"timeUnixNano":"1544712661000000000","asDouble":0.25}]}}]}]}]}"#,
        )
    );
    set.metrics = observer(&[3.0]).metrics();
    let json = set.to_otlp_json();
    assert!(
        json.contains(r#""histogram":{"aggregationTemporality":2,"dataPoints":[{"#),
        "{json}"
    );
    assert!(
        json.contains(r#""bucketCounts":["0","0","0","0","0","1","#),
        "{json}"
    );
    assert!(json.contains(r#""count":"1""#), "{json}");
}

#[test]
fn scalars_name_attributes_and_percentiles() {
    let mut set = MetricSet::new([]);
    set.metrics = observer(&[2.0, 4.0, 6.0]).metrics();
    let names: Vec<String> = set.scalars().into_iter().map(|s| s.name).collect();
    for want in [
        "iron.frame.duration:p50",
        "iron.frame.phase.duration{iron.frame.phase=layout}:p95",
        "iron.frame.jank.count",
    ] {
        assert!(names.iter().any(|n| n == want), "{want} not in {names:?}");
    }
}

static HELD: AtomicU64 = AtomicU64::new(4096);
static TEST_CACHE: Cache = Cache::new(
    "test.cache",
    || CacheUsage {
        bytes: HELD.load(Ordering::SeqCst),
        budget_bytes: Some(8192),
        entries: 2,
        hits: Some(3),
        misses: Some(1),
        ..CacheUsage::default()
    },
    |_| HELD.swap(0, Ordering::SeqCst) as usize,
);
static BROKEN: Cache = Cache::new("test.broken", CacheUsage::default, |_| {
    panic!("broken cache")
});

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "a panic ends the wasm instance")]
fn caches_are_metrics_and_a_notice_empties_them_past_a_broken_one() {
    guardian::register_cache(&BROKEN);
    guardian::register_cache(&TEST_CACHE);
    guardian::register_cache(&TEST_CACHE);
    let of = |name: &str| {
        let set = MetricSet {
            metrics: guardian_metrics(),
            ..MetricSet::default()
        };
        set.scalars()
            .into_iter()
            .filter(|s| s.name == name)
            .map(|s| s.value)
            .collect::<Vec<_>>()
    };
    assert_eq!(of("iron.cache.size{iron.cache.name=test.cache}"), [4096.0]);
    assert_eq!(
        of("iron.cache.requests{iron.cache.name=test.cache,iron.cache.result=hit}"),
        [3.0]
    );
    assert_eq!(guardian::memory_pressure(Pressure::Critical), 4096);
    assert_eq!(of("iron.cache.size{iron.cache.name=test.cache}"), [0.0]);
    assert_eq!(of("iron.guardian.reclaimed"), [4096.0]);
    assert_eq!(of("iron.guardian.pressure.count"), [1.0]);
}

#[test]
fn a_layout_is_timed_by_part_and_a_frame_without_one_does_not_count() {
    let o = observer(&[3.0]);
    o.layout_parts([4.0, 8.0, 1.0, 0.5, 0.25]);
    o.layout_parts([0.0; 5]);
    let list = o.metrics();
    let m = find(&list, "iron.layout.part.duration");
    let parts: Vec<_> = m
        .points
        .iter()
        .map(|p| {
            let MetricValue::Histogram(h) = &p.value else {
                panic!("not a histogram");
            };
            (p.attributes[0].1.to_string(), h.count, h.sum)
        })
        .collect();
    let part = |name: &str, ms: f64| (name.to_owned(), 1, ms / 1000.0);
    assert_eq!(
        parts,
        [
            part("build", 4.0),
            part("solve", 8.0),
            part("geometry", 1.0),
            part("prepare", 0.5),
            part("boxes", 0.25)
        ]
    );
}
