//! Clock installation tests. Kept in their own file so the process-wide clock
//! is set in a process that no other test uses.
#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_runtime::observe::{now_ms, set_clock};

fn fixed() -> f64 {
    42.0
}

fn other() -> f64 {
    7.0
}

#[test]
fn set_clock_first_install_wins() {
    assert!(set_clock(fixed));
    assert!(!set_clock(other));
    assert_eq!(now_ms(), 42.0);
    assert_eq!(now_ms(), 42.0);
}
