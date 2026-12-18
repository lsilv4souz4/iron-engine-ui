//! Style by interaction state on the value and choice controls of this
//! crate (radio, rating, sliders, segmented button, button group, split
//! button, stepper): the contract every styled component keeps, and the
//! states and items each of them maps.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::button_group::{
    ButtonGroupItem, ButtonGroupSelection, ButtonGroupVariant, Md3ButtonGroup, Md3SplitButton,
};
use iron_components::widgets::radio::{Md3RadioButton, Md3RadioGroup, RadioGroupController};
use iron_components::widgets::range_slider::Md3RangeSlider;
use iron_components::widgets::rating::Md3Rating;
use iron_components::widgets::segmented_button::{
    Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment,
};
use iron_components::widgets::slider::Md3Slider;
use iron_components::widgets::stepper::{Md3Stepper, Step};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::app_style::{StateKind, StatePatch, StyleOverride, StyleSlot};
use md3_design::color::Argb;
use state_contract::{keeps_the_state_contract, linear, Make, Stage};

/// A color no component paints by itself.
const PROBE: Argb = Argb::from_rgb(1, 200, 99);
/// Height of a slider handle in the default theme.
const HANDLE_HEIGHT: f32 = md3_design::ComponentMetrics::MATERIAL3.slider.handle_height;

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
    .expect("three segments")
}

fn group(variant: ButtonGroupVariant) -> Md3ButtonGroup {
    Md3ButtonGroup::new(
        "Align",
        vec![
            ButtonGroupItem::text("Left"),
            ButtonGroupItem::text("Center"),
            ButtonGroupItem::text("Right"),
        ],
        variant,
    )
}

fn stepper() -> Md3Stepper {
    Md3Stepper::new(
        "Checkout",
        vec![
            Step::new("Cart"),
            Step::new("Address"),
            Step::new("Payment"),
        ],
    )
}

fn radio_group() -> Md3RadioGroup {
    Md3RadioGroup::new(
        "Size",
        ["Small", "Medium", "Large"],
        RadioGroupController::new(Some(0)),
    )
}

/// A theme with `patch` for `kind` on `slot`.
fn themed(slot: StyleSlot, kind: StateKind, patch: StatePatch) -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(slot, kind, patch);
    theme
}

/// The primitives of `stage` filled with the probe color.
fn probes(stage: &Stage, theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
    stage
        .paint_all(theme)
        .into_iter()
        .filter(|p| p.bg_color == linear(PROBE))
        .collect()
}

#[test]
fn every_styled_control_keeps_the_state_contract() {
    let cases: Vec<(&str, StyleSlot, Make)> = vec![
        (
            "radio button",
            StyleSlot::Radio,
            Box::new(|| Box::new(Md3RadioButton::new("Option"))),
        ),
        (
            "radio button selected",
            StyleSlot::Radio,
            Box::new(|| Box::new(Md3RadioButton::new("Option").with_selected(true))),
        ),
        (
            "radio group",
            StyleSlot::Radio,
            Box::new(|| Box::new(radio_group())),
        ),
        (
            "rating",
            StyleSlot::Rating,
            Box::new(|| Box::new(Md3Rating::new("Quality", 3.0))),
        ),
        (
            "slider",
            StyleSlot::Slider,
            Box::new(|| Box::new(Md3Slider::new("Volume", 0.0, 100.0, 40.0))),
        ),
        (
            "slider with steps",
            StyleSlot::Slider,
            Box::new(|| Box::new(Md3Slider::new("Volume", 0.0, 100.0, 40.0).with_steps(4))),
        ),
        (
            "range slider",
            StyleSlot::Slider,
            Box::new(|| Box::new(Md3RangeSlider::new("Price", 0.0, 100.0, (20.0, 80.0)))),
        ),
        (
            "segmented button",
            StyleSlot::SegmentedButton,
            Box::new(|| Box::new(segmented())),
        ),
        (
            "segmented button selected",
            StyleSlot::SegmentedButton,
            Box::new(|| Box::new(segmented().with_selected_indices(vec![0]))),
        ),
        (
            "button group",
            StyleSlot::ButtonGroup,
            Box::new(|| Box::new(group(ButtonGroupVariant::Standard))),
        ),
        (
            "button group connected selected",
            StyleSlot::ButtonGroup,
            Box::new(|| {
                Box::new(
                    group(ButtonGroupVariant::Connected)
                        .with_selection(ButtonGroupSelection::Single)
                        .with_selected_indices(vec![0]),
                )
            }),
        ),
        (
            "split button",
            StyleSlot::SplitButton,
            Box::new(|| Box::new(Md3SplitButton::new("Save", "More save options"))),
        ),
        (
            "stepper",
            StyleSlot::StepperStep,
            Box::new(|| Box::new(stepper())),
        ),
    ];
    for (name, slot, make) in &cases {
        keeps_the_state_contract(name, *slot, make.as_ref());
    }
}

