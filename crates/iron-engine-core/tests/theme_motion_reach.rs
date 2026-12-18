//! The motion of the theme reaches the layout context and the
//! animations: a context differs when the motion does, a transition follows
//! the springs and the fade of the theme, and the headless host changes the
//! theme's colors, tokens and motion at run time.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::animation::{InteractiveTransition, SpringTrack};
use iron_engine_core::core::conductor::{HeadlessHost, MainContext};
use iron_engine_core::core::theme::{ThemeManager, ThemeOverride};
use iron_engine_core::css::{CssContext, CssVarRegistry};
use md3_design::color::Argb;
use md3_design::motion::{DurationToken, MotionScheme, MotionSpec, SpringPreset};
use md3_design::{ColorRole, MotionTokens, TokenValue};

const DT: f32 = 1.0 / 120.0;

fn frames_to_settle(transition: &mut InteractiveTransition) -> u32 {
    let mut frames = 0;
    while transition.tick(DT) && frames < 10_000 {
        frames += 1;
    }
    frames
}

#[test]
fn the_context_carries_the_motion_and_differs_when_it_does() {
    let app = ThemeManager::default();
    let base = CssContext::new(800.0, 600.0);
    assert_eq!(base.motion, MotionTokens::default());
    let ctx = base.with_motion(app.motion());
    assert_eq!(ctx, base, "the default theme is the default context");

    let panel = app.derive(
        &ThemeOverride::new()
            .with_motion_scheme(MotionScheme::Expressive)
            .with_duration(DurationToken::Medium2, 0.2),
    );
    let scoped = ctx.with_motion(panel.motion());
    assert_ne!(scoped, ctx);
    assert!(!scoped.same_as(&ctx, false));
    assert_eq!(scoped.motion.duration(DurationToken::Medium2), 0.2);
    assert_eq!(
        scoped.motion.spring(SpringPreset::FastSpatial),
        SpringPreset::FastSpatial.params_for(MotionScheme::Expressive)
    );
    // Only a spring tuned differently is enough to tell two contexts apart.
    let mut tuned = app.clone();
    tuned.set_spring(SpringPreset::SlowEffects, Some((500.0, 1.0)));
    assert_ne!(ctx.with_motion(tuned.motion()), ctx);
}

#[test]
fn a_track_takes_the_spring_of_the_theme_only_when_it_changed() {
    let mut track = SpringTrack::new(0.0, SpringPreset::FastSpatial);
    assert_eq!(track.spring(), SpringPreset::FastSpatial.params());
    assert_eq!(track.preset(), SpringPreset::FastSpatial);
    // The default theme is what the constructor already used.
    assert!(!track.set_motion(&MotionTokens::default()));

    let expressive = MotionTokens {
        scheme: MotionScheme::Expressive,
        ..Default::default()
    };
    assert!(track.set_motion(&expressive));
    assert!(!track.set_motion(&expressive));
    assert_eq!(
        track.spring(),
        SpringPreset::FastSpatial.params_for(MotionScheme::Expressive)
    );
    assert!(!track.is_active(), "a spring at rest stays at rest");

    // In flight: position and velocity are kept across the change.
    track.set_target(1.0);
    track.tick(DT);
    let (value, velocity) = (track.value(), track.velocity());
    assert!(track.set_spring(300.0, 1.0));
    assert_eq!((track.value(), track.velocity()), (value, velocity));
    assert!(track.is_active());
    // Values that are not valid are ignored.
    assert!(!track.set_spring(f32::NAN, 1.0));
    assert!(!track.set_spring(-5.0, 1.0));
    assert_eq!(track.spring(), (300.0, 1.0));

    let built = SpringTrack::new(0.0, SpringPreset::SlowSpatial).with_motion(&expressive);
    assert_eq!(
        built.spring(),
        SpringPreset::SlowSpatial.params_for(MotionScheme::Expressive)
    );
}

#[test]
fn an_interactive_transition_follows_new_spring_parameters() {
    let mut standard = InteractiveTransition::new(0.0, SpringPreset::FastEffects);
    standard.set_target(1.0);
    let standard_frames = frames_to_settle(&mut standard);

    // The theme makes the same preset much softer: it takes longer.
    let soft = MotionTokens {
        spec: MotionSpec::default().with_spring(SpringPreset::FastEffects, 60.0, 1.0),
        ..Default::default()
    };
    let mut themed = InteractiveTransition::new(0.0, SpringPreset::FastEffects);
    assert!(themed.set_motion(&soft));
    assert!(!themed.set_motion(&soft), "the same motion changes nothing");
    assert_eq!(themed.spring(), (60.0, 1.0));
    themed.set_target(1.0);
    let themed_frames = frames_to_settle(&mut themed);
    assert!(
        themed_frames > standard_frames * 2,
        "{themed_frames} vs {standard_frames}"
    );
    assert_eq!(themed.value(), 1.0);

    // Retuned in flight, the transition continues from where it is.
    let mut flying = InteractiveTransition::new(0.0, SpringPreset::FastEffects);
    flying.set_target(1.0);
    flying.tick(DT);
    let (value, velocity) = (flying.value(), flying.velocity());
    assert!(value > 0.0 && value < 1.0);
    assert!(flying.set_motion(&soft));
    assert_eq!((flying.value(), flying.velocity()), (value, velocity));
    assert!(flying.is_active());
    flying.set_motion(&MotionTokens::default());
    assert_eq!(flying.spring(), SpringPreset::FastEffects.params());
    frames_to_settle(&mut flying);
    assert_eq!(flying.value(), 1.0);
}

