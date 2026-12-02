//! Dedicated tests: `Md3SplitButton`.
//! Arrows switch the focused part, Enter on the main part fires the action and
//! on the menu part toggles expansion; accessibility exposes both parts.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3SplitButton, SplitButtonPart};

#[test]
fn arrows_move_focus_between_parts() -> Result<(), String> {
    let mut b = Md3SplitButton::new("Save", "More options");
    let rect = std_layout(&mut b, 240.0)?;
    b.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    assert_eq!(b.focused_part(), SplitButtonPart::Leading);
    b.handle_event(&key(RIGHT), rect);
    assert_eq!(
        b.focused_part(),
        SplitButtonPart::Trailing,
        "Right goes to the menu"
    );
    b.handle_event(&key(HOME), rect);
    assert_eq!(
        b.focused_part(),
        SplitButtonPart::Leading,
        "Home returns to the action"
    );
    Ok(())
}

#[test]
fn enter_on_leading_runs_action_and_on_trailing_toggles_menu() -> Result<(), String> {
    let clicks = Rc::new(Cell::new(0u32));
    let menu = Rc::new(Cell::new(false));
    let c = clicks.clone();
    let m = menu.clone();
    let mut b = Md3SplitButton::new("Save", "More options")
        .with_on_click(move || c.set(c.get() + 1))
        .with_on_menu_toggle(move |open| m.set(open));
    let rect = std_layout(&mut b, 240.0)?;
    b.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    b.handle_event(&key(ENTER), rect);
    assert_eq!(clicks.get(), 1, "Enter on the action fires on_click");
    b.handle_event(&key(RIGHT), rect);
    b.handle_event(&key(ENTER), rect);
    assert!(b.is_expanded(), "Enter on the menu expands it");
    assert!(menu.get(), "on_menu_toggle(true)");
    assert_eq!(clicks.get(), 1, "the menu does not fire the action");
    Ok(())
}

#[test]
fn accessibility_exposes_two_buttons_with_menu_expanded_state() -> Result<(), String> {
    let mut b = Md3SplitButton::new("Save", "More options");
    b.set_expanded(true);
    let rect = std_layout(&mut b, 240.0)?;
    let q = A11yQuery::of_widget(&b, rect);
    let buttons = q.by_role(AccessibilityRole::Button);
    assert_eq!(
        buttons.len(),
        2,
        "one part for the action and one for the menu"
    );
    let menu = buttons
        .iter()
        .find(|n| n.label.as_deref() == Some("More options"))
        .ok_or("no menu button")?;
    assert_eq!(menu.expanded, Some(true));
    q.assert_tree_valid()
}

#[test]
fn split_button_is_idle_after_first_draw() -> Result<(), String> {
    let mut b = Md3SplitButton::new("Save", "More options");
    let rect = std_layout(&mut b, 240.0)?;
    assert_idle(&mut b, rect)
}
