//! Motion tokens of the theme: the defaults are the Material 3 table, the
//! application and a scope change them, and springs can be tuned per preset.

#![allow(clippy::unwrap_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use md3_design::motion::{
    CubicBezier, DurationToken, Ease, EasingToken, MotionScheme, MotionSpec, SpringPreset,
    SpringSolver, REDUCED_MOTION_FADE,
};
use md3_design::{DesignConfig, DesignTokens, MotionTokens, ThemeManager, ThemeOverride};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn the_defaults_are_the_material3_table() {
    let motion = ThemeManager::default().motion();
    let millis = [
        50, 100, 150, 200, 250, 300, 350, 400, 450, 500, 550, 600, 700, 800, 900, 1000,
    ];
    for (token, ms) in DurationToken::ALL.into_iter().zip(millis) {
        assert_eq!(token.default_millis(), ms, "{token:?}");
        assert!(
            close(motion.duration(token), f32::from(ms) / 1000.0),
            "{token:?}"
        );
    }
    let curves = [
        (EasingToken::Emphasized, [0.2, 0.0, 0.0, 1.0]),
        (EasingToken::EmphasizedDecelerate, [0.05, 0.7, 0.1, 1.0]),
        (EasingToken::EmphasizedAccelerate, [0.3, 0.0, 0.8, 0.15]),
        (EasingToken::Standard, [0.2, 0.0, 0.0, 1.0]),
        (EasingToken::StandardDecelerate, [0.0, 0.0, 0.0, 1.0]),
        (EasingToken::StandardAccelerate, [0.3, 0.0, 1.0, 1.0]),
        (EasingToken::Linear, [0.0, 0.0, 1.0, 1.0]),
    ];
    assert_eq!(curves.len(), EasingToken::ALL.len());
    for (token, [x1, y1, x2, y2]) in curves {
        assert_eq!(
            motion.easing(token),
            CubicBezier::new(x1, y1, x2, y2),
            "{token:?}"
        );
    }
    assert_eq!(motion.duration_scale(), 1.0);
    assert_eq!(motion.reduced_fade(), REDUCED_MOTION_FADE);
    assert!(motion.spec.is_default());
    for preset in SpringPreset::ALL {
        assert_eq!(motion.spring(preset), preset.params(), "{preset:?}");
    }
    assert_eq!(MotionTokens::default(), motion);
}

#[test]
fn overrides_change_the_lookups() {
    let curve = CubicBezier::new(0.4, 0.0, 0.2, 1.0);
    let theme = ThemeManager::from_config(
        DesignConfig::default()
            .with_duration(DurationToken::Medium2, 0.24)
            .with_easing(EasingToken::Standard, curve)
            .with_spring(SpringPreset::FastSpatial, 1000.0, 0.8)
            .with_duration_scale(0.5),
    )
    .unwrap();
    assert!(close(theme.duration(DurationToken::Medium2), 0.12));
    assert!(close(theme.duration(DurationToken::Short2), 0.05));
    assert!(close(
        theme.motion().spec.base_duration(DurationToken::Medium2),
        0.24
    ));
    assert_eq!(theme.easing(EasingToken::Standard), curve);
    assert_eq!(
        theme.easing(EasingToken::Emphasized),
        CubicBezier::emphasized()
    );
    assert_eq!(theme.spring(SpringPreset::FastSpatial), (1000.0, 0.8));
    assert_eq!(
        theme.spring(SpringPreset::SlowSpatial),
        SpringPreset::SlowSpatial.params()
    );
    assert_eq!(theme.duration_scale(), 0.5);
    assert!(close(
        theme.motion().ease(EasingToken::Standard).sample(0.5),
        curve.evaluate(0.5)
    ));
}

#[test]
fn a_tuned_spring_wins_in_both_schemes_and_the_rest_follow_the_scheme() {
    let mut theme = ThemeManager::default();
    theme.set_motion_scheme(MotionScheme::Expressive);
    assert_eq!(
        theme.spring(SpringPreset::FastSpatial),
        SpringPreset::FastSpatial.params_for(MotionScheme::Expressive)
    );
    theme.set_spring(SpringPreset::FastSpatial, Some((900.0, 0.7)));
    assert_eq!(theme.spring(SpringPreset::FastSpatial), (900.0, 0.7));
    assert_eq!(
        theme.spring(SpringPreset::DefaultSpatial),
        SpringPreset::DefaultSpatial.params_for(MotionScheme::Expressive)
    );
    theme.set_motion_scheme(MotionScheme::Standard);
    assert_eq!(theme.spring(SpringPreset::FastSpatial), (900.0, 0.7));
    theme.set_spring(SpringPreset::FastSpatial, None);
    assert_eq!(
        theme.spring(SpringPreset::FastSpatial),
        SpringPreset::FastSpatial.params()
    );
    assert!(theme.motion_spec().is_default());
}

