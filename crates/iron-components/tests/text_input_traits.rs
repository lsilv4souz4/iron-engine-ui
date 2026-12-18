//! Text input traits on the text widgets of this crate: the contract the
//! controls keep, applied to the ones that live here.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_components::widgets::{
    Md3ChipsField, Md3ColorField, Md3DateField, Md3DateRangeField, Md3OtpField, Md3PasswordField,
    Md3SearchBar, Md3TimeField,
};
use iron_engine_core::core::text_input::{
    AutofillHint, Capitalization, EnterAction, KeyboardKind, TextInputTraits,
};
use iron_engine_core::js::events::DomEventKind;
use md3_design::color::Argb;

#[macro_use]
mod support {
    #[macro_use]
    #[path = "../../../iron-controls/tests/support/interaction_contract.rs"]
    pub mod interaction_contract;
    #[macro_use]
    #[path = "../../../iron-controls/tests/support/text_input_contract.rs"]
    pub mod text_input_contract;
}
use support::interaction_contract::{Bench, Probe};
use support::text_input_contract::{
    forwards_the_traits_inside, keeps_the_text_input_contract, overridden_from, reports_nothing,
    traits_of, TextCase,
};

fn code() -> TextInputTraits {
    TextInputTraits::new().with_autofill(AutofillHint::OneTimeCode)
}

fn text_widgets() -> Vec<TextCase> {
    let plain = TextInputTraits::new();
    vec![
        text_case!(
            "password field",
            TextInputTraits::password(),
            Md3PasswordField::new("Password")
        ),
        text_case!(
            "one-time code",
            code().with_keyboard(KeyboardKind::Number),
            Md3OtpField::new(6)
        ),
        text_case!(
            "one-time code with letters",
            code().with_capitalization(Capitalization::Characters),
            Md3OtpField::new(6).with_integer_only(false)
        ),
        text_case!(
            "masked one-time code",
            code().with_keyboard(KeyboardKind::Number).with_secret(true),
            Md3OtpField::new(4).with_mask(true)
        ),
        text_case!("date field", plain, Md3DateField::new("Birth date")),
        text_case!("time field", plain, Md3TimeField::new("Start")),
        text_case!("date range field", plain, Md3DateRangeField::new("Stay")),
        text_case!(
            "color field",
            plain,
            Md3ColorField::new("Accent", Argb::from_rgb(10, 120, 200))
        ),
    ]
}

#[test]
fn every_text_widget_keeps_the_text_input_contract() {
    for case in text_widgets() {
        keeps_the_text_input_contract(&case);
    }
}

#[test]
fn the_chips_field_reports_the_traits_of_its_inline_input() {
    forwards_the_traits_inside(
        "chips field",
        Box::new(Md3ChipsField::new("Tags")),
        TextInputTraits::new(),
    );
    forwards_the_traits_inside(
        "chips field with overrides",
        Box::new(overridden!(Md3ChipsField::new("Tags"))),
        overridden_from(TextInputTraits::new()),
    );
}

#[test]
fn the_search_bar_asks_for_the_search_keyboard_while_open() {
    let search = TextInputTraits::new()
        .with_keyboard(KeyboardKind::Search)
        .with_enter(EnterAction::Search);
    let mut bench = Bench::new(Box::new(Md3SearchBar::new("Search")));
    bench.kind(DomEventKind::Focus);
    assert_eq!(traits_of(bench.root.as_ref()), None, "closed: no caret");
    bench.tap();
    assert_eq!(traits_of(bench.root.as_ref()), Some(search), "open");
    bench.kind(DomEventKind::Blur);
    assert_eq!(traits_of(bench.root.as_ref()), None, "blurred");

    let mut bench = Bench::new(Box::new(overridden!(Md3SearchBar::new("Search"))));
    bench.kind(DomEventKind::Focus);
    bench.tap();
    assert_eq!(
        traits_of(bench.root.as_ref()),
        Some(overridden_from(search)),
        "overrides"
    );
}

#[test]
fn a_widget_that_takes_no_text_reports_nothing() {
    reports_nothing(
        "disabled password field",
        Box::new(Md3PasswordField::new("Password").with_disabled(true)),
    );
    reports_nothing(
        "disabled one-time code",
        Box::new(Md3OtpField::new(4).with_disabled(true)),
    );
    reports_nothing(
        "disabled search bar",
        Box::new(Md3SearchBar::new("Search").with_disabled(true)),
    );
}

#[test]
fn the_field_wrappers_report_hover_and_focus() {
    let fields: Vec<(&str, support::interaction_contract::Make)> = vec![
        (
            "password field",
            Box::new(|p| Box::new(observed_hover_focus!(Md3PasswordField::new("Password"), p))),
        ),
        (
            "one-time code",
            Box::new(|p| Box::new(observed_hover_focus!(Md3OtpField::new(4), p))),
        ),
        (
            "date field",
            Box::new(|p| Box::new(observed_hover_focus!(Md3DateField::new("Birth date"), p))),
        ),
        (
            "time field",
            Box::new(|p| Box::new(observed_hover_focus!(Md3TimeField::new("Start"), p))),
        ),
        (
            "date range field",
            Box::new(|p| Box::new(observed_hover_focus!(Md3DateRangeField::new("Stay"), p))),
        ),
        (
            "color field",
            Box::new(|p| {
                Box::new(observed_hover_focus!(
                    Md3ColorField::new("Accent", Argb::from_rgb(10, 120, 200)),
                    p
                ))
            }),
        ),
    ];
    for (name, make) in fields {
        let probe = Probe::new();
        let mut bench = Bench::new(make(&probe));
        bench.hover();
        bench.hover();
        assert_eq!(probe.hover(), [true], "{name}");
        bench.kind(DomEventKind::Focus);
        assert_eq!(probe.focus(), [true], "{name}");
        bench.leave();
        assert_eq!(probe.hover(), [true, false], "{name}");
        bench.kind(DomEventKind::Blur);
        assert_eq!(probe.focus(), [true, false], "{name}");
    }
}
