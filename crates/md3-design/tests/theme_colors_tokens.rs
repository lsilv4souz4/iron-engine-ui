//! Colors pinned to single roles and application tokens: a pin changes its
//! role and nothing it does not have to, a scope changes only its subtree,
//! high contrast ignores pins, and tokens follow the theme.

#![allow(clippy::unwrap_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use md3_design::app_style::StateColor;
use md3_design::color::{contrast_ratio, Argb, ContrastLevel};
use md3_design::design_tokens::color_scheme_solves;
use md3_design::{
    AppTokens, ColorOverrides, ColorRole, DesignConfig, FillRole, SystemUiPreferences,
    ThemeManager, ThemeOverride, TokenValue,
};

const BRAND: Argb = Argb::from_rgb(0x00, 0x5A, 0xC1);
const PALE: Argb = Argb::from_rgb(0xFF, 0xF4, 0xB0);

fn theme(seed: u32) -> ThemeManager {
    ThemeManager::new(Argb::from_u32(seed), false, ContrastLevel::Standard)
}

/// The roles whose color differs between two themes.
fn changed_roles(a: &ThemeManager, b: &ThemeManager) -> Vec<ColorRole> {
    ColorRole::ALL
        .into_iter()
        .filter(|role| role.color(a.scheme()) != role.color(b.scheme()))
        .collect()
}

#[test]
fn a_pin_changes_only_its_role_and_keeps_a_readable_on_color() {
    let plain = theme(0xFF31_4159);
    let mut pinned = plain.clone();
    pinned.set_color(ColorRole::Primary, Some(BRAND));
    assert_eq!(pinned.scheme().primary, BRAND);
    assert_eq!(pinned.pinned_color(ColorRole::Primary), Some(BRAND));
    assert_eq!(pinned.seed_color(), plain.seed_color());
    // The generated on-primary (white) reads over the brand blue: it stays.
    assert_eq!(changed_roles(&plain, &pinned), [ColorRole::Primary]);

    // A pale pin: the generated on-color no longer reads, so it is settled.
    pinned.set_color(ColorRole::Primary, Some(PALE));
    assert_eq!(
        changed_roles(&plain, &pinned),
        [ColorRole::Primary, ColorRole::OnPrimary]
    );
    let ratio = contrast_ratio(pinned.scheme().primary, pinned.scheme().on_primary);
    assert!(ratio.is_some_and(|r| r >= 4.5), "{ratio:?}");

    // Releasing the pin gives the generated scheme back.
    pinned.set_color(ColorRole::Primary, None);
    assert_eq!(pinned.scheme(), plain.scheme());
    assert_eq!(pinned.pinned_color(ColorRole::Primary), None);
}

#[test]
fn a_pinned_on_color_is_never_derived_again() {
    let odd = Argb::from_rgb(0xFF, 0xF0, 0xA0);
    let theme = ThemeManager::from_config(
        DesignConfig::default()
            .with_color(ColorRole::PrimaryContainer, PALE)
            .with_color(ColorRole::OnPrimaryContainer, odd),
    )
    .unwrap();
    assert_eq!(theme.scheme().primary_container, PALE);
    assert_eq!(theme.scheme().on_primary_container, odd);
}

#[test]
fn pins_hold_in_dark_and_for_another_seed_and_solve_nothing() {
    let mut theme = theme(0xFF27_1828);
    theme.set_dark_mode(true);
    theme.set_dark_mode(false);
    let before = color_scheme_solves();
    theme.set_color(ColorRole::Secondary, Some(BRAND));
    theme.set_dark_mode(true);
    assert_eq!(theme.scheme().secondary, BRAND);
    theme.set_dark_mode(false);
    assert_eq!(theme.scheme().secondary, BRAND);
    assert_eq!(
        color_scheme_solves(),
        before,
        "pins go over the memoized scheme"
    );
    theme.set_seed_color(Argb::from_u32(0xFF16_1803));
    assert_eq!(theme.scheme().secondary, BRAND);
}

