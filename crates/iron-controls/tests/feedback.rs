//! Feedback requests of the controls: one activation by the user asks for
//! exactly one request of the kind of the control; code, a disabled control
//! and a control at rest ask for none.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::time::Duration;

use iron_controls::actions::{ButtonVariant, Md3Button, Md3Fab};
use iron_controls::icon_button::Md3IconButton;
use iron_controls::inputs::{Md3Select, Md3TextField};
use iron_controls::interaction::Md3Interaction;
use iron_controls::list::{ListItem, Md3List};
use iron_controls::number_field::Md3NumberField;
use iron_controls::selection::{CheckState, Md3Checkbox, Md3Chip, Md3Switch};
use iron_controls::text::Md3Text;
use iron_engine_core::core::accessibility::AccessibilityRole;
use iron_engine_core::core::conductor::VirtualClock;
use iron_engine_core::core::feedback::FeedbackKind;
use iron_engine_core::core::graph::{Owner, Signal};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::{DomEvent, DomEventKind};

mod support {
    pub mod feedback_contract;
    pub mod interaction_contract;
}
use support::feedback_contract::{
    a_key_asks, asked, code_asks_nothing, keeps_the_feedback_contract, FeedbackCase,
};
use support::interaction_contract::Bench;

const ICON: &str = "M0 0h24v24H0z";

fn case<W: Widget + 'static>(
    name: &'static str,
    kind: FeedbackKind,
    make: fn() -> W,
    make_disabled: fn() -> W,
) -> FeedbackCase {
    FeedbackCase {
        name,
        kind,
        make: Box::new(move || Box::new(make())),
        make_disabled: Box::new(move || Box::new(make_disabled())),
    }
}

/// Every single control of the crate with the kind a tap on it asks for.
fn controls() -> Vec<FeedbackCase> {
    vec![
        case(
            "button",
            FeedbackKind::Tap,
            || Md3Button::new("Save", ButtonVariant::Filled),
            || Md3Button::new("Save", ButtonVariant::Filled).with_disabled(true),
        ),
        case(
            "loading button",
            FeedbackKind::Tap,
            || Md3Button::new("Save", ButtonVariant::Filled).with_loading(false),
            || Md3Button::new("Save", ButtonVariant::Filled).with_loading(true),
        ),
        case(
            "fab",
            FeedbackKind::Tap,
            || Md3Fab::regular(ICON, "Add"),
            || Md3Fab::regular(ICON, "Add").with_disabled(true),
        ),
        case(
            "icon button",
            FeedbackKind::Tap,
            || Md3IconButton::new(ICON, "Add"),
            || Md3IconButton::new(ICON, "Add").with_disabled(true),
        ),
        case(
            "toggleable icon button",
            FeedbackKind::Toggle,
            || Md3IconButton::new(ICON, "Favorite").toggleable(None),
            || {
                Md3IconButton::new(ICON, "Favorite")
                    .toggleable(None)
                    .with_disabled(true)
            },
        ),
        case(
            "assist chip",
            FeedbackKind::Tap,
            || Md3Chip::assist("Share"),
            || Md3Chip::assist("Share").with_disabled(true),
        ),
        case(
            "filter chip",
            FeedbackKind::Toggle,
            || Md3Chip::filter("Unread"),
            || Md3Chip::filter("Unread").with_disabled(true),
        ),
        case(
            "switch",
            FeedbackKind::Toggle,
            || Md3Switch::new(false),
            || Md3Switch::new(false).with_disabled(true),
        ),
        case(
            "checkbox",
            FeedbackKind::Toggle,
            || Md3Checkbox::new(CheckState::Unchecked),
            || Md3Checkbox::new(CheckState::Unchecked).with_disabled(true),
        ),
    ]
}

#[test]
fn every_control_keeps_the_feedback_contract() {
    for case in controls() {
        keeps_the_feedback_contract(&case);
    }
}

#[test]
fn enter_and_space_ask_once_and_a_held_key_asks_no_more() {
    for case in controls() {
        let clock = VirtualClock::new();
        let _time = clock.enter();
        let _ = asked();
        let mut bench = Bench::new((case.make)());
        bench.kind(DomEventKind::Focus);
        bench.key(vk::Enter, false);
        assert_eq!(asked(), [case.kind], "{}: Enter", case.name);
        bench.key(vk::Enter, true);
        bench.key(vk::Enter, true);
        assert_eq!(asked(), [], "{}: the key held", case.name);
        bench.key(vk::Space, false);
        assert_eq!(asked(), [case.kind], "{}: Space", case.name);
    }
}

