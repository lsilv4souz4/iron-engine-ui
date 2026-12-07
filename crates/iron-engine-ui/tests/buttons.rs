//! Integration tests: buttons. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "buttons/button_group.rs"]
mod button_group;
#[path = "buttons/buttons_fab.rs"]
mod buttons_fab;
#[path = "buttons/full_width.rs"]
mod full_width;
#[path = "buttons/r82_icons.rs"]
mod r82_icons;
#[path = "buttons/retained_layout.rs"]
mod retained_layout;
#[path = "buttons/segmented.rs"]
mod segmented;
#[path = "buttons/split.rs"]
mod split;
#[path = "buttons/state_layers.rs"]
mod state_layers;
#[path = "buttons/toggle.rs"]
mod toggle;