#[test]
fn the_aliases_follow_a_pinned_surface_and_primary() {
    let ink = Argb::from_rgb(0x10, 0x14, 0x18);
    let theme = ThemeManager::from_config(
        DesignConfig::default()
            .with_color(ColorRole::Surface, ink)
            .with_color(ColorRole::Primary, BRAND),
    )
    .unwrap();
    let scheme = theme.scheme();
    assert_eq!(scheme.background, ink);
    assert_eq!(scheme.surface_tint, BRAND);
    assert_eq!(scheme.on_background, scheme.on_surface);
    let ratio = contrast_ratio(scheme.surface, scheme.on_surface);
    assert!(ratio.is_some_and(|r| r >= 4.5), "{ratio:?}");
}

#[test]
fn a_scope_pin_reaches_only_the_subtree() {
    let app = theme(0xFF57_7215);
    let panel = app.derive(&ThemeOverride::new().with_color(ColorRole::Primary, BRAND));
    assert_eq!(panel.scheme().primary, BRAND);
    assert_ne!(app.scheme().primary, BRAND);
    assert_eq!(app.pinned_color(ColorRole::Primary), None);
    assert_eq!(changed_roles(&app, &panel), [ColorRole::Primary]);

    // The scope lays its pins over the inherited ones.
    let mut app = app;
    app.set_color(ColorRole::Tertiary, Some(PALE));
    let panel = app.derive(&ThemeOverride::new().with_color(ColorRole::Primary, BRAND));
    assert_eq!(panel.scheme().primary, BRAND);
    assert_eq!(panel.scheme().tertiary, PALE);
}

#[test]
fn high_contrast_and_forced_colors_ignore_pins() {
    let config = DesignConfig::default().with_color(ColorRole::Primary, PALE);
    let mut theme = ThemeManager::from_config(config.clone()).unwrap();
    assert_eq!(theme.scheme().primary, PALE);

    // The application's own high contrast level.
    let mut high = ThemeManager::from_config(config.with_contrast(ContrastLevel::High)).unwrap();
    let generated =
        ThemeManager::from_config(DesignConfig::default().with_contrast(ContrastLevel::High))
            .unwrap();
    assert_eq!(high.scheme(), generated.scheme());
    assert_eq!(
        high.pinned_color(ColorRole::Primary),
        Some(PALE),
        "the pin is kept"
    );
    high.set_contrast(ContrastLevel::Standard);
    assert_eq!(high.scheme().primary, PALE);

    // The system forcing its colors.
    theme.set_system_preferences(SystemUiPreferences {
        high_contrast: Some(true),
        ..Default::default()
    });
    assert_eq!(theme.scheme(), generated.scheme());
    let scoped = theme.derive(&ThemeOverride::new().with_color(ColorRole::Secondary, BRAND));
    assert_eq!(scoped.scheme().secondary, generated.scheme().secondary);
}

#[test]
fn the_derived_warning_pair_cannot_be_pinned() {
    let mut pins = ColorOverrides::NONE;
    assert!(!pins.set(ColorRole::WarningContainer, Some(BRAND)));
    assert!(pins.is_empty());
    assert!(pins.set(ColorRole::Outline, Some(BRAND)));
    assert!(!pins.set(ColorRole::Outline, Some(BRAND)));
    assert_eq!(
        pins.iter().collect::<Vec<_>>(),
        [(ColorRole::Outline, BRAND)]
    );
    assert!(pins.set(ColorRole::Outline, None));
    assert_eq!(pins, ColorOverrides::NONE);
}

#[test]
fn pinned_colors_come_out_in_the_css_variables() {
    let theme =
        ThemeManager::from_config(DesignConfig::default().with_color(ColorRole::Primary, BRAND))
            .unwrap();
    let vars = theme.tokens().to_css_vars();
    let primary = vars
        .iter()
        .find(|(name, _)| name == "--md-sys-color-primary")
        .map(|(_, value)| value.as_str());
    assert_eq!(primary, Some(BRAND.to_hex().as_str()));
}

