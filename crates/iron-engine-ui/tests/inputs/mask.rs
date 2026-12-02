//! Input mask (`Md3TextField::with_mask`) and key filter
//! (`Md3TextField::with_key_filter`, `KeyFilter`).

use crate::support;
use support::*;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{KeyFilter, Md3TextField};

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 320.0, 80.0)
}

fn press(w: &mut dyn Widget, chord: &str) -> Result<EventResponse, String> {
    Ok(w.handle_event(&KeyDsl::press(chord)?, rect()))
}

fn focused(field: &mut Md3TextField) {
    field.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
}

#[test]
fn pasting_dirty_text_into_a_cpf_mask_gives_the_masked_value() {
    let mut f = Md3TextField::new("CPF").with_mask("999.999.999-99");
    focused(&mut f);
    assert!(f.paste_text("123.abc456789-09"));
    assert_eq!(f.value(), "123.456.789-09");
}

#[test]
fn typing_digits_fills_the_mask_and_skips_literals() {
    let mut f = Md3TextField::new("Telefone").with_mask("(99) 9999[9]-9999");
    focused(&mut f);
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("1198765432"));
    assert_eq!(f.value(), "(11) 9876-5432");
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("3"));
    assert_eq!(
        f.value(),
        "(11) 98765-4323",
        "eleven digits use the cell layout"
    );
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("4"));
    assert_eq!(
        f.value(),
        "(11) 98765-4323",
        "a full mask takes no more digits"
    );
}

#[test]
fn backspace_over_a_literal_skips_it() -> Result<(), String> {
    let mut f = Md3TextField::new("CPF").with_mask("999.999.999-99");
    focused(&mut f);
    assert!(f.paste_text("12345678909"));
    assert_eq!(f.value(), "123.456.789-09");
    press(&mut f, "Home")?;
    for _ in 0..4 {
        press(&mut f, "Right")?;
    }
    assert_eq!(f.cursor_pos(), 4, "caret placed after the literal '.'");
    press(&mut f, "Backspace")?;
    // Backspace over the literal erases the
    // digit before it; the literal stays and the later digits shift left.
    assert_eq!(
        f.value(),
        "124.567.890-9",
        "the digit before the literal goes"
    );
    assert_eq!(f.cursor_pos(), 2, "the caret lands where the digit was");
    Ok(())
}

#[test]
fn key_filter_int_rejects_a_letter_without_moving_the_caret() {
    let mut f = Md3TextField::new("Idade").with_key_filter(KeyFilter::Int);
    focused(&mut f);
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("12"));
    assert_eq!(f.cursor_pos(), 2);
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("a"));
    assert_eq!(f.value(), "12");
    assert_eq!(f.cursor_pos(), 2, "a rejected key does not move the caret");
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("-"));
    assert_eq!(f.value(), "12-");
}

#[test]
fn key_filters_accept_their_character_classes() {
    let mut num = Md3TextField::new("Price").with_key_filter(KeyFilter::Num);
    focused(&mut num);
    KeyDsl::send(&mut num, rect(), &KeyDsl::type_text("4,9.x0"));
    assert_eq!(num.value(), "4,9.0");

    let mut alpha = Md3TextField::new("Sigla").with_key_filter(KeyFilter::Alpha);
    focused(&mut alpha);
    KeyDsl::send(&mut alpha, rect(), &KeyDsl::type_text("ab1c"));
    assert_eq!(alpha.value(), "abc");

    let mut alnum = Md3TextField::new("Code").with_key_filter(KeyFilter::Alphanum);
    focused(&mut alnum);
    KeyDsl::send(&mut alnum, rect(), &KeyDsl::type_text("a1-b2"));
    assert_eq!(alnum.value(), "a1b2");

    let mut chars =
        Md3TextField::new("Hex").with_key_filter(KeyFilter::Chars("0123456789abcdef".to_owned()));
    focused(&mut chars);
    KeyDsl::send(&mut chars, rect(), &KeyDsl::type_text("g1F"));
    assert_eq!(chars.value(), "1");
}

#[test]
fn key_filter_and_max_length_work_together() {
    let mut f = Md3TextField::new("Code")
        .with_key_filter(KeyFilter::Int)
        .with_max_length(3);
    focused(&mut f);
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("1a2b3c4"));
    assert_eq!(f.value(), "123");
}

#[test]
fn mask_and_max_length_work_together() {
    let mut f = Md3TextField::new("CEP")
        .with_mask("99999-999")
        .with_max_length(8);
    focused(&mut f);
    assert!(f.paste_text("12345678901"));
    assert_eq!(f.value(), "12345-678");
}

#[test]
fn mask_sets_the_placeholder_only_when_none_is_set() {
    let f = Md3TextField::new("CPF").with_mask("999.999.999-99");
    assert_eq!(f.placeholder(), "999.999.999-99");
    let g = Md3TextField::new("CPF")
        .with_placeholder("000.000.000-00")
        .with_mask("999.999.999-99");
    assert_eq!(g.placeholder(), "000.000.000-00");
}

#[test]
fn invalid_mask_leaves_the_field_unfiltered() {
    let mut f = Md3TextField::new("Livre").with_mask("[9");
    assert_eq!(f.placeholder(), "", "nothing recorded on a parse error");
    focused(&mut f);
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("ab1"));
    assert_eq!(f.value(), "ab1");
}