#[test]
fn setters_keep_the_revision_on_the_same_value() {
    let mut theme = ThemeManager::default();
    theme.set_duration(DurationToken::Long1, 0.4);
    theme.set_easing(EasingToken::Linear, CubicBezier::new(0.1, 0.1, 0.9, 0.9));
    theme.set_spring(SpringPreset::SlowEffects, Some((500.0, 1.0)));
    theme.set_duration_scale(2.0);
    let revision = theme.revision();
    theme.set_duration(DurationToken::Long1, 0.4);
    theme.set_easing(EasingToken::Linear, CubicBezier::new(0.1, 0.1, 0.9, 0.9));
    theme.set_spring(SpringPreset::SlowEffects, Some((500.0, 1.0)));
    theme.set_duration_scale(2.0);
    theme.set_motion_spec(theme.motion_spec());
    assert_eq!(theme.revision(), revision);
    theme.set_duration_scale(1.5);
    assert_ne!(theme.revision(), revision);
    assert!(close(theme.duration(DurationToken::Long1), 0.6));
}

#[test]
fn invalid_values_are_ignored_and_limits_hold() {
    let spec = MotionSpec::default()
        .with_duration(DurationToken::Short1, f32::NAN)
        .with_duration_scale(f32::INFINITY)
        .with_spring(SpringPreset::FastEffects, -1.0, 1.0)
        .with_spring(SpringPreset::SlowEffects, 100.0, f32::NAN)
        .with_easing(
            EasingToken::Linear,
            CubicBezier::new(f32::NAN, 0.0, 1.0, 1.0),
        )
        .with_reduced_fade(f32::NAN);
    assert_eq!(spec, MotionSpec::default());
    let spec = MotionSpec::default()
        .with_duration(DurationToken::Short1, -3.0)
        .with_duration_scale(99.0)
        .with_spring(SpringPreset::FastEffects, 100.0, 0.0)
        .with_easing(EasingToken::Linear, CubicBezier::new(-1.0, 2.0, 3.0, -2.0))
        .with_reduced_fade(0.05);
    assert_eq!(spec.base_duration(DurationToken::Short1), 0.0);
    assert_eq!(spec.duration_scale(), 10.0);
    assert_eq!(
        spec.spring(SpringPreset::FastEffects),
        Some((100.0, md3_design::motion::MIN_DAMPING_RATIO))
    );
    assert_eq!(
        spec.easing(EasingToken::Linear),
        CubicBezier::new(0.0, 2.0, 1.0, -2.0)
    );
    assert_eq!(spec.reduced_fade(), 0.05);
}

#[test]
fn a_scope_changes_motion_for_its_subtree_only() {
    let mut app = ThemeManager::default();
    app.set_duration(DurationToken::Short4, 0.18);
    let panel = app.derive(
        &ThemeOverride::new()
            .with_motion_scheme(MotionScheme::Expressive)
            .with_duration(DurationToken::Medium2, 0.2)
            .with_spring(SpringPreset::SlowSpatial, 250.0, 0.7)
            .with_duration_scale(2.0),
    );
    assert_eq!(panel.motion_scheme(), MotionScheme::Expressive);
    assert!(close(panel.duration(DurationToken::Medium2), 0.4));
    // What the app set is inherited under the entries the scope set.
    assert!(close(panel.duration(DurationToken::Short4), 0.36));
    assert_eq!(panel.spring(SpringPreset::SlowSpatial), (250.0, 0.7));
    assert_eq!(
        panel.spring(SpringPreset::FastSpatial),
        SpringPreset::FastSpatial.params_for(MotionScheme::Expressive)
    );
    assert_ne!(panel.motion(), app.motion());

    assert_eq!(app.motion_scheme(), MotionScheme::Standard);
    assert!(close(app.duration(DurationToken::Medium2), 0.3));
    assert!(close(app.duration(DurationToken::Short4), 0.18));
    assert_eq!(
        app.spring(SpringPreset::SlowSpatial),
        SpringPreset::SlowSpatial.params()
    );
}

