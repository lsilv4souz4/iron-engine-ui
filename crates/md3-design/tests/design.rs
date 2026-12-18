//! DesignConfig → DesignTokens, ThemeManager and CSS variables.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::collections::HashSet;

use md3_design::color::{Argb, ContrastLevel, DynamicScheme, Variant};
use md3_design::motion::{MotionScheme, SpringPreset};
use md3_design::tokens::ShapeCorner;
use md3_design::{
    ComponentMetrics, CornerGeometry, DesignConfig, DesignTokens, SystemUiPreferences,
    ThemeManager, UiDensity, UiMetrics, MATERIAL3_SEED,
};

/// The scheme the theme computed before the change (tonal spot + text contrast).
fn legacy_scheme(seed: Argb, dark: bool, contrast: ContrastLevel) -> DynamicScheme {
    let mut scheme = DynamicScheme::from_seed_color(seed, dark, contrast);
    scheme.ensure_text_contrast(if contrast == ContrastLevel::High {
        7.0
    } else {
        4.5
    });
    scheme
}

#[test]
fn default_theme_keeps_the_previous_colors_and_metrics() {
    let theme = ThemeManager::default();
    assert_eq!(
        *theme.scheme(),
        legacy_scheme(MATERIAL3_SEED, false, ContrastLevel::Standard)
    );
    assert_eq!(theme.ui_metrics(), UiMetrics::default());
    assert_eq!(theme.corner_geometry(), CornerGeometry::Circular);
    assert!(!theme.reduced_motion() && !theme.reduced_transparency());

    let seed = Argb::from_rgb(0x12, 0x80, 0x40);
    let theme = ThemeManager::new(seed, true, ContrastLevel::High);
    assert_eq!(
        *theme.scheme(),
        legacy_scheme(seed, true, ContrastLevel::High)
    );
}

#[test]
fn every_config_field_reaches_the_tokens() -> Result<(), md3_design::UiMetricsError> {
    let mut components = ComponentMetrics::MATERIAL3;
    components.menu.item_height = 40.0;
    let config = DesignConfig::default()
        .with_seed(Argb::from_rgb(0x00, 0x6A, 0x60))
        .with_variant(Variant::Vibrant)
        .with_contrast(ContrastLevel::Medium)
        .with_dark(true)
        .with_density(UiDensity::Compact)
        .with_text_scale(1.5)
        .with_shape_family(CornerGeometry::Continuous)
        .with_motion(MotionScheme::Expressive)
        .with_reduced_motion(true)
        .with_reduced_transparency(true)
        .with_components(components);
    let t = DesignTokens::resolve(&config)?;
    assert!(t.color.is_dark);
    assert_eq!(t.color.variant, Variant::Vibrant);
    assert_eq!(t.color.contrast_level, ContrastLevel::Medium);
    assert_eq!(t.metrics.density(), UiDensity::Compact);
    assert_eq!(t.spacing.density, UiDensity::Compact);
    assert_eq!(t.metrics.text_scale(), 1.5);
    assert_eq!(t.metrics.components().menu.item_height, 40.0);
    assert_eq!(t.components, components);
    assert_eq!(t.shape.family, CornerGeometry::Continuous);
    assert_eq!(t.shape.radius(ShapeCorner::Medium, 40.0), 12.0);
    assert_eq!(t.shape.radius(ShapeCorner::Full, 40.0), 20.0);
    assert_eq!(
        t.motion.spring(SpringPreset::DefaultSpatial),
        SpringPreset::DefaultSpatial.params_for(MotionScheme::Expressive)
    );
    assert!(t.motion.reduced && t.reduced_transparency);
    Ok(())
}

#[test]
fn invalid_text_scale_is_rejected() {
    let config = DesignConfig::default().with_text_scale(5.0);
    assert!(config.validate().is_err());
    assert!(DesignTokens::resolve(&config).is_err());
    assert!(ThemeManager::from_config(config).is_err());
    let mut theme = ThemeManager::default();
    assert!(theme.set_text_scale(f32::NAN).is_err());
    assert_eq!(theme, ThemeManager::default());
}

#[test]
fn system_preferences_override_without_losing_the_app_choice() {
    let mut theme = ThemeManager::default();
    assert!(theme.set_system_preferences(SystemUiPreferences {
        high_contrast: Some(true),
        animations: Some(false),
        transparency: None,
        ..Default::default()
    }));
    assert_eq!(theme.contrast(), ContrastLevel::High);
    assert_eq!(
        *theme.scheme(),
        legacy_scheme(MATERIAL3_SEED, false, ContrastLevel::High)
    );
    assert!(theme.reduced_motion() && theme.reduced_transparency());
    assert_eq!(theme.config().contrast, ContrastLevel::Standard);
    assert!(!theme.config().reduced_motion);

    theme.clear_system_preferences();
    assert_eq!(theme, ThemeManager::default());
}

