//! Integration tests: image. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "image/decode_perf.rs"]
mod decode_perf;
#[path = "image/density.rs"]
mod density;
#[path = "image/image_widget.rs"]
mod image_widget;
