//! The app's validators of a text field: synchronous and asynchronous, at
//! the moments of the field's own validation, after its built-in rules, with
//! the spinner, `busy`, the submit rule and the drop safety, from one runner
//! in the kit.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use iron_controls::autocomplete::Md3Autocomplete;
use iron_controls::inputs::{Md3TextField, TrailingAction};
use iron_controls::number_field::Md3NumberField;
use iron_controls::widget_kit::field_validation::{ValidatedField as _, ValidationResponder};
use iron_engine_core::core::conductor::VirtualClock;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::js::events::DomEventKind;

mod support {
    pub mod status_contract;
}
use support::status_contract::Stage;

fn too_short(text: &str) -> Option<String> {
    (text.chars().count() < 3).then(|| "At least 3 letters".to_owned())
}

fn type_text(stage: &mut Stage, text: &str) {
    stage.kind(DomEventKind::TextInput(text.to_owned()));
}

fn field(stage: &Stage) -> &Md3TextField {
    stage.root.as_any().downcast_ref::<Md3TextField>().unwrap()
}

fn field_mut(stage: &mut Stage) -> &mut Md3TextField {
    stage
        .root
        .as_any_mut()
        .downcast_mut::<Md3TextField>()
        .unwrap()
}

/// The answers an asynchronous validator was asked for, in order.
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

fn primary(stage: &Stage) -> [f32; 4] {
    stage.theme.scheme().primary.to_linear_f32_rgba()
}

#[test]
fn a_validator_runs_on_blur_then_on_each_edit() {
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("Name").with_validator(too_short),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ab");
    // Typing before the first blur runs nothing.
    assert!(!field(&stage).is_invalid());
    stage.kind(DomEventKind::Blur);
    assert_eq!(field(&stage).error(), Some("At least 3 letters"));
    assert!(field(&stage).validity().custom_error);
    let painted = stage.frame();
    assert!(painted.shows("At least 3 letters"));
    assert!(stage.node().is_invalid);
    // Now every edit runs it again.
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "c");
    assert!(!field(&stage).is_invalid());
    assert!(field(&stage).validity().valid());
    stage.press_key(vk::Backspace);
    assert_eq!(field(&stage).error(), Some("At least 3 letters"));
    // An empty optional field is not given to the validator.
    stage.press_key(vk::Backspace);
    stage.press_key(vk::Backspace);
    assert_eq!(field(&stage).value(), "");
    assert!(!field(&stage).is_invalid());
}

#[test]
fn a_built_in_error_wins_over_the_validators() {
    let asked = Rc::new(Cell::new(0));
    let counted = asked.clone();
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("Code")
            .with_required(true)
            .with_pattern(r"\d+", "Digits only")
            .unwrap()
            .with_validator(move |_| {
                counted.set(counted.get() + 1);
                Some("Unknown code".to_owned())
            }),
    ));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    assert_eq!(field(&stage).error(), Some("Fill in this field"));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ab");
    assert_eq!(field(&stage).error(), Some("Digits only"));
    assert_eq!(asked.get(), 0, "a built-in error leaves the validators out");
    stage.press_key(vk::Backspace);
    stage.press_key(vk::Backspace);
    type_text(&mut stage, "12");
    assert_eq!(field(&stage).error(), Some("Unknown code"));
    // The app's error still shows over it, and the validators' message is
    // in the field's own slot.
    field_mut(&mut stage).set_error(Some("Server down".to_owned()));
    assert_eq!(field(&stage).error(), Some("Server down"));
    assert_eq!(field(&stage).validation_error(), Some("Unknown code"));
}

#[test]
fn validators_run_in_order_and_the_first_message_shows() {
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("Name")
            .with_validator(|text| text.contains(' ').then(|| "No spaces".to_owned()))
            .with_validator(too_short),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "a b");
    stage.kind(DomEventKind::Blur);
    assert_eq!(field(&stage).error(), Some("No spaces"));
}

#[test]
fn a_value_set_by_the_app_is_validated_only_once_the_field_was() {
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("Name").with_validator(too_short),
    ));
    field_mut(&mut stage).set_value("x");
    assert!(!field(&stage).is_invalid());
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    assert_eq!(field(&stage).error(), Some("At least 3 letters"));
    field_mut(&mut stage).set_value("Ana");
    assert!(!field(&stage).is_invalid());
    field_mut(&mut stage).set_value("An");
    assert_eq!(field(&stage).error(), Some("At least 3 letters"));
}

