//! Text input traits on the text widgets of this crate: what each one
//! derives, the app's overrides on top, the wrappers that forward and the
//! widgets that report nothing.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_controls::autocomplete::Md3Autocomplete;
use iron_controls::failure_boundary::Md3FailureBoundary;
use iron_controls::inputs::{KeyFilter, Md3InputGroup, Md3TextField};
use iron_controls::number_field::Md3NumberField;
use iron_controls::widget_kit::text_input::TextInputOverrides;
use iron_engine_core::core::text_input::{
    AutofillHint, Capitalization, EnterAction, KeyboardKind, TextInputTraits,
};
use iron_engine_core::core::widget::Widget;

#[macro_use]
mod support {
    pub mod interaction_contract;
    #[macro_use]
    pub mod text_input_contract;
}
use support::text_input_contract::{
    forwards_the_traits_inside, keeps_the_text_input_contract, reports_nothing, TextCase,
};

/// Every text widget of the crate as an app builds it, with the traits it
/// derives from that configuration.
fn text_widgets() -> Vec<TextCase> {
    let plain = TextInputTraits::new();
    vec![
        text_case!("text field", plain, Md3TextField::new("Name")),
        text_case!(
            "password",
            TextInputTraits::password(),
            Md3TextField::new("Password").with_password(true)
        ),
        text_case!(
            "sensitive field",
            plain.with_secret(true),
            Md3TextField::new("Token").with_sensitive(true)
        ),
        text_case!(
            "sensitive field that may be copied",
            plain.with_secret(true),
            Md3TextField::new("Token").with_sensitive_copy(std::time::Duration::from_secs(30))
        ),
        text_case!(
            "e-mail field",
            plain
                .with_keyboard(KeyboardKind::Email)
                .with_autofill(AutofillHint::Email),
            {
                let mut field = Md3TextField::new("E-mail");
                field.set_validate_as_email(true);
                field
            }
        ),
        text_case!(
            "whole-number filter",
            plain.with_keyboard(KeyboardKind::Number),
            Md3TextField::new("Age").with_key_filter(KeyFilter::Int)
        ),
        text_case!(
            "number filter",
            plain.with_keyboard(KeyboardKind::Decimal),
            Md3TextField::new("Weight").with_key_filter(KeyFilter::Num)
        ),
        text_case!(
            "letters filter",
            plain,
            Md3TextField::new("Initials").with_key_filter(KeyFilter::Alpha)
        ),
        text_case!(
            "field with a submit callback",
            plain.with_enter(EnterAction::Done),
            Md3TextField::new("Name").with_on_submit(|_| {})
        ),
        text_case!(
            "password with a submit callback",
            TextInputTraits::password().with_enter(EnterAction::Done),
            Md3TextField::new("Password")
                .with_password(true)
                .with_on_submit(|_| {})
        ),
        text_case!(
            "number field, whole step",
            plain.with_keyboard(KeyboardKind::Number),
            Md3NumberField::new("Quantity", 1.0)
        ),
        text_case!(
            "number field, decimal step",
            plain.with_keyboard(KeyboardKind::Decimal),
            Md3NumberField::new("Price", 1.0).with_step(0.01)
        ),
        text_case!(
            "number field, decimal minimum",
            plain.with_keyboard(KeyboardKind::Decimal),
            Md3NumberField::new("Offset", 0.5).with_range(0.5, 10.5)
        ),
        text_case!("autocomplete", plain, Md3Autocomplete::new("City")),
    ]
}

#[test]
fn every_text_widget_keeps_the_text_input_contract() {
    for case in text_widgets() {
        keeps_the_text_input_contract(&case);
    }
}

#[test]
fn a_widget_that_takes_no_text_reports_nothing() {
    reports_nothing(
        "disabled field",
        Box::new(Md3TextField::new("Name").with_disabled(true)),
    );
    reports_nothing(
        "read-only field",
        Box::new(Md3TextField::new("Name").with_readonly(true)),
    );
    reports_nothing(
        "disabled number field",
        Box::new(Md3NumberField::new("Quantity", 1.0).with_disabled(true)),
    );
}

#[test]
fn wrappers_forward_the_traits_of_the_field_they_wrap() {
    let email = TextInputTraits::new()
        .with_keyboard(KeyboardKind::Email)
        .with_autofill(AutofillHint::Email)
        .with_enter(EnterAction::Next);
    let field = || {
        let mut field = Md3TextField::new("E-mail").with_enter_action(EnterAction::Next);
        field.set_validate_as_email(true);
        field
    };
    forwards_the_traits_inside("input group", Box::new(Md3InputGroup::new(field())), email);
    forwards_the_traits_inside(
        "failure boundary",
        Box::new(Md3FailureBoundary::new(field())),
        email,
    );
}

#[test]
fn the_setter_replaces_the_overrides_on_a_built_widget() {
    let mut field = Md3TextField::new("Name").with_keyboard(KeyboardKind::Url);
    assert_eq!(
        field.text_input_overrides().keyboard(),
        Some(KeyboardKind::Url)
    );
    assert_eq!(
        field.derived_text_input_traits(),
        TextInputTraits::new(),
        "the derivation ignores the overrides"
    );
    let mut overrides = TextInputOverrides::NONE;
    overrides.set_capitalization(Capitalization::Words);
    field.set_text_input_overrides(overrides);
    field.set_focused(true);
    assert_eq!(
        field.text_input_traits(),
        Some(TextInputTraits::new().with_capitalization(Capitalization::Words))
    );
}

#[test]
fn a_secret_field_stays_secret_under_a_number_keyboard() {
    let mut pin = Md3TextField::new("PIN")
        .with_password(true)
        .with_keyboard(KeyboardKind::Number);
    pin.set_focused(true);
    let traits = pin.text_input_traits().expect("focused");
    assert_eq!(traits.keyboard, KeyboardKind::Number);
    assert!(traits.is_secret());
}

#[test]
fn the_traits_follow_a_field_that_changes() {
    let mut field = Md3TextField::new("Secret");
    field.set_focused(true);
    assert_eq!(field.text_input_traits(), Some(TextInputTraits::new()));
    field.set_password(true);
    assert_eq!(field.text_input_traits(), Some(TextInputTraits::password()));
    field.set_readonly(true);
    assert_eq!(field.text_input_traits(), None);
    assert!(Widget::ime_caret_area(&field, Default::default()).is_none());
}
