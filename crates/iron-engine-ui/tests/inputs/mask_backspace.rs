//! Backspace (and Delete) over a mask literal
//! erases the neighboring typed character instead of only moving the cursor.

use crate::support;
use support::*;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3TextField;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 320.0, 80.0)
}

fn cpf_with(text: &str) -> Md3TextField {
    let mut f = Md3TextField::new("CPF").with_mask("999.999.999-99");
    f.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text(text));
    f
}

#[test]
fn backspace_after_a_literal_erases_the_digit_before_it() {
    let mut f = cpf_with("123456");
    assert_eq!(f.value(), "123.456");
    for _ in 0..3 {
        f.handle_event(&key(LEFT), rect());
    }
    // Caret right after the '.'.
    f.handle_event(&key(BACKSPACE), rect());
    assert_eq!(f.value(), "124.56");
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("9"));
    assert_eq!(f.value(), "129.456", "the cursor stayed after the 2");
}

#[test]
fn delete_before_a_literal_erases_the_digit_after_it() {
    let mut f = cpf_with("123456");
    for _ in 0..4 {
        f.handle_event(&key(LEFT), rect());
    }
    // Caret right before the '.'.
    f.handle_event(&key(DELETE), rect());
    assert_eq!(f.value(), "123.56");
}

#[test]
fn plain_backspace_without_mask_is_unchanged() {
    let mut f = Md3TextField::new("Nome");
    f.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("a.b"));
    f.handle_event(&key(LEFT), rect());
    f.handle_event(&key(BACKSPACE), rect());
    assert_eq!(f.value(), "ab");
}