#[test]
fn the_asynchronous_validator_waits_for_its_delay_after_an_edit() {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let (asked, validator) = recording();
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("User").with_async_validator(300, validator),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ana");
    stage.frame();
    assert!(
        asked.borrow().is_empty(),
        "nothing runs before the first blur"
    );
    // The blur runs it at once.
    stage.kind(DomEventKind::Blur);
    assert!(field(&stage).is_validating());
    let (text, responder) = take(&asked);
    assert_eq!(text, "ana");
    responder.respond(Some("Taken".to_owned()));
    stage.frame();
    assert_eq!(field(&stage).error(), Some("Taken"));
    assert!(!field(&stage).is_validating());
    // An edit waits for the delay after the last edit.
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "x");
    assert!(field(&stage).is_validating());
    assert!(
        !field(&stage).is_invalid(),
        "the old answer is not for this text"
    );
    clock.advance(Duration::from_millis(200));
    stage.frame();
    type_text(&mut stage, "y");
    clock.advance(Duration::from_millis(299));
    stage.frame();
    assert!(asked.borrow().is_empty());
    clock.advance(Duration::from_millis(1));
    stage.frame();
    let (text, responder) = take(&asked);
    assert_eq!(text, "anaxy");
    assert!(asked.borrow().is_empty(), "one run for the two edits");
    responder.respond(None);
    stage.frame();
    assert!(!field(&stage).is_invalid());
    assert!(!field(&stage).is_validating());
}

#[test]
fn an_answer_for_an_older_text_is_dropped() {
    let (asked, validator) = recording();
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("User").with_async_validator(0, validator),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ana");
    stage.kind(DomEventKind::Blur);
    let (_, old) = take(&asked);
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "s");
    let (text, new) = take(&asked);
    assert_eq!(text, "anas");
    assert!(!old.is_current() && new.is_current());
    old.respond(Some("Taken".to_owned()));
    stage.frame();
    assert!(!field(&stage).is_invalid());
    assert!(field(&stage).is_validating());
    assert_eq!(field(&stage).validation().stale_answers(), 1);
    new.respond(None);
    stage.frame();
    assert!(!field(&stage).is_validating());
}

#[test]
fn a_synchronous_error_keeps_the_asynchronous_validator_out() {
    let (asked, validator) = recording();
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("User")
            .with_validator(too_short)
            .with_async_validator(0, validator),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "an");
    stage.kind(DomEventKind::Blur);
    assert_eq!(field(&stage).error(), Some("At least 3 letters"));
    assert!(asked.borrow().is_empty());
    assert!(!field(&stage).is_validating());
}

#[test]
fn while_validating_the_spinner_turns_at_the_end_and_the_node_is_busy() {
    let (asked, validator) = recording();
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("User").with_async_validator(0, validator),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ana");
    stage.kind(DomEventKind::Blur);
    let painted = stage.paint();
    let color = primary(&stage);
    let dots: Vec<_> = painted
        .prims
        .iter()
        .filter(|p| p.bg_color == color)
        .collect();
    assert!(dots.len() > 8, "the spinner is painted");
    let area = field(&stage).validation_spinner_area(stage.rect);
    for dot in &dots {
        assert!(dot.bounds[0] >= area.x && dot.bounds[0] + dot.bounds[2] <= area.x + area.width);
    }
    assert!(stage.node().busy);
    // The spinner turns: the next frame paints it elsewhere.
    assert!(stage.step());
    let turned = stage.paint();
    let first = |p: &support::status_contract::Painted| {
        p.prims
            .iter()
            .find(|p| p.bg_color == color)
            .map(|p| p.bounds)
    };
    assert_ne!(first(&painted), first(&turned));
    let (_, responder) = take(&asked);
    responder.respond(None);
    let painted = stage.frame();
    assert!(!painted.uses(color), "no spinner once answered");
    assert!(!stage.node().busy);
    assert!(stage.root.tick_idle(), "the field rests again");
}

#[test]
fn the_spinner_sits_inside_a_trailing_action() {
    let (_asked, validator) = recording();
    let field = Md3TextField::new("User")
        .with_trailing_action(TrailingAction::Clear)
        .with_async_validator(0, validator);
    let rect = iron_engine_core::layout::engine::LayoutRect::new(0.0, 0.0, 320.0, 64.0);
    let spinner = field.validation_spinner_area(rect);
    let action = field.trailing_rect(rect);
    assert!(spinner.x + spinner.width <= action.x + 8.0 + f32::EPSILON);
}

