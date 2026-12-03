//! Per-frame reactive counters (writes, runs, flush time).
#![allow(clippy::unwrap_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::diagnostics::{ReactiveWork, UiDiagnostics};
use iron_engine_core::core::graph::{set_timing, stats, timing, Effect, Signal};

#[test]
fn writes_count_only_when_someone_depends_on_them() {
    let before = stats();
    let lonely = Signal::new(0);
    lonely.set(1);
    assert_eq!(stats().since(before).writes, 0, "nobody observes it");
    let watched = Signal::new(0);
    let _e = Effect::new(move || {
        watched.get();
    });
    let before = stats();
    watched.set(1);
    watched.update(|v| *v += 1);
    watched.notify();
    let delta = stats().since(before);
    assert_eq!(delta.writes, 3);
    assert_eq!(delta.effect_runs, 3);
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "no host clock is installed in a wasm32 test; the default clock reads zero"
)]
fn flush_time_is_measured_only_with_timing_on() {
    let s = Signal::new(0_u64);
    let _e = Effect::new(move || {
        let mut x = s.get();
        for i in 0..2000 {
            x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(i));
        }
        std::hint::black_box(x);
    });
    set_timing(false);
    let before = stats();
    s.set(1);
    assert_eq!(stats().since(before).flush_ns, 0);
    set_timing(true);
    assert!(timing());
    let before = stats();
    for v in 2..50 {
        s.set(v);
    }
    assert!(stats().since(before).flush_ns > 0);
    set_timing(false);
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "no host clock is installed in a wasm32 test; the default clock reads zero"
)]
fn frame_counters_carry_the_reactive_work_and_turn_timing_on() {
    set_timing(false);
    let diagnostics = UiDiagnostics::new(8);
    let s = Signal::new(0);
    let _e = Effect::new(move || {
        s.get();
    });
    let start = diagnostics.frame_counters();
    assert!(timing(), "asking for frame counters turns graph timing on");
    s.set(1);
    let frame = diagnostics.frame_counters().since(start);
    let delta = frame.work.reactive;
    assert_eq!(delta.writes, 1);
    assert_eq!(delta.effect_runs, 1);
    assert!(frame.reactive_ns > 0, "the flush was timed");
    // A frame with no write: nothing moves.
    let idle = diagnostics.frame_counters();
    assert_eq!(
        diagnostics.frame_counters().since(idle).work.reactive,
        ReactiveWork::default()
    );
    set_timing(false);
}
