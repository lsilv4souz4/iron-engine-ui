//! A theme recomputes its colours only when a colour input changed,
//! and takes a new revision (which redraws every retained widget) only when
//! something it resolves changed.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use md3_design::color::{Argb, ContrastLevel, Variant};
use md3_design::design_tokens::color_scheme_solves;
use md3_design::motion::{MotionScheme, MotionSpec, ReducedMotion, SpringPreset};
use md3_design::{
    ColorRole, ComponentMetrics, CornerGeometry, DesignConfig, MotionPolicy, SystemUiPreferences,
    ThemeManager, ThemeOverride, UiDensity,
};

/// A seed no other test of this file uses: the solve memo is per thread.
fn theme(seed: u32) -> ThemeManager {
    ThemeManager::new(Argb::from_u32(seed), false, ContrastLevel::Standard)
}

fn solves_during(run: impl FnOnce()) -> u64 {
    let before = color_scheme_solves();
    run();
    color_scheme_solves() - before
}

#[test]
fn a_scope_that_changes_no_colour_input_solves_no_colours() {
    let parent = theme(0xFF11_2233);
    for changes in [
        ThemeOverride::new().with_density(UiDensity::Compact),
        ThemeOverride::new().with_text_scale(1.25),
        ThemeOverride::new().with_material(md3_design::MaterialKind::Glass(
            md3_design::GlassKind::Regular,
        )),
    ] {
        let mut derived = None;
        let solved = solves_during(|| derived = Some(parent.derive(&changes)));
        assert_eq!(solved, 0, "{changes:?}");
        let derived = derived.unwrap_or_default();
        assert_eq!(derived.scheme(), parent.scheme());
        assert_ne!(derived.revision(), parent.revision(), "it is another theme");
    }
    // A colour input does solve, once.
    let dark = ThemeOverride::dark();
    assert_eq!(solves_during(|| drop(parent.derive(&dark))), 1);
}

#[test]
fn system_preferences_that_are_not_contrast_solve_no_colours() {
    let mut theme = theme(0xFF22_3344);
    let solved = solves_during(|| {
        theme.set_system_preferences(SystemUiPreferences {
            text_scale_percent: Some(150),
            ..Default::default()
        });
        theme.set_system_preferences(SystemUiPreferences {
            animations: Some(false),
            transparency: Some(false),
            ..Default::default()
        });
    });
    assert_eq!(solved, 0);
    assert!((theme.ui_metrics().text_scale() - 1.5).abs() < 1e-6);
    // High contrast changes the scheme.
    let solved = solves_during(|| {
        theme.set_system_preferences(SystemUiPreferences {
            high_contrast: Some(true),
            ..Default::default()
        });
    });
    assert_eq!(solved, 1);
    assert_eq!(theme.contrast(), ContrastLevel::High);
}

#[test]
fn a_scheme_seen_before_is_not_solved_again() {
    let mut theme = theme(0xFF33_4455);
    let light = *theme.scheme();
    assert_eq!(
        solves_during(|| {
            theme.toggle_dark_mode();
        }),
        1
    );
    let dark = *theme.scheme();
    assert_ne!(light, dark);
    let solved = solves_during(|| {
        theme.toggle_dark_mode();
        assert_eq!(*theme.scheme(), light);
        theme.toggle_dark_mode();
        assert_eq!(*theme.scheme(), dark);
    });
    assert_eq!(solved, 0);
}

#[test]
fn a_theme_from_a_configuration_solves_its_scheme_once() {
    // The default scheme, which `from_config` used to solve first, is cached
    // by the first theme of the thread.
    drop(ThemeManager::default());
    let config = DesignConfig::default().with_seed(Argb::from_u32(0xFF44_5566));
    let mut built = None;
    let solved = solves_during(|| built = ThemeManager::from_config(config).ok());
    assert_eq!(solved, 1);
    assert_eq!(
        built.map(|t| t.seed_color()),
        Some(Argb::from_u32(0xFF44_5566))
    );
}

