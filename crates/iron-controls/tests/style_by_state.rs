//! Style by interaction state on the controls: with no state patch a control
//! paints what it painted before; a patch in the theme or on the instance
//! changes the state it names, fades in, and gives way to high contrast.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_controls::actions::{ButtonVariant, Md3Button, Md3Fab};
use iron_controls::icon_button::{IconButtonVariant, Md3IconButton};
use iron_controls::selection::{CheckState, Md3Checkbox, Md3Chip, Md3Switch};
use iron_engine_core::core::theme::ThemeManager;
use md3_design::app_style::{
    BorderRole, FillRole, StateKind, StatePatch, StyleOverride, StyleSlot,
};
use md3_design::color::{Argb, ContrastLevel};
use md3_design::ColorRole;

mod support {
    pub mod state_contract;
}
use support::state_contract::{keeps_the_state_contract, linear, Make, Stage};

const VARIANTS: [ButtonVariant; 5] = [
    ButtonVariant::Filled,
    ButtonVariant::Elevated,
    ButtonVariant::Tonal,
    ButtonVariant::Outlined,
    ButtonVariant::Text,
];

#[test]
fn a_button_with_no_patch_paints_the_same_under_a_theme_that_styles_other_slots() {
    let plain = ThemeManager::default();
    let mut other = ThemeManager::default();
    other.set_slot_state(
        StyleSlot::Card,
        StateKind::Hovered,
        StatePatch::NONE.fill(FillRole::Error),
    );
    for variant in VARIANTS {
        let mut a = Stage::new(Md3Button::new("Save", variant), &plain);
        let mut b = Stage::new(Md3Button::new("Save", variant), &other);
        for step in 0..3 {
            match step {
                0 => {}
                1 => (a.hover(), b.hover()).0,
                _ => (a.press(), b.press()).0,
            }
            // One tick: a running fade would show here.
            a.root.tick(0.016);
            b.root.tick(0.016);
            assert_eq!(a.paint(&plain), b.paint(&other), "{variant:?} step {step}");
        }
    }
}

#[test]
fn a_themed_hover_changes_every_variant_and_only_while_hovered() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::Button,
        StateKind::Hovered,
        StatePatch::NONE
            .fill(FillRole::TertiaryContainer)
            .border(BorderRole::Tertiary, 3.0)
            .layer_color(ColorRole::Error)
            .layer_opacity(0.25),
    );
    let scheme = *theme.scheme();
    for variant in VARIANTS {
        let mut stage = Stage::new(Md3Button::new("Save", variant), &theme);
        let rest = stage.paint(&theme);
        assert_ne!(
            rest.bg_color,
            linear(scheme.tertiary_container),
            "{variant:?}"
        );
        stage.hover();
        // The first frame is between the two looks.
        stage.root.tick(0.016);
        let mid = stage.paint(&theme);
        assert_ne!(mid.bg_color, rest.bg_color, "{variant:?} did not start");
        assert_ne!(
            mid.bg_color,
            linear(scheme.tertiary_container),
            "{variant:?} jumped"
        );
        stage.settle();
        let hovered = stage.paint(&theme);
        assert_eq!(
            hovered.bg_color,
            linear(scheme.tertiary_container),
            "{variant:?}"
        );
        assert_eq!(hovered.border_color, linear(scheme.tertiary), "{variant:?}");
        assert_eq!(hovered.border_width(), 3.0, "{variant:?}");
        let mut layer = linear(scheme.error);
        layer[3] *= 0.25;
        assert_eq!(hovered.state_color, layer, "{variant:?}");
        stage.leave();
        stage.settle();
        assert_eq!(stage.paint(&theme), rest, "{variant:?} did not come back");
    }
}

#[test]
fn the_label_takes_the_color_that_reads_over_the_state_fill() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::Button,
        StateKind::Pressed,
        StatePatch::NONE.fill(FillRole::Error),
    );
    let mut stage = Stage::new(Md3Button::new("Delete", ButtonVariant::Text), &theme);
    stage.press();
    stage.settle();
    let mut text = Vec::new();
    stage
        .root
        .render_text(stage.rect, stage.rect, &theme, &mut text);
    assert_eq!(text[0].color, linear(theme.scheme().on_error));
    // An explicit content color wins over the one derived from the fill.
    let local = StyleOverride::NONE.pressed(StatePatch::NONE.content(ColorRole::Tertiary));
    let mut stage = Stage::new(
        Md3Button::new("Delete", ButtonVariant::Text).with_style(local),
        &theme,
    );
    stage.press();
    stage.settle();
    let mut text = Vec::new();
    stage
        .root
        .render_text(stage.rect, stage.rect, &theme, &mut text);
    assert_eq!(text[0].color, linear(theme.scheme().tertiary));
}

