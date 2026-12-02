//! Unit tests for all official tokens of `md3_design::tokens`
//! (Typography, CornerRadius4, ShapeCorner, Elevation, StateLayerOpacity, WindowSizeClass).

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;
// Test code: an out-of-range index fails the test, it is not a user-facing crash.

use md3_design::tokens::{
    CornerRadius4, Elevation, ShapeCorner, StateLayerOpacity, TypographyScale, WindowSizeClass,
};

#[test]
fn test_window_size_class_breakpoints() {
    assert_eq!(WindowSizeClass::from_width(400.0), WindowSizeClass::Compact);
    assert_eq!(WindowSizeClass::from_width(599.0), WindowSizeClass::Compact);
    assert_eq!(WindowSizeClass::from_width(600.0), WindowSizeClass::Medium);
    assert_eq!(WindowSizeClass::from_width(839.0), WindowSizeClass::Medium);
    assert_eq!(
        WindowSizeClass::from_width(840.0),
        WindowSizeClass::Expanded
    );
    assert_eq!(
        WindowSizeClass::from_width(1199.0),
        WindowSizeClass::Expanded
    );
    assert_eq!(WindowSizeClass::from_width(1200.0), WindowSizeClass::Large);
    assert_eq!(WindowSizeClass::from_width(1599.0), WindowSizeClass::Large);
    assert_eq!(
        WindowSizeClass::from_width(1600.0),
        WindowSizeClass::ExtraLarge
    );
}

#[test]
fn test_shape_corner_radii() {
    assert_eq!(ShapeCorner::None.radius_dp(40.0), 0.0);
    assert_eq!(ShapeCorner::ExtraSmall.radius_dp(40.0), 4.0);
    assert_eq!(ShapeCorner::Small.radius_dp(40.0), 8.0);
    assert_eq!(ShapeCorner::Medium.radius_dp(40.0), 12.0);
    assert_eq!(ShapeCorner::Large.radius_dp(40.0), 16.0);
    assert_eq!(ShapeCorner::ExtraLarge.radius_dp(40.0), 28.0);
    assert_eq!(ShapeCorner::Full.radius_dp(40.0), 20.0);
}

#[test]
fn test_corner_radius4_morphing() {
    let pill = CornerRadius4::all(20.0);
    let rect = CornerRadius4::all(0.0);
    let mid = rect.interpolate(pill, 0.5);
    assert_eq!(mid.top_left, 10.0);
    assert_eq!(mid.top_right, 10.0);
    assert_eq!(mid.bottom_right, 10.0);
    assert_eq!(mid.bottom_left, 10.0);
}

/// Independent copy of `md.sys.elevation.level1..5` (Material Web / Compose):
/// `[offset_y, blur, spread, opacity]` for key (30%) and ambient (15%) light.
const MD3_ELEVATION: [(Elevation, f32, [f32; 4], [f32; 4]); 6] = [
    (Elevation::Level0, 0.0, [0.0; 4], [0.0; 4]),
    (
        Elevation::Level1,
        1.0,
        [1.0, 2.0, 0.0, 0.30],
        [1.0, 3.0, 1.0, 0.15],
    ),
    (
        Elevation::Level2,
        3.0,
        [1.0, 2.0, 0.0, 0.30],
        [2.0, 6.0, 2.0, 0.15],
    ),
    (
        Elevation::Level3,
        6.0,
        [1.0, 3.0, 0.0, 0.30],
        [4.0, 8.0, 3.0, 0.15],
    ),
    (
        Elevation::Level4,
        8.0,
        [2.0, 3.0, 0.0, 0.30],
        [6.0, 10.0, 4.0, 0.15],
    ),
    (
        Elevation::Level5,
        12.0,
        [4.0, 4.0, 0.0, 0.30],
        [8.0, 12.0, 6.0, 0.15],
    ),
];

