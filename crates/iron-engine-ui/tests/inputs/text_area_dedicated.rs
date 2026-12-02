//! Dedicated tests: `Md3TextArea`.
//! Typing inserts text, Enter breaks the line, Ctrl+Enter submits, the character
//! limit is respected and the TextField role publishes multiline and value.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3TextArea;

#[test]
fn typing_and_enter_build_multiline_text() -> Result<(), String> {
    let mut area = Md3TextArea::new("Notes").with_value("ab");
    let rect = std_layout(&mut area, 320.0)?;
    area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    area.handle_event(&key(END), rect);
    KeyDsl::send(&mut area, rect, &KeyDsl::type_text("c"));
    area.handle_event(&key(ENTER), rect);
    KeyDsl::send(&mut area, rect, &KeyDsl::type_text("d"));
    assert_eq!(area.text(), "abc\nd", "Enter inserts a line");
    Ok(())
}

#[test]
fn ctrl_enter_submits_without_inserting_a_line() -> Result<(), String> {
    let sent = Rc::new(RefCell::new(String::new()));
    let sink = sent.clone();
    let mut area = Md3TextArea::new("Notes")
        .with_value("pronto")
        .with_on_submit(move |t| *sink.borrow_mut() = t.to_string());
    let rect = std_layout(&mut area, 320.0)?;
    area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    area.handle_event(&KeyDsl::press("Ctrl+Enter")?, rect);
    assert_eq!(sent.borrow().as_str(), "pronto", "Ctrl+Enter envia");
    assert_eq!(area.text(), "pronto", "does not insert a break");
    Ok(())
}

#[test]
fn max_length_stops_typing_at_the_limit() -> Result<(), String> {
    let mut area = Md3TextArea::new("Notes")
        .with_value("abc")
        .with_max_length(4);
    let rect = std_layout(&mut area, 320.0)?;
    area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    area.handle_event(&key(END), rect);
    KeyDsl::send(&mut area, rect, &KeyDsl::type_text("xyz"));
    assert_eq!(area.text(), "abcx", "o limite de 4 caracteres vale");
    assert_eq!(area.counter_text().as_deref(), Some("4/4"));
    Ok(())
}

#[test]
fn accessibility_publishes_multiline_text_field_with_value() -> Result<(), String> {
    let mut area = Md3TextArea::new("Notes")
        .with_value("line 1\nline 2")
        .with_disabled(false);
    area.set_error(Some("required".into()));
    let rect = std_layout(&mut area, 320.0)?;
    let q = A11yQuery::of_widget(&area, rect);
    let node = q
        .by_role(AccessibilityRole::TextField)
        .first()
        .copied()
        .ok_or("no TextField node")?;
    assert_eq!(node.label.as_deref(), Some("Notes"));
    assert!(node.multiline, "a text area is multiline");
    assert!(node.is_invalid, "an error marks the node as invalid");
    assert_eq!(node.value.as_deref(), Some("line 1\nline 2"));
    q.assert_tree_valid()
}

#[test]
fn text_area_is_idle_after_first_draw() -> Result<(), String> {
    let mut area = Md3TextArea::new("Notes").with_value("text");
    let rect = std_layout(&mut area, 320.0)?;
    assert_idle(&mut area, rect)
}
