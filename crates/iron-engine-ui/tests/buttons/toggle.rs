//! Dedicated tests: `Md3ToggleButton`.
//! Enter and Space toggle the state, the callback receives the new value, the role
//! is Button with toggle state and the button settles at rest.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleToggled};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3ToggleButton, ToggleButtonVariant};

#[test]
fn enter_and_space_toggle_the_state() -> Result<(), String> {
    let mut b = Md3ToggleButton::new("Bold", ToggleButtonVariant::Filled);
    let rect = std_layout(&mut b, 160.0)?;
    b.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    assert!(!b.is_selected());
    b.handle_event(&key(ENTER), rect);
    assert!(b.is_selected(), "Enter turns it on");
    b.handle_event(&key(SPACE), rect);
    assert!(!b.is_selected(), "Space turns it off");
    Ok(())
}

#[test]
fn toggle_callback_receives_the_new_state() -> Result<(), String> {
    let last = Rc::new(Cell::new(false));
    let sink = last.clone();
    let mut b = Md3ToggleButton::new("Italic", ToggleButtonVariant::Outlined)
        .with_on_toggle(move |on| sink.set(on));
    let rect = std_layout(&mut b, 160.0)?;
    b.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    b.handle_event(&key(ENTER), rect);
    assert!(last.get(), "on_toggle(true)");
    Ok(())
}

#[test]
fn accessibility_publishes_button_with_toggled_state() -> Result<(), String> {
    let mut b = Md3ToggleButton::new("Underline", ToggleButtonVariant::Tonal).with_selected(true);
    let rect = std_layout(&mut b, 160.0)?;
    let q = A11yQuery::of_widget(&b, rect);
    let node = q
        .by_role(AccessibilityRole::Button)
        .first()
        .copied()
        .ok_or("no Button node")?;
    assert_eq!(node.label.as_deref(), Some("Underline"));
    assert!(matches!(node.toggled, Some(AccessibleToggled::True)));
    q.assert_tree_valid()
}

#[test]
fn disabled_toggle_ignores_activation() -> Result<(), String> {
    let mut b = Md3ToggleButton::new("Bold", ToggleButtonVariant::Filled).with_disabled(true);
    let rect = std_layout(&mut b, 160.0)?;
    b.handle_event(&key(ENTER), rect);
    assert!(!b.is_selected(), "disabled does not toggle");
    Ok(())
}

#[test]
fn toggle_button_is_idle_after_first_draw() -> Result<(), String> {
    let mut b = Md3ToggleButton::new("Bold", ToggleButtonVariant::Elevated);
    let rect = std_layout(&mut b, 160.0)?;
    assert_idle(&mut b, rect)
}
