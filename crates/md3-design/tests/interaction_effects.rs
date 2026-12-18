//! The interaction effects of the theme: one switch for the state layer and
//! one ripple style, set in the configuration, on the live theme, in a
//! `ThemeOverride` and per instance.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use md3_design::app_style::{StateColor, StyleOverride};
use md3_design::color::ContrastLevel;
use md3_design::tokens::{InteractionEffects, RipplePatch, RippleStyle, StateLayerOpacity};
use md3_design::{ColorRole, DesignConfig, ThemeManager, ThemeOverride};

#[test]
fn the_default_effects_are_the_values_the_engine_always_had() {
    let effects = InteractionEffects::default();
    assert!(effects.state_layer);
    assert!(effects.ripple.enabled);
    assert_eq!(effects.ripple.color, None);
    assert_eq!(effects.ripple.opacity, 0.12);
    assert_eq!((effects.ripple.expand, effects.ripple.fade), (0.225, 0.150));
    let theme = ThemeManager::default();
    assert_eq!(theme.interaction_effects(), effects);
    assert_eq!(theme.state_layers(), StateLayerOpacity::DEFAULT);
}

#[test]
fn the_switch_zeroes_the_interaction_levels_and_keeps_the_disabled_ones() {
    let levels = StateLayerOpacity {
        hover: 0.2,
        focus: 0.3,
        press: 0.4,
        drag: 0.5,
        ..StateLayerOpacity::DEFAULT
    };
    let off = InteractionEffects::DEFAULT
        .with_state_layer(false)
        .levels(levels);
    assert_eq!(
        (off.hover, off.focus, off.press, off.drag),
        (0.0, 0.0, 0.0, 0.0)
    );
    assert_eq!(off.disabled_container, levels.disabled_container);
    assert_eq!(off.disabled_content, levels.disabled_content);
    assert_eq!(InteractionEffects::DEFAULT.levels(levels), levels);
    // Every state resolves to no layer; a disabled control too, as before.
    for (dragged, pressed, focused, hovered) in [
        (true, false, false, false),
        (false, true, false, false),
        (false, false, true, false),
        (false, false, false, true),
    ] {
        assert_eq!(
            off.interaction_dragged(false, dragged, pressed, focused, hovered),
            0.0
        );
    }
    // Drag wins over press, focus and hover.
    assert_eq!(
        levels.interaction_dragged(false, true, true, true, true),
        0.5
    );
    assert_eq!(
        levels.interaction_dragged(false, false, true, true, true),
        0.4
    );
    assert_eq!(levels.interaction(false, true, true, true), 0.4);
    assert_eq!(
        levels.interaction_dragged(true, true, true, true, true),
        0.0
    );
}

#[test]
fn the_theme_applies_the_switch_to_the_levels_every_widget_reads() {
    let mut theme = ThemeManager::default();
    theme.set_state_layers(StateLayerOpacity {
        hover: 0.3,
        ..StateLayerOpacity::DEFAULT
    });
    assert_eq!(theme.state_layers().hover, 0.3);
    let revision = theme.revision();
    theme.set_state_layer(true);
    theme.set_ripple(RippleStyle::DEFAULT);
    theme.set_interaction_effects(InteractionEffects::DEFAULT);
    assert_eq!(theme.revision(), revision, "the same value changes nothing");

    theme.set_state_layer(false);
    assert!(theme.revision() > revision);
    let levels = theme.state_layers();
    assert_eq!(
        (levels.hover, levels.focus, levels.press, levels.drag),
        (0.0, 0.0, 0.0, 0.0)
    );
    assert_eq!(
        levels.disabled_container,
        StateLayerOpacity::DEFAULT.disabled_container
    );
    assert_eq!(
        levels.disabled_content,
        StateLayerOpacity::DEFAULT.disabled_content
    );
    assert_eq!(theme.tokens().state, levels);
    // What the app configured is kept, and comes back with the switch.
    assert_eq!(theme.config().state_layers.hover, 0.3);
    theme.set_state_layer(true);
    assert_eq!(theme.state_layers().hover, 0.3);
}

