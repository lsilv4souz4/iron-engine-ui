//! Feedback requests of the components of this crate: the contract the
//! controls keep, applied to the ones that live here.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_components::widgets::{
    ButtonGroupItem, ButtonGroupVariant, Md3ButtonGroup, Md3OtpField, Md3RadioButton, Md3Rating,
    Md3SegmentedButton, Md3SelectableTile, Md3Slider, Md3SplitButton, Md3Tabs, Md3ToggleButton,
    SegmentedButtonMode, SegmentedButtonSegment, TabItem, TabsVariant, ToggleButtonVariant,
};
use iron_engine_core::core::feedback::FeedbackKind;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::DomEventKind;

mod support {
    #[path = "../../../iron-controls/tests/support/feedback_contract.rs"]
    pub mod feedback_contract;
    #[path = "../../../iron-controls/tests/support/interaction_contract.rs"]
    pub mod interaction_contract;
}
use support::feedback_contract::{
    a_key_asks, asked, code_asks_nothing, keeps_the_feedback_contract, FeedbackCase,
};
use support::interaction_contract::Bench;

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

fn segmented() -> Md3SegmentedButton {
    Md3SegmentedButton::new(
        "View",
        vec![
            SegmentedButtonSegment::new("Day"),
            SegmentedButtonSegment::new("Week"),
            SegmentedButtonSegment::new("Month"),
        ],
        SegmentedButtonMode::Single,
    )
    .unwrap()
    .with_selected_indices(vec![0])
}

fn tabs() -> Md3Tabs {
    Md3Tabs::new(
        "Sections",
        vec![
            TabItem::new("One"),
            TabItem::new("Two"),
            TabItem::new("Three"),
        ],
        TabsVariant::Primary,
    )
}

fn group() -> Md3ButtonGroup {
    Md3ButtonGroup::new(
        "Align",
        vec![
            ButtonGroupItem::text("Left"),
            ButtonGroupItem::text("Center"),
            ButtonGroupItem::text("Right"),
        ],
        ButtonGroupVariant::default(),
    )
}

/// Every single component with the kind one tap on its middle asks for.
fn components() -> Vec<FeedbackCase> {
    vec![
        case(
            "radio button",
            FeedbackKind::Toggle,
            || Md3RadioButton::new("One"),
            || Md3RadioButton::new("One").with_disabled(true),
        ),
        case(
            "toggle button",
            FeedbackKind::Toggle,
            || Md3ToggleButton::new("Bold", ToggleButtonVariant::default()),
            || Md3ToggleButton::new("Bold", ToggleButtonVariant::default()).with_disabled(true),
        ),
        case(
            "selectable tile",
            FeedbackKind::Toggle,
            || Md3SelectableTile::new("Plan"),
            || Md3SelectableTile::new("Plan").with_disabled(true),
        ),
        case(
            "segmented button",
            FeedbackKind::Selection,
            segmented,
            || segmented().with_disabled(true),
        ),
        case("tabs", FeedbackKind::Selection, tabs, || {
            tabs().with_disabled(true)
        }),
        case("button group", FeedbackKind::Tap, group, || {
            group().with_disabled(true)
        }),
        case(
            "rating",
            FeedbackKind::Selection,
            || Md3Rating::new("Stars", 0.0),
            || Md3Rating::new("Stars", 0.0).with_disabled(true),
        ),
    ]
}

#[test]
fn every_component_keeps_the_feedback_contract() {
    for case in components() {
        keeps_the_feedback_contract(&case);
    }
}

#[test]
fn each_part_of_a_split_button_is_a_tap() {
    let _ = asked();
    let mut bench = Bench::new(Box::new(Md3SplitButton::new("Send", "More ways to send")));
    // The middle of the box is the gap between the parts.
    bench.at.0 = bench.rect.x + bench.rect.width * 0.2;
    bench.tap();
    assert_eq!(asked(), [FeedbackKind::Tap], "the action");
    bench.at.0 = bench.rect.x + bench.rect.width - 8.0;
    bench.tap();
    assert_eq!(asked(), [FeedbackKind::Tap], "the menu");

    let mut bench = Bench::new(Box::new(
        Md3SplitButton::new("Send", "More ways to send").with_disabled(true),
    ));
    bench.at.0 = bench.rect.x + bench.rect.width * 0.2;
    bench.tap();
    bench.key(vk::Enter, false);
    assert_eq!(asked(), [], "disabled");
}

