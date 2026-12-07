//! Integration tests: app style. Modules: the guard against fixed style literals.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

#[cfg(not(target_arch = "wasm32"))]
#[path = "style/no_style_literals.rs"]
mod no_style_literals;
#[path = "style/order.rs"]
mod order;
#[path = "style/scope_geometry.rs"]
mod scope_geometry;
#[cfg(not(target_arch = "wasm32"))]
#[path = "support/source.rs"]
mod source;
mod support;
