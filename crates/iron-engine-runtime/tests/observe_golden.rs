//! Golden test: the same recorded sequence must give the same snapshot, JSON,
//! Chrome trace and issue notifications, whatever the internal layout.
#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_runtime::observe::*;
use std::sync::{Arc, Mutex};

fn fnv(h: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *h ^= u64::from(*b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn run() -> (u64, usize, usize) {
    let o = Observer::new(ObserveConfig {
        enabled: true,
        tracing: true,
        logical_cores: 4,
        sample_history: 64,
        ring_capacity: 300,
        ..ObserveConfig::default()
    });
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let s2 = seen.clone();
    let id = o.on_issue(move |i| s2.lock().unwrap().push(format!("{}|{}", i.code, i.message)));
    let s3 = seen.clone();
    o.on_issue(move |i| s3.lock().unwrap().push(format!("B{}", i.at_ms)));
    for i in 0..600u32 {
        let t = f64::from(i) * 16.0;
        match i % 7 {
            0..=2 => {
                let d = if i % 50 == 0 {
                    90.0
                } else {
                    6.0 + f64::from(i % 11)
                };
                o.frame(FrameRecord {
                    start_ms: t,
                    end_ms: t + d,
                    cpu_layout_ms: 2.0,
                    cpu_paint_ms: 3.0,
                    cpu_tick_ms: 1.0,
                    submit_ms: Some(t + 8.5),
                    present_ms: Some(t + 9.0),
                    cause: if i % 2 == 0 { "animation" } else { "input" },
                });
            }
            3 => o.action(ActionRecord {
                kind: "click",
                received_ms: t,
                handled_ms: t + 1.0,
                frame_submitted_ms: Some(t + 4.0),
                presented_ms: Some(t + if i % 40 == 3 { 300.0 } else { 6.0 }),
                ..ActionRecord::default()
            }),
            4 => o.queue(QueueSample {
                name: if i % 2 == 0 { "main" } else { "io" },
                now_ms: t,
                depth: (i % 13) as usize,
                capacity: Some(12),
                enqueued_total: u64::from(i),
                completed_total: u64::from(i / 30),
                dropped_total: u64::from(i / 200),
                panicked_total: u64::from(i / 400),
                max_workers: 2,
                ..QueueSample::default()
            }),
            5 => {
                o.job("work", "main", 1, t, t + f64::from(i % 90), 0.5);
                o.timer("ui", f64::from(i % 40));
            }
            _ => {
                o.span("main", "span", 2, t, t + 3.0);
                o.instant("cat", "mark", 3, t);
                o.drain(t, 2, 1, 4.0);
                o.sample_process(t, Some(t * 0.95), Some(1 << 20), Some(8));
                o.sample_gpu(t, Some(5.0), Some(1000 + u64::from(i) * 10), Some(1500));
                o.log(
                    t,
                    if i % 20 == 6 {
                        Severity::Error
                    } else {
                        Severity::Info
                    },
                    "t",
                    format!("m{i}"),
                );
            }
        }
        if i == 300 {
            assert!(o.unsubscribe(id));
        }
    }
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    fnv(&mut h, o.to_json().as_bytes());
    fnv(&mut h, o.to_chrome_trace().as_bytes());
    let seen = seen.lock().unwrap();
    for m in seen.iter() {
        fnv(&mut h, m.as_bytes());
    }
    (h, seen.len(), o.snapshot().issues.len())
}

#[test]
fn recorded_sequence_gives_the_same_exports() {
    let a = run();
    assert_eq!(a, run(), "the run must be deterministic");
    println!("GOLDEN {a:?}");
    assert_eq!(a, GOLDEN);
}

const GOLDEN: (u64, usize, usize) = (14_229_025_556_450_943_958, 85, 56);
