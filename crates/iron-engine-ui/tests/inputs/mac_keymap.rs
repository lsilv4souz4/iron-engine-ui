//! B3: the macOS editing map reaches the text fields. Cmd+Backspace deletes
//! to the line start, Control+K (Emacs) deletes to the end, and the standard
//! map keeps Ctrl+Backspace as "delete word" elsewhere.

use iron_engine_ui::core::keyboard::{set_key_platform, KeyPlatform};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::js::events::{
    set_held_control, set_held_modifiers, DomEvent, DomEventKind, EventModifiers,
};
use iron_engine_ui::layout::engine::LayoutRect;
use iron_engine_ui::widgets::Md3TextField;
use std::cell::RefCell;
use std::rc::Rc;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 320.0, 48.0)
}

fn key(key_code: u32, ctrl: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code,
        shift: false,
        ctrl,
        alt: false,
    })
}

/// Field with `text`, focused, caret moved by `left` presses from the end;
/// returns it and the last value it reported.
fn field(text: &str, left: usize) -> (Md3TextField, Rc<RefCell<String>>) {
    let last = Rc::new(RefCell::new(text.to_owned()));
    let seen = last.clone();
    let mut field = Md3TextField::new("Nome")
        .with_value(text.to_owned())
        .with_on_change(move |v| *seen.borrow_mut() = v.to_owned());
    field.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
    field.handle_event(&key(35, false), rect()); // End
    for _ in 0..left {
        field.handle_event(&key(37, false), rect()); // Left
    }
    (field, last)
}

/// Keyboard state written by a test; dropping it puts back the defaults,
/// even when an assertion fails. The platform and the held modifiers are
/// thread-locals, and wasm runs every test on one thread.
#[must_use]
struct KeyState;

impl Drop for KeyState {
    fn drop(&mut self) {
        set_key_platform(KeyPlatform::Other);
        set_held_control(false);
        set_held_modifiers(EventModifiers::default());
    }
}

fn hold(platform: KeyPlatform, cmd: bool, control: bool) -> KeyState {
    set_key_platform(platform);
    set_held_control(control);
    set_held_modifiers(EventModifiers {
        ctrl: cmd,
        shift: false,
        alt: false,
    });
    KeyState
}

#[test]
fn mac_command_backspace_deletes_to_the_line_start() {
    let _keys = hold(KeyPlatform::Mac, true, false);
    let (mut f, value) = field("hello world", 5);
    f.handle_event(&key(8, true), rect());
    assert_eq!(value.borrow().as_str(), "world");
}

#[test]
fn mac_control_k_deletes_to_the_line_end() {
    let _keys = hold(KeyPlatform::Mac, false, true);
    let (mut f, value) = field("hello world", 6);
    f.handle_event(&key(75, true), rect());
    assert_eq!(value.borrow().as_str(), "hello");
}

#[test]
fn other_platforms_keep_ctrl_backspace_as_delete_word() {
    let _keys = hold(KeyPlatform::Other, true, true);
    let (mut f, value) = field("hello world", 0);
    f.handle_event(&key(8, true), rect());
    assert_eq!(value.borrow().as_str(), "hello ");
}