#[test]
fn a_change_from_code_asks_for_nothing() {
    code_asks_nothing("radio button", || {
        Md3RadioButton::new("One").set_selected(true);
    });
    code_asks_nothing("toggle button", || {
        Md3ToggleButton::new("Bold", ToggleButtonVariant::default()).set_selected(true);
    });
    code_asks_nothing("segmented button", || {
        assert_eq!(segmented().set_segment_selected(2, true), Ok(()));
    });
    code_asks_nothing("tabs", || tabs().select(2));
    code_asks_nothing("rating", || Md3Rating::new("Stars", 1.0).set_value(4.0));
    code_asks_nothing("slider", || {
        Md3Slider::new("Volume", 0.0, 10.0, 5.0)
            .with_steps(10)
            .set_value(10.0);
    });
    code_asks_nothing("button group", || {
        assert_eq!(group().set_selected_indices(&[1]), Ok(()));
    });
}

#[test]
fn the_slider_steps_and_stops_at_its_ends() {
    let slider = || Box::new(Md3Slider::new("Level", 0.0, 2.0, 1.0).with_steps(2));
    a_key_asks(
        "one step",
        slider(),
        &[vk::ArrowRight],
        &[FeedbackKind::Selection],
    );
    a_key_asks(
        "against the end",
        slider(),
        &[vk::ArrowRight, vk::ArrowRight, vk::ArrowRight],
        &[
            FeedbackKind::Selection,
            FeedbackKind::Limit,
            FeedbackKind::Limit,
        ],
    );
    a_key_asks(
        "against the start",
        slider(),
        &[vk::Home, vk::ArrowLeft],
        &[FeedbackKind::Selection, FeedbackKind::Limit],
    );
    a_key_asks(
        "disabled",
        Box::new(
            Md3Slider::new("Level", 0.0, 2.0, 1.0)
                .with_steps(2)
                .with_disabled(true),
        ),
        &[vk::ArrowRight, vk::End],
        &[],
    );
}

#[test]
fn a_drag_ticks_only_when_a_stepped_slider_changes_step() {
    let _ = asked();
    let mut bench = Bench::new(Box::new(
        Md3Slider::new("Level", 0.0, 4.0, 2.0).with_steps(4),
    ));
    let (x, y, w) = (bench.rect.x, bench.at.1, bench.rect.width);
    bench.send(iron_engine_core::js::events::DomEvent::pointer_down(
        x + w * 0.5,
        y,
        0,
    ));
    let _ = asked();
    for step in 0..20 {
        let at = x + w * (0.5 + 0.004 * step as f32);
        bench.send(iron_engine_core::js::events::DomEvent::pointer_move(at, y));
    }
    assert_eq!(asked(), [], "moving inside one step");
    bench.send(iron_engine_core::js::events::DomEvent::pointer_move(
        x + w * 0.76,
        y,
    ));
    bench.send(iron_engine_core::js::events::DomEvent::pointer_move(
        x + w * 0.77,
        y,
    ));
    assert_eq!(asked(), [FeedbackKind::Selection], "one step crossed");

    // A continuous slider is silent while dragged.
    let mut bench = Bench::new(Box::new(Md3Slider::new("Volume", 0.0, 1.0, 0.5)));
    let (x, y, w) = (bench.rect.x, bench.at.1, bench.rect.width);
    bench.send(iron_engine_core::js::events::DomEvent::pointer_down(
        x + w * 0.5,
        y,
        0,
    ));
    let _ = asked();
    for step in 0..20 {
        let at = x + w * (0.5 + 0.02 * step as f32);
        bench.send(iron_engine_core::js::events::DomEvent::pointer_move(at, y));
    }
    assert_eq!(asked(), [], "continuous drag");
}

#[test]
fn keys_move_the_selection_of_a_group_once_each() {
    a_key_asks(
        "tabs",
        Box::new(tabs()),
        &[vk::ArrowRight],
        &[FeedbackKind::Selection],
    );
    a_key_asks(
        "rating",
        Box::new(Md3Rating::new("Stars", 2.0)),
        &[vk::ArrowRight],
        &[FeedbackKind::Selection],
    );
}

#[test]
fn a_required_code_left_empty_is_an_error_once() {
    let _ = asked();
    let mut bench = Bench::new(Box::new(Md3OtpField::new(4).with_required(true)));
    bench.kind(DomEventKind::Focus);
    bench.kind(DomEventKind::Blur);
    assert_eq!(asked(), [FeedbackKind::Error]);
    bench.kind(DomEventKind::Focus);
    bench.kind(DomEventKind::Blur);
    assert_eq!(asked(), [], "already invalid: nothing new");
}
