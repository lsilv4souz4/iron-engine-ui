//! Native host text input (Android hidden field path): the app focuses a text
//! field, the IME observer hears about it, and injected committed or
//! composed text lands in the focused field.
use iron_engine_core::core::accessibility::SemanticAction;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::Md3TextField;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

/// Two fields in a column, with their ids, so focus can move between them.
fn form() -> (FlexContainer, WidgetId, WidgetId) {
    let first = Md3TextField::new("Name");
    let second = Md3TextField::new("City");
    let ids = (first.id(), second.id());
    let mut column = FlexContainer::col();
    column.add_child(first);
    column.add_child(second);
    (column, ids.0, ids.1)
}

/// The value of the field `id`, read back from the root column.
fn text_of(app: &mut WinitApp, id: WidgetId) -> Result<String, String> {
    let root = app.root_widget_mut().ok_or("root")?;
    let column = root
        .as_any_mut()
        .downcast_mut::<FlexContainer>()
        .ok_or("column")?;
    column
        .children()
        .iter()
        .filter_map(|child| child.as_any().downcast_ref::<Md3TextField>())
        .find(|field| field.id() == id)
        .map(|field| field.edit_state().text().to_string())
        .ok_or_else(|| "field".to_string())
}

/// Runs one frame so the host lays out and syncs the IME state.
fn frame(app: &mut WinitApp, now: Instant, i: u64) {
    app.step_frame_with_now(now + Duration::from_millis(16 * i));
    assert!(app.build_main_scene(400, 300));
}

#[test]
fn ime_observer_hears_focus_gain_and_loss() -> Result<(), String> {
    let (mut column, first, _second) = form();
    let button = Md3Button::new("Save", ButtonVariant::Filled);
    let button_id = button.id();
    column.add_child(button);
    let seen: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seen);
    let mut app = WinitApp::new("ime", 400, 300)
        .with_root(column)
        .with_ime_observer(Box::new(move |state| {
            sink.borrow_mut().push(state.is_some())
        }));
    let now = Instant::now();
    for i in 1..4 {
        frame(&mut app, now, i);
    }
    assert!(app.dispatch_semantic_action(&SemanticAction::Focus(first)));
    frame(&mut app, now, 4);
    assert_eq!(
        seen.borrow().last(),
        Some(&true),
        "focus: {:?}",
        seen.borrow()
    );
    // Focus moves to a button: no text field, the observer hears None.
    assert!(app.dispatch_semantic_action(&SemanticAction::Focus(button_id)));
    frame(&mut app, now, 5);
    assert_eq!(
        seen.borrow().last(),
        Some(&false),
        "blur: {:?}",
        seen.borrow()
    );
    Ok(())
}

#[test]
fn injected_commit_with_accents_reaches_the_focused_field() -> Result<(), String> {
    let (column, first, _second) = form();
    let mut app = WinitApp::new("ime", 400, 300).with_root(column);
    let now = Instant::now();
    for i in 1..4 {
        frame(&mut app, now, i);
    }
    assert!(app.dispatch_semantic_action(&SemanticAction::Focus(first)));
    frame(&mut app, now, 4);
    assert!(app.inject_text_commit("ação é".to_string()));
    frame(&mut app, now, 5);
    assert_eq!(text_of(&mut app, first)?, "ação é");
    Ok(())
}

#[test]
fn preedit_then_commit_leaves_only_the_committed_text() -> Result<(), String> {
    let (column, first, _second) = form();
    let mut app = WinitApp::new("ime", 400, 300).with_root(column);
    let now = Instant::now();
    for i in 1..4 {
        frame(&mut app, now, i);
    }
    assert!(app.dispatch_semantic_action(&SemanticAction::Focus(first)));
    frame(&mut app, now, 4);
    assert!(app.inject_ime_preedit("aç".to_string(), Some((2, 2))));
    frame(&mut app, now, 5);
    assert!(app.inject_text_commit("ação".to_string()));
    frame(&mut app, now, 6);
    assert_eq!(text_of(&mut app, first)?, "ação");
    Ok(())
}

