//! Error, required and loading on the components of this crate: the same
//! contract the controls keep, from the same implementation in the kit.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::cell::Cell;
use std::rc::Rc;

use iron_components::widgets::{
    Md3ChipsField, Md3ColorField, Md3DateField, Md3DateRangeField, Md3OtpField, Md3PasswordField,
    Md3RadioGroup, Md3RangeSlider, Md3SegmentedButton, Md3Slider, Md3SplitButton, Md3TimeField,
    Md3ToggleButton, RadioGroupController, SegmentedButtonMode, SegmentedButtonSegment,
    ToggleButtonVariant,
};
use iron_engine_core::js::events::DomEventKind;
use md3_design::color::Argb;

mod support {
    #[path = "../../../iron-controls/tests/support/status_contract.rs"]
    pub mod status_contract;
}
use support::status_contract::{
    error_color, keeps_the_loading_contract, keeps_the_status_contract,
    loading_rests_with_reduced_motion, LoadingSubject, Stage, StatusSubject,
};

const ICON: &str = "M0 0h24v24H0z";

fn segmented() -> Md3SegmentedButton {
    Md3SegmentedButton::new(
        "View",
        vec![
            SegmentedButtonSegment::new("Day"),
            SegmentedButtonSegment::new("Week"),
        ],
        SegmentedButtonMode::Single,
    )
    .unwrap()
}

fn fields() -> Vec<StatusSubject> {
    vec![
        status_subject!(
            "password field", Md3PasswordField, Md3PasswordField::new("Password"),
            color true, message true, marker true
        ),
        status_subject!(
            "otp field", Md3OtpField, Md3OtpField::new(4),
            color true, message true, marker false
        ),
        status_subject!(
            "chips field", Md3ChipsField, Md3ChipsField::new("Tags"),
            color true, message true, marker true
        ),
        status_subject!(
            "radio group", Md3RadioGroup,
            Md3RadioGroup::new("Plan", ["Free", "Paid"], RadioGroupController::new(None)),
            color true, message true, marker false
        ),
        status_subject!(
            "segmented button", Md3SegmentedButton, segmented(),
            color true, message false, marker false
        ),
        status_subject!(
            "date field", Md3DateField, Md3DateField::new("Birth date"),
            color true, message true, marker true
        ),
        status_subject!(
            "time field", Md3TimeField, Md3TimeField::new("Start"),
            color true, message true, marker true
        ),
        status_subject!(
            "date range field", Md3DateRangeField, Md3DateRangeField::new("Stay"),
            color true, message true, marker true
        ),
        status_subject!(
            "color field", Md3ColorField,
            Md3ColorField::new("Accent", Argb::from_rgb(10, 120, 200)),
            color true, message true, marker true
        ),
    ]
}

#[test]
fn every_field_keeps_the_status_contract() {
    for subject in fields() {
        keeps_the_status_contract(&subject);
    }
}

/// A slider has no error colors and no line: the error reaches the style
/// state and assistive technology, and the pixels do not change.
#[test]
fn the_slider_reports_its_status_without_painting_it() {
    keeps_the_status_contract(&status_subject!(
        "slider", Md3Slider, Md3Slider::new("Volume", 0.0, 10.0, 4.0),
        color false, message false, marker false
    ));
}

/// The range slider keeps the same contract: no pixels, the status on the
/// group node (and on each thumb).
#[test]
fn the_range_slider_reports_its_status_without_painting_it() {
    keeps_the_status_contract(&status_subject!(
        "range slider", Md3RangeSlider, Md3RangeSlider::new("Price", 0.0, 10.0, (2.0, 8.0)),
        color false, message false, marker false
    ));
}

fn actions() -> Vec<LoadingSubject> {
    vec![
        loading_subject!(
            "toggle button",
            Md3ToggleButton,
            |count: Rc<Cell<u32>>| {
                Md3ToggleButton::new("Bold", ToggleButtonVariant::Outlined)
                    .with_on_change(move |_| count.set(count.get() + 1))
            },
            at(0.5, 0.5)
        ),
        loading_subject!(
            "split button",
            Md3SplitButton,
            |count: Rc<Cell<u32>>| {
                Md3SplitButton::new("Send", "More ways to send")
                    .with_icon(ICON)
                    .with_on_click(move || count.set(count.get() + 1))
            },
            at(0.2, 0.5)
        )
        .with_part(0),
    ]
}

#[test]
fn every_action_keeps_the_loading_contract() {
    for subject in actions() {
        keeps_the_loading_contract(&subject);
    }
}

#[test]
fn loading_is_a_static_arc_with_reduced_motion() {
    for subject in actions() {
        loading_rests_with_reduced_motion(&subject);
    }
}

fn date_field(stage: &Stage) -> &Md3DateField {
    stage.root.as_any().downcast_ref::<Md3DateField>().unwrap()
}

