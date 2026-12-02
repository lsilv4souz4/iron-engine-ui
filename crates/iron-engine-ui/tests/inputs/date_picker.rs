//! Dedicated tests: `Md3DatePicker`.
//! Arrows move the focused date, PageUp/PageDown change the month, Enter/Space
//! select; the grid publishes buttons with the selection state.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3DatePicker;
use md3_design::motion::CalendarDate;

fn picker() -> Md3DatePicker {
    Md3DatePicker::new(2024, 5)
}

#[test]
fn arrows_move_the_focused_date() -> Result<(), String> {
    let mut p = picker();
    let rect = std_layout(&mut p, 340.0)?;
    p.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let start = p.focused_date().day;
    p.handle_event(&key(RIGHT), rect);
    assert_eq!(p.focused_date().day, start + 1, "Right advances one day");
    p.handle_event(&key(DOWN), rect);
    assert_eq!(p.focused_date().day, start + 8, "Down advances one week");
    p.handle_event(&key(LEFT), rect);
    p.handle_event(&key(UP), rect);
    assert_eq!(
        p.focused_date().day,
        start,
        "Esquerda e Cima voltam ao dia inicial"
    );
    Ok(())
}

#[test]
fn page_down_moves_to_next_month() -> Result<(), String> {
    let mut p = picker();
    let rect = std_layout(&mut p, 340.0)?;
    p.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    p.handle_event(&key(PAGE_DOWN), rect);
    assert_eq!(p.focused_date().month, 6, "PageDown goes to the next month");
    p.handle_event(&key(PAGE_UP), rect);
    assert_eq!(
        p.focused_date().month,
        5,
        "PageUp goes back to the previous month"
    );
    Ok(())
}

#[test]
fn enter_selects_the_focused_date_and_fires_callback() -> Result<(), String> {
    let picked = Rc::new(Cell::new(0u8));
    let sink = picked.clone();
    let mut p = picker().with_on_date_selected(move |d| sink.set(d.day));
    let rect = std_layout(&mut p, 340.0)?;
    p.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    p.handle_event(&key(RIGHT), rect);
    let focused = p.focused_date().day;
    p.handle_event(&key(ENTER), rect);
    assert_eq!(picked.get(), focused, "Enter seleciona o dia em foco");
    Ok(())
}

#[test]
fn accessibility_marks_selected_day_button() -> Result<(), String> {
    let mut p = picker().with_selected_date(CalendarDate::new(2024, 5, 10));
    let rect = std_layout(&mut p, 340.0)?;
    let q = A11yQuery::of_widget(&p, rect);
    let buttons = q.by_role(AccessibilityRole::Button);
    assert!(buttons.len() >= 28, "one cell per day of the month");
    assert_eq!(
        buttons.iter().filter(|n| n.selected == Some(true)).count(),
        1,
        "exatamente um dia selecionado"
    );
    q.assert_tree_valid()
}

#[test]
fn date_picker_is_idle_after_first_draw() -> Result<(), String> {
    let mut p = picker();
    let rect = std_layout(&mut p, 340.0)?;
    assert_idle(&mut p, rect)
}

/// Each day sits on a 48 dp pitch, as the MD3 date picker asks, so a
/// finger gets a 48 dp target; the grid takes up to 360 dp wide. Before,
/// rows were 32 dp apart and the picker stopped at 320 dp.
#[test]
fn days_sit_on_a_48_dp_pitch() -> Result<(), String> {
    let mut p = picker();
    let rect = std_layout(&mut p, 600.0)?;
    assert_eq!(rect.width, 360.0, "the picker takes 360 dp");
    let first = p.day_bounds(rect, 0).ok_or("day 0")?;
    let right = p.day_bounds(rect, 1).ok_or("day 1")?;
    let below = p.day_bounds(rect, 7).ok_or("day 7")?;
    assert!(right.x - first.x >= 48.0, "columns {}", right.x - first.x);
    assert!(below.y - first.y >= 48.0, "rows {}", below.y - first.y);
    assert!(first.width >= 48.0 && first.height >= 48.0, "{first:?}");
    Ok(())
}
