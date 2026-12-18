//! Initial focus: `with_autofocus(true)` on the toggle and radio buttons, the
//! text field, the select and both sliders,
//! and the precedence `Md3Modal` gives a marked descendant over its
//! `InitialFocus` when it opens.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::widgets::{
    InitialFocus, Md3Modal, Md3RadioButton, Md3RangeSlider, Md3Select, Md3Slider, Md3TextField,
    Md3ToggleButton, ModalController, ToggleButtonVariant,
};
use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::text::Md3Text;
use iron_engine_core::core::interaction::{take_deferred_focus_request, InteractionManager};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::testing::render;

fn frame(root: &mut Box<dyn Widget>, manager: &mut InteractionManager) {
    let frame = render(root, &ThemeManager::default());
    manager.reconcile_keyboard_focus(root, &frame.hits, &frame.boxes);
}

#[test]
fn toggle_radio_field_select_and_sliders_take_the_mark() {
    let controls: Vec<Box<dyn Widget>> = vec![
        Box::new(Md3ToggleButton::new("Bold", ToggleButtonVariant::Outlined).with_autofocus(true)),
        Box::new(Md3RadioButton::new("Small").with_autofocus(true)),
        Box::new(Md3TextField::new("Name").with_autofocus(true)),
        Box::new(Md3Select::new("City", ["Lisboa", "Faro"]).with_autofocus(true)),
        Box::new(Md3Slider::new("Volume", 0.0, 100.0, 40.0).with_autofocus(true)),
        Box::new(Md3RangeSlider::new("Price", 0.0, 100.0, (20.0, 80.0)).with_autofocus(true)),
    ];
    for (i, control) in controls.into_iter().enumerate() {
        let _ = take_deferred_focus_request();
        // The control's own id, or the part that takes focus (the range
        // slider's first thumb).
        let id = control.autofocus_target().expect("marked");
        if i == 5 {
            assert_ne!(id, control.id(), "the range slider names its first thumb");
        }
        let mut root: Box<dyn Widget> = Box::new(
            FlexContainer::row()
                .with_child(Md3Button::new("Other", ButtonVariant::Text))
                .with_child_box(control),
        );
        let mut manager = InteractionManager::new();
        frame(&mut root, &mut manager);
        assert_eq!(manager.focused_widget, Some(id), "control {i}");
    }
}

/// A dialog with two actions, the second marked; `initial` as asked.
fn dialog(initial: InitialFocus) -> (Box<dyn Widget>, ModalController, WidgetId, WidgetId) {
    let cancel = Md3Button::new("Cancel", ButtonVariant::Text);
    let cancel_id = cancel.id();
    let save = Md3Button::new("Save", ButtonVariant::Filled).with_autofocus(true);
    let save_id = save.id();
    let controller = ModalController::new();
    let modal = Md3Modal::new(
        Md3Text::new("page"),
        FlexContainer::row().with_child(cancel).with_child(save),
        controller.clone(),
    )
    .with_initial_focus(initial)
    .with_animated_reveal(false);
    (Box::new(modal), controller, cancel_id, save_id)
}

#[test]
fn the_marked_descendant_wins_over_the_first_action() {
    let _ = take_deferred_focus_request();
    let (mut root, controller, cancel_id, save_id) = dialog(InitialFocus::FirstAction);
    let mut manager = InteractionManager::new();
    frame(&mut root, &mut manager);
    controller.open();
    frame(&mut root, &mut manager);
    assert_eq!(manager.focused_widget, Some(save_id), "not {cancel_id:?}");
}

#[test]
fn the_marked_descendant_wins_over_the_dialog_itself_and_on_every_open() {
    let _ = take_deferred_focus_request();
    let (mut root, controller, cancel_id, save_id) = dialog(InitialFocus::Dialog);
    let mut manager = InteractionManager::new();
    controller.open();
    frame(&mut root, &mut manager);
    assert_eq!(manager.focused_widget, Some(save_id));

    // The user moves to Cancel, closes, opens again: the mark wins again.
    let boxes = render(&mut root, &ThemeManager::default()).boxes;
    manager.set_keyboard_focus(Some(cancel_id), &mut root, &boxes);
    controller.close();
    frame(&mut root, &mut manager);
    frame(&mut root, &mut manager);
    controller.open();
    frame(&mut root, &mut manager);
    assert_eq!(manager.focused_widget, Some(save_id));
}

