//! Style by interaction state on the components of this crate that paint a
//! field container: the code editor (its own container, slot `CodeEditor`)
//! and the text area (the shape of its inner text field).

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components_document::editor::Md3CodeEditor;
use iron_components_document::text_area::Md3TextArea;
use iron_engine_core::core::theme::ThemeManager;
use md3_design::app_style::{StateKind, StatePatch, StyleOverride, StyleSlot};
use md3_design::color::Argb;
use state_contract::{keeps_the_state_contract, linear, Make, Stage};

/// A color no component paints by itself.
const PROBE: Argb = Argb::from_rgb(1, 200, 99);

fn shows(stage: &Stage, theme: &ThemeManager) -> bool {
    stage
        .paint_all(theme)
        .iter()
        .any(|p| p.bg_color == linear(PROBE))
}

#[test]
fn the_code_editor_keeps_the_state_contract() {
    keeps_the_state_contract("code editor", StyleSlot::CodeEditor, &|| {
        Box::new(Md3CodeEditor::new())
    });
}

#[test]
fn the_focused_code_editor_takes_the_focused_patch() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::CodeEditor,
        StateKind::Focused,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut stage = Stage::new(Md3CodeEditor::new(), &theme);
    assert!(!shows(&stage, &theme), "the probe shows with no focus");
    // A press inside the editor focuses it.
    stage.press();
    stage.settle();
    assert!(shows(&stage, &theme), "the focused patch does not show");
}

#[test]
fn the_code_editor_takes_the_state_patch_of_the_instance() {
    let theme = ThemeManager::default();
    let style = StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE));
    let mut stage = Stage::new(Md3CodeEditor::new().with_style(style), &theme);
    let rest = stage.paint_all(&theme);
    assert!(!shows(&stage, &theme), "the probe shows at rest");
    stage.hover();
    stage.root.tick(0.016);
    assert!(!shows(&stage, &theme), "no fade on the first frame");
    stage.settle();
    assert!(shows(&stage, &theme), "the hover patch does not show");
    stage.leave();
    stage.settle();
    assert_eq!(stage.paint_all(&theme), rest, "back at rest");
}

/// The text area paints its shape through its inner text field. A state
/// patch set on the instance reaches the shape for the hovered and the
/// focused states.
#[test]
fn the_text_area_takes_the_state_patches_of_the_instance() {
    let theme = ThemeManager::default();
    let style = StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE));
    let mut stage = Stage::new(Md3TextArea::outlined("Notes").with_style(style), &theme);
    let rest = stage.paint_all(&theme);
    assert!(!shows(&stage, &theme), "the probe shows at rest");
    stage.hover();
    stage.settle();
    assert!(shows(&stage, &theme), "the hover patch does not show");
    stage.leave();
    stage.settle();
    assert_eq!(stage.paint_all(&theme), rest, "back at rest");

    let style = StyleOverride::NONE.focused(StatePatch::NONE.fill_color(PROBE));
    let mut stage = Stage::new(Md3TextArea::outlined("Notes").with_style(style), &theme);
    assert!(!shows(&stage, &theme), "the probe shows with no focus");
    stage.send(iron_engine_core::js::events::DomEvent::new(
        iron_engine_core::js::events::DomEventKind::Focus,
    ));
    stage.settle();
    assert!(shows(&stage, &theme), "the focused patch does not show");
}

/// With no state patch the text area paints the same, at rest, hovered and
/// pressed, as under a theme that styles another slot.
#[test]
fn the_text_area_paints_the_same_with_no_patch() {
    let plain = ThemeManager::default();
    let mut other = ThemeManager::default();
    other.set_slot_state(
        StyleSlot::Card,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut a = Stage::new(Md3TextArea::outlined("Notes"), &plain);
    let mut b = Stage::new(Md3TextArea::outlined("Notes"), &other);
    for step in 0..3 {
        match step {
            0 => {}
            1 => (a.hover(), b.hover()).0,
            _ => (a.press(), b.press()).0,
        }
        a.root.tick(0.016);
        b.root.tick(0.016);
        assert_eq!(a.paint_all(&plain), b.paint_all(&other), "step {step}");
    }
}

/// The theme's patch reaches the text area, which paints its shape through
/// an inner text field it never lays out.
#[test]
fn the_text_area_keeps_the_state_contract() {
    let make: Make = Box::new(|| Box::new(Md3TextArea::outlined("Notes")));
    keeps_the_state_contract("text area", StyleSlot::TextField, make.as_ref());
    let make: Make = Box::new(|| Box::new(Md3TextArea::filled("Notes")));
    keeps_the_state_contract(
        "text area filled",
        StyleSlot::TextFieldFilled,
        make.as_ref(),
    );
}

/// A resting fill of the instance style shows on the editor's container, and
/// a theme that patches whole groups with no state style changes nothing.
#[test]
fn the_code_editor_takes_the_resting_style_of_the_instance_only() {
    use md3_design::app_style::{FillRole, SurfaceGroup, SurfacePatch};
    let plain = ThemeManager::default();
    let styled = Stage::new(
        Md3CodeEditor::new().with_style(StyleOverride::NONE.fill_color(PROBE)),
        &plain,
    );
    assert!(shows(&styled, &plain), "the resting fill does not show");

    let mut grouped = ThemeManager::default();
    for group in [
        SurfaceGroup::Control,
        SurfaceGroup::Container,
        SurfaceGroup::Field,
    ] {
        grouped.set_surface_group(group, SurfacePatch::default().with_fill(FillRole::Error));
    }
    let mut a = Stage::new(Md3CodeEditor::new(), &plain);
    let mut b = Stage::new(Md3CodeEditor::new(), &grouped);
    assert_eq!(a.paint_all(&plain), b.paint_all(&grouped), "at rest");
    a.hover();
    b.hover();
    a.settle();
    b.settle();
    assert_eq!(a.paint_all(&plain), b.paint_all(&grouped), "hovered");
}