/// Moving focus from one text field to another
/// must tell the platform which field it is, so the system keyboard starts
/// over (Gboard kept suggesting with the previous field's text).
#[test]
fn ime_state_names_the_focused_field_so_the_keyboard_can_restart() -> Result<(), String> {
    let (column, first, second) = form();
    let seen: Rc<RefCell<Vec<Option<WidgetId>>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seen);
    let mut app = WinitApp::new("ime", 400, 300)
        .with_root(column)
        .with_ime_observer(Box::new(move |state| {
            sink.borrow_mut().push(state.map(|s| s.widget))
        }));
    let now = Instant::now();
    for i in 1..4 {
        frame(&mut app, now, i);
    }
    assert!(app.dispatch_semantic_action(&SemanticAction::Focus(first)));
    frame(&mut app, now, 4);
    assert_eq!(seen.borrow().last().copied().flatten(), Some(first));
    assert!(app.dispatch_semantic_action(&SemanticAction::Focus(second)));
    frame(&mut app, now, 5);
    assert_eq!(seen.borrow().last().copied().flatten(), Some(second));
    Ok(())
}

/// Web gallery: a modal that focuses its own text field, closed
/// with Escape, must hand the page host the field that gets focus back, and
/// typing must reach it. Records every IME state the host sends.
#[test]
fn ime_state_follows_focus_into_a_modal_and_back() -> Result<(), String> {
    use iron_engine_ui::widgets::{Md3Modal, ModalController};
    let base_field = Md3TextField::new("Name");
    let base_id = base_field.id();
    let modal_field = Md3TextField::new("City");
    let modal_id = modal_field.id();
    let mut base = FlexContainer::col();
    base.add_child(base_field);
    let controller = ModalController::new();
    let modal = Md3Modal::new(base, modal_field, controller.clone());
    let seen: Rc<RefCell<Vec<Option<WidgetId>>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seen);
    let mut app = WinitApp::new("ime", 400, 300)
        .with_root(modal)
        .with_ime_observer(Box::new(move |state| {
            sink.borrow_mut().push(state.map(|s| s.widget))
        }));
    let now = Instant::now();
    let mut i = 0;
    let mut frames = |app: &mut WinitApp, n: u64| {
        for _ in 0..n {
            i += 1;
            frame(app, now, i);
        }
    };
    frames(&mut app, 3);
    assert!(app.dispatch_semantic_action(&SemanticAction::Focus(base_id)));
    frames(&mut app, 1);
    assert_eq!(seen.borrow().last().copied().flatten(), Some(base_id));

    controller.open();
    frames(&mut app, 60);
    assert_eq!(
        seen.borrow().last().copied().flatten(),
        Some(modal_id),
        "the modal's initial focus goes to its field: {:?}",
        seen.borrow()
    );
    assert!(
        app.inject_text_commit("a".to_string()),
        "types in the modal"
    );

    assert!(app.inject_key(27, false), "Escape closes");
    frames(&mut app, 60);
    assert_eq!(
        seen.borrow().last().copied().flatten(),
        Some(base_id),
        "focus returns to the page field: {:?}",
        seen.borrow()
    );
    assert!(
        app.inject_text_commit("b".to_string()),
        "types in the page field"
    );
    Ok(())
}

/// The MCP path (`press_keys` Ctrl+A, then `type`): Ctrl+A selects the text
/// of the focused field, so the typed text replaces it.
#[test]
fn injected_ctrl_a_then_text_replaces_the_field() -> Result<(), String> {
    let (column, first, _second) = form();
    let mut app = WinitApp::new("ime", 400, 300).with_root(column);
    let now = Instant::now();
    for i in 1..4 {
        frame(&mut app, now, i);
    }
    assert!(app.dispatch_semantic_action(&SemanticAction::Focus(first)));
    frame(&mut app, now, 4);
    assert!(app.inject_text_commit("antigo".to_string()));
    frame(&mut app, now, 5);
    assert!(app.inject_key(65, true), "Ctrl+A handled");
    frame(&mut app, now, 6);
    assert!(app.inject_text_commit("novo".to_string()));
    frame(&mut app, now, 7);
    assert_eq!(text_of(&mut app, first)?, "novo");
    Ok(())
}