#[test]
fn a_change_from_code_asks_for_nothing() {
    code_asks_nothing("switch", || {
        let mut switch = Md3Switch::new(false);
        switch.set_selected(true);
        switch.toggle();
    });
    code_asks_nothing("checkbox", || {
        let mut checkbox = Md3Checkbox::new(CheckState::Unchecked);
        checkbox.set_state(CheckState::Checked);
        checkbox.toggle();
    });
    code_asks_nothing("number field", || {
        let mut field = Md3NumberField::new("Quantity", 1.0).with_range(0.0, 2.0);
        field.set_value(2.0);
        field.step_by(1.0);
        field.step_by(-1.0);
    });
    code_asks_nothing("select", || {
        let mut select = Md3Select::new("Size", ["S", "M", "L"]);
        let _ = select.set_selected_index(Some(1));
    });
    code_asks_nothing("text field", || {
        let mut field = Md3TextField::new("Code")
            .with_max_length(2)
            .with_required(true);
        field.set_value("abcdef");
        field.set_value("");
    });
}

#[test]
fn a_bound_source_asks_for_nothing() {
    let owner = Owner::new();
    let on = Signal::new_in(&owner, false);
    let _ = asked();
    let mut bench = Bench::new(Box::new(Md3Switch::new(on)));
    bench.settle();
    on.set(true);
    bench.settle();
    assert_eq!(asked(), [], "the signal flipped the switch");
    bench.tap();
    assert_eq!(asked(), [FeedbackKind::Toggle], "the user did");
}

#[test]
fn a_long_press_asks_once_and_its_release_asks_for_no_tap() {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let _ = asked();
    let mut bench = Bench::new(Box::new(
        Md3Button::new("Save", ButtonVariant::Filled).with_on_long_press(|| {}),
    ));
    bench.hover();
    bench.down();
    clock.advance(Duration::from_millis(600));
    bench.step();
    assert_eq!(asked(), [FeedbackKind::LongPress]);
    clock.advance(Duration::from_millis(2000));
    bench.settle();
    bench.up();
    bench.click();
    assert_eq!(asked(), [], "the release of a long press is not a tap");
    bench.tap();
    assert_eq!(asked(), [FeedbackKind::Tap], "the next tap is");
}

#[test]
fn a_held_button_that_repeats_asks_once() {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let _ = asked();
    let mut bench = Bench::new(Box::new(
        Md3Button::new("More", ButtonVariant::Filled).with_repeat(true),
    ));
    bench.hover();
    bench.down();
    for _ in 0..10 {
        clock.advance(Duration::from_millis(100));
        bench.step();
    }
    bench.up();
    bench.click();
    assert_eq!(
        asked(),
        [],
        "the repeats are one hold, already felt as a press"
    );
    bench.tap();
    assert_eq!(asked(), [FeedbackKind::Tap]);
}

#[test]
fn the_number_field_steps_and_stops_at_its_ends() {
    let field = || Box::new(Md3NumberField::new("Quantity", 1.0).with_range(0.0, 2.0));
    a_key_asks(
        "one step up",
        field(),
        &[vk::ArrowUp],
        &[FeedbackKind::Selection],
    );
    a_key_asks(
        "up to the end and against it",
        field(),
        &[vk::ArrowUp, vk::ArrowUp, vk::ArrowUp],
        &[
            FeedbackKind::Selection,
            FeedbackKind::Limit,
            FeedbackKind::Limit,
        ],
    );
    a_key_asks(
        "down to the start and against it",
        field(),
        &[vk::ArrowDown, vk::ArrowDown],
        &[FeedbackKind::Selection, FeedbackKind::Limit],
    );
    a_key_asks(
        "End jumps, End again is the limit",
        field(),
        &[vk::End, vk::End],
        &[FeedbackKind::Selection, FeedbackKind::Limit],
    );
    a_key_asks(
        "no end, no limit",
        Box::new(Md3NumberField::new("Quantity", 1.0)),
        &[vk::ArrowUp, vk::ArrowUp],
        &[FeedbackKind::Selection, FeedbackKind::Selection],
    );
    a_key_asks(
        "disabled",
        Box::new(Md3NumberField::new("Quantity", 1.0).with_disabled(true)),
        &[vk::ArrowUp, vk::End],
        &[],
    );
}

fn typed(bench: &mut Bench, text: &str) {
    bench.kind(DomEventKind::TextInput(text.to_owned()));
}