#[test]
fn the_configuration_and_the_scope_set_the_effects() {
    let pink = StateColor::Role(ColorRole::Tertiary);
    let theme = ThemeManager::from_config(
        DesignConfig::default()
            .with_state_layer(false)
            .with_ripple(RippleStyle::DEFAULT.with_color(pink).with_opacity(0.3)),
    )
    .expect("a valid configuration");
    assert!(!theme.state_layer());
    assert_eq!(theme.ripple().color, Some(pink));
    assert_eq!(theme.ripple().opacity, 0.3);

    // A scope changes only what it names, over the theme outside.
    let scoped = theme.derive(
        &ThemeOverride::new()
            .with_state_layer(true)
            .with_ripple(RipplePatch::NONE.durations(0.4, 0.2)),
    );
    assert!(scoped.state_layer());
    assert_eq!(
        scoped.state_layers().hover,
        StateLayerOpacity::DEFAULT.hover
    );
    assert_eq!(scoped.ripple().color, Some(pink));
    assert_eq!(scoped.ripple().opacity, 0.3);
    assert_eq!((scoped.ripple().expand, scoped.ripple().fade), (0.4, 0.2));
    assert!(
        !theme.state_layer(),
        "the theme outside the scope is the same"
    );
    assert!(
        !theme
            .derive(&ThemeOverride::new().without_ripple())
            .ripple()
            .enabled
    );
}

#[test]
fn the_instance_patch_goes_over_the_ripple_of_the_theme() {
    let theme = RippleStyle::DEFAULT.with_opacity(0.2);
    assert_eq!(RipplePatch::NONE.over(theme), theme);
    assert!(StyleOverride::NONE.ripple.is_empty());
    assert!(StyleOverride::NONE.is_empty());
    let local = StyleOverride::NONE.ripple(RipplePatch::NONE.opacity(0.5));
    assert!(!local.is_empty());
    let own = local.ripple.over(theme);
    assert_eq!(own.opacity, 0.5);
    assert_eq!((own.expand, own.fade), (theme.expand, theme.fade));
    assert!(!StyleOverride::NONE
        .without_ripple()
        .ripple
        .over(theme)
        .is_visible());
}

#[test]
fn values_that_are_not_valid_fall_back_and_the_style_can_show_nothing() {
    let bad = RippleStyle::DEFAULT
        .with_opacity(f32::NAN)
        .with_durations(f32::NAN, f32::INFINITY)
        .sanitized();
    assert_eq!(bad, RippleStyle::DEFAULT);
    assert!(!RippleStyle::OFF.is_visible());
    assert!(!RippleStyle::DEFAULT.with_opacity(0.0).is_visible());
    assert!(RippleStyle::DEFAULT.is_visible());
}

#[test]
fn high_contrast_drops_the_colour_of_the_app_and_keeps_the_opacity() {
    let mut theme = ThemeManager::default();
    theme.set_ripple(
        RippleStyle::DEFAULT
            .with_color(StateColor::Role(ColorRole::Tertiary))
            .with_opacity(0.3),
    );
    let content = theme.scheme().on_surface;
    assert_eq!(
        theme.ripple_color(&theme.ripple(), content),
        theme.scheme().tertiary
    );
    theme.set_contrast(ContrastLevel::High);
    let content = theme.scheme().on_surface;
    assert_eq!(theme.ripple_color(&theme.ripple(), content), content);
    assert_eq!(theme.ripple().opacity, 0.3);
}

#[test]
fn the_effects_are_published_as_css_variables() {
    let mut theme = ThemeManager::default();
    let var = |theme: &ThemeManager, name: &str| {
        theme
            .tokens()
            .to_css_vars()
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
            .unwrap_or_else(|| panic!("{name} is published"))
    };
    assert_eq!(var(&theme, "--iron-sys-ripple-color"), "currentColor");
    theme.set_state_layer(false);
    theme.set_ripple(RippleStyle::OFF);
    let off = var(&theme, "--iron-sys-ripple");
    let layer = var(&theme, "--iron-sys-state-layer");
    theme.set_state_layer(true);
    theme.set_ripple(RippleStyle::DEFAULT);
    assert_ne!(var(&theme, "--iron-sys-ripple"), off);
    assert_ne!(var(&theme, "--iron-sys-state-layer"), layer);
}

