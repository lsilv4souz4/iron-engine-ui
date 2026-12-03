//! Without a clock of its own, the observer reads the process
//! clock of the conductor, so its stamps share one time base with the timers
//! and follow the same control (its own test binary: the control is
//! process-wide, and no observer clock may be installed here).

// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_runtime::conductor::{advance_time, clock_now, freeze_time, resume_time};
use iron_engine_runtime::observe::now_ms;
use std::time::Duration;

fn ms(at: Duration) -> f64 {
    at.as_secs_f64() * 1000.0
}

#[test]
fn the_observer_clock_is_the_conductor_clock_and_follows_its_control() {
    // One time base: the two readings bracket each other.
    let before = clock_now();
    let observed = now_ms();
    let after = clock_now();
    assert!(ms(before) <= observed && observed <= ms(after));

    freeze_time();
    let frozen = now_ms();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(
        now_ms(),
        frozen,
        "frozen time stands still for the observer"
    );
    assert_eq!(frozen, ms(clock_now()));
    advance_time(Duration::from_millis(250));
    assert!((now_ms() - frozen - 250.0).abs() < 1e-6, "moved by hand");
    resume_time();
    // The same tolerance as above: `frozen + 250.0` is a sum of two
    // rounded numbers and may land a hair above the clock's own value.
    assert!(now_ms() >= frozen + 250.0 - 1e-6);
}
