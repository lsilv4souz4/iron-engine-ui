//! The FAB, the text field and the popover take part in the retained
//! contract. Before, none of them was ever clean, so every frame of a page
//! holding one (the gallery shell holds all three) laid the whole page out
//! again and repainted: paid on every hover and key, hidden at rest only
//! because the window draws no frame then.
//!
//! Each widget alone settles to frames the paint cache skips whole; and every
//! change it shows (hover, press, focus, typing, IME, selection, blur,
//! opening and closing) is on the next frames exactly as a twin window that
//! paints everything from scratch every frame draws it.
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Fab, Md3Popover, Md3TextField, PopoverController};

use crate::retained_twin::Twin;

const PLUS: &str = "M19 13h-6v6h-2v-6H5v-2h6V5h2v6h6v2z";

fn fab_page() -> (FlexContainer, WidgetId) {
    let fab = Md3Fab::regular(PLUS, "New R50");
    let id = fab.id;
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(40.0);
    col.add_child(fab);
    col.add_child(Md3Text::new("R50 below the FAB"));
    (col, id)
}

fn field_page() -> (FlexContainer, WidgetId) {
    let field = Md3TextField::new("R50 Name")
        .with_supporting_text("R50 support")
        .with_max_length(20);
    let id = field.id;
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(40.0);
    col.add_child(field);
    col.add_child(Md3Text::new("R50 below the field"));
    (col, id)
}

fn popover_page(controller: PopoverController) -> (FlexContainer, WidgetId) {
    let trigger = Md3Button::new("R50 Details", ButtonVariant::Tonal);
    let id = trigger.id;
    let popover = Md3Popover::new(trigger, Md3Text::new("R50 popover body"))
        .with_controller(controller)
        .with_label("R50 popover");
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(40.0);
    col.add_child(popover);
    col.add_child(Md3Text::new("R50 below the popover"));
    (col, id)
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_fab_at_rest_skips_its_frames() {
    for reduced in [true, false] {
        Twin::with_motion(reduced, fab_page).assert_rests(&format!("FAB (reduced {reduced})"));
    }
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_text_field_at_rest_skips_its_frames() {
    let mut twin = Twin::with_motion(true, field_page);
    twin.assert_rests("text field");
    // Focused under reduced motion the caret does not blink: still at rest.
    let at = twin.center();
    twin.click(at);
    twin.assert_rests("focused text field");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_closed_popover_at_rest_skips_its_frames() {
    let mut twin = Twin::with_motion(true, || popover_page(PopoverController::new()));
    twin.assert_rests("closed popover");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_fab_shows_hover_press_and_focus_on_the_next_frame() {
    for reduced in [true, false] {
        let mut twin = Twin::with_motion(reduced, fab_page);
        let at = twin.center();
        twin.both(|app| {
            app.pointer_moved(at);
        });
        twin.assert_same(&format!("hover (reduced {reduced})"));
        twin.both(|app| {
            app.pointer_button(true, 0);
        });
        twin.assert_same(&format!("press (reduced {reduced})"));
        twin.both(|app| {
            app.pointer_button(false, 0);
        });
        twin.assert_same(&format!("release (reduced {reduced})"));
        twin.both(|app| {
            app.pointer_moved(LogicalPoint::new(500.0, 350.0));
        });
        twin.assert_same(&format!("leave (reduced {reduced})"));
        twin.both(|app| {
            app.inject_key_with(9, false, false, false);
        });
        twin.assert_same(&format!("Tab focus (reduced {reduced})"));
        twin.both(|app| {
            app.inject_key_with(13, false, false, false);
        });
        twin.assert_same(&format!("Enter (reduced {reduced})"));
        // The press wave of Enter grows and fades in 375 ms, longer than the
        // ten frames `assert_rests` settles with.
        twin.settle();
        twin.frames(30);
        twin.assert_rests(&format!("FAB after the inputs (reduced {reduced})"));
    }
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_text_field_shows_every_edit_on_the_next_frame() {
    let mut twin = Twin::with_motion(true, field_page);
    let at = twin.center();
    twin.both(|app| {
        app.pointer_moved(at);
    });
    twin.assert_same("hover");
    twin.click(at);
    twin.assert_same("focus by click");
    twin.both(|app| {
        app.inject_text_commit("abc".into());
    });
    twin.assert_same("typing");
    twin.both(|app| {
        app.inject_ime_preedit("ã".into(), Some((1, 1)));
    });
    twin.assert_same("IME preedit");
    twin.both(|app| {
        app.inject_text_commit("ã".into());
    });
    twin.assert_same("IME commit");
    // Shift+Left twice: a selection of two graphemes.
    twin.both(|app| {
        app.inject_key_with(37, true, false, false);
        app.inject_key_with(37, true, false, false);
    });
    twin.assert_same("selection");
    twin.both(|app| {
        app.inject_key_with(8, false, false, false);
    });
    twin.assert_same("Backspace over the selection");
    twin.both(|app| {
        app.inject_key_with(90, false, true, false);
    });
    twin.assert_same("undo");
    // A press outside answers `Ignored` and blurs the field.
    twin.click(LogicalPoint::new(560.0, 380.0));
    twin.assert_same("blur by a press outside");
    twin.click(at);
    twin.assert_same("focus again");
    twin.both(|app| {
        app.inject_key_with(9, false, false, false);
    });
    twin.assert_same("blur by Tab");
    twin.assert_rests("text field after the edits");
}

/// The error text adds a row under the field: a change of the layout made
/// by a validation, which moves the text below.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_validation_error_moves_what_is_below_the_field() {
    let build = || {
        let field = Md3TextField::new("R50 E-mail").with_required(true);
        let id = field.id;
        let mut col = FlexContainer::col();
        col.style = col.style.with_padding_all(40.0);
        col.add_child(field);
        col.add_child(Md3Text::new("R50 below the email"));
        (col, id)
    };
    let mut twin = Twin::with_motion(true, build);
    let field = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    let at = twin.center();
    twin.click(at);
    twin.both(|app| {
        app.inject_text_commit("a".into());
        app.inject_key_with(8, false, false, false);
    });
    twin.assert_same("required field emptied");
    let grown = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    assert!(
        grown.height > field.height,
        "the error row is laid out: {field:?} -> {grown:?}"
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_popover_shows_opening_and_closing_on_the_next_frame() {
    for reduced in [true, false] {
        let controllers = std::cell::RefCell::new(Vec::new());
        let mut twin = Twin::with_motion(reduced, || {
            let controller = PopoverController::new();
            controllers.borrow_mut().push(controller.clone());
            popover_page(controller)
        });
        let controllers = controllers.into_inner();
        let at = twin.center();
        twin.click(at);
        twin.assert_same(&format!("open by click (reduced {reduced})"));
        assert!(controllers.iter().all(PopoverController::is_open));
        twin.both(|app| {
            app.inject_key_with(27, false, false, false);
        });
        twin.assert_same(&format!("close by Escape (reduced {reduced})"));
        assert!(!controllers.iter().any(PopoverController::is_open));
        twin.assert_rests(&format!("closed again (reduced {reduced})"));
        // From outside: the app opens and closes it through the controller.
        controllers.iter().for_each(PopoverController::open);
        twin.assert_same(&format!("open by the controller (reduced {reduced})"));
        controllers.iter().for_each(PopoverController::close);
        twin.assert_same(&format!("close by the controller (reduced {reduced})"));
        twin.assert_rests(&format!("closed by the controller (reduced {reduced})"));
    }
}
