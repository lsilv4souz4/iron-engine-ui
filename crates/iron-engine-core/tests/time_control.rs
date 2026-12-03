//! `iron_engine_core::time::Instant` follows the conductor's clock while
//! a test controls it (its own binary: the control is process-wide).

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::time::{Duration, Instant};

#[test]
fn controlled_time_follows_the_conductor_and_never_goes_back() {
    let before = Instant::now();
    iron_engine_runtime::conductor::freeze_time();
    let frozen = Instant::now();
    assert!(frozen >= before);
    assert_eq!(Instant::now(), frozen);
    iron_engine_runtime::conductor::advance_time(Duration::from_millis(500));
    assert_eq!(Instant::now(), frozen + Duration::from_millis(500));
    iron_engine_runtime::conductor::resume_time();
    assert!(Instant::now() >= frozen + Duration::from_millis(500));
}
