//! The platform-neutral WebView contract must not depend on the widget
//! crate. The `security` feature used to pull `iron-components` (all the
//! widgets) for one `From` impl; the profile models now live in
//! `iron-security`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

#[test]
fn the_contract_does_not_depend_on_the_widgets() {
    let manifest = include_str!("../Cargo.toml");
    let offenders: Vec<&str> = manifest
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter(|line| line.contains("iron-components") || line.contains("iron-engine-ui"))
        .collect();
    assert!(offenders.is_empty(), "{offenders:#?}");
}
