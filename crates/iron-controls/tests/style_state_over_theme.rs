//! A theme that moves the resting fill of a slot does not erase the colors a
//! state gives (selected, on, checked, error), the accessibility filter alone
//! never counts as a move, escape colors go through the filter, and a local
//! style reaches what the control paints.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::icon_button::Md3IconButton;
use iron_controls::inputs::{Md3Select, Md3TextField};
use iron_controls::popover::Md3Popover;
use iron_controls::selection::{CheckState, Md3Checkbox, Md3Chip, Md3Switch};
use iron_controls::widget_kit::primitives::{Md3Badge, Md3Icon, Md3Surface};
use iron_controls::widget_kit::style::{moved, resolve};
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FocusRing, TextDrawCommand, Widget};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::{paint, paint_all};
use md3_design::app_style::{
    FillRole, MaterialKind, SlotPatch, StyleOverride, StyleSlot, SurfaceGroup, SurfacePatch,
};
use md3_design::color::{contrast_ratio, Argb, ContrastLevel};
use md3_design::tokens::CornerRole;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 200.0, 56.0)
}

/// The fill of the whole `Control` group moved by the theme.
fn control_theme() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_surface_group(
        SurfaceGroup::Control,
        SurfacePatch::default().with_fill(FillRole::Container),
    );
    theme
}

fn linear(c: Argb) -> [f32; 4] {
    c.to_linear_f32_rgba()
}

#[test]
fn switch_on_and_off_differ_when_the_theme_moves_the_control_fill() {
    let theme = control_theme();
    let on = paint(&Md3Switch::new(true), rect(), &theme);
    let off = paint(&Md3Switch::new(false), rect(), &theme);
    assert_ne!(on.bg_color, off.bg_color);
    assert_eq!(
        on.bg_color,
        linear(theme.scheme().primary),
        "on keeps primary"
    );
    assert_eq!(
        off.bg_color,
        linear(theme.scheme().surface_container),
        "off takes the themed fill"
    );
}

#[test]
fn checked_checkbox_keeps_a_readable_mark_when_the_theme_moves_the_fill() {
    let theme = control_theme();
    let all = paint_all(&Md3Checkbox::new(CheckState::Checked), rect(), &theme);
    let surface = all
        .iter()
        .find(|p| p.bg_color[3] > 0.0 && p.corner_radii[0] > 1.0)
        .expect("checkbox box");
    let mark = all.last().expect("check mark");
    let scheme = theme.scheme();
    assert_eq!(surface.bg_color, linear(scheme.primary));
    assert_eq!(mark.bg_color, linear(scheme.on_primary));
    let ratio = contrast_ratio(scheme.primary, scheme.on_primary).expect("opaque");
    assert!(ratio >= 3.0, "mark contrast {ratio}");
}

#[test]
fn destructive_button_keeps_error_when_the_theme_moves_the_button_fill() {
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        StyleSlot::Button,
        SlotPatch::default().with_surface(SurfacePatch::default().with_fill(FillRole::Container)),
    );
    let plain = paint(&Md3Button::new("Go", ButtonVariant::Filled), rect(), &theme);
    assert_eq!(plain.bg_color, linear(theme.scheme().surface_container));
    let danger = paint(
        &Md3Button::new("Delete", ButtonVariant::Filled).with_destructive(true),
        rect(),
        &theme,
    );
    assert_eq!(danger.bg_color, linear(theme.scheme().error));
}

#[test]
fn selected_toggle_and_filter_chip_keep_their_state_fill() {
    let theme = control_theme();
    let mut themed = theme.clone();
    themed.set_slot_style(
        StyleSlot::IconButton,
        SlotPatch::default().with_surface(SurfacePatch::default().with_fill(FillRole::Container)),
    );
    let off = Md3IconButton::new("M0 0", "t").toggleable(None);
    let on = Md3IconButton::new("M0 0", "t")
        .toggleable(None)
        .with_selected(true);
    let (off, on) = (paint(&off, rect(), &themed), paint(&on, rect(), &themed));
    assert_eq!(off.bg_color, linear(themed.scheme().surface_container));
    assert_ne!(on.bg_color, off.bg_color, "selected toggle keeps its fill");
    let chip_off = paint(&Md3Chip::filter("a"), rect(), &theme);
    let chip_on = paint(&Md3Chip::filter("a").selected(), rect(), &theme);
    assert_eq!(
        chip_on.bg_color,
        linear(theme.scheme().secondary_container),
        "selected filter chip"
    );
    assert_ne!(chip_off.bg_color, chip_on.bg_color);
}

