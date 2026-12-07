//! The painted radius and border of the core controls come from the theme.

use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::inputs::Md3Select;
use iron_controls::inputs::Md3TextField;
use iron_controls::selection::Md3Chip;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::testing::paint;
use md3_design::app_style::{SlotPatch, StyleOverride, StyleSlot, SurfacePatch};
use md3_design::tokens::CornerRole;

fn themed(slot: StyleSlot) -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        slot,
        SlotPatch::default()
            .with_corner(CornerRole::ExtraLarge)
            .with_surface(SurfacePatch::default().with_border_width(3.0)),
    );
    theme
}

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 200.0, 40.0)
}

fn check(w: &dyn Widget, slot: StyleSlot, default_radius: f32) {
    let base = paint(w, rect(), &ThemeManager::default());
    assert_eq!(
        base.corner_radii, [default_radius; 4],
        "{slot:?} default radius"
    );
    assert_eq!(base.border_width(), 1.0, "{slot:?} default border");
    let themed = paint(w, rect(), &themed(slot));
    assert_eq!(themed.corner_radii, [28.0; 4], "{slot:?} themed radius");
    assert_eq!(themed.border_width(), 3.0, "{slot:?} themed border");
}

#[test]
fn button_follows_the_theme() {
    check(
        &Md3Button::new("ok", ButtonVariant::Outlined),
        StyleSlot::Button,
        20.0,
    );
}

#[test]
fn button_setter_wins_over_the_theme() {
    let b = Md3Button::new("ok", ButtonVariant::Outlined)
        .with_style(StyleOverride::NONE.corner(CornerRole::Small));
    assert_eq!(
        paint(&b, rect(), &themed(StyleSlot::Button)).corner_radii,
        [8.0; 4]
    );
}

#[test]
fn text_field_follows_the_theme() {
    let f = Md3TextField::outlined("name");
    let mut base = Vec::new();
    f.paint_shape(rect(), None, rect(), &ThemeManager::default(), &mut base);
    assert_eq!(base[0].corner_radii, [4.0; 4]);
    assert_eq!(base[0].border_width(), 1.0);
    let mut out = Vec::new();
    f.paint_shape(
        rect(),
        None,
        rect(),
        &themed(StyleSlot::TextField),
        &mut out,
    );
    assert_eq!(out[0].corner_radii, [28.0; 4]);
    assert_eq!(out[0].border_width(), 3.0);
}

#[test]
fn select_follows_the_theme() {
    check(&Md3Select::new("pick", ["a", "b"]), StyleSlot::Select, 4.0);
}

#[test]
fn chip_follows_the_theme() {
    check(&Md3Chip::new("tag"), StyleSlot::Chip, 8.0);
}