#[test]
fn a_submit_while_validating_waits_for_the_answer() {
    let (asked, validator) = recording();
    let submitted = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen = submitted.clone();
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("User")
            .with_async_validator(250, validator)
            .with_on_submit(move |text| seen.borrow_mut().push(text.to_owned())),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ana");
    stage.press_key(vk::Enter);
    // The submit runs the validator at once, without the delay, and waits.
    assert!(field(&stage).is_validating());
    assert!(submitted.borrow().is_empty());
    let (text, responder) = take(&asked);
    assert_eq!(text, "ana");
    responder.respond(Some("Taken".to_owned()));
    stage.frame();
    assert_eq!(*submitted.borrow(), ["ana"]);
    assert_eq!(field(&stage).error(), Some("Taken"));

    // An edit before the answer drops the held submit with the run.
    stage.press_key(vk::Enter);
    let (_, stale) = take(&asked);
    type_text(&mut stage, "s");
    stale.respond(None);
    stage.frame();
    assert_eq!(submitted.borrow().len(), 1);

    // An answer given at once submits at once.
    let submitted = Rc::new(Cell::new(0));
    let seen = submitted.clone();
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("User")
            .with_async_validator(0, |_, responder| responder.respond(None))
            .with_on_submit(move |_| seen.set(seen.get() + 1)),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ana");
    stage.press_key(vk::Enter);
    assert_eq!(submitted.get(), 1);
    assert!(!field(&stage).is_validating());
}

#[test]
fn an_answer_after_the_field_was_dropped_does_nothing() {
    let (asked, validator) = recording();
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("User").with_async_validator(0, validator),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ana");
    stage.kind(DomEventKind::Blur);
    let (_, responder) = take(&asked);
    assert!(responder.is_current());
    drop(stage);
    assert!(!responder.is_current());
    responder.respond(Some("Taken".to_owned()));
}

#[test]
fn a_debounce_pending_when_the_field_is_dropped_never_runs() {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let (asked, validator) = recording();
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("User").with_async_validator(300, validator),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ana");
    stage.kind(DomEventKind::Blur);
    let _ = take(&asked);
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "s");
    drop(stage);
    clock.advance(Duration::from_millis(400));
    assert!(asked.borrow().is_empty());
}

#[test]
fn the_wrappers_have_the_same_validators() {
    // The number field judges its text as typed.
    let mut stage = Stage::new(Box::new(
        Md3NumberField::new("Amount", 3.0)
            .with_validator(|text| (text == "13").then(|| "Unlucky".to_owned())),
    ));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::KeyDown {
        key_code: vk::A,
        shift: false,
        ctrl: true,
        alt: false,
    });
    type_text(&mut stage, "13");
    stage.kind(DomEventKind::Blur);
    let number = stage
        .root
        .as_any()
        .downcast_ref::<Md3NumberField>()
        .unwrap();
    assert_eq!(number.error(), Some("Unlucky"));

    // The autocomplete judges the text of its field.
    let (asked, validator) = recording();
    let mut stage = Stage::new(Box::new(
        Md3Autocomplete::new("City").with_async_validator(0, validator),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "Rio");
    stage.kind(DomEventKind::Blur);
    let auto = stage
        .root
        .as_any()
        .downcast_ref::<Md3Autocomplete>()
        .unwrap();
    assert!(auto.is_validating());
    assert!(stage.node().busy);
    let (text, responder) = take(&asked);
    assert_eq!(text, "Rio");
    responder.respond(Some("Not served".to_owned()));
    stage.frame();
    let auto = stage
        .root
        .as_any()
        .downcast_ref::<Md3Autocomplete>()
        .unwrap();
    assert_eq!(auto.error(), Some("Not served"));
    assert!(!auto.is_validating());
}

/// Audit steps: an asynchronous validator, Enter (the submit is held), then
/// the focus leaves with the text unchanged. The run goes on (no second
/// run), the held submit is kept, and `on_submit` fires with the answer.
/// The delay is in milliseconds as a `u64`, like `with_delay_ms`.
#[test]
fn a_blur_after_enter_keeps_the_held_submit() {
    let (asked, validator) = recording();
    let submitted = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen = submitted.clone();
    let delay_ms: u64 = 250;
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("User")
            .with_async_validator(delay_ms, validator)
            .with_on_submit(move |text| seen.borrow_mut().push(text.to_owned())),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ana");
    stage.press_key(vk::Enter);
    assert!(field(&stage).is_validating());
    stage.kind(DomEventKind::Blur);
    stage.frame();
    assert_eq!(
        asked.borrow().len(),
        1,
        "the blur did not start another run"
    );
    let (text, responder) = take(&asked);
    assert_eq!(text, "ana");
    assert!(responder.is_current(), "the answer is still awaited");
    responder.respond(None);
    stage.frame();
    assert_eq!(*submitted.borrow(), ["ana"], "the held submit goes on");
}
