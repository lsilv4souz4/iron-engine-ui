//! Md3Card and Md3Modal read corner, fill and border from the theme: changing
//! the theme changes what they paint; the default theme paints what they
//! painted before the style came from the theme.

use iron_components::widgets::{CardVariant, Md3Card, Md3Modal, ModalController};
use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::{paint, paint_overlay};
use md3_design::app_style::{BorderRole, FillRole, SlotPatch, StyleSlot, SurfacePatch};
use md3_design::tokens::CornerRole;

fn card_rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 200.0, 120.0)
}

fn view() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 800.0, 600.0)
}

fn dialog_paint(theme: &ThemeManager) -> GpuPrimitiveInstance {
    let controller = ModalController::new();
    let modal = Md3Modal::new(
        Md3Button::new("Open", ButtonVariant::Outlined),
        Md3Button::new("Apply", ButtonVariant::Filled),
        controller.clone(),
    );
    controller.open();
    let out = paint_overlay(&modal, view(), theme);
    assert!(out.len() >= 2, "scrim and dialog surface are painted");
    out.get(1).copied().unwrap_or_default()
}

fn themed(slot: StyleSlot) -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        slot,
        SlotPatch::default()
            .with_corner(CornerRole::None)
            .with_surface(
                SurfacePatch::default()
                    .with_fill(FillRole::SecondaryContainer)
                    .with_border(BorderRole::Primary, 3.0),
            ),
    );
    theme
}

#[test]
fn card_follows_the_theme() {
    let card = Md3Card::new(CardVariant::Filled);
    let base = ThemeManager::default();
    let p = paint(&card, card_rect(), &base);
    assert_eq!(p.corner_radii, [12.0; 4], "default look unchanged");
    assert_eq!(p.border_width(), 0.0);
    let t = themed(StyleSlot::CardFilled);
    let q = paint(&card, card_rect(), &t);
    assert_eq!(q.corner_radii, [0.0; 4]);
    assert_eq!(q.border_width(), 3.0);
    assert_eq!(q.border_color, t.scheme().primary.to_linear_f32_rgba());
    let outlined = paint(&Md3Card::new(CardVariant::Outlined), card_rect(), &base);
    assert_eq!(outlined.border_width(), 1.0);
    assert_eq!(
        outlined.border_color,
        base.scheme().outline_variant.to_linear_f32_rgba()
    );
    let explicit = paint(
        &Md3Card::new(CardVariant::Filled).with_style(
            md3_design::app_style::StyleOverride::NONE
                .radii(md3_design::tokens::CornerRadius4::all(5.0)),
        ),
        card_rect(),
        &t,
    );
    assert_eq!(explicit.corner_radii, [5.0; 4], "the setter wins");
}

#[test]
fn modal_follows_the_theme() {
    let base = ThemeManager::default();
    let p = dialog_paint(&base);
    assert_eq!(p.corner_radii, [28.0; 4], "default look unchanged");
    assert_eq!(
        p.bg_color,
        base.scheme().surface_container_high.to_linear_f32_rgba()
    );
    assert_eq!(p.border_width(), 0.0);
    let t = themed(StyleSlot::Dialog);
    let q = dialog_paint(&t);
    assert_eq!(q.corner_radii, [0.0; 4]);
    assert_eq!(
        q.bg_color,
        t.scheme().secondary_container.to_linear_f32_rgba()
    );
    assert_eq!(q.border_width(), 3.0);
    assert_eq!(q.border_color, t.scheme().primary.to_linear_f32_rgba());
}

#[test]
fn card_fill_is_the_slot_fill_and_the_escapes_win() {
    let base = ThemeManager::default();
    let t = themed(StyleSlot::CardFilled);
    let card = Md3Card::new(CardVariant::Filled);
    assert_eq!(
        paint(&card, card_rect(), &base).bg_color,
        base.scheme().surface_container_highest.to_linear_f32_rgba()
    );
    assert_eq!(
        paint(&card, card_rect(), &t).bg_color,
        t.scheme().secondary_container.to_linear_f32_rgba(),
        "the theme moved the slot fill"
    );
    let local = md3_design::app_style::StyleOverride::NONE.fill(FillRole::Primary);
    assert_eq!(
        paint(&card.clone().with_style(local), card_rect(), &t).bg_color,
        t.scheme().primary.to_linear_f32_rgba(),
        "the instance style wins over the theme"
    );
    let color = md3_design::color::Argb::from_rgb(1, 2, 3);
    assert_eq!(
        paint(
            &Md3Card::new(CardVariant::Filled).with_bg_color(color),
            card_rect(),
            &t
        )
        .bg_color,
        color.to_linear_f32_rgba()
    );
}

#[test]
fn card_hover_raises_the_slot_elevation() {
    let base = ThemeManager::default();
    let mut card = Md3Card::new(CardVariant::Elevated);
    let rest = paint(&card, card_rect(), &base);
    card.set_hovered(true);
    let hover = paint(&card, card_rect(), &base);
    assert_ne!(rest.shadow_data, hover.shadow_data, "hover lifts the card");
    card = Md3Card::new(CardVariant::Elevated).with_hover_lift(false);
    card.set_hovered(true);
    assert_eq!(
        paint(&card, card_rect(), &base).shadow_data,
        rest.shadow_data
    );
}
