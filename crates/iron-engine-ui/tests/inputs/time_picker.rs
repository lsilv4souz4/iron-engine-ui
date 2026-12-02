//! Dedicated tests: `Md3TimePicker`.
//! Side arrows switch between hours and minutes, vertical arrows change the
//! value with wrap-around, Space toggles AM/PM and the group publishes the time as its value.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3TimePicker;

/// Value published by the picker's group (hour, minute and AM/PM).
fn group_value(t: &Md3TimePicker, rect: LayoutRect) -> Result<String, String> {
    let q = A11yQuery::of_widget(t, rect);
    let node = q
        .by_role(AccessibilityRole::Group)
        .first()
        .copied()
        .ok_or("no group node")?;
    node.value.clone().ok_or_else(|| "no value".to_string())
}

#[test]
fn up_and_down_change_hours_and_wrap_at_twelve() -> Result<(), String> {
    let seen = Rc::new(RefCell::new((0u32, 0u32, false)));
    let sink = seen.clone();
    let mut t = Md3TimePicker::new(11, 30, false)
        .with_on_change(move |h, m, pm| *sink.borrow_mut() = (h, m, pm));
    let rect = std_layout(&mut t, 320.0)?;
    t.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    t.handle_event(&key(UP), rect);
    assert_eq!(seen.borrow().0, 12, "subir a hora 11 chega a 12");
    t.handle_event(&key(UP), rect);
    assert_eq!(seen.borrow().0, 1, "the hour wraps from 12 to 1");
    t.handle_event(&key(DOWN), rect);
    assert_eq!(seen.borrow().0, 12, "descer volta a 12");
    Ok(())
}

#[test]
fn left_right_switch_between_hours_and_minutes() -> Result<(), String> {
    let mut t = Md3TimePicker::new(9, 30, false);
    let rect = std_layout(&mut t, 320.0)?;
    t.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    t.handle_event(&key(RIGHT), rect);
    t.handle_event(&key(UP), rect);
    assert_eq!(
        group_value(&t, rect)?,
        "09:31 AM",
        "the arrow changes the minutes"
    );
    t.handle_event(&key(LEFT), rect);
    t.handle_event(&key(UP), rect);
    assert_eq!(group_value(&t, rect)?, "10:31 AM", "volta às horas");
    Ok(())
}

#[test]
fn space_toggles_am_pm() -> Result<(), String> {
    let mut t = Md3TimePicker::new(9, 30, false);
    let rect = std_layout(&mut t, 320.0)?;
    t.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    t.handle_event(&key(SPACE), rect);
    assert_eq!(group_value(&t, rect)?, "09:30 PM");
    Ok(())
}

#[test]
fn time_picker_is_idle_after_first_draw() -> Result<(), String> {
    let mut t = Md3TimePicker::new(9, 30, false);
    let rect = std_layout(&mut t, 320.0)?;
    assert_idle(&mut t, rect)
}