#[test]
fn the_accessibility_filter_alone_is_not_a_move() {
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        StyleSlot::Button,
        SlotPatch::default().with_surface(
            SurfacePatch::default()
                .with_material(MaterialKind::Glass(md3_design::GlassKind::Regular)),
        ),
    );
    let r = resolve(&theme, StyleSlot::Button, &StyleOverride::NONE, 40.0);
    let m = moved(&theme, StyleSlot::Button, &r);
    assert!(
        m.material && !m.fill,
        "glass moves the material, not the fill"
    );
    theme.set_reduced_transparency(true);
    let r = resolve(&theme, StyleSlot::Button, &StyleOverride::NONE, 40.0);
    assert_eq!(r.material, MaterialKind::Solid);
    let m = moved(&theme, StyleSlot::Button, &r);
    assert!(!m.fill && !m.material && !m.border && !m.elevation, "{m:?}");
}

#[test]
fn fieldset_has_no_fill_under_high_contrast() {
    use iron_controls::accordion::{ExpansionLook, ExpansionSection};
    let mut theme = ThemeManager::default();
    theme.set_contrast(ContrastLevel::High);
    let section = ExpansionSection::new(
        ExpansionLook::Fieldset,
        "title".into(),
        Box::new(Md3Surface::default()) as Box<dyn Widget>,
    );
    let p = paint(&section, rect(), &theme);
    assert_eq!(p.bg_color, [0.0; 4]);
}

#[test]
fn escape_colors_are_ignored_under_high_contrast() {
    let red = Argb::from_rgb(255, 0, 0);
    let normal = ThemeManager::default();
    let mut high = ThemeManager::default();
    high.set_contrast(ContrastLevel::High);
    let surface = Md3Surface::default().with_bg_color(red);
    let at = [0.0, 0.0, 100.0, 50.0];
    assert_eq!(
        surface.to_gpu_instance(&normal, at, at).bg_color,
        linear(red)
    );
    assert_ne!(surface.to_gpu_instance(&high, at, at).bg_color, linear(red));
    let badge = Md3Badge::count(3, red, Argb::WHITE);
    assert_eq!(paint(&badge, rect(), &normal).bg_color, linear(red));
    assert_ne!(paint(&badge, rect(), &high).bg_color, linear(red));
}

/// First primitive the open list paints on the overlay (its surface).
fn list_surface(select: &Md3Select, theme: &ThemeManager) -> GpuPrimitiveInstance {
    let window = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let mut out = Vec::new();
    select.render_overlay(rect(), window, theme, &mut out);
    out.into_iter().next().unwrap_or_default()
}

#[test]
fn open_select_list_has_the_corner_of_the_list_and_the_ring_the_header_one() {
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        StyleSlot::SelectList,
        SlotPatch::default().with_corner(CornerRole::ExtraLarge),
    );
    let mut select = Md3Select::new("Pick", ["a", "b"]);
    select.set_open(true);
    assert!(select.is_open());
    assert_eq!(list_surface(&select, &theme).corner_radii, [28.0; 4]);
    // The header keeps its own slot: the ring follows what it paints.
    let FocusRing::Shape { radii, .. } = select.focus_ring(rect(), &theme) else {
        panic!("the ring follows the painted shape");
    };
    assert_eq!(paint(&select, rect(), &theme).corner_radii, radii);
    assert_ne!(radii, [28.0; 4]);
}

#[test]
fn popover_set_style_marks_the_widget() {
    let mut popover = Md3Popover::new(
        Md3Button::new("Open", ButtonVariant::Text),
        iron_controls::text::Md3Text::new("Body"),
    );
    let flags = popover.dirty_flags().expect("flags").clone();
    flags.clear(Dirty::LAYOUT | Dirty::PAINT);
    assert!(!flags.is_dirty(Dirty::PAINT));
    popover.set_style(StyleOverride::NONE.corner(CornerRole::Small));
    assert!(flags.is_dirty(Dirty::PAINT));
}

#[test]
fn outlined_text_field_paints_a_local_fill() {
    let theme = ThemeManager::default();
    let field =
        Md3TextField::outlined("name").with_style(StyleOverride::NONE.fill(FillRole::Container));
    let mut out = Vec::new();
    field.paint_shape(rect(), None, rect(), &theme, &mut out);
    assert_eq!(out[0].bg_color, linear(theme.scheme().surface_container));
    let plain = Md3TextField::outlined("name");
    let mut base = Vec::new();
    plain.paint_shape(rect(), None, rect(), &theme, &mut base);
    assert_eq!(base[0].bg_color, [0.0; 4], "default stays clear");
}

#[test]
fn icon_color_set_last_wins_over_the_role() {
    let theme = ThemeManager::default();
    let red = Argb::from_rgb(255, 0, 0);
    let color_of = |icon: &Md3Icon| {
        let mut out = Vec::new();
        icon.render_text(rect(), rect(), &theme, &mut out);
        let Some(TextDrawCommand { color, .. }) = out.into_iter().next() else {
            panic!("the icon drew nothing");
        };
        color
    };
    let by_color = Md3Icon::from_path("M0 0")
        .with_theme_color()
        .with_color(red);
    assert_eq!(color_of(&by_color), linear(red));
    let by_role = Md3Icon::from_path("M0 0")
        .with_color(red)
        .with_color_role(md3_design::ColorRole::Error);
    assert_eq!(color_of(&by_role), linear(theme.scheme().error));
}
