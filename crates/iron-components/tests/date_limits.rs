//! Date limits, unavailable days, the typing mode and other calendar
//! systems in `Md3DatePicker` and `Md3DateRangePicker`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::cell::RefCell;
use std::rc::Rc;

use iron_components::widgets::pickers::{DatePickerMode, DatePickerView, TypedDateError};
use iron_components::widgets::{CalendarKind, DateLimitError, Md3DatePicker, Md3DateRangePicker};
use iron_engine_core::core::accessibility::AccessibleNode;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::CalendarLocale;
use md3_design::motion::CalendarDate;

const RECT: LayoutRect = LayoutRect {
    x: 0.0,
    y: 0.0,
    width: 320.0,
    height: 420.0,
};

fn d(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate::new(year, month, day)
}

fn key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        ctrl: false,
        alt: false,
        shift: false,
    })
}

const ENTER: u32 = 13;
const PAGE_DOWN: u32 = 34;
const RIGHT: u32 = 39;
const LEFT: u32 = 37;

/// The node labelled `label` among the virtual nodes of `w`.
fn node(w: &dyn Widget, label: &str) -> Option<AccessibleNode> {
    w.virtual_accessibility_nodes(RECT)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(label))
}

fn activate(w: &mut dyn Widget, label: &str) {
    let target = node(w, label).map(|n| n.id);
    assert!(target.is_some(), "no node {label}");
    if let Some(target) = target {
        w.handle_event(
            &DomEvent::new(DomEventKind::AccessibilityItem {
                target,
                activate: true,
            }),
            RECT,
        );
    }
}

fn selecting_picker() -> (Md3DatePicker, Rc<RefCell<Vec<CalendarDate>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let p = Md3DatePicker::new(2026, 1)
        .with_locale(CalendarLocale::en_us())
        .with_min_date(d(2026, 1, 10))
        .with_max_date(d(2026, 2, 20))
        .with_date_unavailable(|date| date.day == 15)
        .with_on_date_selected(move |date| log.borrow_mut().push(date));
    (p, seen)
}

/// An unavailable day and a day outside the limits are reported disabled,
/// are not focusable and cannot be selected, by pointer or by assistive
/// technology.
#[test]
fn unavailable_and_out_of_range_days_are_disabled() {
    let (mut p, seen) = selecting_picker();
    for label in ["January 15, 2026", "January 9, 2026"] {
        let n = node(&p, label);
        assert!(
            n.as_ref().is_some_and(|n| n.is_disabled && !n.is_focusable),
            "{label}"
        );
        activate(&mut p, label);
    }
    // Pointer on the 15th.
    let grid = p.get_month_grid();
    let index = grid
        .cells
        .iter()
        .position(|c| *c == d(2026, 1, 15))
        .unwrap_or(0);
    let cell = p.day_bounds(RECT, index).unwrap_or_default();
    p.handle_event(
        &DomEvent::click(cell.x + cell.width * 0.5, cell.y + cell.height * 0.5),
        RECT,
    );
    assert!(seen.borrow().is_empty(), "nothing was selected");
    assert!(!p.is_date_allowed(d(2026, 1, 15)));
    let ok = node(&p, "January 16, 2026");
    assert!(ok.is_some_and(|n| !n.is_disabled && n.is_focusable));
    activate(&mut p, "January 16, 2026");
    assert_eq!(seen.borrow().as_slice(), &[d(2026, 1, 16)]);
}

/// The keyboard skips an unavailable day: the next available one in the
/// direction of the move.
#[test]
fn keyboard_skips_unavailable_days() {
    let (mut p, _) = selecting_picker();
    p.set_focused_date(d(2026, 1, 14));
    p.handle_event(&key(RIGHT), RECT);
    assert_eq!(p.focused_date(), d(2026, 1, 16));
    p.handle_event(&key(LEFT), RECT);
    assert_eq!(p.focused_date(), d(2026, 1, 14));
    // Not before the earliest date.
    p.set_focused_date(d(2026, 1, 10));
    p.handle_event(&key(LEFT), RECT);
    assert_eq!(p.focused_date(), d(2026, 1, 10));
    // Page Down lands on February 15 (unavailable): the 16th.
    p.set_focused_date(d(2026, 1, 15 - 1));
    p.handle_event(&key(PAGE_DOWN), RECT);
    assert_eq!(p.focused_date(), d(2026, 2, 14));
    p.set_focused_date(d(2026, 1, 16));
    p.handle_event(&key(PAGE_DOWN), RECT);
    assert_eq!(p.focused_date(), d(2026, 2, 16));
    p.handle_event(&key(ENTER), RECT);
    assert_eq!(p.selected_date, Some(d(2026, 2, 16)));
}

