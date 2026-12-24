//! "Date limits and calendars" page: earliest and latest dates, unavailable
//! days, time limits with a minute step, and the calendar systems.

use crate::catalog::GallerySection;
use crate::demos::common::{page_to_the_sides, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::design::motion::CalendarDate;
use iron_engine_ui::locale::Locale;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    CalendarKind, CalendarLocale, Md3DateField, Md3DatePicker, Md3DateRangePicker, Md3TimeField,
};

pub const PAGE: Page = Page::new(
    "date_limits",
    build_date_limits_demo,
    GallerySection::Components,
    "Selection and values",
    "Date limits and calendars",
    "Earliest and latest dates, unavailable days, time limits and twelve calendar systems.",
    "let date = Md3DatePicker::new(2026, 10)\n    .with_min_date(CalendarDate::new(2026, 10, 5))\n    .with_max_date(CalendarDate::new(2026, 11, 20))\n    .with_date_unavailable(|d| matches!(d.day_of_week(), 0 | 6))\n    .with_calendar(CalendarKind::Hebrew);",
)
.with_playground(build_calendars_playground);

/// The day the demos treat as today.
const TODAY: CalendarDate = CalendarDate {
    year: 2026,
    month: 10,
    day: 21,
};
const MIN: CalendarDate = CalendarDate {
    year: 2026,
    month: 10,
    day: 5,
};
const MAX: CalendarDate = CalendarDate {
    year: 2026,
    month: 11,
    day: 20,
};

/// Weekends cannot be booked (0 = Sunday, 6 = Saturday).
fn weekend(date: CalendarDate) -> bool {
    matches!(date.day_of_week(), 0 | 6)
}

/// Calendar conventions for the language that is on.
fn calendar_locale() -> CalendarLocale {
    CalendarLocale::for_locale(if is_pt() { Locale::PtBr } else { Locale::EnUs })
}

/// A date in the order the fields use: day first in Portuguese, month
/// first in English.
fn show(date: CalendarDate) -> String {
    if is_pt() {
        format!("{:02}/{:02}/{}", date.day, date.month, date.year)
    } else {
        format!("{:02}/{:02}/{}", date.month, date.day, date.year)
    }
}

pub fn build_date_limits_demo() -> Box<dyn Widget> {
    let mut col = page_to_the_sides();
    let status = Label::new(tr(
        "Weekends and days outside October 5 to November 20 cannot be chosen.",
    ));

    let text = status.signal();
    col.add_child(section(
        tr("Earliest, latest and unavailable days"),
        tr("Days outside the limits and weekends show disabled; the arrows stop at the limits and the keyboard skips blocked days."),
        Md3DatePicker::new(2026, 10)
            .with_locale(calendar_locale())
            .with_today(TODAY)
            .with_min_date(MIN)
            .with_max_date(MAX)
            .with_date_unavailable(weekend)
            .with_on_date_selected(move |d| text.set(format!("{}: {}", tr("Date"), show(d)))),
    ));

    let mut fields = wrap_row(16.0);
    let text = status.signal();
    fields.add_child(
        Md3DateField::new(tr("Appointment"))
            .with_today(TODAY)
            .with_min_date(MIN)
            .with_max_date(MAX)
            .with_date_unavailable(weekend)
            .with_on_change(move |d| text.set(format!("{}: {}", tr("Appointment"), show(d)))),
    );
    let text = status.signal();
    fields.add_child(
        Md3TimeField::new(tr("Opening hours"))
            .with_time(9, 0)
            .with_min_time((8, 0))
            .with_max_time((18, 0))
            .with_minute_step(15)
            .with_on_change(move |h, m| {
                text.set(format!("{}: {h:02}:{m:02}", tr("Opening hours")))
            }),
    );
    col.add_child(section(
        tr("Typed fields"),
        tr("A typed date before the first day, after the last or on a weekend is rejected with the reason. The time goes from 08:00 to 18:00 in steps of 15 minutes."),
        fields,
    ));

    let text = status.signal();
    col.add_child(section(
        tr("Range across blocked days"),
        tr("A range cannot span a weekend: the second click on the other side starts a new range."),
        Md3DateRangePicker::new(2026, 10)
            .with_locale(calendar_locale())
            .with_today(TODAY)
            .with_min_date(MIN)
            .with_max_date(MAX)
            .with_date_unavailable(weekend)
            .with_on_change(move |start, end| {
                let end = end.map(show).unwrap_or_else(|| "…".into());
                text.set(format!("{}: {} – {end}", tr("Range"), show(start)));
            }),
    ));
    col.add_child(status);
    Box::new(col)
}

/// The names shown in the playground, in the order of `CalendarKind::ALL`.
const CALENDARS: [&str; 12] = [
    "Gregorian",
    "Japanese",
    "Buddhist",
    "Republic of China",
    "Islamic (civil)",
    "Islamic (tabular)",
    "Umm al-Qura",
    "Persian",
    "Hebrew",
    "Indian (Saka)",
    "Coptic",
    "Ethiopian",
];

/// The date picker in the calendar system `index` of `CalendarKind::ALL`.
fn calendar_stage(index: usize) -> Box<dyn Widget> {
    let kind = CalendarKind::ALL
        .get(index)
        .copied()
        .unwrap_or(CalendarKind::Gregorian);
    Box::new(
        Md3DatePicker::new(2026, 10)
            .with_locale(calendar_locale())
            .with_today(TODAY)
            .with_selected_date(TODAY)
            .with_calendar(kind),
    )
}

/// Playground: the same date (October 21, 2026) in each calendar system.
pub fn build_calendars_playground() -> Box<dyn Widget> {
    let calendar = Signal::new(0usize);
    let key = move || calendar.try_get().unwrap_or(0);
    Playground::new(key, |&index| calendar_stage(index))
        .select(tr("Calendar"), &CALENDARS.map(tr), calendar)
        .code(move || {
            let kind = CalendarKind::ALL
                .get(key())
                .copied()
                .unwrap_or(CalendarKind::Gregorian);
            format!(
                "let date = Md3DatePicker::new(2026, 10)\n    .with_selected_date(CalendarDate::new(2026, 10, 21))\n    .with_calendar(CalendarKind::{kind:?});"
            )
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn page_draws_the_month_and_the_limits_hint() {
        let mut demo = build_date_limits_demo();
        let mut f = Frame::default();
        f.draw(&mut demo);
        assert!(f.text.iter().any(|t| t.text.contains("October")));
        assert!(f.text.iter().any(|t| t.text.contains("Weekends")));
    }

    #[test]
    fn every_calendar_stage_draws_text() {
        for index in 0..CALENDARS.len() {
            let mut stage = calendar_stage(index);
            let mut f = Frame::default();
            f.draw(&mut stage);
            assert!(!f.text.is_empty(), "calendar {index} drew no text");
        }
    }

    #[test]
    fn the_names_follow_the_kinds() {
        assert_eq!(CALENDARS.len(), CalendarKind::ALL.len());
        assert_eq!(CalendarKind::ALL[8], CalendarKind::Hebrew);
    }
}
