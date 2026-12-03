//! First consumers of `iron_engine_core::locale` (the `Md3Slider` label via
//! `NumberFormat`, `Md3DatePicker` via `DateFormat`) and compatibility of the
//! old `CalendarLocale` paths.

use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::layout::engine::LayoutRect;
use iron_engine_ui::locale::{self, DateFormat, Locale, NumberFormat};
use iron_engine_ui::widgets::{Md3DatePicker, Md3Slider};
use md3_design::motion::CalendarDate;

fn a11y_value(widget: &dyn Widget) -> Option<String> {
    widget
        .accessibility_node(LayoutRect::new(0.0, 0.0, 360.0, 400.0))
        .and_then(|node| node.value)
}

#[test]
fn slider_label_uses_number_format() {
    let price = Md3Slider::new("Preço", 0.0, 5000.0, 1234.5)
        .with_number_format(NumberFormat::currency(Locale::PtBr));
    assert_eq!(price.formatted_value(), "R$\u{a0}1.234,50");
    assert_eq!(a11y_value(&price).as_deref(), Some("R$\u{a0}1.234,50"));

    let ratio = Md3Slider::new("Mistura", 0.0, 1.0, 0.25)
        .with_number_format(NumberFormat::percent(Locale::DeDe));
    assert_eq!(ratio.formatted_value(), "25\u{a0}%");
}

#[test]
fn slider_default_label_is_unchanged_and_formatter_wins() {
    assert_eq!(
        Md3Slider::new("v", 0.0, 100.0, 42.0).formatted_value(),
        "42"
    );
    assert_eq!(Md3Slider::new("v", 0.0, 1.0, 0.5).formatted_value(), "0.50");
    assert_eq!(
        Md3Slider::new("v", 0.0, 10000.0, 2500.0).formatted_value(),
        "2500"
    );
    let custom = Md3Slider::new("v", 0.0, 100.0, 7.0)
        .with_number_format(NumberFormat::currency(Locale::EnUs))
        .with_value_formatter(|v| format!("{v} un"));
    assert_eq!(custom.formatted_value(), "7 un");
}

#[test]
fn date_picker_uses_date_format_of_locale() {
    let picker = Md3DatePicker::new(2024, 2)
        .with_locale(Locale::DeDe.calendar())
        .with_selected_date(CalendarDate::new(2024, 2, 5));
    assert_eq!(picker.title(false), "Februar 2024");
    assert_eq!(picker.title(true), "Feb 2024");
    assert_eq!(a11y_value(&picker).as_deref(), Some("5. Februar 2024"));

    let ja = Md3DatePicker::new(2024, 11).with_locale(Locale::JaJp.calendar());
    assert_eq!(ja.title(false), "2024年11月");

    let pt = Md3DatePicker::new(2024, 2).with_locale(Locale::PtBr.calendar());
    assert_eq!(pt.title(false), "Fevereiro 2024");
    assert_eq!(pt.title(true), "Fev 2024");
}

#[test]
fn calendar_locale_old_paths_still_work() {
    let old: iron_engine_ui::widgets::CalendarLocale =
        iron_engine_ui::widgets::pickers::CalendarLocale::en_us();
    let new: locale::CalendarLocale = old.clone();
    assert_eq!(old, new);
    assert_eq!(
        DateFormat::long(&new).format(CalendarDate::new(2024, 7, 4)),
        "July 4, 2024"
    );
    assert_eq!(
        iron_engine_ui::widgets::DateOrder::MonthDayYear,
        new.date_order
    );
}