/// The month arrows stop at the earliest and latest months, and are
/// reported disabled there; the year grid offers only the years inside.
#[test]
fn month_arrows_and_year_grid_stop_at_the_limits() {
    let (mut p, _) = selecting_picker();
    assert!(!p.can_step_month(false));
    p.prev_month();
    assert_eq!((p.year, p.month), (2026, 1));
    let previous = node(&p, &p.locale.previous_month_label.clone());
    assert!(previous.is_some_and(|n| n.is_disabled));
    p.next_month();
    assert_eq!((p.year, p.month), (2026, 2));
    p.next_month();
    assert_eq!(
        (p.year, p.month),
        (2026, 2),
        "March is after the latest date"
    );
    assert!(!p.can_step_month(true));

    let mut years = Md3DatePicker::new(2026, 1)
        .with_min_date(d(2024, 6, 1))
        .with_max_date(d(2027, 2, 1));
    years.set_view(DatePickerView::Years);
    assert!(years.year_bounds(RECT, 3).is_some(), "2024 to 2027");
    assert!(years.year_bounds(RECT, 4).is_none());
    // Choosing 2024 offers only June to December.
    activate(&mut years, "2024");
    assert_eq!(years.view(), DatePickerView::Months);
    let may = node(&years, "May");
    assert!(may.is_some_and(|n| n.is_disabled));
    activate(&mut years, "May");
    assert_eq!(years.view(), DatePickerView::Months, "May is not chosen");
    activate(&mut years, "June");
    assert_eq!((years.year, years.month), (2024, 6));
}

/// The days of the neighbouring months can be chosen in both pickers, and
/// both read the days with the long date.
#[test]
fn out_of_month_days_are_selectable_in_both_pickers() {
    // October 2026 starts on a Thursday: September 27 to 30 come first.
    let mut single = Md3DatePicker::new(2026, 10).with_locale(CalendarLocale::en_us());
    activate(&mut single, "September 30, 2026");
    assert_eq!(single.selected_date, Some(d(2026, 9, 30)));

    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let mut range = Md3DateRangePicker::new(2026, 10)
        .with_locale(CalendarLocale::en_us())
        .with_on_range_change(move |start, end| log.borrow_mut().push((start, end)));
    assert!(node(&range, "September 30, 2026").is_some(), "long label");
    activate(&mut range, "September 30, 2026");
    assert_eq!(range.start(), Some(d(2026, 9, 30)));
    assert_eq!(range.displayed_month(), (2026, 9), "its month is shown");
}

/// A range across an unavailable day is not taken unless the picker
/// allows it; unavailable ends are never taken.
#[test]
fn range_cannot_cross_an_unavailable_day_by_default() {
    let make = |allow: bool| {
        Md3DateRangePicker::new(2026, 1)
            .with_locale(CalendarLocale::en_us())
            .with_date_unavailable(|date| date.day == 15)
            .with_allow_unavailable_in_range(allow)
    };
    let mut strict = make(false);
    activate(&mut strict, "January 10, 2026");
    activate(&mut strict, "January 20, 2026");
    assert_eq!(strict.end(), None, "the range would cross the 15th");
    assert_eq!(strict.start(), Some(d(2026, 1, 20)), "a new range starts");
    activate(&mut strict, "January 15, 2026");
    assert_eq!(
        strict.start(),
        Some(d(2026, 1, 20)),
        "the 15th is not taken"
    );
    assert!(node(&strict, "January 15, 2026").is_some_and(|n| n.is_disabled));

    let mut loose = make(true);
    activate(&mut loose, "January 10, 2026");
    activate(&mut loose, "January 20, 2026");
    assert_eq!(loose.end(), Some(d(2026, 1, 20)));
}

