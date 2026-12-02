//! One API contract for every widget.
//!
//! * `with_label` takes `impl Into<Prop<String>>` everywhere: a literal, a
//!   `String` or a `Signal<String>` that the widget follows;
//! * a widget that can hide its text says so with `with_label_visible(bool)`;
//! * every callback setter is `with_on_*`;
//! * error types carry their domain in the name;
//! * the animation names live in `prelude::motion`, outside the lean prelude.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_ui::prelude::motion::{Draggable, MotionProps};
use iron_engine_ui::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

mod support;

#[test]
fn select_label_accepts_a_literal_and_follows_a_signal() {
    let fixed = Md3Select::new("Color", ["Blue", "Green"]).with_label("Tone");
    assert_eq!(fixed.label(), "Tone");

    let name = Signal::new(String::from("Color"));
    let mut select = Md3Select::new("", ["Blue", "Green"]).with_label(name);
    assert_eq!(select.label(), "Color");
    name.set(String::from("Tone"));
    support::settle(&mut select);
    assert_eq!(
        select.label(),
        "Tone",
        "the select follows its label signal"
    );
}

#[test]
fn copy_button_label_is_text_and_visibility_is_its_own_option() {
    let name = Signal::new(String::from("Copy code"));
    let mut button = Md3CopyButton::new("fn main() {}")
        .with_label(name)
        .with_label_visible(true)
        .with_on_copied(|| {});
    assert_eq!(button.label(), "Copy code");
    name.set(String::from("Copy snippet"));
    support::settle(&mut button);
    assert_eq!(
        button.label(),
        "Copy snippet",
        "the button follows its signal"
    );

    let icon_only = Md3CopyButton::new("x").with_label("Copy");
    assert_eq!(icon_only.label(), "Copy");
}

#[test]
fn gesture_callbacks_use_the_with_on_prefix() {
    let pressed = Rc::new(Cell::new(0_u32));
    let seen = pressed.clone();
    let props = MotionProps::new();
    let _drag = Draggable::new(&props)
        .with_label("Handle")
        .with_on_press(move || seen.set(seen.get() + 1))
        .with_on_release(|| {});
    assert_eq!(pressed.get(), 0);
}

#[test]
fn error_types_carry_their_domain() {
    let error = ColumnStateCodecError {
        line: 1,
        message: String::from("x"),
    };
    assert_eq!(error.line, 1);
    #[cfg(feature = "security")]
    {
        let _: Option<iron_engine_ui::security::ProfileLoadError> = None;
    }
}
