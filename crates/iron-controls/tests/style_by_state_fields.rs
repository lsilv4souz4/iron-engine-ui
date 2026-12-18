//! Style by interaction state on the fields: the text field (both
//! variants), the number field and the input group that paint through it,
//! and the select with its option rows.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "support/state_contract.rs"]
mod state_contract;

use iron_controls::inputs::{Md3InputGroup, Md3Select, Md3TextField, TextFieldVariant};
use iron_controls::number_field::Md3NumberField;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::FRAME_SIZE;
use md3_design::app_style::{StateKind, StatePatch, StyleOverride, StyleSlot};
use md3_design::color::Argb;
use state_contract::{keeps_the_state_contract, linear, Make, Stage};

const PROBE: Argb = Argb::from_rgb(1, 200, 99);

fn shows(primitives: &[GpuPrimitiveInstance]) -> bool {
    primitives.iter().any(|p| p.bg_color == linear(PROBE))
}

fn themed(slot: StyleSlot, kind: StateKind) -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(slot, kind, StatePatch::NONE.fill_color(PROBE));
    theme
}

#[test]
fn every_field_keeps_the_state_contract() {
    let cases: Vec<(&str, StyleSlot, Make)> = vec![
        (
            "text field outlined",
            StyleSlot::TextField,
            Box::new(|| Box::new(Md3TextField::outlined("Name"))),
        ),
        (
            "text field filled",
            StyleSlot::TextFieldFilled,
            Box::new(|| Box::new(Md3TextField::filled("Name"))),
        ),
        (
            "text field with an error",
            StyleSlot::TextField,
            Box::new(|| {
                let mut field = Md3TextField::outlined("Name");
                field.set_error(Some("Required".to_owned()));
                Box::new(field)
            }),
        ),
        (
            "number field",
            StyleSlot::TextField,
            Box::new(|| Box::new(Md3NumberField::new("Amount", 3.0))),
        ),
        (
            "number field filled",
            StyleSlot::TextFieldFilled,
            Box::new(|| {
                Box::new(Md3NumberField::new("Amount", 3.0).with_variant(TextFieldVariant::Filled))
            }),
        ),
        (
            "select",
            StyleSlot::Select,
            Box::new(|| Box::new(Md3Select::new("Size", ["Small", "Large"]))),
        ),
    ];
    for (name, slot, make) in &cases {
        keeps_the_state_contract(name, *slot, make.as_ref());
    }
}

#[test]
fn a_text_field_shows_the_patch_of_each_state_it_is_in() {
    // Error: settled from the first paint, no pointer needed.
    let theme = themed(StyleSlot::TextField, StateKind::Error);
    let mut field = Md3TextField::outlined("Name");
    field.set_error(Some("Required".to_owned()));
    let stage = Stage::new(field, &theme);
    assert!(shows(&stage.paint_all(&theme)), "error");
    let stage = Stage::new(Md3TextField::outlined("Name"), &theme);
    assert!(!shows(&stage.paint_all(&theme)), "no error, no patch");

    // Disabled.
    let theme = themed(StyleSlot::TextFieldFilled, StateKind::Disabled);
    let stage = Stage::new(Md3TextField::filled("Name").with_disabled(true), &theme);
    assert!(shows(&stage.paint_all(&theme)), "disabled");

    // Focused: fades in after the field takes the focus.
    let theme = themed(StyleSlot::TextField, StateKind::Focused);
    let mut stage = Stage::new(Md3TextField::outlined("Name"), &theme);
    assert!(!shows(&stage.paint_all(&theme)));
    stage.send(DomEvent::new(DomEventKind::Focus));
    stage.settle();
    assert!(shows(&stage.paint_all(&theme)), "focused");
    stage.send(DomEvent::new(DomEventKind::Blur));
    stage.settle();
    assert!(!shows(&stage.paint_all(&theme)), "blurred");
}

#[test]
fn a_state_border_replaces_the_color_and_the_width_of_the_outline() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::TextField,
        StateKind::Focused,
        StatePatch::NONE.border_color(PROBE, 5.0),
    );
    let plain = ThemeManager::default();
    let focused = |theme: &ThemeManager| {
        let mut stage = Stage::new(Md3TextField::outlined("Name"), theme);
        stage.send(DomEvent::new(DomEventKind::Focus));
        stage.settle();
        stage.paint(theme)
    };
    let (with, without) = (focused(&theme), focused(&plain));
    assert_eq!(with.border_width(), 5.0);
    assert_ne!(without.border_width(), 5.0);
    assert_eq!(
        with.border_color,
        linear(PROBE),
        "the patch color, not the focus color"
    );
}

