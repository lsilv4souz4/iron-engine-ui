//! Integration tests: a11y. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[cfg(all(feature = "docking", feature = "components-data"))]
#[path = "a11y/finger_areas.rs"]
mod finger_areas;
#[path = "a11y/focus_glide.rs"]
mod focus_glide;
#[path = "a11y/focus_ring_frame.rs"]
mod focus_ring_frame;
#[path = "a11y/focus_ring_geometry.rs"]
mod focus_ring_geometry;
#[path = "a11y/focus_ring_geometry_2.rs"]
mod focus_ring_geometry_2;
#[path = "a11y/focus_ring_virtual.rs"]
mod focus_ring_virtual;
#[path = "a11y/focus_visible.rs"]
mod focus_visible;
#[path = "a11y/forced_colors_theme.rs"]
mod forced_colors_theme;
#[cfg(feature = "components-media")]
#[path = "a11y/native_completion.rs"]
mod native_completion;
#[cfg(all(feature = "docking", feature = "components-media"))]
#[path = "a11y/native_foundation.rs"]
mod native_foundation;
#[path = "a11y/orientation.rs"]
mod orientation;
#[path = "a11y/query_selector.rs"]
mod query_selector;
#[path = "a11y/r52_a11y.rs"]
mod r52_a11y;
#[path = "a11y/roles_announce.rs"]
mod roles_announce;
#[path = "a11y/scene_contrast.rs"]
mod scene_contrast;
#[path = "a11y/scroll_ranges.rs"]
mod scroll_ranges;
#[cfg(all(feature = "docking", feature = "components-media"))]
#[path = "a11y/states.rs"]
mod states;
#[cfg(feature = "components-data")]
#[path = "a11y/tree_audit.rs"]
mod tree_audit;