/// The pencil switches to typing: a typed date is selected, a date outside
/// the limits is kept with its reason, and the button reads its action.
#[test]
fn mode_toggle_types_the_date() {
    let (picker, seen) = selecting_picker();
    let mut p = picker.with_mode_toggle(true);
    assert_eq!(p.mode(), DatePickerMode::Calendar);
    activate(&mut p, "Switch to text input");
    assert_eq!(p.mode(), DatePickerMode::Input);
    assert!(node(&p, "Switch to calendar").is_some());
    let type_text = |p: &mut Md3DatePicker, text: &str| {
        for c in text.chars() {
            p.handle_event(&DomEvent::new(DomEventKind::TextInput(c.to_string())), RECT);
        }
        p.handle_event(&key(ENTER), RECT);
    };
    type_text(&mut p, "03/01/2026");
    assert_eq!(
        p.typed_error(),
        Some(TypedDateError::Limits(DateLimitError::AfterMax))
    );
    assert!(seen.borrow().is_empty());
    for _ in 0..10 {
        p.handle_event(&key(8), RECT);
    }
    type_text(&mut p, "1/2026");
    assert_eq!(p.typed_error(), Some(TypedDateError::Format));
    for _ in 0..6 {
        p.handle_event(&key(8), RECT);
    }
    type_text(&mut p, "01/20/2026");
    assert_eq!(p.typed_error(), None);
    assert_eq!(seen.borrow().as_slice(), &[d(2026, 1, 20)]);
    assert_eq!(p.typed_text(), "01/20/2026");
    activate(&mut p, "Switch to calendar");
    assert_eq!(p.mode(), DatePickerMode::Calendar);
    assert_eq!((p.year, p.month), (2026, 1));
}

/// In the Hebrew calendar the grid shows the Hebrew month (a leap year has
/// 13 months on the month grid) and the month arrows follow its months.
#[test]
fn hebrew_calendar_months() {
    let mut p = Md3DatePicker::new(2024, 3)
        .with_locale(CalendarLocale::en_us())
        .with_calendar(CalendarKind::Hebrew);
    // March 1, 2024 is in Adar I 5784.
    assert_eq!((p.year, p.month), (5784, 6));
    assert_eq!(p.title(false), "Adar I 5784 AM");
    p.next_month();
    assert_eq!(p.title(false), "Adar II 5784 AM");
    // The first cell of the month is its 1st day.
    let grid = p.get_month_grid();
    let first = grid
        .cells
        .iter()
        .zip(&grid.is_current_month)
        .find(|(_, current)| **current)
        .map(|(c, _)| *c);
    assert_eq!(first, Some(d(2024, 3, 11)), "1 Adar II 5784");
    p.set_view(DatePickerView::Months);
    assert!(p.month_bounds(RECT, 12).is_some(), "13 months");
    assert!(p.month_bounds(RECT, 13).is_none());
    // The value stays Gregorian.
    activate(&mut p, "Elul");
    let elul = p.get_month_grid();
    assert!(elul.cells.contains(&d(2024, 9, 4)));
}

/// Types `text` into a picker in the input mode, one key at a time.
fn type_into(p: &mut Md3DatePicker, text: &str) {
    for c in text.chars() {
        p.handle_event(&DomEvent::new(DomEventKind::TextInput(c.to_string())), RECT);
    }
}

/// Leaving the input mode with the button takes a valid typed date as
/// Enter does (with the callback); an invalid text is dropped and the
/// selected date stays, with no error.
#[test]
fn leaving_the_input_mode_takes_the_typed_date() {
    let (picker, seen) = selecting_picker();
    let mut p = picker.with_mode_toggle(true);
    activate(&mut p, "Switch to text input");
    type_into(&mut p, "01/20/2026");
    activate(&mut p, "Switch to calendar");
    assert_eq!(p.mode(), DatePickerMode::Calendar);
    assert_eq!(seen.borrow().as_slice(), &[d(2026, 1, 20)]);
    assert_eq!(p.selected_date, Some(d(2026, 1, 20)));

    activate(&mut p, "Switch to text input");
    assert_eq!(p.typed_text(), "01/20/2026");
    for _ in 0..10 {
        p.handle_event(&key(8), RECT);
    }
    type_into(&mut p, "13/45/2026");
    activate(&mut p, "Switch to calendar");
    assert_eq!(seen.borrow().len(), 1, "an invalid text reports nothing");
    assert_eq!(p.selected_date, Some(d(2026, 1, 20)), "the old date stays");
    assert_eq!(p.typed_error(), None, "and no error is shown");
}

