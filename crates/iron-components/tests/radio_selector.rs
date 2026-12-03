//! A radio group wakes only the two radios whose answer changed.
#![allow(clippy::unwrap_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::widgets::{Md3RadioButton, RadioGroupController};
use iron_engine_core::core::graph::stats;

#[test]
fn selecting_in_a_group_wakes_two_radios_not_all() {
    let group = RadioGroupController::new(Some(0));
    let radios: Vec<Md3RadioButton> = (0..20)
        .map(|i| Md3RadioButton::new(format!("Option {i}")).in_group(&group, i))
        .collect();
    let before = stats();
    group.select(Some(7));
    let runs = stats().since(before).effect_runs;
    // The selector's watcher plus the old and the new radio.
    assert!(runs <= 3, "{runs} effects ran for one selection change");
    assert!(radios[7].is_selected());
    assert!(!radios[0].is_selected());
    // Re-selecting the same radio wakes no radio.
    let before = stats();
    group.select(Some(7));
    assert!(stats().since(before).effect_runs <= 1);
}
