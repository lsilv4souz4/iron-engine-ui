//! The app's validators on the text area: they judge the whole text, line
//! breaks included, at the moments of the area's own validation, with the
//! spinner, `busy` and the submit rule of every field.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::cell::RefCell;
use std::rc::Rc;

use iron_components_document::text_area::{EnterKey, Md3TextArea};
use iron_controls::widget_kit::field_validation::ValidationResponder;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::js::events::DomEventKind;

mod support {
    #[path = "../../../iron-controls/tests/support/status_contract.rs"]
    pub mod status_contract;
}
use support::status_contract::Stage;

fn area(stage: &Stage) -> &Md3TextArea {
    stage.root.as_any().downcast_ref::<Md3TextArea>().unwrap()
}

#[test]
fn the_text_area_validates_its_whole_text() {
    let seen = Rc::new(RefCell::new(Vec::<String>::new()));
    let kept = seen.clone();
    let mut stage = Stage::new(Box::new(Md3TextArea::new("Notes").with_validator(
        move |text| {
            kept.borrow_mut().push(text.to_owned());
            (text.lines().count() > 2).then(|| "Two lines at most".to_owned())
        },
    )));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::AccessibilitySetValue(
        "one\ntwo\nthree".to_owned(),
    ));
    assert!(
        seen.borrow().is_empty(),
        "nothing runs before the first blur"
    );
    stage.kind(DomEventKind::Blur);
    assert_eq!(*seen.borrow(), ["one\ntwo\nthree"]);
    assert_eq!(area(&stage).error(), Some("Two lines at most"));
    assert!(stage.frame().shows("Two lines at most"));
    assert!(stage.node().is_invalid);
    // Each edit runs it again now.
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::AccessibilitySetValue("one\ntwo".to_owned()));
    assert_eq!(seen.borrow().last().map(String::as_str), Some("one\ntwo"));
    assert!(!area(&stage).is_invalid());
}

#[test]
fn the_required_check_wins_over_the_validators() {
    let mut stage = Stage::new(Box::new(
        Md3TextArea::new("Notes")
            .with_required(true)
            .with_validator(|_| Some("Never".to_owned())),
    ));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    assert_eq!(area(&stage).error(), Some("Fill in this field"));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::TextInput("x".to_owned()));
    assert_eq!(area(&stage).error(), Some("Never"));
}

#[test]
fn a_submit_of_the_text_area_waits_for_the_asynchronous_answer() {
    let asked: Rc<RefCell<Vec<(String, ValidationResponder)>>> = Rc::default();
    let kept = asked.clone();
    let submitted = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen = submitted.clone();
    let mut stage = Stage::new(Box::new(
        Md3TextArea::new("Message")
            .with_enter_key(EnterKey::Submit)
            .with_async_validator(300, move |text, responder| {
                kept.borrow_mut().push((text, responder))
            })
            .with_on_submit(move |text| seen.borrow_mut().push(text.to_owned())),
    ));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::TextInput("hello".to_owned()));
    stage.press_key(vk::Enter);
    assert!(area(&stage).is_validating());
    assert!(submitted.borrow().is_empty());
    assert!(stage.node().busy);
    let (text, responder) = asked.borrow_mut().remove(0);
    assert_eq!(text, "hello");
    responder.respond(None);
    stage.frame();
    assert_eq!(*submitted.borrow(), ["hello"]);
    assert!(!area(&stage).is_validating());
    assert!(!stage.node().busy);
}

#[test]
fn the_text_area_paints_the_spinner_while_validating() {
    let asked: Rc<RefCell<Vec<ValidationResponder>>> = Rc::default();
    let kept = asked.clone();
    let mut stage = Stage::new(Box::new(
        Md3TextArea::new("Notes")
            .with_async_validator(0, move |_, responder| kept.borrow_mut().push(responder)),
    ));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::TextInput("draft".to_owned()));
    stage.kind(DomEventKind::Blur);
    let color = stage.theme.scheme().primary.to_linear_f32_rgba();
    let dots = |stage: &mut Stage| {
        stage
            .paint()
            .prims
            .iter()
            .filter(|p| p.bg_color == color)
            .count()
    };
    assert!(dots(&mut stage) > 8);
    let responder = asked.borrow_mut().pop().unwrap();
    responder.respond(Some("Flagged".to_owned()));
    let painted = stage.frame();
    assert!(painted.shows("Flagged"));
    assert_eq!(dots(&mut stage), 0);
    drop(stage);
}