#[test]
fn css_variables_carry_durations_and_easings() {
    let get = |tokens: &DesignTokens, name: &str| {
        tokens
            .to_css_vars()
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v)
    };
    let base = DesignTokens::default();
    assert_eq!(
        get(&base, "--md-sys-motion-duration-short1").as_deref(),
        Some("50ms")
    );
    assert_eq!(
        get(&base, "--md-sys-motion-duration-extra-long4").as_deref(),
        Some("1000ms")
    );
    assert_eq!(
        get(&base, "--md-sys-motion-easing-emphasized-decelerate").as_deref(),
        Some("cubic-bezier(0.05, 0.7, 0.1, 1)")
    );
    assert_eq!(
        get(&base, "--md-sys-motion-easing-linear").as_deref(),
        Some("cubic-bezier(0, 0, 1, 1)")
    );
    assert_eq!(
        get(&base, "--iron-sys-motion-duration-scale").as_deref(),
        Some("1")
    );
    let names: Vec<String> = base
        .to_css_vars()
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| {
            n.starts_with("--md-sys-motion-duration-") || n.starts_with("--md-sys-motion-easing-")
        })
        .collect();
    assert_eq!(names.len(), 16 + 7);

    let tuned = DesignTokens::resolve(
        &DesignConfig::default()
            .with_duration(DurationToken::Medium2, 0.24)
            .with_duration_scale(0.5)
            .with_spring(SpringPreset::FastSpatial, 1000.0, 0.8),
    )
    .unwrap();
    assert_eq!(
        get(&tuned, "--md-sys-motion-duration-medium2").as_deref(),
        Some("120ms")
    );
    assert_eq!(
        get(&tuned, "--md-sys-motion-spring-fast-spatial-stiffness").as_deref(),
        Some("1000")
    );
}

#[test]
fn solvers_and_spring_eases_take_the_theme_parameters() {
    let motion = ThemeManager::from_config(
        DesignConfig::default()
            .with_motion(MotionScheme::Expressive)
            .with_spring(SpringPreset::DefaultEffects, 400.0, 1.0),
    )
    .unwrap()
    .motion();
    let expressive = motion.solver(2.0, SpringPreset::FastSpatial);
    assert_eq!(
        (expressive.stiffness, expressive.damping_ratio),
        SpringPreset::FastSpatial.params_for(MotionScheme::Expressive)
    );
    assert_eq!((expressive.position, expressive.target), (2.0, 2.0));
    let tuned = motion.solver(0.0, SpringPreset::DefaultEffects);
    assert_eq!((tuned.stiffness, tuned.damping_ratio), (400.0, 1.0));

    // Explicit parameters, and the preset constructor unchanged.
    let explicit = SpringSolver::with_params(1.0, 400.0, 1.0);
    assert_eq!((explicit.stiffness, explicit.damping_ratio), (400.0, 1.0));
    let (k, zeta) = SpringPreset::FastSpatial.params();
    assert_eq!(
        SpringSolver::with_params(0.0, k, zeta),
        SpringSolver::new(0.0, SpringPreset::FastSpatial)
    );
    let invalid = SpringSolver::with_params(0.0, f32::NAN, -1.0);
    assert_eq!(
        (invalid.stiffness, invalid.damping_ratio),
        SpringPreset::DefaultSpatial.params()
    );

    // A spring in flight keeps position and velocity when retuned.
    let mut solver = SpringSolver::new(0.0, SpringPreset::DefaultSpatial);
    solver.set_target(1.0);
    solver.step(0.05);
    let (position, velocity) = (solver.position, solver.velocity);
    assert!(solver.set_params(200.0, 0.5));
    assert!(!solver.set_params(200.0, 0.5));
    assert_eq!((solver.position, solver.velocity), (position, velocity));

    // The spring curve of the Standard scheme is the one `Ease::spring` had.
    let standard = Ease::spring(SpringPreset::FastSpatial);
    let same = MotionTokens::default().spring_ease(SpringPreset::FastSpatial);
    let overshooting = motion.spring_ease(SpringPreset::FastSpatial);
    let mut differs = false;
    for i in 0..=20 {
        let t = i as f32 / 20.0;
        assert_eq!(standard.sample(t), same.sample(t));
        differs |= (standard.sample(t) - overshooting.sample(t)).abs() > 1e-3;
    }
    assert!(differs, "the expressive spring has another trajectory");
    let peak = (0..=100)
        .map(|i| overshooting.sample(i as f32 / 100.0))
        .fold(0.0f32, f32::max);
    assert!(peak > 1.0, "the expressive spatial spring overshoots");
}