/// The date field's own "not a date" message is its validation: laying it
/// out again never overwrites the error the app set, and clearing the app's
/// error uncovers it.
#[test]
fn the_date_field_keeps_the_app_error() {
    let mut stage = Stage::new(Box::new(
        Md3DateField::new("Birth date").with_error(Some("Must be an adult".to_owned())),
    ));
    for _ in 0..3 {
        let painted = stage.frame();
        assert_eq!(date_field(&stage).error(), Some("Must be an adult"));
        assert_eq!(
            painted.text_color("Must be an adult"),
            Some(error_color(&stage.theme))
        );
    }
    // Text that is not a date: the field's own message waits behind the app's.
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::TextInput("zz".to_owned()));
    let painted = stage.frame();
    assert!(date_field(&stage).is_invalid());
    assert_eq!(date_field(&stage).error(), Some("Must be an adult"));
    assert!(painted.shows("Must be an adult"));
    stage
        .root
        .as_any_mut()
        .downcast_mut::<Md3DateField>()
        .unwrap()
        .set_error(None);
    let painted = stage.frame();
    let own = date_field(&stage).error().map(str::to_owned);
    assert!(own.is_some(), "the field's own message shows now");
    assert!(date_field(&stage).is_invalid());
    assert!(painted.shows(own.as_deref().unwrap()));
}

/// A required code or list of values left empty gets the localized message
/// when the focus leaves; filling it in clears the message.
#[test]
fn required_is_checked_when_the_focus_leaves() {
    let mut stage = Stage::new(Box::new(Md3OtpField::new(4).with_required(true)));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    let painted = stage.frame();
    let otp = stage.root.as_any().downcast_ref::<Md3OtpField>().unwrap();
    assert_eq!(otp.error(), Some("Fill in this field"));
    assert!(painted.shows("Fill in this field"));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::TextInput("7".to_owned()));
    let otp = stage.root.as_any().downcast_ref::<Md3OtpField>().unwrap();
    assert_eq!(otp.error(), None);

    let mut stage = Stage::new(Box::new(Md3ChipsField::new("Tags").with_required(true)));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    let chips = stage.root.as_any().downcast_ref::<Md3ChipsField>().unwrap();
    assert_eq!(chips.error(), Some("Fill in this field"));
    assert!(stage.frame().shows("Fill in this field"));
}

/// What a required picker field left empty shows after the focus left and
/// the field was laid out again: the error and whether it is invalid.
fn blurred_empty<W: iron_engine_core::core::widget::Widget + 'static>(
    field: W,
    read: fn(&W) -> (Option<String>, bool),
) -> ((Option<String>, bool), bool) {
    let mut stage = Stage::new(Box::new(field));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    // Each frame lays the field out again.
    stage.frame();
    let painted = stage.frame();
    let state = read(stage.root.as_any().downcast_ref::<W>().unwrap());
    (state, painted.shows("Fill in this field"))
}

/// The date, time and range fields own a text field and tell it "not a
/// date" through its owner slot. With nothing to tell, the layout leaves the
/// text field's own "fill in this field" as it is.
#[test]
fn a_required_picker_field_left_empty_keeps_the_required_message() {
    let required = ((Some("Fill in this field".to_owned()), true), true);
    assert_eq!(
        blurred_empty(Md3DateField::new("Birth date").with_required(true), |f| {
            (f.error().map(str::to_owned), f.is_invalid())
        }),
        required,
        "date field"
    );
    assert_eq!(
        blurred_empty(Md3TimeField::new("Start").with_required(true), |f| {
            (f.error().map(str::to_owned), f.is_invalid())
        }),
        required,
        "time field"
    );
    assert_eq!(
        blurred_empty(Md3DateRangeField::new("Stay").with_required(true), |f| {
            (f.error().map(str::to_owned), f.is_invalid())
        }),
        required,
        "date range field"
    );
}

/// The required error of the code field goes away when the field becomes
/// optional, by the setter or by the bound signal.
#[test]
fn an_optional_otp_field_drops_the_required_error() {
    use iron_engine_core::core::graph::{Owner, Signal};
    let otp = |stage: &Stage| {
        let otp = stage.root.as_any().downcast_ref::<Md3OtpField>().unwrap();
        (otp.error().map(str::to_owned), otp.is_invalid())
    };
    let mut stage = Stage::new(Box::new(Md3OtpField::new(4).with_required(true)));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    assert_eq!(otp(&stage), (Some("Fill in this field".to_owned()), true));
    stage
        .root
        .as_any_mut()
        .downcast_mut::<Md3OtpField>()
        .unwrap()
        .set_required(false);
    let painted = stage.frame();
    assert_eq!(otp(&stage), (None, false));
    assert!(!painted.shows("Fill in this field"));

    let owner = Owner::new();
    let required = Signal::new_in(&owner, true);
    let mut stage = Stage::new(Box::new(Md3OtpField::new(4).with_required(required)));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    assert_eq!(otp(&stage), (Some("Fill in this field".to_owned()), true));
    required.set(false);
    let painted = stage.frame();
    assert_eq!(otp(&stage), (None, false));
    assert!(!painted.shows("Fill in this field"));
}