#[test]
fn the_reduced_motion_fade_lasts_what_the_theme_says() {
    let fade_frames = |seconds: Option<f32>| {
        let mut transition = InteractiveTransition::new(0.0, SpringPreset::FastEffects);
        if let Some(seconds) = seconds {
            let motion = MotionTokens {
                spec: MotionSpec::default().with_reduced_fade(seconds),
                ..Default::default()
            };
            assert!(transition.set_motion(&motion));
            assert_eq!(transition.reduced_fade(), seconds);
        }
        transition.set_reduced_motion(true);
        transition.set_target(1.0);
        let frames = frames_to_settle(&mut transition);
        assert_eq!(transition.value(), 1.0);
        frames
    };
    let default = fade_frames(None);
    // 0.15 s at 120 Hz.
    assert!((17..=19).contains(&default), "{default}");
    let long = fade_frames(Some(0.3));
    assert!((35..=37).contains(&long), "{long}");
    assert_eq!(fade_frames(Some(0.0)), 0, "a zero fade lands at once");
}

#[test]
fn the_headless_host_changes_colors_tokens_and_motion() {
    let brand = Argb::from_rgb(0x00, 0x5A, 0xC1);
    let mut host = HeadlessHost::new();
    assert!(host.set_color(ColorRole::Primary, Some(brand)));
    assert!(!host.set_color(ColorRole::Primary, Some(brand)));
    assert_eq!(host.theme().scheme().primary, brand);
    assert!(host.set_color(ColorRole::Primary, None));
    assert_ne!(host.theme().scheme().primary, brand);

    assert!(host.set_token("brand", Some(TokenValue::Color(brand))));
    assert!(!host.set_token("brand", Some(TokenValue::Color(brand))));
    assert_eq!(host.theme().token_color("brand"), Some(brand));
    assert!(host.set_token("brand", None));
    assert!(!host.set_token("brand", None));

    let spec = MotionSpec::default().with_duration_scale(0.5);
    assert!(host.set_motion_spec(spec));
    assert!(!host.set_motion_spec(spec));
    assert_eq!(host.theme().duration(DurationToken::Short4), 0.1);
}

/// `same_as` is the comparison every clean retained widget pays on a layout
/// pass: it agrees with `==` on every field, and leaves the environment out
/// only when asked to.
#[test]
fn same_as_agrees_with_equality_and_skips_the_environment_on_request() {
    use iron_engine_core::css::values::CssEnv;
    use md3_design::tokens::{InteractionEffects, StateLayerOpacity};
    use md3_design::{SlotSet, StyleSlot, TextDirection};

    let base = CssContext::new(800.0, 600.0);
    assert!(base.same_as(&base, true) && base.same_as(&base, false));
    assert!(base.same_as(&CssContext::new(800.0, 600.0), true));

    let mut theme = ThemeManager::default();
    theme.set_text_scale(1.5).unwrap_or_default();
    let mut slots = SlotSet::EMPTY;
    slots.insert(StyleSlot::Card);
    let mut root = base;
    root.root_font_size = 20.0;
    let mut parent = base;
    parent.parent_font_size = 20.0;
    let mut scale = base;
    scale.scale_factor = 2.0;
    let mut metrics = base;
    metrics.ui_metrics = theme.ui_metrics();
    let mut locale = base;
    locale.locale = iron_engine_core::locale::Locale::PtBr;
    let different = [
        base.with_viewport(801.0, 600.0),
        base.with_viewport(800.0, 601.0),
        root,
        parent,
        scale,
        metrics,
        locale,
        base.with_direction(TextDirection::Rtl),
        base.with_glass_slots(slots),
        base.with_styled_states(slots),
        base.with_state_layers(StateLayerOpacity::DEFAULT.without_interaction()),
        base.with_effects(InteractionEffects::DEFAULT.without_ripple()),
        base.with_motion(MotionTokens {
            reduced: true,
            ..MotionTokens::default()
        }),
        base.with_motion(MotionTokens {
            spec: MotionSpec::default().with_duration_scale(2.0),
            ..MotionTokens::default()
        }),
    ];
    for (index, other) in different.iter().enumerate() {
        assert_ne!(*other, base, "case {index}");
        assert!(!other.same_as(&base, false), "case {index}");
        assert!(!base.same_as(other, true), "case {index}");
        assert!(other.same_as(other, true), "case {index}");
    }

    // The environment counts only for a layout that read it.
    let keyboard = base.with_env(CssEnv::new([0.0; 4], 300.0));
    assert_ne!(keyboard, base);
    assert!(keyboard.same_as(&base, false));
    assert!(!keyboard.same_as(&base, true));
    assert!(!different[0]
        .with_env(CssEnv::new([0.0; 4], 300.0))
        .same_as(&base, false));
}

