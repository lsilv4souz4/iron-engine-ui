//! Error, required and loading on the controls: the same names, the same
//! look and the same answers to assistive technology on every one, from one
//! implementation in the kit.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_controls::actions::{ButtonVariant, Md3Button, Md3Fab};
use iron_controls::autocomplete::Md3Autocomplete;
use iron_controls::icon_button::Md3IconButton;
use iron_controls::inputs::{Md3Select, Md3TextField};
use iron_controls::number_field::Md3NumberField;
use iron_controls::selection::{CheckState, Md3Checkbox, Md3Switch};
use iron_engine_core::core::graph::{Owner, Signal};
use iron_engine_core::js::events::DomEventKind;

mod support {
    pub mod status_contract;
}
use support::status_contract::{
    error_color, keeps_the_loading_contract, keeps_the_status_contract,
    loading_rests_with_reduced_motion, LoadingSubject, Stage, StatusSubject,
};

const ICON: &str = "M0 0h24v24H0z";

fn fields() -> Vec<StatusSubject> {
    vec![
        status_subject!(
            "text field", Md3TextField, Md3TextField::new("Name"),
            color true, message true, marker true
        ),
        status_subject!(
            "number field", Md3NumberField, Md3NumberField::new("Amount", 3.0),
            color true, message true, marker true
        ),
        status_subject!(
            "autocomplete", Md3Autocomplete, Md3Autocomplete::new("City"),
            color true, message true, marker true
        ),
        status_subject!(
            "select", Md3Select, Md3Select::new("Size", ["Small", "Large"]),
            color true, message true, marker true
        ),
        status_subject!(
            "checkbox", Md3Checkbox,
            Md3Checkbox::new(CheckState::Unchecked).with_label("Accept"),
            color true, message false, marker false
        ),
        status_subject!(
            "switch", Md3Switch, Md3Switch::new(false),
            color true, message false, marker false
        ),
    ]
}

#[test]
fn every_field_keeps_the_status_contract() {
    for subject in fields() {
        keeps_the_status_contract(&subject);
    }
}

