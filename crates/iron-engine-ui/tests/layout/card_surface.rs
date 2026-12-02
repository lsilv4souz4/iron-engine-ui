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
        .with_color_role(|s| s.surface_container)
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
    let mut w = card().with_style(style).with_corner_radius(0.0);
    w.add_child(FlexContainer::col());
    let r = std_layout(&mut w, 300.0)?;
    assert_eq!((r.width, r.height), (200.0, 64.0));
    assert_eq!(w.corner_radii.to_array(), [0.0; 4]);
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
    let mut w = Md3Surface {
        border_width: 1.0,
        ..Default::default()
    }
    .with_bg_role(|s| s.secondary_container)
    .with_border_role(|s| s.outline);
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
    // The role wins over an explicit color, as in `Md3Icon::with_color_role`.
    let explicit = Md3Surface {
        bg_color: md3_design::color::Argb::from_rgb(1, 2, 3),
        ..Default::default()
    }
    .with_bg_role(|s| s.primary);
    let (prims, _) = paint_with(&explicit, r, &theme);
    assert_eq!(
        prims.first().ok_or("no background")?.bg_color,
        theme.scheme().primary.to_linear_f32_rgba()
    );
    Ok(())
}
