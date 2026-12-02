//! Dedicated tests: `Md3RadioGroup`.
//! Arrows move and select (LTR), Space and Enter confirm, the group publishes
//! RadioGroup with checked buttons and settles with no work at rest.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3RadioGroup;

fn group() -> Md3RadioGroup {
    Md3RadioGroup::new(
        "Escolha",
        ["A", "B", "C"],
        RadioGroupController::new(Some(0)),
    )
}

#[test]
fn arrows_move_focus_and_select_in_ltr() -> Result<(), String> {
    let mut g = group();
    let rect = std_layout(&mut g, 320.0)?;
    g.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    g.handle_event(&key(DOWN), rect);
    assert_eq!(g.selected(), Some(1), "Down arrow selects the next one");
    g.handle_event(&key(RIGHT), rect);
    assert_eq!(g.selected(), Some(2), "Right advances in LTR");
    g.handle_event(&key(RIGHT), rect);
    assert_eq!(g.focus_index(), 0, "Right on the last option wraps around");
    Ok(())
}

#[test]
fn space_and_enter_select_the_focused_option() -> Result<(), String> {
    let calls = Rc::new(Cell::new(usize::MAX));
    let sink = calls.clone();
    let mut g = group().with_on_change(move |i| sink.set(i));
    let rect = std_layout(&mut g, 320.0)?;
    g.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    g.handle_event(&key(RIGHT), rect);
    g.handle_event(&key(SPACE), rect);
    assert_eq!(g.selected(), Some(1));
    assert_eq!(calls.get(), 1, "on_change receives the index");
    g.handle_event(&key(RIGHT), rect);
    g.handle_event(&key(ENTER), rect);
    assert_eq!(g.selected(), Some(2));
    assert_eq!(calls.get(), 2);
    Ok(())
}

#[test]
fn accessibility_publishes_radio_group_with_checked_buttons() -> Result<(), String> {
    let mut g = group();
    let rect = std_layout(&mut g, 320.0)?;
    let q = A11yQuery::of_widget(&g, rect);
    assert_eq!(q.by_role(AccessibilityRole::RadioGroup).len(), 1);
    let buttons = q.by_role(AccessibilityRole::RadioButton);
    assert_eq!(buttons.len(), 3, "one option per item");
    let checked: Vec<_> = buttons
        .iter()
        .filter(|n| n.toggled == Some(iron_engine_ui::core::accessibility::AccessibleToggled::True))
        .collect();
    // No English state text in the value.
    assert!(buttons.iter().all(|n| n.value.is_none()));
    assert_eq!(checked.len(), 1, "exactly one option checked");
    assert_eq!(
        checked.first().and_then(|n| n.label.clone()).as_deref(),
        Some("A")
    );
    q.assert_tree_valid()
}

#[test]
fn disabled_group_ignores_keys() -> Result<(), String> {
    let mut g = group().with_disabled(true);
    let rect = std_layout(&mut g, 320.0)?;
    g.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    g.handle_event(&key(DOWN), rect);
    assert_eq!(
        g.selected(),
        Some(0),
        "disabled does not change the selection"
    );
    Ok(())
}

#[test]
fn radio_group_is_idle_after_first_draw() -> Result<(), String> {
    let mut g = group();
    let rect = std_layout(&mut g, 320.0)?;
    assert_idle(&mut g, rect)
}
