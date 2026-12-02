//! Integration tests: app. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "app/color_field_rebuild.rs"]
mod color_field_rebuild;
#[path = "app/consumer_regressions.rs"]
mod consumer_regressions;
#[cfg(feature = "declarative")]
#[path = "app/declarative.rs"]
mod declarative;
#[cfg(feature = "declarative")]
#[path = "app/declarative_layout.rs"]
mod declarative_layout;
#[cfg(feature = "docking")]
#[path = "app/design_tokens.rs"]
mod design_tokens;
#[path = "app/dictation.rs"]
mod dictation;
#[path = "app/dynamic_view_keyed_ids.rs"]
mod dynamic_view_keyed_ids;
#[path = "app/file_drop.rs"]
mod file_drop;
#[path = "app/followups_r6.rs"]
mod followups_r6;
#[cfg(feature = "docking")]
#[path = "app/gallery_capabilities.rs"]
mod gallery_capabilities;
#[path = "app/glass_host.rs"]
mod glass_host;
#[path = "app/idle_hook.rs"]
mod idle_hook;
#[path = "app/ime_bridge.rs"]
mod ime_bridge;
#[path = "app/inject_wheel.rs"]
mod inject_wheel;
#[path = "app/keyed_list.rs"]
mod keyed_list;
#[cfg(feature = "docking")]
#[path = "app/metrics.rs"]
mod metrics;
#[path = "app/native_menu_host.rs"]
mod native_menu_host;
#[path = "app/native_overlay.rs"]
mod native_overlay;
#[path = "app/observer_contract.rs"]
mod observer_contract;
#[path = "app/platform_contracts.rs"]
mod platform_contracts;
#[cfg(feature = "docking")]
#[path = "app/public_api.rs"]
mod public_api;
// Property test: proptest does not build for wasm32.
#[path = "app/r52_components_arch.rs"]
mod r52_components_arch;
#[path = "app/r52_components_paint.rs"]
mod r52_components_paint;
#[path = "app/r52_components_perf.rs"]
mod r52_components_perf;
#[path = "app/r52_components_popups.rs"]
mod r52_components_popups;
#[path = "app/r52_components_rtl_a11y.rs"]
mod r52_components_rtl_a11y;
#[path = "app/r52_controls.rs"]
mod r52_controls;
#[path = "app/r52_controls_arch.rs"]
mod r52_controls_arch;
#[path = "app/r53_modal_palette.rs"]
mod r53_modal_palette;
#[path = "app/r53_private_fields.rs"]
mod r53_private_fields;
#[path = "app/r53_rtl.rs"]
mod r53_rtl;
#[path = "app/r54_layout.rs"]
mod r54_layout;
#[path = "app/r54_outside.rs"]
mod r54_outside;
#[path = "app/r54_unbounded_list.rs"]
mod r54_unbounded_list;
#[cfg(not(target_arch = "wasm32"))]
#[path = "app/random_events.rs"]
mod random_events;
#[path = "app/reactive_props.rs"]
mod reactive_props;
#[path = "app/rebuilt_text_focus.rs"]
mod rebuilt_text_focus;
#[path = "app/requests_s01_s13.rs"]
mod requests_s01_s13;
#[path = "app/resume_hit_boxes.rs"]
mod resume_hit_boxes;
#[path = "app/retained_r50_02.rs"]
mod retained_r50_02;
#[path = "app/retained_r50_13.rs"]
mod retained_r50_13;
#[path = "app/retained_r50_14.rs"]
mod retained_r50_14;
#[path = "app/retained_r50_15.rs"]
mod retained_r50_15;
#[path = "app/retained_r50_16.rs"]
mod retained_r50_16;
#[path = "app/retained_r50_17.rs"]
mod retained_r50_17;
#[path = "app/retained_twin.rs"]
mod retained_twin;
#[path = "app/safe_area.rs"]
mod safe_area;
#[cfg(feature = "security")]
#[path = "app/security.rs"]
mod security;
#[path = "app/settle_check_r48.rs"]
mod settle_check_r48;
#[path = "app/support_helpers.rs"]
mod support_helpers;
#[path = "app/theme_scope.rs"]
mod theme_scope;
#[cfg(all(
    feature = "docking",
    feature = "components-data",
    feature = "components-media"
))]
#[path = "app/widget_matrix.rs"]
mod widget_matrix;
#[path = "app/with_id.rs"]
mod with_id;
