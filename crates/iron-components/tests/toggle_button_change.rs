//! `Md3ToggleButton`: `with_on_change` once per user toggle, never on a
//! programmatic change nor on a signal change; `with_selected` two-way with
//! a writable signal.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::cell::RefCell;
use std::rc::Rc;

use iron_components::widgets::{Md3ToggleButton, ToggleButtonVariant};
use iron_engine_core::core::graph::{Owner, Signal};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, Widget};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::testing::render;

fn mounted(button: Md3ToggleButton) -> (Box<dyn Widget>, LayoutRect) {
    let id = button.id();
    let mut root: Box<dyn Widget> = Box::new(button);
    let frame = render(&mut root, &ThemeManager::default());
    let rect = *frame.boxes.get(&id).expect("laid out");
    (root, rect)
}

fn click(root: &mut Box<dyn Widget>, rect: LayoutRect) {
    let (x, y) = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
    root.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
    root.handle_event(&DomEvent::pointer_up(x, y, 0), rect);
    root.handle_event(&DomEvent::click(x, y), rect);
}

fn button(root: &mut Box<dyn Widget>) -> &mut Md3ToggleButton {
    root.as_any_mut()
        .downcast_mut::<Md3ToggleButton>()
        .expect("toggle button")
}

#[test]
fn on_change_fires_once_per_user_toggle() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seen);
    let (mut root, rect) = mounted(
        Md3ToggleButton::new("Bold", ToggleButtonVariant::Outlined)
            .with_on_change(move |on| sink.borrow_mut().push(on)),
    );
    click(&mut root, rect);
    root.handle_event(
        &DomEvent::new(DomEventKind::KeyDown {
            key_code: vk::Enter,
            shift: false,
            ctrl: false,
            alt: false,
        }),
        rect,
    );
    assert_eq!(*seen.borrow(), [true, false]);
    button(&mut root).set_selected(true);
    assert_eq!(*seen.borrow(), [true, false], "a programmatic change");
}

#[test]
fn with_selected_is_two_way_with_a_signal() {
    let owner = Owner::new();
    let bold = Signal::new_in(&owner, false);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seen);
    let (mut root, rect) = mounted(
        Md3ToggleButton::new("Bold", ToggleButtonVariant::Tonal)
            .with_selected(bold)
            .with_on_change(move |on| sink.borrow_mut().push((on, bold.get_untracked()))),
    );
    click(&mut root, rect);
    assert!(bold.get_untracked(), "the user toggle is written back");
    assert_eq!(
        *seen.borrow(),
        [(true, true)],
        "written before the callback"
    );

    bold.set(false);
    for _ in 0..10 {
        tick_child(root.as_mut(), 0.016);
    }
    assert!(
        !button(&mut root).is_selected(),
        "the button follows the signal"
    );
    assert_eq!(seen.borrow().len(), 1, "no callback for a signal change");

    button(&mut root).set_selected(true);
    assert!(
        bold.get_untracked(),
        "a programmatic change writes the signal"
    );
    assert_eq!(seen.borrow().len(), 1);
}

#[test]
fn with_selected_takes_a_plain_bool() {
    assert!(Md3ToggleButton::new("a", ToggleButtonVariant::Filled)
        .with_selected(true)
        .is_selected());
}
