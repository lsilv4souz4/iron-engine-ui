//! Integration tests: navigation. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "navigation/badges.rs"]
mod badges;
#[path = "navigation/bar_rail_drawer.rs"]
mod bar_rail_drawer;
#[path = "navigation/breadcrumb.rs"]
mod breadcrumb;
#[path = "navigation/nav_core.rs"]
mod nav_core;
#[path = "navigation/rail_compact.rs"]
mod rail_compact;
#[path = "navigation/retained_layout.rs"]
mod retained_layout;
#[path = "navigation/rtl.rs"]
mod rtl;
#[path = "navigation/stepper.rs"]
mod stepper;
#[path = "navigation/tab_editor.rs"]
mod tab_editor;
#[path = "navigation/tab_panels.rs"]
mod tab_panels;
#[path = "navigation/tab_targets.rs"]
mod tab_targets;
#[path = "navigation/toolbar.rs"]
mod toolbar;
