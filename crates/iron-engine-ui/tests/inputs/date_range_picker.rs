//! Dedicated tests: `Md3DateRangePicker`.
//! Arrows move the focused day, Enter/Space choose start and end, and the group
//! publishes the range as its value.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3DateRangePicker;
use md3_design::motion::CalendarDate;

#[test]
fn first_pick_sets_start_and_second_pick_sets_end() -> Result<(), String> {
    let log = Rc::new(RefCell::new(Vec::<(u8, Option<u8>)>::new()));
    let sink = log.clone();
    let mut p = Md3DateRangePicker::new(2024, 5).with_on_range_change(move |s, e| {
        sink.borrow_mut().push((s.day, e.map(|d| d.day)));
    });
    let rect = std_layout(&mut p, 360.0)?;
    p.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    p.handle_event(&key(ENTER), rect);
    assert_eq!(p.start().map(|d| d.day), Some(p.focused_date().day));
    for _ in 0..3 {
        p.handle_event(&key(RIGHT), rect);
    }
    let end = p.focused_date().day;
    p.handle_event(&key(SPACE), rect);
    assert_eq!(p.end().map(|d| d.day), Some(end), "segundo dia vira o fim");
    let calls = log.borrow();
    let last = calls.last().ok_or("no call")?;
    assert_eq!(last.1, Some(end), "on_range_change recebe o intervalo");
    Ok(())
}

#[test]
fn arrows_move_focus_by_one_day_and_week() -> Result<(), String> {
    let mut p = Md3DateRangePicker::new(2024, 5);
    let rect = std_layout(&mut p, 360.0)?;
    p.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let start = p.focused_date().day;
    p.handle_event(&key(RIGHT), rect);
    assert_eq!(p.focused_date().day, start + 1);
    p.handle_event(&key(DOWN), rect);
    assert_eq!(p.focused_date().day, start + 8);
    Ok(())
}

#[test]
fn accessibility_publishes_group_with_range_value() -> Result<(), String> {
    let mut p = Md3DateRangePicker::new(2024, 5).with_range(
        CalendarDate::new(2024, 5, 3),
        Some(CalendarDate::new(2024, 5, 9)),
    );
    let rect = std_layout(&mut p, 360.0)?;
    let q = A11yQuery::of_widget(&p, rect);
    let node = q
        .by_role(AccessibilityRole::Group)
        .first()
        .copied()
        .ok_or("no group node")?;
    assert!(node.value.is_some(), "the range is published as the value");
    assert!(
        q.by_role(AccessibilityRole::GridCell).len() >= 28,
        "one cell per day"
    );
    q.assert_tree_valid()
}

#[test]
fn date_range_picker_is_idle_after_first_draw() -> Result<(), String> {
    let mut p = Md3DateRangePicker::new(2024, 5);
    let rect = std_layout(&mut p, 360.0)?;
    assert_idle(&mut p, rect)
}