#[test]
fn tokens_resolve_and_a_role_token_follows_dark_mode() {
    let mut theme = ThemeManager::from_config(
        DesignConfig::default()
            .with_token("brand", BRAND)
            .with_token("accent", ColorRole::Tertiary)
            .with_token("panel-width", 320.0),
    )
    .unwrap();
    assert_eq!(theme.token_color("brand"), Some(BRAND));
    assert_eq!(theme.token_number("panel-width"), Some(320.0));
    assert_eq!(theme.token_number("brand"), None);
    assert_eq!(theme.token_color("panel-width"), None);
    assert_eq!(theme.token("missing"), None);
    assert_eq!(theme.app_tokens().len(), 3);

    let light = theme.scheme().tertiary;
    assert_eq!(theme.token_color("accent"), Some(light));
    theme.set_dark_mode(true);
    let dark = theme.scheme().tertiary;
    assert_ne!(light, dark);
    assert_eq!(theme.token_color("accent"), Some(dark));
    assert_eq!(
        theme.token_color("brand"),
        Some(BRAND),
        "a fixed color stays"
    );

    // A role token follows a pinned role too.
    theme.set_color(ColorRole::Tertiary, Some(PALE));
    assert_eq!(theme.token_color("accent"), Some(PALE));
}

#[test]
fn setting_and_removing_tokens_changes_the_revision_only_on_a_change() {
    let mut theme = theme(0xFF66_2607);
    let start = theme.revision();
    theme.set_token("gap", Some(12.0.into()));
    let set = theme.revision();
    assert_ne!(set, start);
    theme.set_token("gap", Some(12.0.into()));
    assert_eq!(theme.revision(), set);
    theme.set_token("gap", Some(16.0.into()));
    assert_ne!(theme.revision(), set);
    assert_eq!(theme.token_number("gap"), Some(16.0));
    theme.set_token("gap", None);
    assert_eq!(theme.token("gap"), None);
    assert!(theme.app_tokens().is_empty());
    let removed = theme.revision();
    theme.set_token("gap", None);
    assert_eq!(theme.revision(), removed);
    // A number that is not finite is not stored.
    theme.set_token("bad", Some(f32::NAN.into()));
    assert_eq!(theme.token("bad"), None);
    assert_eq!(theme.revision(), removed);
}

#[test]
fn a_scope_swaps_tokens_for_its_subtree() {
    let app = ThemeManager::from_config(
        DesignConfig::default()
            .with_token("brand", BRAND)
            .with_token("gap", 8.0),
    )
    .unwrap();
    let panel = app.derive(
        &ThemeOverride::new()
            .with_token("brand", PALE)
            .with_token("rail", 72.0),
    );
    assert_eq!(panel.token_color("brand"), Some(PALE));
    assert_eq!(panel.token_number("gap"), Some(8.0), "inherited");
    assert_eq!(panel.token_number("rail"), Some(72.0));
    assert_eq!(app.token_color("brand"), Some(BRAND));
    assert_eq!(app.token("rail"), None);
}

#[test]
fn tokens_are_exported_as_app_css_variables() {
    let theme = ThemeManager::from_config(
        DesignConfig::default()
            .with_token("brand", BRAND)
            .with_token("accent", ColorRole::Primary)
            .with_token("panel-width", 320.0),
    )
    .unwrap();
    let vars = theme.tokens().to_css_vars();
    let get = |name: &str| vars.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
    assert_eq!(get("--app-brand"), Some(BRAND.to_hex()));
    assert_eq!(get("--app-accent"), get("--md-sys-color-primary"));
    assert_eq!(get("--app-panel-width").as_deref(), Some("320"));
    // No token, no `--app-` variable.
    let plain = ThemeManager::default().tokens().to_css_vars();
    assert!(!plain.iter().any(|(n, _)| n.starts_with("--app-")));
}