#[test]
fn a_hover_style_shows_only_on_the_hovered_item() {
    let hover = StatePatch::NONE.fill_color(PROBE);

    // Segmented button: the third segment.
    let theme = themed(StyleSlot::SegmentedButton, StateKind::Hovered, hover);
    let mut stage = Stage::new(segmented(), &theme);
    let rect = stage.rect;
    assert!(probes(&stage, &theme).is_empty());
    stage.send(DomEvent::pointer_move(
        rect.x + rect.width * 5.0 / 6.0,
        rect.y + rect.height * 0.5,
    ));
    stage.settle();
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "segmented button");
    assert!(hit[0].bounds[0] > rect.x + rect.width * 0.5, "{:?}", hit[0]);

    // Button group: the last button.
    let theme = themed(StyleSlot::ButtonGroup, StateKind::Hovered, hover);
    let mut stage = Stage::new(group(ButtonGroupVariant::Connected), &theme);
    let rect = stage.rect;
    stage.send(DomEvent::pointer_move(
        rect.x + rect.width - 6.0,
        rect.y + rect.height * 0.5,
    ));
    stage.settle();
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "button group");
    assert!(hit[0].bounds[0] > rect.x + rect.width * 0.5, "{:?}", hit[0]);

    // Split button: the menu part.
    let theme = themed(StyleSlot::SplitButton, StateKind::Hovered, hover);
    let mut stage = Stage::new(Md3SplitButton::new("Save", "More save options"), &theme);
    let rect = stage.rect;
    stage.send(DomEvent::pointer_move(
        rect.x + rect.width - 6.0,
        rect.y + rect.height * 0.5,
    ));
    stage.settle();
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "split button");
    assert!(hit[0].bounds[0] > rect.x + rect.width * 0.5, "{:?}", hit[0]);

    // Radio group: the ring of the second option.
    let theme = themed(StyleSlot::Radio, StateKind::Hovered, hover);
    let mut stage = Stage::new(radio_group(), &theme);
    let rect = stage.rect;
    stage.send(DomEvent::pointer_move(
        rect.x + 8.0,
        rect.y + rect.height * 0.5,
    ));
    stage.settle();
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "radio group");
    let middle = rect.y + rect.height * 0.5;
    assert!(
        hit[0].bounds[1] < middle && hit[0].bounds[1] + hit[0].bounds[3] > middle,
        "{:?}",
        hit[0]
    );

    // Stepper: the circle of the second step.
    let theme = themed(StyleSlot::StepperStep, StateKind::Hovered, hover);
    let mut stage = Stage::new(stepper(), &theme);
    let rect = stage.rect;
    stage.send(DomEvent::pointer_move(
        rect.x + rect.width * 0.5,
        rect.y + 4.0,
    ));
    stage.settle();
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "stepper");
    let center = hit[0].bounds[0] + hit[0].bounds[2] * 0.5;
    assert!(
        (center - (rect.x + rect.width * 0.5)).abs() < 1.0,
        "{:?}",
        hit[0]
    );

    // Range slider: the thumb on the pointer's side of the track.
    let theme = themed(StyleSlot::Slider, StateKind::Hovered, hover);
    let mut stage = Stage::new(
        Md3RangeSlider::new("Price", 0.0, 100.0, (20.0, 80.0)),
        &theme,
    );
    let rect = stage.rect;
    stage.send(DomEvent::pointer_move(
        rect.x + rect.width - 6.0,
        rect.y + rect.height * 0.5,
    ));
    stage.settle();
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "range slider");
    assert!(hit[0].bounds[0] > rect.x + rect.width * 0.5, "{:?}", hit[0]);
    assert_eq!(hit[0].bounds[3], HANDLE_HEIGHT);
}

