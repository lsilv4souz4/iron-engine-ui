//! New gallery: `Md3Card` as a layout surface. The color comes from a theme
//! role read at paint time (follows light/dark), the card's own layout can
//! be swapped and hover may not raise the elevation.

use crate::support;
use support::*;

use iron_engine_ui::core::widget::FlexContainer;
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{CardVariant, Md3Card};

fn card() -> Md3Card {
    Md3Card::new(CardVariant::Filled)
        .with_color_role(iron_engine_ui::design::ColorRole::SurfaceContainer)
        .with_hover_lift(false)
}

#[test]
fn color_role_is_read_from_the_theme_at_paint_time() -> Result<(), String> {
    let mut w = card();
    let r = std_layout(&mut w, 300.0)?;
    let mut light = ThemeManager::default();
    let (prims, _) = paint_with(&w, r, &light);
    let bg = prims.first().ok_or("no background")?.bg_color;
    assert_eq!(bg, light.scheme().surface_container.to_linear_f32_rgba());
    light.set_dark_mode(true);
    let (prims, _) = paint_with(&w, r, &light);
    let dark_bg = prims.first().ok_or("no background")?.bg_color;
    assert_eq!(
        dark_bg,
        light.scheme().surface_container.to_linear_f32_rgba()
    );
    assert_ne!(bg, dark_bg, "the card followed the theme switch");
    Ok(())
}

#[test]
fn custom_style_replaces_the_default_anatomy() -> Result<(), String> {
    let mut style = FlexDivStyle::row().with_padding_all(24.0);
    style.width = CssValue::Dp(200.0);
    style.height = CssValue::Dp(64.0);
    let mut w = card().with_layout_style(style).with_style(
        md3_design::app_style::StyleOverride::NONE
            .radii(md3_design::tokens::CornerRadius4::all(0.0)),
    );
    w.add_child(FlexContainer::col());
    let r = std_layout(&mut w, 300.0)?;
    assert_eq!((r.width, r.height), (200.0, 64.0));
    assert_eq!(w.style().radii.map(|r| r.to_array()), Some([0.0; 4]));
    assert_eq!(w.layout_style().padding_left, CssValue::Dp(24.0));
    // Without its own style, the layout stays the default.
    assert_eq!(
        Md3Card::new(CardVariant::Filled).layout_style().width,
        Md3Card::new(CardVariant::Filled).flex_style().width
    );
    Ok(())
}

#[test]
fn hover_without_lift_changes_nothing() -> Result<(), String> {
    let mut still = card();
    let r = std_layout(&mut still, 300.0)?;
    let before = paint(&still, r).0;
    let enter = DomEvent::with_coords(DomEventKind::PointerEnter, 10.0, 10.0);
    assert_eq!(still.handle_event(&enter, r), EventResponse::Ignored);
    assert_eq!(paint(&still, r).0, before);
    // The default still lifts on hover.
    let mut lifted = Md3Card::new(CardVariant::Filled);
    let r = std_layout(&mut lifted, 300.0)?;
    assert_eq!(lifted.handle_event(&enter, r), EventResponse::Handled);
    Ok(())
}

/// `Md3Surface` with background and border roles read at paint time; switching
/// from light to dark changes the painted colors without rebuilding the tree.
#[test]
fn surface_bg_and_border_roles_follow_the_theme_without_rebuild() -> Result<(), String> {
    use iron_engine_ui::widgets::Md3Surface;
    let mut w = Md3Surface::default().with_style(
        md3_design::app_style::StyleOverride::NONE
            .fill(md3_design::app_style::FillRole::SecondaryContainer)
            .border(md3_design::app_style::BorderRole::Outline, 1.0),
    );
    let r = std_layout(&mut w, 300.0)?;
    let mut theme = ThemeManager::default();
    let (prims, _) = paint_with(&w, r, &theme);
    let light = prims.first().ok_or("no background")?;
    assert_eq!(
        light.bg_color,
        theme.scheme().secondary_container.to_linear_f32_rgba()
    );
    assert_eq!(
        light.border_color,
        theme.scheme().outline.to_linear_f32_rgba()
    );
    let (light_bg, light_border) = (light.bg_color, light.border_color);
    theme.set_dark_mode(true);
    let (prims, _) = paint_with(&w, r, &theme);
    let dark = prims.first().ok_or("no background")?;
    assert_eq!(
        dark.bg_color,
        theme.scheme().secondary_container.to_linear_f32_rgba()
    );
    assert_eq!(
        dark.border_color,
        theme.scheme().outline.to_linear_f32_rgba()
    );
    assert_ne!(light_bg, dark.bg_color, "the background followed the theme");
    assert_ne!(
        light_border, dark.border_color,
        "the border followed the theme"
    );
    // The explicit color is the escape: it wins over the role of the style.
    let explicit = Md3Surface {
        bg_color: Some(md3_design::color::Argb::from_rgb(1, 2, 3)),
        ..Default::default()
    }
    .with_style(
        md3_design::app_style::StyleOverride::NONE.fill(md3_design::app_style::FillRole::Primary),
    );
    let (prims, _) = paint_with(&explicit, r, &theme);
    assert_eq!(
        prims.first().ok_or("no background")?.bg_color,
        md3_design::color::Argb::from_rgb(1, 2, 3).to_linear_f32_rgba()
    );
    Ok(())
}

