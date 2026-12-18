//! Text input traits, hover and focus, and feedback on the text widgets of
//! this crate: the same contracts the controls keep.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_components_document::document::Md3DocumentEditor;
use iron_components_document::editor::Md3CodeEditor;
use iron_components_document::text_area::{EnterKey, Md3TextArea};
use iron_engine_core::core::feedback::FeedbackKind;
use iron_engine_core::core::text_input::{EnterAction, TextInputTraits};
use iron_engine_core::js::events::DomEventKind;

#[macro_use]
mod support {
    #[macro_use]
    #[path = "../../../iron-controls/tests/support/interaction_contract.rs"]
    pub mod interaction_contract;
    #[path = "../../../iron-controls/tests/support/feedback_contract.rs"]
    pub mod feedback_contract;
    #[macro_use]
    #[path = "../../../iron-controls/tests/support/text_input_contract.rs"]
    pub mod text_input_contract;
}
use support::feedback_contract::asked;
use support::interaction_contract::{Bench, Probe};
use support::text_input_contract::{keeps_the_text_input_contract, reports_nothing, TextCase};

/// Several lines of code: nothing corrected, nothing capitalized.
fn code() -> TextInputTraits {
    TextInputTraits::new()
        .with_multiline(true)
        .with_enter(EnterAction::NewLine)
}

fn text_widgets() -> Vec<TextCase> {
    vec![
        text_case!(
            "text area",
            TextInputTraits::prose(),
            Md3TextArea::new("Notes")
        ),
        text_case!(
            "message box",
            TextInputTraits::prose().with_enter(EnterAction::Send),
            Md3TextArea::new("Message").with_enter_key(EnterKey::Submit)
        ),
        text_case!(
            "code editor",
            code(),
            Md3CodeEditor::from_text("fn main() {}")
        ),
        text_case!(
            "document editor",
            TextInputTraits::prose(),
            Md3DocumentEditor::new()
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
fn a_widget_that_takes_no_text_reports_nothing() {
    reports_nothing(
        "disabled text area",
        Box::new(Md3TextArea::new("Notes").with_disabled(true)),
    );
    reports_nothing(
        "read-only text area",
        Box::new(Md3TextArea::new("Notes").with_readonly(true)),
    );
    reports_nothing(
        "read-only code editor",
        Box::new(Md3CodeEditor::from_text("fn main() {}").with_readonly(true)),
    );
    reports_nothing(
        "read-only document",
        Box::new(Md3DocumentEditor::new().with_readonly(true)),
    );
}

#[test]
fn the_text_area_reports_hover_and_focus() {
    let probe = Probe::new();
    let mut bench = Bench::new(Box::new(observed_hover_focus!(
        Md3TextArea::new("Notes"),
        &probe
    )));
    bench.hover();
    bench.hover();
    assert_eq!(probe.hover(), [true]);
    assert!(probe.state().hovered);
    bench.kind(DomEventKind::Focus);
    assert_eq!(probe.focus(), [true]);
    bench.leave();
    assert_eq!(probe.hover(), [true, false]);
    bench.kind(DomEventKind::Blur);
    assert_eq!(probe.focus(), [true, false]);
}

#[test]
fn typing_into_a_full_area_is_the_limit() {
    let _ = asked();
    let mut bench = Bench::new(Box::new(Md3TextArea::new("Note").with_max_length(2)));
    bench.kind(DomEventKind::Focus);
    bench.kind(DomEventKind::TextInput("ab".to_owned()));
    assert_eq!(asked(), [], "typing up to the maximum");
    bench.kind(DomEventKind::TextInput("c".to_owned()));
    assert_eq!(asked(), [FeedbackKind::Limit]);
}

#[test]
fn a_required_area_left_empty_is_an_error_once() {
    let _ = asked();
    let mut bench = Bench::new(Box::new(Md3TextArea::new("Notes").with_required(true)));
    bench.kind(DomEventKind::Focus);
    bench.kind(DomEventKind::Blur);
    assert_eq!(asked(), [FeedbackKind::Error]);
    bench.kind(DomEventKind::Focus);
    bench.kind(DomEventKind::Blur);
    assert_eq!(asked(), [], "already invalid: nothing new");
}