#[test]
fn ui_metrics_setters_keep_the_component_tokens() -> Result<(), md3_design::UiMetricsError> {
    let mut components = ComponentMetrics::MATERIAL3;
    components.touch_target = 56.0;
    let mut theme = ThemeManager::from_config(DesignConfig::default().with_components(components))?;
    theme.set_ui_metrics(UiMetrics::new(2.0, UiDensity::Comfortable)?);
    theme.set_text_scale(1.25)?;
    theme.set_density(UiDensity::Compact);
    let m = theme.ui_metrics();
    assert_eq!((m.text_scale(), m.density()), (1.25, UiDensity::Compact));
    assert_eq!(m.components().touch_target, 56.0);
    assert_eq!(theme.config().text_scale, 1.25);
    // Inherit cannot be the root family.
    theme.set_corner_geometry(CornerGeometry::Inherit);
    assert_eq!(theme.corner_geometry(), CornerGeometry::Circular);
    assert_eq!(theme.tokens().shape.family, CornerGeometry::Circular);
    Ok(())
}

#[test]
fn set_ui_metrics_divides_out_the_system_text_factor() -> Result<(), md3_design::UiMetricsError> {
    let mut theme = ThemeManager::from_config(DesignConfig::default())?;
    theme.set_system_preferences(SystemUiPreferences {
        text_scale_percent: Some(150),
        ..Default::default()
    });
    assert_eq!(theme.ui_metrics().text_scale(), 1.5);
    assert_eq!(theme.config().text_scale, 1.0);
    // Handing the effective metrics back never compounds the system factor.
    for _ in 0..3 {
        let metrics = theme.ui_metrics().with_density(UiDensity::Compact);
        theme.set_ui_metrics(metrics);
    }
    assert_eq!(theme.ui_metrics().text_scale(), 1.5);
    assert_eq!(theme.config().text_scale, 1.0);
    // A genuinely new effective scale becomes the application scale / factor.
    theme.set_ui_metrics(UiMetrics::new(1.8, UiDensity::Compact)?);
    assert!((theme.config().text_scale - 1.2).abs() < 1e-5);
    assert!((theme.ui_metrics().text_scale() - 1.8).abs() < 1e-5);
    Ok(())
}

#[test]
fn css_vars_are_unique_and_cover_every_group() -> Result<(), md3_design::UiMetricsError> {
    let vars = DesignTokens::resolve(&DesignConfig::default())?.to_css_vars();
    let names: HashSet<&str> = vars.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names.len(), vars.len(), "duplicated variable");
    for prefix in [
        "--md-sys-color-",
        "--md-sys-elevation-",
        "--md-sys-shape-corner-",
        "--md-sys-typescale-",
        "--md-sys-state-",
        "--md-sys-motion-spring-",
        "--iron-sys-",
        "--iron-comp-",
    ] {
        assert!(
            names.iter().any(|n| n.starts_with(prefix)),
            "missing {prefix}"
        );
    }
    let get = |name: &str| {
        vars.iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(get("--md-sys-color-primary").map(str::len), Some(7));
    assert_eq!(get("--md-sys-elevation-level2"), Some("3dp"));
    assert_eq!(get("--md-sys-shape-corner-full"), Some("9999px"));
    assert_eq!(get("--md-sys-typescale-body-large-size"), Some("16dp"));
    assert_eq!(
        get("--md-sys-state-hover-state-layer-opacity"),
        Some("0.08")
    );
    assert_eq!(get("--iron-comp-menu-item-height"), Some("48dp"));
    assert_eq!(get("--iron-comp-control-button-height"), Some("40dp"));
    assert_eq!(get("--iron-comp-control-chip-height"), Some("32dp"));
    assert_eq!(get("--iron-comp-control-field-height"), Some("56dp"));
    // 64 dp: the height of the Material 3 small top app bar.
    assert_eq!(get("--iron-comp-control-app-bar-height"), Some("64dp"));

    let scaled = DesignTokens::resolve(&DesignConfig::default().with_text_scale(2.0))?;
    let vars = scaled.to_css_vars();
    let size = vars
        .iter()
        .find(|(n, _)| n == "--md-sys-typescale-body-large-size")
        .map(|(_, v)| v.as_str());
    assert_eq!(size, Some("32dp"));
    Ok(())
}