/// A `Secondary` fill and border in the style follow a theme switch (light to
/// dark) without rebuilding the tree.
#[test]
fn surface_secondary_roles_follow_the_theme_switch() -> Result<(), String> {
    use iron_engine_ui::widgets::Md3Surface;
    use md3_design::app_style::{BorderRole, FillRole, StyleOverride};
    let mut w = Md3Surface::default().with_style(
        StyleOverride::NONE
            .fill(FillRole::Secondary)
            .border(BorderRole::Secondary, 1.0),
    );
    let r = std_layout(&mut w, 300.0)?;
    let mut theme = ThemeManager::default();
    let (prims, _) = paint_with(&w, r, &theme);
    let light = *prims.first().ok_or("no background")?;
    assert_eq!(
        light.bg_color,
        theme.scheme().secondary.to_linear_f32_rgba()
    );
    assert_eq!(
        light.border_color,
        theme.scheme().secondary.to_linear_f32_rgba()
    );
    theme.set_dark_mode(true);
    let (prims, _) = paint_with(&w, r, &theme);
    let dark = *prims.first().ok_or("no background")?;
    assert_eq!(dark.bg_color, theme.scheme().secondary.to_linear_f32_rgba());
    assert_eq!(
        dark.border_color,
        theme.scheme().secondary.to_linear_f32_rgba()
    );
    assert_ne!(light.bg_color, dark.bg_color, "the fill followed the theme");
    Ok(())
}

/// The card's escape colors (`with_bg_color`, `with_color_role`) pass the
/// accessibility filter like any local fill: under high contrast the card is
/// plain, and `container_color` is the filtered color.
#[test]
fn card_escape_colors_are_ignored_under_high_contrast() -> Result<(), String> {
    use md3_design::color::{Argb, ContrastLevel};
    let red = Argb::from_rgb(255, 0, 0);
    let normal = ThemeManager::default();
    let mut high = ThemeManager::default();
    high.set_contrast(ContrastLevel::High);
    let r = LayoutRect::new(0.0, 0.0, 300.0, 100.0);
    for card in [
        Md3Card::new(CardVariant::Filled).with_bg_color(red),
        Md3Card::new(CardVariant::Filled).with_color_role(iron_engine_ui::design::ColorRole::Error),
    ] {
        let want = card.container_color(&normal);
        let (prims, _) = paint_with(&card, r, &normal);
        assert_eq!(prims[0].bg_color, want.to_linear_f32_rgba());
        let (prims, _) = paint_with(&card, r, &high);
        let plain = Md3Card::new(CardVariant::Filled);
        let (base, _) = paint_with(&plain, r, &high);
        assert_eq!(prims[0].bg_color, base[0].bg_color, "plain under contrast");
        assert_eq!(
            card.container_color(&high),
            plain.container_color(&high),
            "the fill reported is the painted one"
        );
    }
    Ok(())
}

#[test]
fn card_set_hovered_marks_the_widget() -> Result<(), String> {
    use iron_engine_ui::core::dirty::Dirty;
    let mut card = Md3Card::new(CardVariant::Filled);
    let flags = card.dirty_flags().ok_or("flags")?.clone();
    flags.clear(Dirty::PAINT);
    card.set_hovered(true);
    assert!(flags.is_dirty(Dirty::PAINT));
    flags.clear(Dirty::PAINT);
    card.set_hovered(true);
    assert!(!flags.is_dirty(Dirty::PAINT), "no change, no mark");
    Ok(())
}