#[test]
fn an_instance_patch_styles_one_field_only() {
    let theme = ThemeManager::default();
    let style = StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE));
    let mut styled = Stage::new(Md3NumberField::new("Amount", 1.0).with_style(style), &theme);
    let mut plain = Stage::new(Md3NumberField::new("Amount", 1.0), &theme);
    styled.hover();
    plain.hover();
    styled.settle();
    plain.settle();
    assert!(shows(&styled.paint_all(&theme)));
    assert!(!shows(&plain.paint_all(&theme)));
}

/// The group is not hit-testable: the pointer reaches its field, which
/// paints the shape of the whole group.
#[test]
fn an_input_group_shows_the_hover_patch_of_its_field() {
    let make = || {
        let group = Md3InputGroup::new(Md3TextField::outlined("Site"));
        let field = group.field().expect("the group has a field").id;
        (group, field)
    };
    let hover = |stage: &mut Stage, field, inside: bool| {
        let (x, y) = if inside {
            (stage.rect.x + 4.0, stage.rect.y + 4.0)
        } else {
            (stage.rect.x - 50.0, stage.rect.y - 50.0)
        };
        let rect = stage.rect;
        stage
            .root
            .dispatch_event_to_target(field, &DomEvent::pointer_move(x, y), rect);
    };

    // No patch for the slot: the same paint as under a theme that styles
    // another slot, hovered too.
    let plain = ThemeManager::default();
    let other = themed(StyleSlot::Card, StateKind::Hovered);
    let (group, field_a) = make();
    let mut a = Stage::new(group, &plain);
    let (group, field_b) = make();
    let mut b = Stage::new(group, &other);
    assert_eq!(a.paint_all(&plain), b.paint_all(&other));
    hover(&mut a, field_a, true);
    hover(&mut b, field_b, true);
    a.root.tick(0.016);
    b.root.tick(0.016);
    assert_eq!(a.paint_all(&plain), b.paint_all(&other));

    let theme = themed(StyleSlot::TextField, StateKind::Hovered);
    let (group, field) = make();
    let mut stage = Stage::new(group, &theme);
    let rest = stage.paint_all(&theme);
    assert!(!shows(&rest));
    hover(&mut stage, field, true);
    stage.settle();
    assert!(shows(&stage.paint_all(&theme)), "the hover patch shows");
    hover(&mut stage, field, false);
    stage.settle();
    assert_eq!(stage.paint_all(&theme), rest);
}

/// Says whether the keyboard focus shows, as the interaction manager does
/// from the last input: `false` after a pointer, `true` after a key.
fn focus_shows(shows: bool) {
    iron_engine_core::core::InteractionManager::new().set_focus_visible(shows);
}

fn view() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, FRAME_SIZE.0, FRAME_SIZE.1)
}

/// What the select paints on the overlay (its list), anchored at its box.
fn overlay(stage: &Stage, theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
    let mut out = Vec::new();
    stage
        .root
        .render_overlay(stage.rect, view(), theme, &mut out);
    out
}

/// A select with the second of three options chosen, opened by a click on
/// its header.
fn open_select(theme: &ThemeManager) -> Stage {
    open_styled_select(theme, StyleOverride::NONE)
}

/// [`open_select`] for a select with an instance style.
fn open_styled_select(theme: &ThemeManager, style: StyleOverride) -> Stage {
    let mut select = Md3Select::new("Size", ["Small", "Medium", "Large"]).with_style(style);
    select.set_selected_index(Some(1)).expect("a valid index");
    let mut stage = Stage::new(select, theme);
    // The first overlay paint tells the host its viewport.
    overlay(&stage, theme);
    stage.send(DomEvent::click(stage.rect.x + 4.0, stage.rect.y + 4.0));
    stage.settle();
    assert!(!overlay(&stage, theme).is_empty(), "the list is open");
    stage
}

/// The list surface is the first primitive of the overlay.
fn list_rect(stage: &Stage, theme: &ThemeManager) -> [f32; 4] {
    overlay(stage, theme)
        .first()
        .expect("the list surface")
        .bounds
}