/// The default motion is told apart by its mask alone, and a theme that sets
/// an entry to its Material 3 value hands the layout the default context.
#[test]
fn a_theme_with_the_defaults_spelled_out_is_the_default_context() {
    let mut theme = ThemeManager::default();
    let revision = theme.revision();
    theme.set_duration_scale(1.0);
    theme.set_duration(DurationToken::Medium2, 0.3);
    assert_eq!(theme.revision(), revision);
    let base = CssContext::new(800.0, 600.0);
    assert!(base.with_motion(theme.motion()).same_as(&base, true));
    assert!(std::mem::size_of::<MotionSpec>() > 64, "worth a short cut");
}

#[test]
fn the_headless_host_changes_the_interaction_effects() {
    use md3_design::tokens::RippleStyle;
    use md3_design::InteractionEffects;

    let mut host = HeadlessHost::new();
    assert!(!host.set_interaction_effects(InteractionEffects::DEFAULT));
    let effects = InteractionEffects::DEFAULT
        .with_state_layer(false)
        .with_ripple(RippleStyle::DEFAULT.with_opacity(0.3));
    let handle = host.handle();
    let _ = handle.post(move |ctx| {
        assert!(ctx.set_interaction_effects(effects));
        assert!(!ctx.set_interaction_effects(effects));
    });
    let _ = host.drain();
    assert_eq!(host.redraw_count(), 1);
    assert_eq!(host.theme().interaction_effects(), effects);
    assert_eq!(host.theme().state_layers().hover, 0.0);
    // A duration that is not a number takes the Material 3 one, which
    // `effects` already has: nothing changes.
    let mut odd = effects;
    odd.ripple.expand = f32::NAN;
    assert!(!host.set_interaction_effects(odd));
}

/// A request that changes nothing visible asks for no redraw: a motion entry
/// set to its default, a pin under high contrast.
#[test]
fn the_headless_host_does_not_redraw_for_a_change_nobody_sees() {
    let brand = Argb::from_rgb(0x00, 0x5A, 0xC1);
    let mut host = HeadlessHost::new();
    assert!(!host.set_motion_spec(MotionSpec::default().with_duration_scale(1.0)));
    assert!(host.set_contrast(md3_design::color::ContrastLevel::High));
    let handle = host.handle();
    let _ = handle.post(|_| {});
    let _ = host.drain();
    let redraws = host.redraw_count();
    let revision = host.theme().revision();
    let _ = handle.post(move |ctx| {
        assert!(
            ctx.set_color(ColorRole::Primary, Some(brand)),
            "the pin is kept"
        );
        assert!(!ctx.set_color(ColorRole::Primary, Some(brand)));
    });
    let _ = host.drain();
    assert_eq!(host.theme().pinned_color(ColorRole::Primary), Some(brand));
    assert_eq!(host.theme().revision(), revision);
    assert_eq!(host.redraw_count(), redraws, "no pixel changed");
    assert!(host.set_contrast(md3_design::color::ContrastLevel::Standard));
    assert_eq!(host.theme().scheme().primary, brand);
}

#[test]
fn the_variable_registry_follows_the_application_tokens() {
    let mut theme = ThemeManager::default();
    theme.set_token("gap", Some(12.0.into()));
    theme.set_token("accent", Some(ColorRole::Primary.into()));
    let mut registry = CssVarRegistry::from_design_tokens(theme.tokens());
    assert_eq!(registry.get("--app-gap"), Some("12"));
    assert_eq!(
        registry.get("--app-accent"),
        registry.get("--md-sys-color-primary")
    );
    assert_eq!(
        registry.get("--md-sys-motion-duration-medium2"),
        Some("300ms")
    );
    registry.set("--custom", "1");
    theme.set_token("gap", None);
    registry.sync_design_tokens(theme.tokens());
    assert_eq!(registry.get("--app-gap"), None);
    assert!(registry.get("--app-accent").is_some());
    assert_eq!(registry.get("--custom"), Some("1"));
}