#[test]
fn a_token_converts_to_the_colors_styles_take() {
    let theme = ThemeManager::from_config(
        DesignConfig::default()
            .with_token("brand", BRAND)
            .with_token("accent", ColorRole::Tertiary)
            .with_token("gap", 8.0),
    )
    .unwrap();
    assert_eq!(theme.token_fill("brand"), Some(FillRole::Custom(BRAND)));
    assert_eq!(
        theme.token_fill("accent"),
        Some(FillRole::Custom(theme.scheme().tertiary))
    );
    assert_eq!(theme.token_fill("gap"), None);
    let state = |name| theme.token(name).and_then(TokenValue::state_color);
    assert_eq!(state("brand"), Some(StateColor::Custom(BRAND)));
    assert_eq!(state("accent"), Some(StateColor::Role(ColorRole::Tertiary)));
    assert_eq!(state("gap"), None);
}

#[test]
fn a_cloned_table_is_shared_until_it_is_edited() {
    let base = AppTokens::new().with("a", 1.0).with("b", 2.0);
    let mut copy = base.clone();
    assert_eq!(copy, base);
    assert!(!copy.set("a", Some(TokenValue::Number(1.0))));
    assert!(copy.set("a", Some(TokenValue::Number(3.0))));
    assert_eq!(base.number("a"), Some(1.0));
    assert_eq!(copy.number("a"), Some(3.0));
    let merged = base.merged(&AppTokens::new().with("b", 5.0).with("c", 6.0));
    assert_eq!(
        merged.iter().collect::<Vec<_>>(),
        [
            ("a", TokenValue::Number(1.0)),
            ("b", TokenValue::Number(5.0)),
            ("c", TokenValue::Number(6.0)),
        ]
    );
}

/// Under high contrast and forced colors a pin is kept but not applied:
/// changing one resolves nothing and keeps the revision.
#[test]
fn a_pin_changed_under_high_contrast_keeps_the_revision() {
    let mut theme = theme(0xFF2D_6A4F);
    theme.set_color(ColorRole::Secondary, Some(PALE));
    theme.set_system_preferences(SystemUiPreferences {
        high_contrast: Some(true),
        ..Default::default()
    });
    let revision = theme.revision();
    let scheme = *theme.scheme();
    theme.set_color(ColorRole::Primary, Some(BRAND));
    theme.set_color(ColorRole::Secondary, None);
    theme.set_colors(theme.colors().with(ColorRole::Tertiary, PALE));
    assert_eq!(theme.revision(), revision);
    assert_eq!(*theme.scheme(), scheme);
    assert_eq!(theme.pinned_color(ColorRole::Primary), Some(BRAND));
    assert_eq!(theme.pinned_color(ColorRole::Secondary), None);

    // The application's own high contrast level behaves the same.
    let mut high =
        ThemeManager::from_config(DesignConfig::default().with_contrast(ContrastLevel::High))
            .unwrap();
    let revision = high.revision();
    high.set_color(ColorRole::Primary, Some(BRAND));
    assert_eq!(high.revision(), revision);
    // The pins apply once the contrast allows them.
    high.set_contrast(ContrastLevel::Standard);
    assert_eq!(high.scheme().primary, BRAND);
    theme.clear_system_preferences();
    assert_eq!(theme.scheme().primary, BRAND);
    assert_eq!(theme.scheme().tertiary, PALE);
    // Outside high contrast a pin still takes a new revision.
    let revision = theme.revision();
    theme.set_color(ColorRole::Primary, None);
    assert_ne!(theme.revision(), revision);
}

#[test]
fn the_token_table_is_replaced_at_once() {
    let mut theme = ThemeManager::default();
    theme.set_token("gap", Some(12.0.into()));
    let table = AppTokens::new().with("brand", BRAND).with("width", 320.0);
    theme.set_tokens(table.clone());
    assert_eq!(theme.app_tokens(), &table);
    assert_eq!(theme.token("gap"), None);
    assert_eq!(theme.token_color("brand"), Some(BRAND));
    let revision = theme.revision();
    theme.set_tokens(table);
    assert_eq!(theme.revision(), revision);
    theme.set_tokens(AppTokens::NONE);
    assert_ne!(theme.revision(), revision);
    assert!(theme.app_tokens().is_empty());
}