/// State-layer opacities are clamped to 0..=1
/// and a NaN takes the baseline, so setting the same value again changes
/// nothing (a NaN used to compare different every time and rebuild the theme).
#[test]
fn state_layer_opacities_are_sanitized() {
    use md3_design::ThemeManager;
    let mut theme = ThemeManager::default();
    let wild = md3_design::tokens::StateLayerOpacity {
        hover: f32::NAN,
        press: 7.0,
        focus: -1.0,
        ..md3_design::tokens::StateLayerOpacity::DEFAULT
    };
    theme.set_state_layers(wild);
    let revision = theme.revision();
    theme.set_state_layers(wild);
    assert_eq!(theme.revision(), revision, "the same value changes nothing");
    let layers = theme.config().state_layers;
    assert_eq!(
        layers.hover,
        md3_design::tokens::StateLayerOpacity::DEFAULT.hover
    );
    assert_eq!((layers.press, layers.focus), (1.0, 0.0));
}

/// The application decides whether the system's "animation effects"
/// setting reduces motion. `FollowSystem` (default) keeps the old behavior;
/// `Full` plays everything even when the system asks for less; `Reduced`
/// reduces even when the system does not ask.
#[test]
fn motion_policy_can_override_the_system_request() {
    use md3_design::motion::ReducedMotion;
    use md3_design::MotionPolicy;
    let system_off = SystemUiPreferences {
        animations: Some(false),
        ..Default::default()
    };
    let mut theme = ThemeManager::default();
    assert_eq!(theme.motion_policy(), MotionPolicy::FollowSystem);
    assert_eq!(theme.reduced_motion_policy(), ReducedMotion::ShortFade);
    assert!(!theme.system_requests_reduced_motion());
    theme.set_system_preferences(system_off);
    assert!(theme.system_requests_reduced_motion());
    assert!(theme.reduced_motion(), "following the system reduces");

    theme.set_motion_policy(MotionPolicy::Full);
    assert!(
        theme.system_requests_reduced_motion(),
        "the request is still known"
    );
    assert!(!theme.reduced_motion(), "Full wins over the system");

    theme.set_motion_policy(MotionPolicy::Reduced);
    theme.clear_system_preferences();
    assert!(theme.reduced_motion(), "Reduced needs no system request");

    // The behavior under reduced motion lives in the tokens too.
    theme.set_reduced_motion_policy(ReducedMotion::JumpToEnd);
    assert_eq!(
        theme.tokens().motion.reduced_policy,
        ReducedMotion::JumpToEnd
    );
    assert_eq!(
        theme.config().reduced_motion_policy,
        ReducedMotion::JumpToEnd
    );

    // The builder form resolves the same way.
    let config = DesignConfig::default()
        .with_motion_policy(MotionPolicy::Full)
        .with_reduced_motion_policy(ReducedMotion::JumpToEnd);
    let mut theme = ThemeManager::from_config(config).unwrap_or_default();
    theme.set_system_preferences(system_off);
    assert!(!theme.reduced_motion());
    assert_eq!(theme.reduced_motion_policy(), ReducedMotion::JumpToEnd);
}

#[test]
fn a_bad_text_scale_is_a_named_metrics_error() {
    use md3_design::{
        DesignConfig, DesignTokens, ThemeManager, UiDensity, UiMetrics, UiMetricsError,
    };
    let err = UiMetricsError::TextScaleOutOfRange { text_scale: 4.0 };
    assert_eq!(UiMetrics::new(4.0, UiDensity::Standard), Err(err));
    assert_eq!(
        err.to_string(),
        "Text scale must be finite and within 0.5..=3.0"
    );
    let nan = UiMetrics::default().with_text_scale(f32::NAN);
    assert!(matches!(
        nan,
        Err(UiMetricsError::TextScaleOutOfRange { text_scale }) if text_scale.is_nan()
    ));
    let config = DesignConfig::default().with_text_scale(0.1);
    let expected = Err(UiMetricsError::TextScaleOutOfRange { text_scale: 0.1 });
    assert_eq!(config.validate(), expected);
    assert_eq!(DesignTokens::resolve(&config).map(|_| ()), expected);
    assert_eq!(ThemeManager::from_config(config).map(|_| ()), expected);
    let mut theme = ThemeManager::default();
    assert_eq!(theme.set_text_scale(0.1), expected);
    let _: &dyn std::error::Error = &err;
}
