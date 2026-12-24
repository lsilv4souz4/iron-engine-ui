//! Integration tests: components. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "components/aliases.rs"]
mod aliases;
#[path = "components/api_setters.rs"]
mod api_setters;
#[path = "components/avatar.rs"]
mod avatar;
#[path = "components/batch1.rs"]
mod batch1;
#[path = "components/batch2_progress.rs"]
mod batch2_progress;
#[path = "components/batch3_navigation_search.rs"]
mod batch3_navigation_search;
#[path = "components/catalog.rs"]
mod catalog;
#[path = "components/failure_boundary.rs"]
mod failure_boundary;
#[path = "components/gallery_leftovers.rs"]
mod gallery_leftovers;
#[path = "components/glass_chrome.rs"]
mod glass_chrome;
#[path = "components/glass_group.rs"]
mod glass_group;
#[path = "components/glass_surface.rs"]
mod glass_surface;
#[path = "components/icon_motion.rs"]
mod icon_motion;
#[path = "components/image_fit.rs"]
mod image_fit;
#[path = "components/mesh_gradient.rs"]
mod mesh_gradient;
#[path = "components/meter_timeline.rs"]
mod meter_timeline;
#[path = "components/modal_layer.rs"]
mod modal_layer;
#[path = "components/narrow_width.rs"]
mod narrow_width;
#[path = "components/number_motion.rs"]
mod number_motion;
#[path = "components/observe_hud.rs"]
mod observe_hud;
#[path = "components/panel_entrance.rs"]
mod panel_entrance;
#[path = "components/particles.rs"]
mod particles;
#[path = "components/phase_motion.rs"]
mod phase_motion;
#[path = "components/progress.rs"]
mod progress;
#[path = "components/pull_to_refresh.rs"]
mod pull_to_refresh;
#[path = "components/r32_animate.rs"]
mod r32_animate;
#[path = "components/r32_gesture.rs"]
mod r32_gesture;
#[path = "components/r32_layout_transition.rs"]
mod r32_layout_transition;
#[path = "components/r32_scroll_timeline.rs"]
mod r32_scroll_timeline;
#[path = "components/r32_text.rs"]
mod r32_text;
#[path = "components/r32_tools.rs"]
mod r32_tools;
#[path = "components/r32_vector.rs"]
mod r32_vector;
#[path = "components/r36_dialog_sheet.rs"]
mod r36_dialog_sheet;
#[path = "components/r36_motion_policy.rs"]
mod r36_motion_policy;
#[path = "components/r82_max_width.rs"]
mod r82_max_width;
#[path = "components/retained_leftovers.rs"]
mod retained_leftovers;
#[path = "components/retained_media.rs"]
mod retained_media;
#[path = "components/retained_r34_controls.rs"]
mod retained_r34_controls;
#[path = "components/retained_r34_data_3d_web.rs"]
mod retained_r34_data_3d_web;
#[path = "components/retained_r34_navigation_pickers.rs"]
mod retained_r34_navigation_pickers;
#[path = "components/retained_r34_widgets.rs"]
mod retained_r34_widgets;
#[path = "components/shader_effect.rs"]
mod shader_effect;
#[cfg(feature = "components-media")]
#[path = "components/surfaces.rs"]
mod surfaces;
#[path = "components/tilt.rs"]
mod tilt;
#[path = "components/timeline_tick.rs"]
mod timeline_tick;
#[path = "components/vector_animation.rs"]
mod vector_animation;
#[path = "components/wheel_direction.rs"]
mod wheel_direction;
