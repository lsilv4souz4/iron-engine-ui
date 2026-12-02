//! Integration tests: layout. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "layout/accordion.rs"]
mod accordion;
#[path = "layout/card_surface.rs"]
mod card_surface;
#[path = "layout/css_grid.rs"]
mod css_grid;
#[path = "layout/flexbox_components.rs"]
mod flexbox_components;
#[path = "layout/motion.rs"]
mod motion;
#[path = "layout/overflow_scroll.rs"]
mod overflow_scroll;
#[path = "layout/panel.rs"]
mod panel;
// Property test: proptest does not build for wasm32.
#[cfg(not(target_arch = "wasm32"))]
#[path = "layout/property_flex.rs"]
mod property_flex;
#[path = "layout/r37_text_max_content.rs"]
mod r37_text_max_content;
#[cfg(all(
    feature = "docking",
    feature = "components-data",
    feature = "components-media"
))]
#[path = "layout/size_classes.rs"]
mod size_classes;
#[path = "layout/split_pane.rs"]
mod split_pane;
#[path = "layout/transforms.rs"]
mod transforms;
#[path = "layout/utilities.rs"]
mod utilities;
#[path = "layout/web_engines.rs"]
mod web_engines;