#[test]
fn without_a_mark_the_initial_focus_is_unchanged() {
    let _ = take_deferred_focus_request();
    let cancel = Md3Button::new("Cancel", ButtonVariant::Text);
    let cancel_id = cancel.id();
    let controller = ModalController::new();
    let mut root: Box<dyn Widget> = Box::new(
        Md3Modal::new(Md3Text::new("page"), cancel, controller.clone()).with_animated_reveal(false),
    );
    let mut manager = InteractionManager::new();
    controller.open();
    frame(&mut root, &mut manager);
    assert_eq!(manager.focused_widget, Some(cancel_id));
}

/// The fields that wrap a text field (number, password, autocomplete),
/// the text area, the code field and the chips field take the mark; the
/// focus goes to the part that types (the inner text field, the chips
/// field's inline input).
fn wrapping_fields() -> Vec<Box<dyn Widget>> {
    use iron_components::widgets::{
        Md3Autocomplete, Md3ChipsField, Md3ColorField, Md3DateField, Md3DateRangeField,
        Md3NumberField, Md3OtpField, Md3PasswordField, Md3TextArea, Md3TimeField,
    };
    vec![
        Box::new(Md3NumberField::new("Quantity", 1.0).with_autofocus(true)),
        Box::new(Md3PasswordField::new("Password").with_autofocus(true)),
        Box::new(Md3Autocomplete::new("City").with_autofocus(true)),
        Box::new(Md3TextArea::new("Notes").with_autofocus(true)),
        Box::new(Md3OtpField::new(4).with_autofocus(true)),
        Box::new(Md3ChipsField::new("Tags").with_autofocus(true)),
        Box::new(Md3DateField::new("Date").with_autofocus(true)),
        Box::new(Md3TimeField::new("Time").with_autofocus(true)),
        Box::new(Md3DateRangeField::new("Stay").with_autofocus(true)),
        Box::new(
            Md3ColorField::new("Accent", md3_design::color::Argb::from_rgb(10, 120, 200))
                .with_autofocus(true),
        ),
    ]
}

#[test]
fn the_wrapping_fields_take_the_mark() {
    for (i, control) in wrapping_fields().into_iter().enumerate() {
        let _ = take_deferred_focus_request();
        let id = control.autofocus_target().expect("marked");
        let mut root: Box<dyn Widget> = Box::new(
            FlexContainer::row()
                .with_child(Md3Button::new("Other", ButtonVariant::Text))
                .with_child_box(control),
        );
        let mut manager = InteractionManager::new();
        frame(&mut root, &mut manager);
        assert_eq!(manager.focused_widget, Some(id), "field {i}");
    }
}

#[test]
fn a_modal_gives_the_initial_focus_to_the_inner_target_of_a_wrapping_field() {
    for (i, control) in wrapping_fields().into_iter().enumerate() {
        let _ = take_deferred_focus_request();
        let id = control.autofocus_target().expect("marked");
        let cancel = Md3Button::new("Cancel", ButtonVariant::Text);
        let controller = ModalController::new();
        let mut root: Box<dyn Widget> = Box::new(
            Md3Modal::new(
                Md3Text::new("page"),
                FlexContainer::col()
                    .with_child(cancel)
                    .with_child_box(control),
                controller.clone(),
            )
            .with_initial_focus(InitialFocus::FirstAction)
            .with_animated_reveal(false),
        );
        let mut manager = InteractionManager::new();
        frame(&mut root, &mut manager);
        controller.open();
        frame(&mut root, &mut manager);
        assert_eq!(manager.focused_widget, Some(id), "field {i}");
    }
}

/// A range slider is not focusable itself (its thumbs are): the modal's
/// search takes its target, the first thumb, all the same.
#[test]
fn a_modal_gives_the_initial_focus_to_a_marked_range_slider() {
    let _ = take_deferred_focus_request();
    let cancel = Md3Button::new("Cancel", ButtonVariant::Text);
    let cancel_id = cancel.id();
    let range = Md3RangeSlider::new("Price", 0.0, 100.0, (20.0, 80.0)).with_autofocus(true);
    let thumb = range.autofocus_target().expect("marked");
    assert!(!range.is_focusable(), "only its thumbs focus");
    let controller = ModalController::new();
    let mut root: Box<dyn Widget> = Box::new(
        Md3Modal::new(
            Md3Text::new("page"),
            FlexContainer::col().with_child(cancel).with_child(range),
            controller.clone(),
        )
        .with_initial_focus(InitialFocus::FirstAction)
        .with_animated_reveal(false),
    );
    let mut manager = InteractionManager::new();
    frame(&mut root, &mut manager);
    controller.open();
    frame(&mut root, &mut manager);
    assert_eq!(manager.focused_widget, Some(thumb), "not {cancel_id:?}");
}