#[test]
fn the_rows_of_a_select_with_no_patch_paint_the_same() {
    let plain = ThemeManager::default();
    let other = themed(StyleSlot::Card, StateKind::Hovered);
    let mut a = open_select(&plain);
    let mut b = open_select(&other);
    assert_eq!(overlay(&a, &plain), overlay(&b, &other));
    let list = list_rect(&a, &plain);
    let point = DomEvent::pointer_move(list[0] + 20.0, list[1] + 12.0);
    a.send(point.clone());
    b.send(point);
    a.root.tick(0.016);
    b.root.tick(0.016);
    assert_eq!(overlay(&a, &plain), overlay(&b, &other));
}

#[test]
fn a_hovered_row_of_a_select_fades_to_the_menu_item_patch() {
    // Opened by the pointer: the highlight of the current option is not a
    // keyboard highlight.
    focus_shows(false);
    let theme = themed(StyleSlot::MenuItem, StateKind::Hovered);
    let mut stage = open_select(&theme);
    let rest = overlay(&stage, &theme);
    assert!(!shows(&rest), "no row is hovered");
    let list = list_rect(&stage, &theme);
    stage.send(DomEvent::pointer_move(list[0] + 20.0, list[1] + 12.0));
    stage.root.tick(0.016);
    let first = overlay(&stage, &theme);
    assert!(!shows(&first), "the patch fades in");
    assert_ne!(first, rest, "the hover changed nothing");
    stage.settle();
    let hovered = overlay(&stage, &theme);
    assert_eq!(
        hovered
            .iter()
            .filter(|p| p.bg_color == linear(PROBE))
            .count(),
        1,
        "one row shows the patch"
    );
    // The pointer leaves the list.
    stage.send(DomEvent::pointer_move(list[0] - 30.0, list[1] - 30.0));
    stage.settle();
    assert_eq!(overlay(&stage, &theme), rest);
}

#[test]
fn the_current_option_of_a_select_shows_the_selected_patch() {
    let theme = themed(StyleSlot::MenuItem, StateKind::Selected);
    let stage = open_select(&theme);
    let rows = overlay(&stage, &theme);
    assert_eq!(
        rows.iter().filter(|p| p.bg_color == linear(PROBE)).count(),
        1,
        "only the current option"
    );
    let plain = ThemeManager::default();
    let stage = open_select(&plain);
    assert!(!shows(&overlay(&stage, &plain)));
}

/// The row the keyboard highlights is hovered and focused, as in a menu.
#[test]
fn the_keyboard_highlight_of_a_select_takes_the_hovered_and_the_focused_patch() {
    for kind in [StateKind::Hovered, StateKind::Focused] {
        let theme = themed(StyleSlot::MenuItem, kind);
        focus_shows(true);
        let stage = open_select(&theme);
        let rows = overlay(&stage, &theme);
        assert_eq!(
            rows.iter().filter(|p| p.bg_color == linear(PROBE)).count(),
            1,
            "{kind:?}: the highlighted option"
        );
        focus_shows(false);
        let stage = open_select(&theme);
        assert!(
            !shows(&overlay(&stage, &theme)),
            "{kind:?}: opened by the pointer"
        );
    }
}

/// The state patches of the select's own style reach its option rows; its
/// resting fields stay with the header and the list surface.
#[test]
fn the_state_patches_of_the_instance_reach_the_option_rows() {
    focus_shows(false);
    let theme = ThemeManager::default();
    let style = StyleOverride::NONE
        .corner(md3_design::tokens::CornerRole::Large)
        .hovered(StatePatch::NONE.fill_color(PROBE));
    let mut stage = open_styled_select(&theme, style);
    let rest = overlay(&stage, &theme);
    assert!(!shows(&rest), "no row is hovered");
    let list = list_rect(&stage, &theme);
    stage.send(DomEvent::pointer_move(list[0] + 20.0, list[1] + 12.0));
    stage.settle();
    assert_eq!(
        overlay(&stage, &theme)
            .iter()
            .filter(|p| p.bg_color == linear(PROBE))
            .count(),
        1,
        "the hovered row shows the instance patch"
    );
    assert!(
        !stage.step(),
        "still asks for frames with the style settled"
    );
}
