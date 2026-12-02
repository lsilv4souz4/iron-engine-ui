//! `Md3DatePicker` keyboard according to the APG (date
//! picker dialog): arrows, Home/End and PageUp/PageDown move only the focused date;
//! Enter/Space select and fire `on_date_selected` once.

use crate::support;
use crate::support::widgets::shift_key;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::DateFormat;
use md3_design::motion::CalendarDate;

fn picker(log: Rc<RefCell<Vec<CalendarDate>>>) -> (Md3DatePicker, LayoutRect) {
    // 15 May 2024 is a Wednesday; the default grid starts on Sunday.
    let mut p = Md3DatePicker::new(2024, 5)
        .with_selected_date(CalendarDate::new(2024, 5, 15))
        .with_on_date_selected(move |d| log.borrow_mut().push(d));
    let r = LayoutRect::new(0.0, 0.0, 320.0, 400.0);
    p.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    (p, r)
}

#[test]
fn arrows_move_focus_without_selecting() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (mut p, r) = picker(log.clone());
    p.handle_event(&key(RIGHT), r);
    p.handle_event(&key(DOWN), r);
    assert_eq!(p.focused_date(), CalendarDate::new(2024, 5, 23));
    assert_eq!(p.selected_date, Some(CalendarDate::new(2024, 5, 15)));
    assert!(
        log.borrow().is_empty(),
        "arrows do not fire on_date_selected"
    );
    p.handle_event(&key(ENTER), r);
    assert_eq!(p.selected_date, Some(CalendarDate::new(2024, 5, 23)));
    assert_eq!(*log.borrow(), vec![CalendarDate::new(2024, 5, 23)]);
}

#[test]
fn home_and_end_go_to_the_start_and_end_of_the_week() {
    let (mut p, r) = picker(Rc::new(RefCell::new(Vec::new())));
    let first = p.locale.first_weekday;
    p.handle_event(&key(HOME), r);
    let start = p.focused_date();
    p.handle_event(&key(END), r);
    let end = p.focused_date();
    assert_eq!(end.day - start.day, 6, "{start:?}..{end:?}");
    assert!(start.day <= 15 && end.day >= 15, "the week contains day 15");
    assert_ne!(
        start.day, 1,
        "Home does not go to the start of the month (week {first})"
    );
}

#[test]
fn page_keys_move_by_month_and_shift_by_year() {
    let (mut p, r) = picker(Rc::new(RefCell::new(Vec::new())));
    p.handle_event(&key(PAGE_DOWN), r);
    assert_eq!(p.focused_date(), CalendarDate::new(2024, 6, 15));
    assert_eq!((p.year, p.month), (2024, 6));
    p.handle_event(&shift_key(PAGE_UP), r);
    assert_eq!(p.focused_date(), CalendarDate::new(2023, 6, 15));
    assert_eq!(p.selected_date, Some(CalendarDate::new(2024, 5, 15)));
}

#[test]
fn the_focused_date_is_the_active_descendant() {
    let (mut p, r) = picker(Rc::new(RefCell::new(Vec::new())));
    p.handle_event(&key(LEFT), r);
    let tree = A11yQuery::of_widget(&p, r);
    let active = tree
        .active_descendant_of(p.id)
        .and_then(|n| n.label.clone());
    let label = DateFormat::long(&p.locale).format(CalendarDate::new(2024, 5, 14));
    assert_eq!(active, Some(label));
}