fn actions() -> Vec<LoadingSubject> {
    vec![
        loading_subject!(
            "button",
            Md3Button,
            |count: std::rc::Rc<std::cell::Cell<u32>>| {
                Md3Button::new("Save", ButtonVariant::Filled)
                    .with_on_click(move || count.set(count.get() + 1))
            },
            at(0.5, 0.5)
        ),
        loading_subject!(
            "button with icon",
            Md3Button,
            |count: std::rc::Rc<std::cell::Cell<u32>>| {
                Md3Button::new("Save", ButtonVariant::Outlined)
                    .with_icon(ICON)
                    .with_on_click(move || count.set(count.get() + 1))
            },
            at(0.5, 0.5)
        ),
        loading_subject!(
            "icon button",
            Md3IconButton,
            |count: std::rc::Rc<std::cell::Cell<u32>>| {
                Md3IconButton::new(ICON, "Refresh")
                    .with_on_click(move || count.set(count.get() + 1))
            },
            at(0.5, 0.5)
        ),
        loading_subject!(
            "fab",
            Md3Fab,
            |count: std::rc::Rc<std::cell::Cell<u32>>| {
                Md3Fab::regular(ICON, "Add").with_on_click(move || count.set(count.get() + 1))
            },
            at(0.5, 0.5)
        ),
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

/// The room a loading control takes: with a leading icon nothing changes
/// (the spinner takes the icon's place); with the label alone it is 10 dp
/// more (one 26 dp slot, less the 16 dp of padding a label with an icon
/// gives back), never more than the slot.
#[test]
fn the_loading_width_rule() {
    use iron_controls::widget_kit::label_icons::LabelIcons;
    let room = |icons: LabelIcons| icons.padding() * 2.0 + icons.space();
    let alone = LabelIcons {
        leading: None,
        trailing: None,
    };
    let with_icon = LabelIcons {
        leading: Some(ICON),
        trailing: None,
    };
    assert_eq!(room(with_icon.with_spinner_room()), room(with_icon));
    assert_eq!(room(alone.with_spinner_room()) - room(alone), 10.0);
    assert_eq!(alone.with_spinner_room().leading_space(), 26.0);
}

fn type_text(stage: &mut Stage, text: &str) {
    stage.kind(DomEventKind::TextInput(text.to_owned()));
}

/// The app's error and the field's own validation are two sources: typing
/// (which re-validates) never erases what the app set.
#[test]
fn the_app_error_survives_typing_and_validation() {
    let mut stage = Stage::new(Box::new(
        Md3TextField::new("E-mail").with_error(Some("Already registered".to_owned())),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ana@example.com");
    stage.kind(DomEventKind::Blur);
    let painted = stage.frame();
    let field = stage.root.as_any().downcast_ref::<Md3TextField>().unwrap();
    assert_eq!(field.error(), Some("Already registered"));
    assert_eq!(field.validation_error(), None);
    assert_eq!(
        painted.text_color("Already registered"),
        Some(error_color(&stage.theme))
    );

    // The validation has its own message; the app's shows first, and
    // clearing the app's uncovers the validation's.
    let mut stage = Stage::new(Box::new(Md3TextField::new("Name").with_required(true)));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    let field = stage.root.as_any().downcast_ref::<Md3TextField>().unwrap();
    assert_eq!(field.error(), Some("Fill in this field"));
    assert!(stage.frame().shows("Fill in this field"));
    let field = stage
        .root
        .as_any_mut()
        .downcast_mut::<Md3TextField>()
        .unwrap();
    field.set_error(Some("Server refused".to_owned()));
    assert_eq!(field.error(), Some("Server refused"));
    assert_eq!(field.validation_error(), Some("Fill in this field"));
    field.set_error(None);
    assert_eq!(field.error(), Some("Fill in this field"));
    assert!(field.is_invalid());
    // Filling the field in clears the validation's.
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "Ana");
    stage.kind(DomEventKind::Blur);
    let field = stage.root.as_any().downcast_ref::<Md3TextField>().unwrap();
    assert_eq!(field.error(), None);
    assert!(!field.is_invalid());
}

/// The required message follows the language of the layout.
#[test]
fn the_required_message_is_localized() {
    use iron_engine_core::locale::{Locale, UiStrings};
    for locale in [Locale::PtBr, Locale::DeDe, Locale::JaJp] {
        let strings = UiStrings::of(locale);
        assert_ne!(strings.field_required, "Fill in this field", "{locale:?}");
        assert_ne!(
            strings.field_invalid_email,
            UiStrings::of(Locale::EnUs).field_invalid_email,
            "{locale:?}"
        );
    }
}

/// The supporting text is one reactive property; the error takes its line.
#[test]
fn the_supporting_text_is_reactive_and_yields_to_the_error() {
    let owner = Owner::new();
    let help = Signal::new_in(&owner, "Two words".to_owned());
    let mut stage = Stage::new(Box::new(
        Md3Select::new("Size", ["Small", "Large"]).with_supporting_text(help),
    ));
    assert!(stage.frame().shows("Two words"));
    assert_eq!(stage.node().description.as_deref(), Some("Two words"));
    help.set("Three words now".to_owned());
    assert!(stage.frame().shows("Three words now"));
    let select = stage.root.as_any_mut().downcast_mut::<Md3Select>().unwrap();
    select.set_error(Some("Pick one".to_owned()));
    let painted = stage.frame();
    assert!(painted.shows("Pick one") && !painted.shows("Three words now"));
}

fn text_field(stage: &Stage) -> &Md3TextField {
    stage.root.as_any().downcast_ref::<Md3TextField>().unwrap()
}

/// The required error belongs to the required flag: making the field
/// optional, by the setter or by the bound signal, clears it. Another
/// validation error stays.
#[test]
fn an_optional_field_drops_the_required_error() {
    let mut stage = Stage::new(Box::new(Md3TextField::new("Name").with_required(true)));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    assert_eq!(text_field(&stage).error(), Some("Fill in this field"));
    stage
        .root
        .as_any_mut()
        .downcast_mut::<Md3TextField>()
        .unwrap()
        .set_required(false);
    let painted = stage.frame();
    assert_eq!(text_field(&stage).error(), None);
    assert!(!text_field(&stage).is_invalid());
    assert!(text_field(&stage).validity().valid());
    assert!(!painted.shows("Fill in this field"));

    let owner = Owner::new();
    let required = Signal::new_in(&owner, true);
    let mut stage = Stage::new(Box::new(Md3TextField::new("Name").with_required(required)));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    assert_eq!(text_field(&stage).error(), Some("Fill in this field"));
    required.set(false);
    let painted = stage.frame();
    assert_eq!(text_field(&stage).error(), None);
    assert!(!text_field(&stage).is_invalid());
    assert!(text_field(&stage).validity().valid());
    assert!(!painted.shows("Fill in this field"));
    // Required again: nothing shows until the field is checked again.
    required.set(true);
    stage.frame();
    assert!(!text_field(&stage).is_invalid());

    let mut stage = Stage::new(Box::new(
        Md3TextField::new("Code")
            .with_required(true)
            .with_pattern(r"\d{3}", "Three digits")
            .unwrap(),
    ));
    stage.kind(DomEventKind::Focus);
    type_text(&mut stage, "ab");
    stage.kind(DomEventKind::Blur);
    assert_eq!(text_field(&stage).error(), Some("Three digits"));
    stage
        .root
        .as_any_mut()
        .downcast_mut::<Md3TextField>()
        .unwrap()
        .set_required(false);
    stage.frame();
    assert_eq!(text_field(&stage).error(), Some("Three digits"));
}

/// A required number whose text is deleted is invalid while empty; the blur
/// restores the number, and with it a valid field.
#[test]
fn a_required_number_restored_on_blur_is_valid() {
    use iron_engine_core::core::keyboard::vk;
    let mut stage = Stage::new(Box::new(
        Md3NumberField::new("Amount", 3.0).with_required(true),
    ));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::KeyDown {
        key_code: vk::A,
        shift: false,
        ctrl: true,
        alt: false,
    });
    stage.press_key(vk::Backspace);
    let number = |stage: &Stage| {
        let field = stage
            .root
            .as_any()
            .downcast_ref::<Md3NumberField>()
            .unwrap();
        (field.is_invalid(), field.error().map(str::to_owned))
    };
    assert_eq!(
        number(&stage),
        (true, Some("Fill in this field".to_owned()))
    );
    stage.kind(DomEventKind::Blur);
    let painted = stage.frame();
    assert_eq!(number(&stage), (false, None));
    assert!(!painted.shows("Fill in this field"));
}

/// The field's own message and the one of the component that owns the field
/// are two slots: the owner clearing its own leaves the field's showing.
#[test]
fn the_owner_clearing_its_error_keeps_the_fields_own_message() {
    let mut stage = Stage::new(Box::new(Md3TextField::new("Name").with_required(true)));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    let field = stage
        .root
        .as_any_mut()
        .downcast_mut::<Md3TextField>()
        .unwrap();
    field.set_validation_error(None);
    assert_eq!(field.error(), Some("Fill in this field"));
    field.set_validation_error(Some("Not a date".to_owned()));
    assert_eq!(field.error(), Some("Not a date"));
    field.set_validation_error(None);
    assert_eq!(field.error(), Some("Fill in this field"));
    assert!(field.is_invalid());
    assert!(stage.frame().shows("Fill in this field"));
}

/// A loading control asks for frames while its spinner may turn, also in a
/// frame where the clock did not move.
#[test]
fn a_loading_button_keeps_asking_for_frames_under_a_frozen_clock() {
    use iron_engine_core::core::widget::tick_child;
    let mut root: Box<dyn iron_engine_core::core::widget::Widget> =
        Box::new(Md3Button::new("Save", ButtonVariant::Filled).with_loading(true));
    assert!(tick_child(root.as_mut(), 0.016));
    assert!(
        tick_child(root.as_mut(), 0.0),
        "a frame with dt 0 stopped it"
    );
    assert!(!root.tick_idle());
    assert!(tick_child(root.as_mut(), 0.016));
}
