//! The process clock can be frozen, moved by hand and resumed
//! (its own test binary: the control is process-wide).

// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_runtime::conductor::{
    advance_time, clock_now, freeze_time, resume_time, time_controlled, time_frozen,
};
use std::time::Duration;

fn spin(ms: u64) {
    let start = clock_now();
    while clock_now() < start + Duration::from_millis(ms) {
        std::hint::spin_loop();
    }
}

#[test]
fn frozen_time_stands_still_moves_by_hand_and_resumes_without_a_jump() {
    let before = clock_now();
    spin(5);
    assert!(clock_now() > before, "time runs");
    freeze_time();
    assert!(time_frozen());
    let frozen = clock_now();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(clock_now(), frozen, "frozen time stands still");
    advance_time(Duration::from_secs(2));
    assert_eq!(clock_now(), frozen + Duration::from_secs(2));
    assert!(time_controlled());
    resume_time();
    assert!(!time_frozen());
    let resumed = clock_now();
    assert!(resumed >= frozen + Duration::from_secs(2));
    assert!(
        resumed < frozen + Duration::from_secs(2) + Duration::from_millis(20),
        "no jump"
    );
    spin(5);
    assert!(clock_now() > resumed, "time runs again");
}