#[test]
fn test_elevation_layers_match_md3_tokens() {
    for (level, dp, key, ambient) in MD3_ELEVATION {
        assert_eq!(level.dp(), dp, "{level:?} dp");
        let (k, a) = level.shadow_geometry();
        assert_eq!(k.to_array(), key, "{level:?} key light");
        assert_eq!(a.to_array(), ambient, "{level:?} ambient light");
        assert_eq!(level.shadow_layers(), [k, a]);
        // Both layers reach the GPU: ambient in shadow_data, key in shadow_key.
        assert_eq!(level.to_shader_params(), ambient, "{level:?} shadow_data");
        assert_eq!(level.to_key_shader_params(), key, "{level:?} shadow_key");
    }
}

#[test]
fn test_elevation_layers_are_ordered_key_then_ambient() {
    for (level, ..) in &MD3_ELEVATION[1..] {
        let (key, ambient) = level.shadow_geometry();
        // Key light is the short dark umbra; ambient is the wide soft penumbra.
        assert!(key.opacity > ambient.opacity, "{level:?}");
        assert!(key.blur_radius <= ambient.blur_radius, "{level:?}");
        assert!(key.offset_y <= ambient.offset_y, "{level:?}");
        assert_eq!(key.spread, 0.0, "{level:?}");
    }
    // Higher levels never cast a smaller ambient shadow.
    for pair in MD3_ELEVATION.windows(2) {
        let (a, b) = (pair[0].3, pair[1].3);
        assert!(b[0] >= a[0] && b[1] >= a[1] && b[2] >= a[2]);
    }
}

#[test]
fn test_state_layer_opacities() {
    let state = StateLayerOpacity::default();
    assert_eq!(state.hover, 0.08);
    assert_eq!(state.focus, 0.10);
    assert_eq!(state.press, 0.10);
    assert_eq!(state.drag, 0.16);
    assert_eq!(state.disabled_container, 0.12);
    assert_eq!(state.disabled_content, 0.38);
}

#[test]
fn test_typography_scale_15_styles() {
    let scale = TypographyScale::default();
    assert_eq!(scale.display_large.font_size, 57.0);
    assert_eq!(scale.display_medium.font_size, 45.0);
    assert_eq!(scale.display_small.font_size, 36.0);
    assert_eq!(scale.headline_large.font_size, 32.0);
    assert_eq!(scale.headline_medium.font_size, 28.0);
    assert_eq!(scale.headline_small.font_size, 24.0);
    assert_eq!(scale.title_large.font_size, 22.0);
    assert_eq!(scale.title_medium.font_size, 16.0);
    assert_eq!(scale.title_small.font_size, 14.0);
    assert_eq!(scale.body_large.font_size, 16.0);
    assert_eq!(scale.body_medium.font_size, 14.0);
    assert_eq!(scale.body_small.font_size, 12.0);
    assert_eq!(scale.label_large.font_size, 14.0);
    assert_eq!(scale.label_medium.font_size, 12.0);
    assert_eq!(scale.label_small.font_size, 11.0);
}

#[test]
fn expressive_shape_steps_type_emphasis_and_breakpoints() {
    use md3_design::tokens::shape::ShapeCorner;
    use md3_design::tokens::typography::TypographyScale;
    assert_eq!(ShapeCorner::LargeIncreased.radius_dp(40.0), 20.0);
    assert_eq!(ShapeCorner::ExtraLargeIncreased.radius_dp(40.0), 32.0);
    assert_eq!(ShapeCorner::ExtraExtraLarge.radius_dp(40.0), 48.0);
    assert_eq!(
        ShapeCorner::Full.radius_pixels(40.0),
        ShapeCorner::Full.radius_dp(40.0)
    );
    let base = TypographyScale::default();
    let emphasized = base.emphasized();
    assert_eq!(emphasized.display_large.font_weight, 500);
    assert_eq!(emphasized.title_medium.font_weight, 700);
    assert_eq!(emphasized.body_large.font_size, base.body_large.font_size);
    let phone = md3_design::tokens::layout::Breakpoint::from_size(800.0, 400.0);
    assert!(phone.is_short_landscape());
    assert!(md3_design::tokens::layout::WindowSizeClass::Expanded.uses_expanded_rail());
    assert!(!md3_design::tokens::layout::WindowSizeClass::Medium.uses_expanded_rail());
}