#[test]
fn a_selected_style_shows_on_the_selected_item_at_rest() {
    let selected = StatePatch::NONE.fill_color(PROBE);

    let theme = themed(StyleSlot::Radio, StateKind::Selected, selected);
    let stage = Stage::new(Md3RadioButton::new("Option").with_selected(true), &theme);
    assert_eq!(probes(&stage, &theme).len(), 1, "radio button on");
    let stage = Stage::new(Md3RadioButton::new("Option"), &theme);
    assert!(probes(&stage, &theme).is_empty(), "radio button off");
    let stage = Stage::new(radio_group(), &theme);
    assert_eq!(probes(&stage, &theme).len(), 1, "radio group");

    let theme = themed(StyleSlot::SegmentedButton, StateKind::Selected, selected);
    let stage = Stage::new(segmented().with_selected_indices(vec![1]), &theme);
    let rect = stage.rect;
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "segmented button");
    let center = hit[0].bounds[0] + hit[0].bounds[2] * 0.5;
    assert!(
        (center - (rect.x + rect.width * 0.5)).abs() < 2.0,
        "{:?}",
        hit[0]
    );

    let theme = themed(StyleSlot::ButtonGroup, StateKind::Selected, selected);
    let stage = Stage::new(
        group(ButtonGroupVariant::Standard)
            .with_selection(ButtonGroupSelection::Multi)
            .with_selected_indices(vec![0, 2]),
        &theme,
    );
    assert_eq!(probes(&stage, &theme).len(), 2, "button group");

    // The menu button of a split button is selected while its menu is open.
    let theme = themed(StyleSlot::SplitButton, StateKind::Selected, selected);
    let mut split = Md3SplitButton::new("Save", "More save options");
    split.set_expanded(true);
    let stage = Stage::new(split, &theme);
    let rect = stage.rect;
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "split button");
    assert!(hit[0].bounds[0] > rect.x + rect.width * 0.5, "{:?}", hit[0]);

    // The current step of a stepper.
    let theme = themed(StyleSlot::StepperStep, StateKind::Selected, selected);
    let stage = Stage::new(stepper(), &theme);
    let rect = stage.rect;
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "stepper");
    assert!(hit[0].bounds[0] < rect.x + rect.width / 3.0, "{:?}", hit[0]);
}

#[test]
fn a_step_with_an_error_takes_the_error_style() {
    let theme = themed(
        StyleSlot::StepperStep,
        StateKind::Error,
        StatePatch::NONE.fill_color(PROBE),
    );
    let stage = Stage::new(stepper(), &theme);
    assert!(probes(&stage, &theme).is_empty());
    let mut failed = stepper();
    failed.set_error(2, true);
    let stage = Stage::new(failed, &theme);
    let rect = stage.rect;
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1);
    assert!(
        hit[0].bounds[0] > rect.x + rect.width * 2.0 / 3.0,
        "{:?}",
        hit[0]
    );
}

#[test]
fn a_dragged_style_shows_on_the_handle_while_it_is_dragged() {
    let theme = themed(
        StyleSlot::Slider,
        StateKind::Dragged,
        StatePatch::NONE.fill_color(PROBE),
    );

    let mut stage = Stage::new(Md3Slider::new("Volume", 0.0, 100.0, 40.0), &theme);
    let rect = stage.rect;
    let (x, y) = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
    stage.send(DomEvent::pointer_move(x, y));
    stage.settle();
    assert!(probes(&stage, &theme).is_empty(), "hovered, not dragged");
    stage.send(DomEvent::pointer_down(x, y, 0));
    stage.settle();
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "slider");
    assert_eq!(hit[0].bounds[3], HANDLE_HEIGHT);
    stage.send(DomEvent::pointer_up(x, y, 0));
    stage.settle();
    assert!(probes(&stage, &theme).is_empty(), "released");

    // Range slider: only the thumb that was grabbed.
    let mut stage = Stage::new(
        Md3RangeSlider::new("Price", 0.0, 100.0, (20.0, 80.0)),
        &theme,
    );
    let rect = stage.rect;
    let (x, y) = (rect.x + rect.width * 0.25, rect.y + rect.height * 0.5);
    stage.send(DomEvent::pointer_down(x, y, 0));
    stage.settle();
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "range slider");
    assert!(hit[0].bounds[0] < rect.x + rect.width * 0.5, "{:?}", hit[0]);
    stage.send(DomEvent::pointer_up(x, y, 0));
    stage.settle();
    assert!(probes(&stage, &theme).is_empty(), "released");
}