/// A scope gives an inherited pin back to the generated scheme and removes
/// an inherited token; the last call on a role or a name wins.
#[test]
fn a_scope_releases_an_inherited_pin_and_removes_an_inherited_token() {
    let generated = ThemeManager::default();
    let app = ThemeManager::from_config(
        DesignConfig::default()
            .with_color(ColorRole::Primary, BRAND)
            .with_color(ColorRole::Tertiary, PALE)
            .with_token("brand", BRAND)
            .with_token("gap", 12.0),
    )
    .unwrap();

    let scoped = app.derive(
        &ThemeOverride::new()
            .without_color(ColorRole::Primary)
            .without_token("gap"),
    );
    assert_eq!(scoped.pinned_color(ColorRole::Primary), None);
    assert_eq!(scoped.scheme().primary, generated.scheme().primary);
    assert_eq!(scoped.scheme().on_primary, generated.scheme().on_primary);
    assert_eq!(scoped.scheme().tertiary, PALE, "the other pin is inherited");
    assert_eq!(scoped.token("gap"), None);
    assert_eq!(scoped.token_color("brand"), Some(BRAND));
    // The application keeps both.
    assert_eq!(app.scheme().primary, BRAND);
    assert_eq!(app.token_number("gap"), Some(12.0));

    // The last call wins, in both orders.
    let repinned = ThemeOverride::new()
        .without_color(ColorRole::Primary)
        .with_color(ColorRole::Primary, PALE)
        .without_token("gap")
        .with_token("gap", 4.0);
    assert!(repinned.unpinned_colors.is_empty() && repinned.removed_tokens.is_empty());
    let scoped = app.derive(&repinned);
    assert_eq!(scoped.scheme().primary, PALE);
    assert_eq!(scoped.token_number("gap"), Some(4.0));
    let released = ThemeOverride::new()
        .with_color(ColorRole::Primary, PALE)
        .with_token("gap", 4.0)
        .without_color(ColorRole::Primary)
        .without_token("gap");
    assert_eq!((&released.colors, &released.tokens), (&None, &None));
    assert_eq!(
        released,
        ThemeOverride::new()
            .without_color(ColorRole::Primary)
            .without_token("gap")
    );
    let scoped = app.derive(&released);
    assert_eq!(scoped.scheme().primary, generated.scheme().primary);
    assert_eq!(scoped.token("gap"), None);

    // Whole tables: they go over the inherited ones and win over an earlier
    // release of the same role or name.
    let tables = ThemeOverride::new()
        .without_color(ColorRole::Primary)
        .without_color(ColorRole::Tertiary)
        .without_token("gap")
        .with_colors(ColorOverrides::NONE.with(ColorRole::Primary, PALE))
        .with_tokens(
            AppTokens::new()
                .with("gap", 8.0)
                .with("accent", ColorRole::Tertiary),
        );
    let scoped = app.derive(&tables);
    assert_eq!(scoped.scheme().primary, PALE);
    assert_eq!(scoped.pinned_color(ColorRole::Tertiary), None);
    assert_eq!(scoped.token_number("gap"), Some(8.0));
    assert_eq!(scoped.token_color("brand"), Some(BRAND));
    assert_eq!(scoped.token_color("accent"), Some(scoped.scheme().tertiary));

    // Releasing what is not inherited changes nothing but is not empty.
    let nothing = ThemeOverride::new()
        .without_color(ColorRole::Error)
        .without_token("absent");
    assert!(!nothing.is_empty());
    assert_eq!(app.derive(&nothing).scheme(), app.scheme());
    assert!(ThemeOverride::new()
        .with_colors(ColorOverrides::NONE)
        .with_tokens(AppTokens::NONE)
        .is_empty());
}