/// A setter given the value the theme already has changes nothing, so the
/// revision stays and no retained widget is redrawn.
#[test]
fn a_setter_given_the_current_value_keeps_the_revision() {
    let mut theme = theme(0xFF55_6677);
    type Setter = (&'static str, fn(&mut ThemeManager));
    let setters: [Setter; 26] = [
        ("density", |t| t.set_density(UiDensity::default())),
        ("text scale", |t| {
            let _ = t.set_text_scale(1.0);
        }),
        ("seed", |t| t.set_seed_color(Argb::from_u32(0xFF55_6677))),
        ("variant", |t| t.set_variant(Variant::default())),
        ("dark", |t| t.set_dark_mode(false)),
        ("contrast", |t| t.set_contrast(ContrastLevel::Standard)),
        ("reduced motion", |t| t.set_reduced_motion(false)),
        ("reduced transparency", |t| {
            t.set_reduced_transparency(false)
        }),
        ("motion scheme", |t| {
            t.set_motion_scheme(MotionScheme::default())
        }),
        ("motion policy", |t| {
            t.set_motion_policy(MotionPolicy::default())
        }),
        ("reduced motion policy", |t| {
            t.set_reduced_motion_policy(ReducedMotion::default())
        }),
        ("component metrics", |t| {
            t.set_component_metrics(ComponentMetrics::MATERIAL3)
        }),
        ("corner geometry", |t| {
            t.set_corner_geometry(CornerGeometry::default())
        }),
        ("ui metrics", |t| t.set_ui_metrics(t.ui_metrics())),
        ("clear system preferences", |t| t.clear_system_preferences()),
        ("color", |t| t.set_color(ColorRole::Primary, None)),
        ("colors", |t| t.set_colors(t.colors())),
        ("remove token", |t| t.set_token("absent", None)),
        ("motion spec", |t| t.set_motion_spec(MotionSpec::default())),
        ("spring", |t| t.set_spring(SpringPreset::FastSpatial, None)),
        ("state layers", |t| t.set_state_layers(t.state_layers())),
        ("interaction effects", |t| {
            t.set_interaction_effects(t.interaction_effects())
        }),
        ("ripple", |t| t.set_ripple(t.ripple())),
        ("state layer switch", |t| t.set_state_layer(true)),
        ("pinned color again", |t| {
            t.set_color(ColorRole::Tertiary, Some(Argb::from_u32(0xFF11_2233)))
        }),
        ("token again", |t| {
            t.set_token("brand", Some(ColorRole::Primary.into()))
        }),
    ];
    // The last two are given twice: the first call is the change.
    theme.set_color(ColorRole::Tertiary, Some(Argb::from_u32(0xFF11_2233)));
    theme.set_token("brand", Some(ColorRole::Primary.into()));
    for (name, set) in setters {
        let before = theme.revision();
        set(&mut theme);
        assert_eq!(theme.revision(), before, "{name}");
    }
    // A real change still takes a new revision.
    let before = theme.revision();
    theme.set_density(UiDensity::Compact);
    assert_ne!(theme.revision(), before);
    let before = theme.revision();
    theme.set_dark_mode(true);
    assert_ne!(theme.revision(), before);
}

/// Font settings are sanitised where they enter the theme. A width
/// that is not a number never equals itself, so the same settings given
/// twice looked changed every time (and the engine hands them to the text
/// shaper every frame, which then cleared its caches every frame).
#[test]
fn font_settings_that_are_not_numbers_do_not_look_changed_forever() {
    use md3_design::FontSettings;
    let mut theme = theme(0xFF66_7788);
    let odd = FontSettings {
        width: f32::NAN,
        weight: 5000,
        ..FontSettings::default()
    };
    assert!(theme.set_font_settings(odd.clone()), "first time: changed");
    let revision = theme.revision();
    assert!(!theme.set_font_settings(odd.clone()), "same settings again");
    assert_eq!(theme.revision(), revision);
    assert_eq!(theme.font_settings().width, 100.0);
    assert_eq!(theme.font_settings().weight, 900);
    let config = DesignConfig::default().with_font_settings(odd);
    assert_eq!(config.font.width, 100.0);
    assert_eq!(config.font.weight, 900);
}

/// The application's own text scale stays in its valid range. With
/// the system asking for small text, adopting a large effective scale stored
/// twice the limit, and every theme derived from it then failed validation
/// and came back as the parent, its override ignored.
#[test]
fn a_derived_theme_keeps_its_override_after_a_large_text_scale() {
    let mut theme = theme(0xFF77_8899);
    theme.set_system_preferences(SystemUiPreferences {
        text_scale_percent: Some(50),
        ..Default::default()
    });
    let large = theme.ui_metrics().with_text_scale(3.0).unwrap_or_default();
    theme.set_ui_metrics(large);
    assert!(
        theme.config().text_scale <= 3.0,
        "{}",
        theme.config().text_scale
    );
    let derived = theme.derive(&ThemeOverride::new().with_density(UiDensity::Compact));
    assert_eq!(derived.ui_metrics().density(), UiDensity::Compact);
}

/// A configuration handed whole is stored in range, like the values of the
/// single setters. A NaN written into a field never equals itself, so the
/// theme looked changed on every later rebuild and took a new revision each
/// time.
#[test]
fn a_configuration_with_values_that_are_not_numbers_does_not_look_changed_forever() {
    use md3_design::tokens::{InteractionEffects, RippleStyle, StateLayerOpacity};
    let mut config = DesignConfig::default().with_seed(Argb::from_u32(0xFF88_99AA));
    config.interaction.ripple.opacity = f32::NAN;
    config.interaction.ripple.expand = f32::INFINITY;
    config.state_layers.hover = f32::NAN;
    config.state_layers.press = 7.0;
    config.elevation.shadow_strength = f32::NAN;
    config.font.width = f32::NAN;

    let mut theme = ThemeManager::from_config(config.clone()).unwrap_or_default();
    assert_eq!(theme.config(), theme.config(), "nothing stored is a NaN");
    assert_eq!(theme.config().interaction, InteractionEffects::DEFAULT);
    assert_eq!(theme.ripple(), RippleStyle::DEFAULT);
    assert_eq!(
        theme.config().state_layers.hover,
        StateLayerOpacity::DEFAULT.hover
    );
    assert_eq!(theme.config().state_layers.press, 1.0);
    assert_eq!(theme.state_layers(), theme.config().state_layers);

    // Setters given the value the theme already has change nothing.
    let revision = theme.revision();
    theme.set_dark_mode(false);
    theme.set_density(UiDensity::Standard);
    theme.set_reduced_motion(false);
    theme.set_ripple(RippleStyle::DEFAULT);
    assert_eq!(theme.revision(), revision);
    // The same odd configuration again is the same theme.
    assert!(theme.set_config(config.clone()).is_ok());
    assert_eq!(theme.revision(), revision);
    assert_eq!(config.sanitized(), *theme.config());
    // A real change still shows.
    theme.set_dark_mode(true);
    assert_ne!(theme.revision(), revision);
}
