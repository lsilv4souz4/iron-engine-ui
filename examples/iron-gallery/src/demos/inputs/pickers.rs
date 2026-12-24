//! "Color, date and time" page: color, date and time pickers with results.

use crate::catalog::GallerySection;
use crate::demos::common::page_to_the_sides;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::design::motion::CalendarDate;
use iron_engine_ui::locale::Locale;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    CalendarLocale, Md3ColorField, Md3ColorPicker, Md3DateField, Md3DatePicker, Md3SpectrumPicker,
    Md3TimeField, Md3TimePicker, PickerStyle,
};

pub const PAGE: Page = Page::new("pickers",build_pickers_demo,GallerySection::Components,"Selection and values","Color, date and time","Real pickers with color, date and time results.","let color = Md3ColorPicker::new(Argb::from_rgb(103, 80, 164));\nlet date = Md3DatePicker::new(2026, 10);\nlet time = Md3TimePicker::new(10, 30, false);").with_playground(build_pickers_playground);

const COMPONENTS: [&str; 3] = ["Color", "Date", "Time"];

/// Calendar conventions for the language that is on.
fn calendar_locale() -> CalendarLocale {
    CalendarLocale::for_locale(if is_pt() { Locale::PtBr } else { Locale::EnUs })
}

/// Builds the chosen component: 0 color, 1 date, 2 time.
fn pickers_stage(component: usize, h24: bool, selected: bool) -> Box<dyn Widget> {
    match component {
        1 => {
            let mut date = Md3DatePicker::new(2026, 10)
                .with_locale(calendar_locale())
                .with_today(CalendarDate::new(2026, 10, 21));
            if selected {
                date = date.with_selected_date(CalendarDate::new(2026, 10, 21));
            }
            Box::new(date)
        }
        2 => Box::new(Md3TimePicker::new(10, 30, false).with_24h(h24)),
        _ => Box::new(Md3ColorPicker::new(Argb::from_rgb(0x67, 0x50, 0xA4))),
    }
}

/// Playground: the shown component, the 24-hour format of the time and the
/// selected date. The three pickers are inline (they open no overlay).
pub fn build_pickers_playground() -> Box<dyn Widget> {
    let component = Signal::new(0usize);
    let h24 = Signal::new(false);
    let selected = Signal::new(false);
    let key = move || {
        (
            component.try_get().unwrap_or(0),
            h24.try_get().unwrap_or(false),
            selected.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(component, h24, selected)| {
        pickers_stage(component, h24, selected)
    })
    .select(tr("Component"), &COMPONENTS.map(tr), component)
    .switch(tr("24-hour format (time)"), h24)
    .switch(tr("Selected date (date)"), selected)
    .code(move || {
        let (component, h24, selected) = key();
        match component {
            1 => {
                let mut code = String::from(
                    "let date = Md3DatePicker::new(2026, 10)\n    .with_locale(CalendarLocale::en_us())\n    .with_today(CalendarDate::new(2026, 10, 21))",
                );
                if selected {
                    code.push_str("\n    .with_selected_date(CalendarDate::new(2026, 10, 21))");
                }
                code.push(';');
                code
            }
            2 => {
                let mut code = String::from("let time = Md3TimePicker::new(10, 30, false)");
                if h24 {
                    code.push_str("\n    .with_24h(true)");
                }
                code.push(';');
                code
            }
            _ => String::from(
                "let color = Md3ColorPicker::new(Argb::from_rgb(0x67, 0x50, 0xA4));",
            ),
        }
    })
    .build()
}

pub fn build_pickers_demo() -> Box<dyn Widget> {
    let mut col = page_to_the_sides();

    let status = crate::presentation::Label::new(tr("Pick a color, date or time."));
    let color_result = status.signal();
    let date_result = status.signal();
    let color_picker =
        Md3ColorPicker::new(Argb::from_rgb(0x67, 0x50, 0xA4)).with_on_color_changed(move |hct| {
            color_result.set(format!("{}: {:?}", tr("Selected color"), hct));
        });

    // The language is injected explicitly; "today" comes from the app.
    let date_picker = Md3DatePicker::new(2026, 10)
        .with_locale(calendar_locale())
        .with_on_date_selected(move |date| {
            date_result.set(format!("{}: {:?}", tr("Selected date"), date));
        });

    let time_result = status.signal();
    let time_picker = Md3TimePicker::new(10, 30, false).with_on_time_selected(move |h, m, pm| {
        time_result.set(format!(
            "{}: {h:02}:{m:02} {}",
            tr("Time"),
            if pm { "PM" } else { "AM" }
        ));
    });

    // Fields with an icon: the icon opens the picker in a popup and the value
    // fills the field in the interface language's format.
    let mut fields = crate::demos::common::wrap_row(16.0);
    let color_text = status.signal();
    fields.add_child(
        Md3ColorField::new(tr("Color"), Argb::from_rgb(0x67, 0x50, 0xA4))
            .with_on_change(move |c| color_text.set(format!("{}: {c:?}", tr("Color")))),
    );
    for (label, style) in [
        (tr("Date (calendar)"), PickerStyle::Classic),
        (tr("Date (wheel)"), PickerStyle::Wheel),
    ] {
        let text = status.signal();
        fields.add_child(
            Md3DateField::new(label)
                .with_date(CalendarDate::new(2026, 10, 31))
                .with_style(style)
                .with_on_change(move |d| {
                    text.set(format!(
                        "{}: {:02}/{:02}/{}",
                        tr("Date"),
                        d.day,
                        d.month,
                        d.year
                    ))
                }),
        );
    }
    for (label, style) in [
        (tr("Time (clock)"), PickerStyle::Classic),
        (tr("Time (wheel)"), PickerStyle::Wheel),
    ] {
        let text = status.signal();
        fields.add_child(
            Md3TimeField::new(label)
                .with_time(9, 30)
                .with_style(style)
                .with_on_change(move |h, m| text.set(format!("{}: {h:02}:{m:02}", tr("Time")))),
        );
    }
    col.add_child(section(
        tr("Fields with a picker"),
        tr("Each field's icon opens the palette, the calendar, the clock or the wheel; you can also type. The format follows the interface language."),
        fields,
    ));
    let spectrum_text = status.signal();
    col.add_child(section(
        tr("Full color picker"),
        tr("For apps where the user picks any color: saturation and brightness square, hue, opacity (optional), HEX and RGB, ready-made and recent colors."),
        Md3SpectrumPicker::new(Argb::from_rgb(0x21, 0x96, 0xF3))
            .with_alpha(true)
            .with_recent(Signal::new(Vec::new()))
            .with_on_change(move |c| spectrum_text.set(format!("{}: {c:?}", tr("Color")))),
    ));
    col.add_child(section(tr("Color (theme tones)"), "", color_picker));
    col.add_child(section(tr("Date"), "", date_picker));
    col.add_child(section(tr("Time"), "", time_picker));
    col.add_child(status);
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_date_stage_draws_the_month_and_color_stage_draws() {
        let mut date = pickers_stage(1, false, true);
        let mut f = Frame::default();
        f.draw(&mut date);
        assert!(f.text.iter().any(|t| t.text.contains("October")));

        let mut color = pickers_stage(0, false, false);
        let mut f = Frame::default();
        f.draw(&mut color);
        assert!(!f.text.is_empty());
    }
}
