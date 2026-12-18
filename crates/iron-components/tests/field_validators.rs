//! The app's validators on the fields of this crate whose text is not a
//! plain text field's: the OTP field judges its code, the chips field the
//! typed entry, the password field its password. One runner in the kit.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::cell::RefCell;
use std::rc::Rc;

use iron_components::widgets::{Md3ChipsField, Md3OtpField, Md3PasswordField};
use iron_controls::widget_kit::field_validation::ValidationResponder;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::js::events::DomEventKind;

mod support {
    #[path = "../../../iron-controls/tests/support/status_contract.rs"]
    pub mod status_contract;
}
use support::status_contract::Stage;

type Asked = Rc<RefCell<Vec<(String, ValidationResponder)>>>;

fn recording() -> (Asked, impl Fn(String, ValidationResponder) + 'static) {
    let asked: Asked = Rc::default();
    let kept = asked.clone();
    (asked, move |text, responder| {
        kept.borrow_mut().push((text, responder))
    })
}

fn take(asked: &Asked) -> (String, ValidationResponder) {
    asked.borrow_mut().remove(0)
}

fn type_text(stage: &mut Stage, text: &str) {
    stage.kind(DomEventKind::TextInput(text.to_owned()));
}

fn spinner_dots(stage: &mut Stage) -> usize {
    let color = stage.theme.scheme().primary.to_linear_f32_rgba();
    stage
        .paint()
        .prims
        .iter()
        .filter(|p| p.bg_color == color)
        .count()
}

fn otp(stage: &Stage) -> &Md3OtpField {
    stage.root.as_any().downcast_ref::<Md3OtpField>().unwrap()
}

fn chips(stage: &Stage) -> &Md3ChipsField {
    stage.root.as_any().downcast_ref::<Md3ChipsField>().unwrap()
}

/// The OTP field judges its code; completing it runs the validators at once.
#[test]
fn the_otp_field_validates_its_code() {
    let seen = Rc::new(RefCell::new(Vec::<String>::new()));
    let kept = seen.clone();
    let mut stage = Stage::new(Box::new(Md3OtpField::new(4).with_validator(move |code| {
        kept.borrow_mut().push(code.to_owned());
        (code == "0000").then(|| "Not a code".to_owned())
    })));
    stage.kind(DomEventKind::Focus);
    for digit in ["0", "0", "0"] {
        type_text(&mut stage, digit);
    }
    assert!(seen.borrow().is_empty(), "an incomplete code before a blur");
    type_text(&mut stage, "0");
    assert_eq!(*seen.borrow(), ["0000"]);
    assert_eq!(otp(&stage).error(), Some("Not a code"));
    assert!(stage.frame().shows("Not a code"));
    // Each edit runs it again, now that it ran.
    stage.press_key(vk::Backspace);
    assert_eq!(seen.borrow().last().map(String::as_str), Some("000"));
    assert!(!otp(&stage).is_invalid());
}

#[test]
fn the_otp_field_waits_for_an_asynchronous_answer() {
    let (asked, validator) = recording();
    let mut stage = Stage::new(Box::new(
        Md3OtpField::new(4).with_async_validator(300, validator),
    ));
    stage.kind(DomEventKind::Focus);
    for digit in ["1", "2", "3", "4"] {
        type_text(&mut stage, digit);
    }
    // Completing the code runs it at once, without the delay.
    assert!(otp(&stage).is_validating());
    assert!(spinner_dots(&mut stage) > 8, "the spinner is painted");
    assert!(stage.node().busy);
    let (code, responder) = take(&asked);
    assert_eq!(code, "1234");
    responder.respond(Some("Expired".to_owned()));
    let painted = stage.frame();
    assert!(painted.shows("Expired"));
    assert!(!otp(&stage).is_validating());
    assert_eq!(spinner_dots(&mut stage), 0);
    assert!(!stage.node().busy);
}

/// The chips field judges the typed entry: one the validators reject stays
/// typed, with their message.
#[test]
fn the_chips_field_validates_the_typed_entry() {
    let mut stage = Stage::new(Box::new(Md3ChipsField::new("E-mails").with_validator(
        |entry| (!entry.contains('@')).then(|| "Not an e-mail".to_owned()),
    )));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ana");
    stage.press_key(vk::Enter);
    assert!(chips(&stage).values().is_empty());
    assert_eq!(chips(&stage).input_text(), "ana");
    assert_eq!(chips(&stage).error(), Some("Not an e-mail"));
    assert!(stage.frame().shows("Not an e-mail"));
    // The next edit runs it again; an accepted entry becomes a chip.
    type_text(&mut stage, "@x.com");
    assert!(!chips(&stage).is_invalid());
    stage.press_key(vk::Enter);
    assert_eq!(chips(&stage).values(), ["ana@x.com"]);
    assert_eq!(chips(&stage).input_text(), "");
    assert!(!chips(&stage).is_invalid());
    // A separator: the accepted pieces become chips, a rejected last piece
    // stays typed with the message.
    type_text(&mut stage, "bia@x.com,carl");
    assert_eq!(chips(&stage).values(), ["ana@x.com", "bia@x.com"]);
    assert_eq!(chips(&stage).input_text(), "carl");
    assert_eq!(chips(&stage).error(), Some("Not an e-mail"));
}

#[test]
fn enter_on_the_chips_field_waits_for_the_asynchronous_answer() {
    let (asked, validator) = recording();
    let mut stage = Stage::new(Box::new(
        Md3ChipsField::new("Users").with_async_validator(200, validator),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ana");
    stage.press_key(vk::Enter);
    assert!(chips(&stage).is_validating());
    assert!(
        chips(&stage).values().is_empty(),
        "the chip waits for the answer"
    );
    assert!(stage.node().busy);
    assert!(spinner_dots(&mut stage) > 8);
    let (entry, responder) = take(&asked);
    assert_eq!(entry, "ana");
    responder.respond(None);
    stage.frame();
    assert_eq!(chips(&stage).values(), ["ana"]);
    assert_eq!(chips(&stage).input_text(), "");
    // A rejected answer leaves the entry typed with the message.
    type_text(&mut stage, "bob");
    stage.press_key(vk::Enter);
    let (entry, responder) = take(&asked);
    assert_eq!(entry, "bob");
    responder.respond(Some("No such user".to_owned()));
    let painted = stage.frame();
    assert_eq!(chips(&stage).values(), ["ana"]);
    assert_eq!(chips(&stage).input_text(), "bob");
    assert!(painted.shows("No such user"));
}

#[test]
fn the_password_field_validates_its_password() {
    let mut stage = Stage::new(Box::new(Md3PasswordField::new("Password").with_validator(
        |text| (text.len() < 8).then(|| "8 characters at least".to_owned()),
    )));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "secret");
    stage.kind(DomEventKind::Blur);
    let field = stage
        .root
        .as_any()
        .downcast_ref::<Md3PasswordField>()
        .unwrap();
    assert_eq!(field.error(), Some("8 characters at least"));
}
