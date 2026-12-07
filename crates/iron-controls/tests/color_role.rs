//! A color role is data: it paints the scheme's color at paint time, follows a
//! theme change, compares by value, and the last call between color and role wins.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_controls::text::Md3Text;
use iron_controls::widget_kit::primitives::Md3Icon;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{TextDrawCommand, Widget};
use iron_engine_core::layout::engine::LayoutRect;
use md3_design::color::{Argb, ContrastLevel};
use md3_design::ColorRole;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 120.0, 40.0)
}

fn icon_color(icon: &Md3Icon, theme: &ThemeManager) -> [f32; 4] {
    let mut out = Vec::new();
    icon.render_text(rect(), rect(), theme, &mut out);
    let Some(TextDrawCommand { color, .. }) = out.into_iter().next() else {
        panic!("the icon drew nothing");
    };
    color
}

fn text_color(text: &Md3Text, theme: &ThemeManager) -> [f32; 4] {
    let mut out = Vec::new();
    text.render_text(rect(), rect(), theme, &mut out);
    let Some(TextDrawCommand { color, .. }) = out.into_iter().next() else {
        panic!("the text drew nothing");
    };
    color
}

fn themes() -> (ThemeManager, ThemeManager) {
    let seed = Argb::from_rgb(0x67, 0x50, 0xA4);
    (
        ThemeManager::new(seed, false, ContrastLevel::Standard),
        ThemeManager::new(seed, true, ContrastLevel::Standard),
    )
}

#[test]
fn icon_role_paints_primary_and_follows_the_theme() {
    let (light, dark) = themes();
    assert_ne!(light.scheme().primary, dark.scheme().primary);
    let icon = Md3Icon::from_path("M0 0 L1 1").with_color_role(ColorRole::Primary);
    assert_eq!(
        icon_color(&icon, &light),
        light.scheme().primary.to_linear_f32_rgba()
    );
    assert_eq!(
        icon_color(&icon, &dark),
        dark.scheme().primary.to_linear_f32_rgba()
    );
}

#[test]
fn text_role_paints_primary_and_follows_the_theme() {
    let (light, dark) = themes();
    let text = Md3Text::new("Role").with_color_role(ColorRole::Primary);
    assert_eq!(
        text_color(&text, &light),
        light.scheme().primary.to_linear_f32_rgba()
    );
    assert_eq!(
        text_color(&text, &dark),
        dark.scheme().primary.to_linear_f32_rgba()
    );
}

#[test]
fn the_last_call_between_color_and_role_wins() {
    let (light, _) = themes();
    let red = Argb::from_rgb(255, 0, 0);
    let role_last = Md3Text::new("a")
        .with_color(red)
        .with_color_role(ColorRole::Error);
    assert_eq!(
        text_color(&role_last, &light),
        light.scheme().error.to_linear_f32_rgba()
    );
    let color_last = Md3Text::new("a")
        .with_color_role(ColorRole::Error)
        .with_color(red);
    assert_eq!(text_color(&color_last, &light), red.to_linear_f32_rgba());
}

#[test]
fn icon_compares_by_role_value() {
    let a = Md3Icon::from_path("M0 0").with_color_role(ColorRole::Primary);
    let mut b = a.clone();
    assert_eq!(a.color_role, b.color_role);
    b.color_role = Some(ColorRole::Secondary);
    assert_ne!(a.color_role, b.color_role);
}

#[test]
fn warning_pair_is_derived_from_the_scheme() {
    let (light, dark) = themes();
    for theme in [&light, &dark] {
        let s = theme.scheme();
        assert_ne!(
            ColorRole::WarningContainer.color(s),
            ColorRole::OnWarningContainer.color(s)
        );
    }
    assert_ne!(
        ColorRole::WarningContainer.color(light.scheme()),
        ColorRole::WarningContainer.color(dark.scheme())
    );
}