#[test]
fn the_instance_wins_over_the_theme_and_disabled_has_its_own_patch() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::Button,
        StateKind::Hovered,
        StatePatch::NONE.fill(FillRole::Tertiary),
    );
    let red = Argb::from_rgb(200, 10, 10);
    let local = StyleOverride::NONE
        .hovered(StatePatch::NONE.fill_color(red))
        .disabled(StatePatch::NONE.fill(FillRole::SurfaceVariant));
    let mut stage = Stage::new(
        Md3Button::new("Save", ButtonVariant::Filled).with_style(local),
        &theme,
    );
    stage.hover();
    stage.settle();
    assert_eq!(stage.paint(&theme).bg_color, linear(red));
    let disabled = Stage::new(
        Md3Button::new("Save", ButtonVariant::Filled)
            .with_style(local)
            .with_disabled(true),
        &theme,
    );
    assert_eq!(
        disabled.paint(&theme).bg_color,
        linear(theme.scheme().surface_variant)
    );
}

#[test]
fn high_contrast_ignores_the_state_colors() {
    let mut theme = ThemeManager::default();
    theme.set_contrast(ContrastLevel::High);
    let mut styled = theme.clone();
    styled.set_slot_state(
        StyleSlot::Button,
        StateKind::Hovered,
        StatePatch::NONE
            .fill_color(Argb::from_rgb(1, 2, 3))
            .content(Argb::from_rgb(4, 5, 6))
            .layer_color(Argb::from_rgb(7, 8, 9)),
    );
    let mut a = Stage::new(Md3Button::new("Save", ButtonVariant::Filled), &theme);
    let mut b = Stage::new(Md3Button::new("Save", ButtonVariant::Filled), &styled);
    a.hover();
    b.hover();
    a.settle();
    b.settle();
    assert_eq!(a.paint(&theme), b.paint(&styled));
}

/// Builds one fresh widget of a case.
#[test]
fn every_styled_control_keeps_the_state_contract() {
    let cases: Vec<(&str, StyleSlot, Make)> = vec![
        (
            "button",
            StyleSlot::Button,
            Box::new(|| Box::new(Md3Button::new("Save", ButtonVariant::Tonal))),
        ),
        (
            "icon button",
            StyleSlot::IconButton,
            Box::new(|| {
                Box::new(
                    Md3IconButton::new("M0 0h24v24H0z", "Add")
                        .with_variant(IconButtonVariant::Filled),
                )
            }),
        ),
        (
            "fab",
            StyleSlot::Fab,
            Box::new(|| Box::new(Md3Fab::regular("M0 0h24v24H0z", "Add"))),
        ),
        (
            "large fab",
            StyleSlot::FabLarge,
            Box::new(|| Box::new(Md3Fab::large("M0 0h24v24H0z", "Add"))),
        ),
        (
            "switch",
            StyleSlot::Switch,
            Box::new(|| Box::new(Md3Switch::new(false))),
        ),
        (
            "switch on",
            StyleSlot::Switch,
            Box::new(|| Box::new(Md3Switch::new(true))),
        ),
        (
            "checkbox",
            StyleSlot::Checkbox,
            Box::new(|| Box::new(Md3Checkbox::new(CheckState::Unchecked))),
        ),
        (
            "checkbox checked",
            StyleSlot::Checkbox,
            Box::new(|| Box::new(Md3Checkbox::new(CheckState::Checked))),
        ),
        (
            "chip",
            StyleSlot::Chip,
            Box::new(|| Box::new(Md3Chip::assist("Tag"))),
        ),
        (
            "filter chip selected",
            StyleSlot::Chip,
            Box::new(|| Box::new(Md3Chip::filter("Tag").selected())),
        ),
    ];
    for (name, slot, make) in &cases {
        keeps_the_state_contract(name, *slot, make.as_ref());
    }
}

#[test]
fn selected_has_its_own_patch_and_hover_goes_over_it() {
    let track = Argb::from_rgb(1, 200, 99);
    let thumb = Argb::from_rgb(200, 1, 99);
    let hover = Argb::from_rgb(9, 9, 200);
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::Switch,
        StateKind::Selected,
        StatePatch::NONE.fill_color(track).content(thumb),
    );
    theme.set_slot_state(
        StyleSlot::Switch,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(hover),
    );
    let has = |stage: &Stage, color: Argb| {
        stage
            .paint_all(&theme)
            .iter()
            .any(|p| p.bg_color == linear(color))
    };
    // Laid out already on: the patch shows at once, with no fade from rest.
    let mut on = Stage::new(Md3Switch::new(true), &theme);
    assert!(has(&on, track) && has(&on, thumb));
    // Off: neither shows.
    let off = Stage::new(Md3Switch::new(false), &theme);
    assert!(!has(&off, track) && !has(&off, thumb));
    // Hover over selected: the hover fill wins, the thumb of selected stays.
    on.hover();
    on.settle();
    assert!(has(&on, hover) && !has(&on, track) && has(&on, thumb));
}
