//! `with_autofocus(true)` on the focusable leaf controls: the first layout
//! after mount requests the keyboard focus, once.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_controls::actions::{ButtonVariant, Md3Button, Md3Fab};
use iron_controls::icon_button::Md3IconButton;
use iron_controls::selection::{CheckState, Md3Checkbox, Md3Chip, Md3Switch};
use iron_engine_core::core::interaction::{take_deferred_focus_request, InteractionManager};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::testing::render;
use md3_icons::Md3IconPaths;

/// Lays out `root`, then lets `manager` apply the focus requests.
fn frame(root: &mut Box<dyn Widget>, manager: &mut InteractionManager) {
    let frame = render(root, &ThemeManager::default());
    manager.reconcile_keyboard_focus(root, &frame.hits, &frame.boxes);
}

#[test]
fn the_marked_control_takes_focus_once_after_its_first_layout() {
    let _ = take_deferred_focus_request();
    let first = Md3Button::new("Cancel", ButtonVariant::Text);
    let first_id = first.id();
    let second = Md3Button::new("Save", ButtonVariant::Filled).with_autofocus(true);
    let second_id = second.id();
    assert!(second.has_autofocus());
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::row().with_child(first).with_child(second));
    let mut manager = InteractionManager::new();
    frame(&mut root, &mut manager);
    assert_eq!(manager.focused_widget, Some(second_id));

    // The user moves on: later layouts do not take the focus back.
    let boxes = render(&mut root, &ThemeManager::default()).boxes;
    manager.set_keyboard_focus(Some(first_id), &mut root, &boxes);
    frame(&mut root, &mut manager);
    frame(&mut root, &mut manager);
    assert_eq!(manager.focused_widget, Some(first_id));
}

#[test]
fn without_the_mark_no_focus_is_requested() {
    let _ = take_deferred_focus_request();
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::row()
            .with_child(Md3Button::new("a", ButtonVariant::Filled).with_autofocus(false))
            .with_child(Md3Switch::new(false)),
    );
    let mut manager = InteractionManager::new();
    frame(&mut root, &mut manager);
    assert_eq!(manager.focused_widget, None);
}

#[test]
fn a_disabled_control_gives_the_request_up() {
    let _ = take_deferred_focus_request();
    let mut root: Box<dyn Widget> = Box::new(
        Md3Button::new("a", ButtonVariant::Filled)
            .with_disabled(true)
            .with_autofocus(true),
    );
    let mut manager = InteractionManager::new();
    frame(&mut root, &mut manager);
    assert_eq!(manager.focused_widget, None);
}

/// Every control of this crate that takes the mark, alone in a window.
#[test]
fn every_focusable_leaf_control_takes_the_mark() {
    let controls: Vec<Box<dyn Widget>> = vec![
        Box::new(Md3Button::new("Save", ButtonVariant::Filled).with_autofocus(true)),
        Box::new(Md3IconButton::new(Md3IconPaths::ADD, "Add").with_autofocus(true)),
        Box::new(Md3Fab::regular(Md3IconPaths::ADD, "New").with_autofocus(true)),
        Box::new(
            Md3Switch::new(false)
                .with_label("Wi-Fi")
                .with_autofocus(true),
        ),
        Box::new(
            Md3Checkbox::new(CheckState::Unchecked)
                .with_label("Agree")
                .with_autofocus(true),
        ),
        Box::new(Md3Chip::filter("Vegan").with_autofocus(true)),
    ];
    for control in controls {
        let _ = take_deferred_focus_request();
        let id: WidgetId = control.id();
        assert!(control.autofocus_target().is_some());
        let mut root: Box<dyn Widget> = Box::new(
            FlexContainer::row()
                .with_child(Md3Button::new("Other", ButtonVariant::Text))
                .with_child_box(control),
        );
        let mut manager = InteractionManager::new();
        frame(&mut root, &mut manager);
        assert_eq!(manager.focused_widget, Some(id));
    }
}

/// A button that asks for the focus at its first layout, as a control in a
/// window that just opened does, while it cannot take it yet (disabled
/// until the window's content is ready).
#[derive(Debug)]
struct AskAtFirstLayout {
    inner: Md3Button,
    asked: bool,
}

impl Widget for AskAtFirstLayout {
    iron_engine_core::delegate_widget! {
        inner;
        fn layout(
            &mut self,
            engine: &mut iron_engine_core::layout::engine::LayoutEngine,
            ctx: &iron_engine_core::css::values::CssContext,
        ) -> iron_engine_core::layout::NodeId {
            if !self.asked {
                self.asked = true;
                iron_engine_core::core::interaction::request_focus_after_layout(self.inner.id());
            }
            self.inner.laid_out(engine, ctx)
        }
    }
}

/// Two windows: the request of a control in the secondary window survives
/// the main window's layouts (which do not hold the target) and presses,
/// and the control takes the focus once it can.
#[test]
fn a_request_in_a_secondary_window_survives_the_main_windows_layouts() {
    use iron_engine_core::core::graph::{Owner, Signal};
    let _ = take_deferred_focus_request();
    let owner = Owner::new();
    let disabled = Signal::new_in(&owner, true);
    let save = Md3Button::new("Save", ButtonVariant::Filled).with_disabled(disabled);
    let save_id = save.id();
    let mut secondary: Box<dyn Widget> =
        Box::new(FlexContainer::row().with_child(AskAtFirstLayout {
            inner: save,
            asked: false,
        }));
    let mut secondary_manager = InteractionManager::new();
    let other = Md3Button::new("Other", ButtonVariant::Text);
    let other_id = other.id();
    let mut main: Box<dyn Widget> = Box::new(FlexContainer::row().with_child(other));
    let mut main_manager = InteractionManager::new();

    frame(&mut secondary, &mut secondary_manager);
    assert_eq!(secondary_manager.focused_widget, None, "not focusable yet");
    // The main window animates: many layouts without the target.
    for _ in 0..10 {
        frame(&mut main, &mut main_manager);
    }
    // A press in the main window is not a choice made in the secondary one.
    let frame_main = render(&mut main, &ThemeManager::default());
    let rect = frame_main.boxes[&other_id];
    let (x, y) = (rect.x + 4.0, rect.y + 4.0);
    main_manager.on_pointer_down(
        iron_engine_core::core::coords::LogicalPoint::new(x, y),
        0,
        &frame_main.hits,
        &mut main,
        &frame_main.boxes,
    );
    assert_eq!(main_manager.focused_widget, Some(other_id));
    assert!(
        iron_engine_core::core::interaction::pending_focus_request().is_some(),
        "the secondary window's request is still pending"
    );

    disabled.set(false);
    iron_engine_core::core::widget::tick_child(secondary.as_mut(), 0.016);
    frame(&mut secondary, &mut secondary_manager);
    assert_eq!(secondary_manager.focused_widget, Some(save_id));
}