/// The exported ripple color is the one painted: under high contrast and
/// forced colors the wave takes the content color, whatever the application
/// set.
#[test]
fn the_ripple_color_variable_is_the_color_painted() {
    use md3_design::{DesignTokens, SystemUiPreferences};
    let var = |theme: &ThemeManager| {
        theme
            .tokens()
            .to_css_vars()
            .into_iter()
            .find(|(key, _)| key == "--iron-sys-ripple-color")
            .map(|(_, value)| value)
            .unwrap_or_default()
    };
    let config = DesignConfig::default()
        .with_ripple(RippleStyle::DEFAULT.with_color(StateColor::Role(ColorRole::Tertiary)));
    let mut theme = ThemeManager::from_config(config.clone()).unwrap();
    assert_eq!(var(&theme), theme.scheme().tertiary.to_hex());

    // The application's own high contrast.
    theme.set_contrast(ContrastLevel::High);
    assert_eq!(var(&theme), "currentColor");
    assert_eq!(theme.ripple().color, None, "the ripple in force");
    assert!(
        theme.config().interaction.ripple.color.is_some(),
        "the setting is kept"
    );
    theme.set_contrast(ContrastLevel::Standard);
    assert_eq!(var(&theme), theme.scheme().tertiary.to_hex());

    // The system forcing its colors.
    theme.set_system_preferences(SystemUiPreferences {
        high_contrast: Some(true),
        ..Default::default()
    });
    assert!(theme.forced_colors());
    assert_eq!(var(&theme), "currentColor");
    let content = theme.scheme().on_surface;
    assert_eq!(theme.ripple_color(&theme.ripple(), content), content);

    // Tokens resolved without a theme manager.
    let tokens = DesignTokens::resolve(&config.with_contrast(ContrastLevel::High)).unwrap();
    assert_eq!(tokens.effects.ripple.color, None);
}

/// The press effect travels like the rest of the ripple: theme, scope and
/// instance, with the CSS variable reporting the one in force.
#[test]
fn the_press_effect_is_set_like_the_ripple_and_reported_in_css() {
    use md3_design::tokens::{PressEffect, PressEffectId};
    let var = |theme: &ThemeManager| {
        theme
            .tokens()
            .to_css_vars()
            .into_iter()
            .find(|(key, _)| key == "--iron-sys-press-effect")
            .map(|(_, value)| value)
            .unwrap_or_default()
    };
    assert_eq!(var(&ThemeManager::default()), "ripple");
    let flat = ThemeManager::from_config(
        DesignConfig::default()
            .with_ripple(RippleStyle::DEFAULT.with_effect(PressEffect::Highlight)),
    )
    .expect("theme");
    assert_eq!(flat.ripple().effect, PressEffect::Highlight);
    assert_eq!(var(&flat), "highlight");
    let quiet = ThemeManager::default()
        .derive(&ThemeOverride::new().with_ripple(RipplePatch::NONE.effect(PressEffect::None)));
    assert_eq!(quiet.ripple().effect, PressEffect::None);
    assert!(!quiet.ripple().is_visible());
    assert_eq!(var(&quiet), "none");
    let id = PressEffectId::fresh();
    let local = StyleOverride::NONE.ripple(RipplePatch::NONE.effect(PressEffect::Custom(id)));
    assert_eq!(
        local.ripple.over(flat.ripple()).effect,
        PressEffect::Custom(id)
    );
    assert_eq!(
        PressEffect::Custom(id).name(),
        format!("custom-{}", id.get())
    );
    // A patch that does not name the effect keeps the inherited one, and the
    // other fields of the ripple are untouched by a patch that only names it.
    assert_eq!(
        RipplePatch::NONE.opacity(0.3).over(flat.ripple()).effect,
        PressEffect::Highlight
    );
    let only_effect = RipplePatch::NONE
        .effect(PressEffect::Highlight)
        .over(RippleStyle::DEFAULT);
    assert_eq!(
        only_effect,
        RippleStyle::DEFAULT.with_effect(PressEffect::Highlight)
    );
    // High contrast drops the color, not the effect.
    let mut contrast = flat.clone();
    contrast.set_system_preferences(md3_design::SystemUiPreferences {
        high_contrast: Some(true),
        ..Default::default()
    });
    assert_eq!(contrast.ripple().effect, PressEffect::Highlight);
}
