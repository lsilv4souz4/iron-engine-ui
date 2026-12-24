//! "Date range picker" page: a period picker with a start and an end.

use crate::catalog::GallerySection;
use crate::demos::common::page_to_the_sides;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::design::motion::CalendarDate;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{Md3DateRangeField, Md3DateRangePicker};

pub const PAGE: Page = Page::new("date_range",build_date_range_demo,GallerySection::Components,"Selection and values","Date range picker","Date range picker: start and end as circles, a band between them, month navigation and keyboard.","let range = Md3DateRangePicker::new(2026, 10)\n    .with_today(CalendarDate::new(2026, 10, 21))\n    .with_on_range_change(|start, end| println!(\"{start:?} {end:?}\"));").with_playground(build_date_range_playground);

const RANGE_TITLES: [&str; 2] = ["Period", "Trip"];

/// Playground: label, a pre-filled range and the "today" mark.
pub fn build_date_range_playground() -> Box<dyn Widget> {
    let title = Signal::new(0usize);
    let filled = Signal::new(true);
    let today = Signal::new(true);
    let key = move || {
        (
            title.try_get().unwrap_or(0),
            filled.try_get().unwrap_or(true),
            today.try_get().unwrap_or(true),
        )
    };
    Playground::new(key, |&(title, filled, today)| {
        let title = tr(RANGE_TITLES.get(title).copied().unwrap_or(RANGE_TITLES[0]));
        let mut picker =
            Md3DateRangePicker::new(2026, 10).with_labels(title, tr("Pick the dates"));
        if today {
            picker = picker.with_today(CalendarDate::new(2026, 10, 21));
        }
        if filled {
            picker = picker.with_range(
                CalendarDate::new(2026, 10, 5),
                Some(CalendarDate::new(2026, 10, 12)),
            );
        }
        Box::new(picker)
    })
    .select(tr("Label"), &RANGE_TITLES.map(tr), title)
    .switch(tr("Pre-filled range"), filled)
    .switch(tr("Mark today"), today)
    .code(move || {
        let (title, filled, today) = key();
        let title = RANGE_TITLES.get(title).copied().unwrap_or(RANGE_TITLES[0]);
        let mut code = format!(
            "let range = Md3DateRangePicker::new(2026, 10)\n    .with_labels(\"{title}\", \"Pick the dates\")"
        );
        if today {
            code.push_str("\n    .with_today(CalendarDate::new(2026, 10, 21))");
        }
        if filled {
            code.push_str(
                "\n    .with_range(CalendarDate::new(2026, 10, 5), Some(CalendarDate::new(2026, 10, 12)))",
            );
        }
        code.push(';');
        code
    })
    .build()
}

pub fn build_date_range_demo() -> Box<dyn Widget> {
    let mut col = page_to_the_sides();
    let status = Label::new(tr("Pick the start and the end; arrows and Enter work too."));
    let field_text = status.signal();
    col.add_child(section(
        tr("Range field"),
        tr("The icon opens the picker; once start and end are chosen, the field shows the range in the language's format and the popup closes. You can also type \"01/10/2026 – 15/10/2026\"."),
        Md3DateRangeField::new(tr("Trip"))
            .with_range(CalendarDate::new(2026, 10, 1), CalendarDate::new(2026, 10, 15))
            .with_on_change(move |a, b| {
                field_text.set(if is_pt() {
                    format!(
                        "Período: {:02}/{:02} a {:02}/{:02}",
                        a.day, a.month, b.day, b.month
                    )
                } else {
                    format!(
                        "Range: {:02}/{:02} to {:02}/{:02}",
                        a.day, a.month, b.day, b.month
                    )
                })
            }),
    ));
    let text = status.signal();
    col.add_child(section(
        tr("Period"),
        tr("Start and end as circles, a band between them and month navigation."),
        Md3DateRangePicker::new(2026, 10)
            .with_today(CalendarDate::new(2026, 10, 21))
            .with_on_range_change(move |start, end| {
                text.set(match (end, is_pt()) {
                    (Some(end), true) => format!(
                        "Período: {:02}/{:02} a {:02}/{:02}",
                        start.day, start.month, end.day, end.month
                    ),
                    (Some(end), false) => format!(
                        "Range: {:02}/{:02} to {:02}/{:02}",
                        start.day, start.month, end.day, end.month
                    ),
                    (None, true) => format!("Início: {:02}/{:02}", start.day, start.month),
                    (None, false) => format!("Start: {:02}/{:02}", start.day, start.month),
                });
            }),
    ));
    col.add_child(status);
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_date_range_draws_the_title() {
        let mut root = build_date_range_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text.contains("Period")));
    }
}
