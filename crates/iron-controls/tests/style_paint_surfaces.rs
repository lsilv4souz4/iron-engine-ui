//! Surfaces, badge, skeleton and expansion sections read corner, fill, border
//! and elevation from the theme; the default theme paints what these
//! components painted before the style came from the theme.

use iron_controls::accordion::{ExpansionLook, ExpansionSection};
use iron_controls::skeleton::Md3Skeleton;
use iron_controls::widget_kit::primitives::{Md3Badge, Md3Surface};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::testing::paint;
use md3_design::app_style::{BorderRole, SlotPatch, StyleOverride, StyleSlot, SurfacePatch};
use md3_design::tokens::CornerRole;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 200.0, 40.0)
}

fn square_and_bordered(slot: StyleSlot) -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        slot,
        SlotPatch::default()
            .with_corner(CornerRole::ExtraLarge)
            .with_surface(SurfacePatch::default().with_border(BorderRole::Outline, 3.0)),
    );
    theme
}

#[test]
fn surface_defaults_and_theme() {
    let theme = ThemeManager::default();
    let p = paint(&Md3Surface::default(), rect(), &theme);
    assert_eq!(p.corner_radii, [12.0; 4]);
    assert_eq!(p.bg_color, theme.scheme().surface.to_linear_f32_rgba());
    assert_eq!(p.border_width(), 0.0);
    assert_eq!(p.shadow_data, [0.0; 4]);
    let themed = paint(
        &Md3Surface::default(),
        rect(),
        &square_and_bordered(StyleSlot::Surface),
    );
    assert_eq!(themed.corner_radii, [28.0; 4]);
    assert_eq!(themed.border_width(), 3.0);
    let local = paint(
        &Md3Surface::default().with_style(StyleOverride::NONE.corner(CornerRole::Small)),
        rect(),
        &square_and_bordered(StyleSlot::Surface),
    );
    assert_eq!(local.corner_radii, [8.0; 4], "the setter wins");
}

#[test]
fn badge_is_a_pill_that_follows_the_theme() {
    let default = paint(
        &Md3Badge::count_default(3),
        rect(),
        &ThemeManager::default(),
    );
    assert_eq!(default.corner_radii, [20.0; 4]);
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        StyleSlot::Badge,
        SlotPatch::default().with_corner(CornerRole::None),
    );
    assert_eq!(
        paint(&Md3Badge::count_default(3), rect(), &theme).corner_radii,
        [0.0; 4]
    );
}

#[test]
fn skeleton_corners_follow_the_theme() {
    let theme = ThemeManager::default();
    let rect_default = paint(&Md3Skeleton::rect(200.0, 40.0), rect(), &theme);
    assert_eq!(rect_default.corner_radii, [12.0; 4]);
    assert_eq!(
        rect_default.bg_color,
        theme
            .scheme()
            .surface_container_highest
            .to_linear_f32_rgba()
    );
    assert_eq!(
        paint(&Md3Skeleton::text(1), rect(), &theme).corner_radii,
        [4.0; 4]
    );
    let themed = square_and_bordered(StyleSlot::Skeleton);
    assert_eq!(
        paint(&Md3Skeleton::rect(200.0, 40.0), rect(), &themed).corner_radii,
        [28.0; 4]
    );
}

fn section(look: ExpansionLook) -> ExpansionSection {
    ExpansionSection::new(
        look,
        "title".into(),
        Box::new(Md3Surface::default()) as Box<dyn Widget>,
    )
}

#[test]
fn expansion_looks_keep_their_default_and_follow_the_theme() {
    let theme = ThemeManager::default();
    let cases = [
        (ExpansionLook::Panel, StyleSlot::AccordionPanel, 12.0),
        (ExpansionLook::Card, StyleSlot::Card, 12.0),
        (ExpansionLook::Fieldset, StyleSlot::CardOutlined, 12.0),
    ];
    for (look, slot, radius) in cases {
        let p = paint(&section(look), rect(), &theme);
        assert_eq!(p.corner_radii, [radius; 4], "{look:?} default radius");
        let themed = paint(&section(look), rect(), &square_and_bordered(slot));
        assert_eq!(themed.corner_radii, [28.0; 4], "{look:?} themed radius");
    }
    let panel = paint(&section(ExpansionLook::Panel), rect(), &theme);
    assert_eq!(
        panel.bg_color,
        theme.scheme().surface_container.to_linear_f32_rgba()
    );
    let card = paint(&section(ExpansionLook::Card), rect(), &theme);
    assert_eq!(
        card.bg_color,
        theme.scheme().surface_container_low.to_linear_f32_rgba()
    );
    assert!(card.shadow_data[3] > 0.0, "the card look keeps level 1");
    let fieldset = paint(&section(ExpansionLook::Fieldset), rect(), &theme);
    assert_eq!(fieldset.border_width(), 1.0);
    assert_eq!(
        fieldset.border_color,
        theme.scheme().outline_variant.to_linear_f32_rgba()
    );
}
