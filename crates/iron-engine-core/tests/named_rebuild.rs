//! A view rebuilt with new named signals keeps their values.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::graph::{
    restore_named, restore_named_on_rebuild, snapshot_named, Signal,
};

#[test]
fn a_rebuilt_named_signal_starts_from_the_kept_value() {
    let typed = Signal::named("r27.title", String::new());
    typed.set("Ana".to_owned());
    let state = snapshot_named();
    // restore_named writes the live signal; the rebuilt one starts empty.
    restore_named(&state);
    let rebuilt = Signal::named("r27.title", String::new());
    assert_eq!(rebuilt.get(), "");
    // restore_named_on_rebuild: the next creation takes the kept value.
    rebuilt.set("Ana Lima".to_owned());
    let state = snapshot_named();
    restore_named_on_rebuild(&state);
    let rebuilt = Signal::named("r27.title", String::new());
    assert_eq!(rebuilt.get(), "Ana Lima");
}