#[test]
fn the_content_color_of_a_slider_state_is_the_active_track() {
    // A fill alone recolors the handle and leaves the active track alone.
    let plain = ThemeManager::default();
    let fill_only = themed(
        StyleSlot::Slider,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut a = Stage::new(Md3Slider::new("Volume", 0.0, 100.0, 40.0), &plain);
    let mut b = Stage::new(Md3Slider::new("Volume", 0.0, 100.0, 40.0), &fill_only);
    a.hover();
    b.hover();
    a.settle();
    b.settle();
    let (unstyled, styled) = (a.paint_all(&plain), b.paint_all(&fill_only));
    assert_eq!(unstyled.len(), styled.len());
    let changed: Vec<_> = unstyled
        .iter()
        .zip(&styled)
        .filter(|(u, s)| u.bg_color != s.bg_color)
        .collect();
    assert_eq!(changed.len(), 1, "only the handle changes");
    assert_eq!(changed[0].1.bg_color, linear(PROBE));

    // A content color goes to the active track, not to the handle.
    let content = themed(
        StyleSlot::Slider,
        StateKind::Hovered,
        StatePatch::NONE.content(PROBE),
    );
    let mut c = Stage::new(Md3Slider::new("Volume", 0.0, 100.0, 40.0), &content);
    c.hover();
    c.settle();
    let styled = c.paint_all(&content);
    let track: Vec<_> = styled
        .iter()
        .filter(|p| p.bg_color == linear(PROBE))
        .collect();
    assert!(
        !track.is_empty(),
        "the active track takes the content color"
    );
    assert!(
        track.iter().all(|p| p.bounds[3] < HANDLE_HEIGHT),
        "the handle keeps its color"
    );
}

#[test]
fn an_instance_style_applies_to_that_instance_only() {
    let theme = ThemeManager::default();
    let local = StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE));

    let mut styled = Stage::new(Md3Rating::new("Quality", 3.0).with_style(local), &theme);
    let mut plain = Stage::new(Md3Rating::new("Quality", 3.0), &theme);
    styled.hover();
    plain.hover();
    styled.settle();
    plain.settle();
    assert_eq!(probes(&styled, &theme).len(), 1, "rating");
    assert!(probes(&plain, &theme).is_empty());

    let mut styled = Stage::new(segmented().with_style(local), &theme);
    styled.hover();
    styled.settle();
    assert_eq!(probes(&styled, &theme).len(), 1, "segmented button");

    let mut styled = Stage::new(stepper().with_style(local), &theme);
    styled.hover();
    styled.settle();
    assert_eq!(probes(&styled, &theme).len(), 1, "stepper");
}

/// A pressed patch shows on the item under the press, and only there.
#[test]
fn a_pressed_style_shows_only_on_the_pressed_item() {
    let theme = themed(
        StyleSlot::SegmentedButton,
        StateKind::Pressed,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut stage = Stage::new(segmented(), &theme);
    let rect = stage.rect;
    stage.hover();
    stage.settle();
    assert!(probes(&stage, &theme).is_empty(), "hovered only");
    stage.press();
    stage.settle();
    let hit = probes(&stage, &theme);
    assert_eq!(hit.len(), 1, "one pressed segment");
    assert!(hit[0].bounds[0] < rect.x + rect.width / 3.0, "{:?}", hit[0]);
}

/// A disabled patch shows on every item of a disabled component, at rest,
/// and on none of an enabled one.
#[test]
fn a_disabled_style_shows_on_the_items_of_a_disabled_component() {
    let theme = themed(
        StyleSlot::SegmentedButton,
        StateKind::Disabled,
        StatePatch::NONE.fill_color(PROBE),
    );
    let enabled = Stage::new(segmented(), &theme);
    assert!(probes(&enabled, &theme).is_empty(), "enabled");
    let disabled = Stage::new(segmented().with_disabled(true), &theme);
    assert_eq!(probes(&disabled, &theme).len(), 3, "every disabled segment");
}