/// A value equal to the Material 3 one is the same as no value: the theme
/// resolves nothing and keeps its revision.
#[test]
fn a_value_equal_to_the_default_keeps_the_revision() {
    let mut theme = ThemeManager::default();
    let revision = theme.revision();
    theme.set_duration_scale(1.0);
    theme.set_duration(DurationToken::Medium2, 0.3);
    theme.set_easing(
        EasingToken::Emphasized,
        EasingToken::Emphasized.default_curve(),
    );
    theme.set_reduced_fade(REDUCED_MOTION_FADE);
    theme.set_motion_spec(
        MotionSpec::default()
            .with_duration_scale(1.0)
            .with_duration(DurationToken::Short1, 0.05),
    );
    assert_eq!(theme.revision(), revision);
    assert!(theme.motion_spec().is_default());
    assert_eq!(theme.motion(), MotionTokens::default());

    // A whole configuration that spells the defaults out is the default one.
    let spelled = DesignConfig::default()
        .with_duration_scale(1.0)
        .with_reduced_fade(REDUCED_MOTION_FADE);
    theme.set_config(spelled.clone()).unwrap();
    assert_eq!(theme.revision(), revision);
    assert_eq!(
        DesignTokens::resolve(&spelled).unwrap().motion,
        MotionTokens::default()
    );

    // Going back to the default is the default again.
    theme.set_duration_scale(2.0);
    assert_ne!(theme.revision(), revision);
    theme.set_duration_scale(1.0);
    assert!(theme.motion_spec().is_default());
    assert_eq!(theme, ThemeManager::default());
    let back = theme.revision();
    theme.set_duration_scale(1.0);
    assert_eq!(theme.revision(), back);
}

/// A scope can still set an entry back to its Material 3 value over a parent
/// that changed it.
#[test]
fn a_scope_sets_an_entry_back_to_the_default_over_its_parent() {
    let mut app = ThemeManager::default();
    app.set_duration_scale(2.0);
    app.set_duration(DurationToken::Short1, 0.07);
    let scoped = app.derive(
        &ThemeOverride::new()
            .with_duration_scale(1.0)
            .with_duration(DurationToken::Short1, 0.05),
    );
    assert_eq!(scoped.duration_scale(), 1.0);
    assert!(close(scoped.duration(DurationToken::Short1), 0.05));
    assert!(scoped.motion_spec().is_default());
    assert_eq!(scoped.motion(), MotionTokens::default());
    assert!(close(app.duration(DurationToken::Short1), 0.14));
}

#[test]
fn the_reduced_fade_is_set_like_every_other_motion_entry() {
    let theme = ThemeManager::from_config(DesignConfig::default().with_reduced_fade(0.05)).unwrap();
    assert_eq!(theme.reduced_fade(), 0.05);
    assert_eq!(theme.motion().reduced_fade(), 0.05);

    let mut live = ThemeManager::default();
    assert_eq!(live.reduced_fade(), REDUCED_MOTION_FADE);
    live.set_reduced_fade(0.3);
    assert_eq!(live.reduced_fade(), 0.3);
    let revision = live.revision();
    live.set_reduced_fade(0.3);
    live.set_reduced_fade(f32::NAN);
    assert_eq!(live.revision(), revision, "same value, invalid value");
    live.set_reduced_fade(1000.0);
    assert_eq!(live.reduced_fade(), 60.0);

    // A scope changes it for its subtree and keeps the rest.
    live.set_duration_scale(2.0);
    let scoped = live.derive(&ThemeOverride::new().with_reduced_fade(0.0));
    assert_eq!(scoped.reduced_fade(), 0.0);
    assert_eq!(scoped.duration_scale(), 2.0);
    assert_eq!(live.reduced_fade(), 60.0);
    // The fade is not a token duration: the scale leaves it alone.
    assert_eq!(live.motion().reduced_fade(), 60.0);
}
