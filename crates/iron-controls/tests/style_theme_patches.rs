//! A theme patch on a slot changes the fill, border and elevation that the
//! components paint, also those whose variant normally chooses the colors;
//! `with_style` does the same for one instance.

use iron_controls::actions::{ButtonVariant, Md3Button, Md3Fab};
use iron_controls::icon_button::Md3IconButton;
use iron_controls::inputs::{Md3Select, Md3TextField};
use iron_controls::selection::Md3Chip;
use iron_controls::widget_kit::primitives::Md3Badge;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::testing::paint;
use md3_design::app_style::{
    BorderRole, FillRole, SlotPatch, StyleOverride, StyleSlot, SurfacePatch,
};
use md3_design::tokens::Elevation;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 200.0, 56.0)
}

fn patch() -> SurfacePatch {
    SurfacePatch::default()
        .with_fill(FillRole::Error)
        .with_border(BorderRole::Primary, 3.0)
        .with_elevation(Elevation::Level5)
}

fn themed(slot: StyleSlot) -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_style(slot, SlotPatch::default().with_surface(patch()));
    theme
}

fn expect_patch(w: &dyn Widget, slot: StyleSlot) {
    let base_theme = ThemeManager::default();
    let base = paint(w, rect(), &base_theme);
    let theme = themed(slot);
    let p = paint(w, rect(), &theme);
    let s = theme.scheme();
    assert_eq!(p.bg_color, s.error.to_linear_f32_rgba(), "{slot:?} fill");
    assert_eq!(
        p.border_color,
        s.primary.to_linear_f32_rgba(),
        "{slot:?} border color"
    );
    assert_eq!(p.border_width(), 3.0, "{slot:?} border width");
    assert_ne!(p.shadow_data, base.shadow_data, "{slot:?} elevation");
    assert_ne!(p.bg_color, base.bg_color, "{slot:?} fill moved");
}

#[test]
fn button_slot_patch_moves_fill_border_and_elevation() {
    for v in [
        ButtonVariant::Filled,
        ButtonVariant::Text,
        ButtonVariant::Outlined,
    ] {
        expect_patch(&Md3Button::new("ok", v), StyleSlot::Button);
    }
}

#[test]
fn fab_slot_patch_moves_fill_border_and_elevation() {
    expect_patch(&Md3Fab::regular("M0 0", "add"), StyleSlot::Fab);
}

#[test]
fn icon_button_slot_patch_moves_fill_border_and_elevation() {
    expect_patch(&Md3IconButton::new("M0 0", "more"), StyleSlot::IconButton);
}

#[test]
fn select_list_slot_patch_moves_fill_border_and_elevation() {
    let mut select = Md3Select::new("pick", vec!["a".to_string(), "b".to_string()]);
    select.set_open(true);
    let theme = themed(StyleSlot::SelectList);
    let list = |theme: &ThemeManager| {
        let mut out = Vec::new();
        select.render_overlay(
            rect(),
            LayoutRect::new(0.0, 0.0, 800.0, 600.0),
            theme,
            &mut out,
        );
        out.into_iter().next().unwrap_or_default()
    };
    let p = list(&theme);
    let base = list(&ThemeManager::default());
    assert_eq!(p.bg_color, theme.scheme().error.to_linear_f32_rgba());
    assert_eq!(p.border_width(), 3.0);
    assert_ne!(p.shadow_data, base.shadow_data);
}

#[test]
fn badge_slot_patch_moves_fill_border_and_elevation() {
    let badge = Md3Badge::count_default(3);
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        StyleSlot::Badge,
        SlotPatch::default().with_surface(patch().with_fill(FillRole::Primary)),
    );
    let p = paint(&badge, rect(), &theme);
    assert_eq!(p.bg_color, theme.scheme().primary.to_linear_f32_rgba());
    assert_eq!(p.border_width(), 3.0);
    assert_ne!(
        p.shadow_data,
        paint(&badge, rect(), &ThemeManager::default()).shadow_data
    );
}

#[test]
fn the_variant_table_stays_while_the_slot_is_untouched() {
    let theme = ThemeManager::default();
    let p = paint(&Md3Button::new("ok", ButtonVariant::Filled), rect(), &theme);
    assert_eq!(p.bg_color, theme.scheme().primary.to_linear_f32_rgba());
    assert_eq!(p.border_width(), 0.0);
}

#[test]
fn with_style_works_on_button_text_field_and_chip() {
    let theme = ThemeManager::default();
    let local = StyleOverride::NONE
        .fill(FillRole::Error)
        .border(BorderRole::Primary, 2.0)
        .elevation(Elevation::Level2);
    let err = theme.scheme().error.to_linear_f32_rgba();

    let b = Md3Button::new("ok", ButtonVariant::Outlined).with_style(local);
    let p = paint(&b, rect(), &theme);
    assert_eq!((p.bg_color, p.border_width()), (err, 2.0));

    let c = Md3Chip::new("tag").with_style(local);
    let p = paint(&c, rect(), &theme);
    assert_eq!((p.bg_color, p.border_width()), (err, 2.0));

    let f = Md3TextField::filled("name").with_style(StyleOverride::NONE.fill(FillRole::Error));
    let mut out = Vec::new();
    f.paint_shape(rect(), None, rect(), &theme, &mut out);
    assert_eq!(out[0].bg_color, err);
}

fn expansion(
    look: iron_controls::accordion::ExpansionLook,
) -> iron_controls::accordion::ExpansionSection {
    iron_controls::accordion::ExpansionSection::new(
        look,
        "title".into(),
        Box::new(iron_controls::widget_kit::primitives::Md3Surface::default()) as Box<dyn Widget>,
    )
}

#[test]
fn accordion_card_panel_and_fieldset_slot_patches_move_what_is_painted() {
    use iron_controls::accordion::ExpansionLook;
    expect_patch(&expansion(ExpansionLook::Card), StyleSlot::Card);
    expect_patch(&expansion(ExpansionLook::Panel), StyleSlot::AccordionPanel);
    // A fieldset is an outlined card with no fill: the patch moves its border,
    // corner and elevation, and the fill stays clear.
    let theme = themed(StyleSlot::CardOutlined);
    let p = paint(&expansion(ExpansionLook::Fieldset), rect(), &theme);
    assert_eq!(p.bg_color, [0.0; 4], "fieldset fill stays clear");
    assert_eq!(p.border_width(), 3.0, "fieldset border width");
    assert_eq!(
        p.border_color,
        theme.scheme().primary.to_linear_f32_rgba(),
        "fieldset border color"
    );
}
