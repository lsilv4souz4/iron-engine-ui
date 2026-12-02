//! Integration tests: gpu. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "gpu/box_style.rs"]
mod box_style;
#[path = "gpu/canvas_effects_perf.rs"]
mod canvas_effects_perf;
#[path = "gpu/canvas_parity.rs"]
mod canvas_parity;
#[path = "gpu/canvas_texture.rs"]
mod canvas_texture;
#[cfg(feature = "charts")]
#[path = "gpu/chart_backend.rs"]
mod chart_backend;
#[path = "gpu/damage.rs"]
mod damage;
#[path = "gpu/external_texture.rs"]
mod external_texture;
#[path = "gpu/flat_damage.rs"]
mod flat_damage;
#[path = "gpu/glass.rs"]
mod glass;
#[path = "gpu/offscreen_readback.rs"]
mod offscreen_readback;
#[path = "gpu/ordered_stack.rs"]
// Builds the renderer on a thread with a small stack: no threads on wasm32.
#[cfg(not(target_arch = "wasm32"))]
mod ordered_stack;
#[path = "gpu/polyline_oracle.rs"]
mod polyline_oracle;
#[path = "gpu/present.rs"]
mod present;
#[path = "gpu/render_quality.rs"]
mod render_quality;
#[path = "gpu/render_work.rs"]
mod render_work;
#[path = "gpu/renderer_telemetry.rs"]
mod renderer_telemetry;
#[path = "gpu/shared_device.rs"]
mod shared_device;
#[path = "gpu/svg_render.rs"]
mod svg_render;
#[path = "gpu/timeline_needle.rs"]
mod timeline_needle;
#[path = "gpu/vector_perf.rs"]
mod vector_perf;
#[path = "gpu/vector_scenes.rs"]
mod vector_scenes;
