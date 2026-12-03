//! Month/year shortcuts of the `Md3DatePicker`: title → years → months → days.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::cell::Cell;
use std::rc::Rc;

use iron_components::widgets::pickers::DatePickerView;
use iron_components::widgets::Md3DatePicker;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use md3_design::motion::CalendarDate;

const RECT: LayoutRect = LayoutRect {
    x: 0.0,
    y: 0.0,
    width: 320.0,
    height: 400.0,
};

fn key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        ctrl: false,
        alt: false,
        shift: false,
    })
}

fn center(b: LayoutRect) -> DomEvent {
    DomEvent::click(b.x + b.width * 0.5, b.y + b.height * 0.5)
}

fn picker() -> (Md3DatePicker, Rc<Cell<u32>>) {
    let fired = Rc::new(Cell::new(0));
    let f = fired.clone();
    let p = Md3DatePicker::new(2026, 10)
        .with_today(CalendarDate::new(2026, 10, 31))
        .with_on_date_selected(move |_| f.set(f.get() + 1));
    (p, fired)
}

fn click_title(p: &mut Md3DatePicker) {
    p.handle_event(&DomEvent::click(40.0, 20.0), RECT);
}

#[test]
fn title_opens_years_then_month_then_days() {
    let (mut p, fired) = picker();
    assert_eq!(p.view(), DatePickerView::Days);
    click_title(&mut p);
    assert_eq!(p.view(), DatePickerView::Years);
    // The current year is scrolled into view.
    let idx = (2026 - 1900) as usize;
    let b = p.year_bounds(RECT, idx).unwrap_or_default();
    assert!(b.y >= 40.0 && b.y + b.height <= RECT.height, "{b:?}");
    // Pick 2030 (four cells later, same scroll).
    p.handle_event(
        &center(p.year_bounds(RECT, idx + 4).unwrap_or_default()),
        RECT,
    );
    assert_eq!(p.view(), DatePickerView::Months);
    assert_eq!(p.year, 2026, "year applies only after a month");
    assert!(
        p.title(false).contains("2030"),
        "o título já mostra o ano escolhido"
    );
    p.handle_event(&center(p.month_bounds(RECT, 2).unwrap_or_default()), RECT);
    assert_eq!(p.view(), DatePickerView::Days);
    assert_eq!((p.year, p.month), (2030, 3));
    assert_eq!(fired.get(), 0);
    assert_eq!(p.selected_date, None);
    // Days still selectable afterwards.
    p.handle_event(&key(13), RECT);
    assert_eq!(fired.get(), 1);
    assert_eq!(p.selected_date.map(|d| (d.year, d.month)), Some((2030, 3)));
}

#[test]
fn escape_and_title_return_to_days_unchanged() {
    let (mut p, _) = picker();
    click_title(&mut p);
    p.handle_event(&key(39), RECT);
    p.handle_event(&key(13), RECT);
    assert_eq!(p.view(), DatePickerView::Months);
    assert_eq!(
        p.handle_event(&key(27), RECT),
        iron_engine_core::core::widget::EventResponse::Consumed
    );
    assert_eq!(p.view(), DatePickerView::Days);
    assert_eq!((p.year, p.month), (2026, 10));
    click_title(&mut p);
    click_title(&mut p);
    assert_eq!(p.view(), DatePickerView::Days);
    // Prev/next still work in the day view.
    p.next_month();
    assert_eq!(p.month, 11);
}

#[test]
fn keyboard_navigation_in_year_grid() {
    let (mut p, _) = picker();
    p.set_view(DatePickerView::Years);
    p.handle_event(&key(39), RECT); // 2027
    p.handle_event(&key(40), RECT); // 2030
    p.handle_event(&key(37), RECT); // 2029
    p.handle_event(&key(38), RECT); // 2026
    p.handle_event(&key(38), RECT); // 2023
    p.handle_event(&key(13), RECT);
    assert_eq!(p.view(), DatePickerView::Months);
    p.handle_event(&key(36), RECT); // January
    p.handle_event(&key(40), RECT); // April
    p.handle_event(&key(32), RECT);
    assert_eq!((p.year, p.month), (2023, 4));

    p.set_view(DatePickerView::Years);
    p.handle_event(&key(36), RECT);
    p.handle_event(&key(13), RECT);
    p.handle_event(&key(13), RECT);
    assert_eq!(p.year, 1900);
    p.set_view(DatePickerView::Years);
    p.handle_event(&key(35), RECT);
    p.handle_event(&key(13), RECT);
    p.handle_event(&key(13), RECT);
    assert_eq!(p.year, 2100);
    // PageDown jumps a page of years and the grid follows.
    p.set_view(DatePickerView::Years);
    p.handle_event(&key(36), RECT);
    p.handle_event(&key(34), RECT);
    p.handle_event(&key(13), RECT);
    p.handle_event(&key(13), RECT);
    assert!(p.year > 1903, "{}", p.year);
}

#[test]
fn year_range_is_respected() {
    let mut p = Md3DatePicker::new(2026, 10).with_year_range(2030, 2020);
    assert_eq!(p.year_range(), (2020, 2030));
    p.set_view(DatePickerView::Years);
    assert!(p.year_bounds(RECT, 11).is_none());
    for _ in 0..10 {
        p.handle_event(&key(40), RECT);
    }
    p.handle_event(&key(13), RECT);
    p.handle_event(&key(13), RECT);
    assert_eq!(p.year, 2030);
    p.set_view(DatePickerView::Years);
    for _ in 0..10 {
        p.handle_event(&key(33), RECT);
    }
    p.handle_event(&key(13), RECT);
    p.handle_event(&key(13), RECT);
    assert_eq!(p.year, 2020);
}

#[test]
fn accessibility_exposes_title_and_cells() {
    let (mut p, _) = picker();
    let nodes = p.virtual_accessibility_nodes(RECT);
    assert!(nodes
        .iter()
        .any(|n| n.label.as_deref() == Some("Choose year")));
    p.set_view(DatePickerView::Years);
    let nodes = p.virtual_accessibility_nodes(RECT);
    assert!(nodes
        .iter()
        .any(|n| n.label.as_deref() == Some("2026") && n.selected == Some(true) && !n.is_disabled));
    p.handle_event(&key(13), RECT);
    let nodes = p.virtual_accessibility_nodes(RECT);
    assert!(nodes
        .iter()
        .any(|n| n.label.as_deref() == Some("October") && n.selected == Some(true)));
}