/// In the input mode the callback fires only when the committed date
/// changes: focus then blur, and Enter then blur, report it at most once.
#[test]
fn input_mode_reports_only_a_new_date() {
    let (picker, seen) = selecting_picker();
    let mut p = picker
        .with_selected_date(d(2026, 1, 12))
        .with_mode(DatePickerMode::Input);
    assert_eq!(p.mode(), DatePickerMode::Input);
    assert_eq!(p.typed_text(), "01/12/2026", "typing starts from the date");
    p.handle_event(&DomEvent::new(DomEventKind::Focus), RECT);
    p.handle_event(&DomEvent::new(DomEventKind::Blur), RECT);
    assert!(seen.borrow().is_empty(), "focus then blur changes nothing");
    for _ in 0..10 {
        p.handle_event(&key(8), RECT);
    }
    type_into(&mut p, "01/20/2026");
    p.handle_event(&key(ENTER), RECT);
    p.handle_event(&DomEvent::new(DomEventKind::Blur), RECT);
    assert_eq!(seen.borrow().as_slice(), &[d(2026, 1, 20)], "once");
}

/// Choosing another year on the year grid keeps the month by its name:
/// from Nisan 5784 (month 8 of a leap year) to Nisan 5785 (month 7).
#[test]
fn choosing_a_year_keeps_the_hebrew_month() {
    let mut p = Md3DatePicker::new(2024, 4)
        .with_locale(CalendarLocale::en_us())
        .with_calendar(CalendarKind::Hebrew);
    // 15 Nisan 5784.
    p.set_focused_date(d(2024, 4, 23));
    assert_eq!((p.year, p.month), (5784, 8));
    p.set_view(DatePickerView::Years);
    p.handle_event(&key(RIGHT), RECT);
    p.handle_event(&key(ENTER), RECT);
    assert_eq!(p.view(), DatePickerView::Months);
    p.handle_event(&key(ENTER), RECT);
    assert_eq!((p.year, p.month), (5785, 7));
    assert_eq!(p.title(false), "Nisan 5785 AM");
}

/// The calendar settings are one set on every date picker: builder, setter
/// and getter, the first day of the week included.
#[test]
fn pickers_share_the_calendar_settings() {
    let mut p = Md3DatePicker::new(2026, 1).with_locale(CalendarLocale::en_us());
    assert_eq!(p.first_weekday(), 0, "the locale's");
    p.set_first_weekday(8);
    p.set_year_range(2030, 2020);
    p.set_calendar(CalendarKind::Persian);
    assert_eq!(
        (p.first_weekday(), p.year_range(), p.calendar()),
        (1, (2020, 2030), CalendarKind::Persian)
    );
    let mut r = Md3DateRangePicker::new(2026, 1).with_locale(CalendarLocale::en_us());
    r.set_first_weekday(6);
    r.set_year_range(2000, 2010);
    r.set_calendar(CalendarKind::Hebrew);
    r.set_allow_unavailable_in_range(true);
    assert_eq!(
        (r.first_weekday(), r.year_range(), r.calendar()),
        (6, (2000, 2010), CalendarKind::Hebrew)
    );
    assert!(r.allows_unavailable_in_range());
}

/// The virtual nodes follow the reading order: the header, the weekdays and
/// the days, so a reader hears the month before its days.
#[test]
fn the_calendar_header_is_read_before_the_days() {
    let position = |w: &dyn Widget, label: &str| {
        w.virtual_accessibility_nodes(RECT)
            .iter()
            .position(|n| n.label.as_deref() == Some(label))
    };
    let mut picker = Md3DatePicker::new(2026, 1)
        .with_locale(CalendarLocale::en_us())
        .with_mode_toggle(true);
    let range = Md3DateRangePicker::new(2026, 1).with_locale(CalendarLocale::en_us());
    for w in [&picker as &dyn Widget, &range] {
        let day = position(w, "January 1, 2026");
        assert!(day.is_some());
        for arrow in ["Previous month", "Next month"] {
            let arrow = position(w, arrow);
            assert!(arrow.is_some() && arrow < day, "{arrow:?} {day:?}");
        }
    }
    let title = picker
        .virtual_accessibility_nodes(RECT)
        .first()
        .map(|n| n.expanded.is_some());
    assert_eq!(title, Some(true), "the title comes first");
    let mode = position(&picker, "Switch to text input");
    assert!(mode.is_some() && mode < position(&picker, "January 1, 2026"));
    for view in [DatePickerView::Years, DatePickerView::Months] {
        picker.set_view(view);
        assert_eq!(position(&picker, "Switch to text input"), Some(1));
    }
}