#[test]
fn typing_into_a_full_field_is_the_limit() {
    let _ = asked();
    let mut bench = Bench::new(Box::new(Md3TextField::new("Code").with_max_length(2)));
    bench.kind(DomEventKind::Focus);
    typed(&mut bench, "a");
    typed(&mut bench, "b");
    assert_eq!(asked(), [], "typing up to the maximum");
    typed(&mut bench, "c");
    assert_eq!(asked(), [FeedbackKind::Limit]);
    typed(&mut bench, "d");
    assert_eq!(asked(), [FeedbackKind::Limit], "once per key refused");
}

#[test]
fn a_field_that_turns_invalid_when_left_or_submitted_is_an_error() {
    let _ = asked();
    let mut bench = Bench::new(Box::new(Md3TextField::new("Name").with_required(true)));
    bench.kind(DomEventKind::Focus);
    bench.kind(DomEventKind::Blur);
    assert_eq!(asked(), [FeedbackKind::Error], "left empty");
    bench.kind(DomEventKind::Focus);
    bench.kind(DomEventKind::Blur);
    assert_eq!(asked(), [], "already invalid: nothing new");

    let mut email = Md3TextField::new("E-mail");
    email.set_validate_as_email(true);
    let mut bench = Bench::new(Box::new(email));
    bench.kind(DomEventKind::Focus);
    typed(&mut bench, "not an address");
    let _ = asked();
    bench.key(vk::Enter, false);
    bench.key(vk::Enter, false);
    assert!(
        asked().len() <= 1,
        "submitting an invalid value asks at most once"
    );

    let mut bench = Bench::new(Box::new(Md3TextField::new("Name").with_required(true)));
    bench.kind(DomEventKind::Focus);
    typed(&mut bench, "Ana");
    bench.kind(DomEventKind::Blur);
    assert_eq!(asked(), [], "a valid value");
}

#[test]
fn a_list_item_is_a_tap() {
    let _ = asked();
    let items = vec![ListItem::new("Inbox"), ListItem::new("Sent")];
    let mut bench = Bench::new(Box::new(Md3List::new("Folders", items)));
    bench.kind(DomEventKind::Focus);
    bench.key(vk::Enter, false);
    assert_eq!(asked(), [FeedbackKind::Tap]);
}

#[test]
fn a_focusable_interaction_with_a_click_is_a_button_that_taps() {
    let _ = asked();
    let wrapper = Md3Interaction::new(Md3Text::new("Open"))
        .with_on_click(|| {})
        .with_focusable(true)
        .with_label("Open the report");
    assert_eq!(wrapper.label(), Some("Open the report"));
    let mut bench = Bench::new(Box::new(wrapper));
    let node = bench
        .root
        .accessibility_node(bench.rect)
        .expect("a focusable wrapper is a node");
    assert_eq!(node.role, AccessibilityRole::Button);
    assert_eq!(node.label.as_deref(), Some("Open the report"));
    assert!(node.is_focusable);
    bench.kind(DomEventKind::Focus);
    assert!(
        bench
            .root
            .accessibility_node(bench.rect)
            .is_some_and(|node| node.is_focused),
        "the wrapper has the focus"
    );
    bench.key(vk::Enter, false);
    assert_eq!(asked(), [FeedbackKind::Tap], "Enter");
    bench.click();
    assert_eq!(asked(), [FeedbackKind::Tap], "a click on plain content");

    // A control inside announces its own activation: the wrapper adds none.
    let mut bench = Bench::new(Box::new(
        Md3Interaction::new(Md3Button::new("Save", ButtonVariant::Filled)).with_on_click(|| {}),
    ));
    let inner = bench.root.children().first().map(|child| child.id());
    let at = bench.at;
    if let Some(id) = inner {
        let rect = bench.rect;
        bench
            .root
            .dispatch_event_to_target(id, &DomEvent::click(at.0, at.1), rect);
    }
    assert_eq!(asked(), [FeedbackKind::Tap], "one tap for one click");
}

#[test]
fn a_plain_interaction_stays_transparent_to_assistive_technology() {
    let wrapper = Md3Interaction::new(Md3Text::new("Open")).with_on_click(|| {});
    let bench = Bench::new(Box::new(wrapper));
    let node = bench.root.accessibility_node(bench.rect);
    assert!(
        node.is_none_or(|node| node.role != AccessibilityRole::Button),
        "no label and not focusable: the content speaks for itself"
    );
    let group = Md3Interaction::new(Md3Text::new("Card")).with_label("Summary");
    let bench = Bench::new(Box::new(group));
    let node = bench.root.accessibility_node(bench.rect).expect("named");
    assert_eq!(node.role, AccessibilityRole::Group);
    assert_eq!(node.label.as_deref(), Some("Summary"));
}
