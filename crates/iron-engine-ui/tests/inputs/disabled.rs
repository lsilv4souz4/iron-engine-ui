//! `with_disabled` / `with_enabled` on fields
//! and pickers. Disabled blocks the widget's own input and appears
//! as `is_disabled` in the accessibility tree.

use crate::support;
use crate::support::widgets::focus;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3Autocomplete, Md3ChipsField, Md3ColorPicker, Md3DatePicker, Md3NumberField, Md3OtpField,
    Md3PasswordField, Md3SearchBar, Md3SelectableTile, Md3TextArea, Md3TimePicker,
};

#[test]
fn otp_disabled_blocks_typing_and_is_reported() -> Result<(), String> {
    let mut otp = Md3OtpField::new(4).with_disabled(true);
    let r = std_layout(&mut otp, 320.0)?;
    assert!(otp.is_disabled());
    focus(&mut otp, r);
    let _ = KeyDsl::send(&mut otp, r, &KeyDsl::type_text("1"));
    assert_eq!(otp.value(), "", "a disabled field does not receive digits");
    let node = otp.accessibility_node(r).ok_or("no group node")?;
    assert!(node.is_disabled, "the group must expose disabled");
    Ok(())
}

#[test]
fn otp_with_enabled_inverts_disabled() {
    assert!(Md3OtpField::new(4).with_enabled(false).is_disabled());
    assert!(!Md3OtpField::new(4).with_enabled(true).is_disabled());
}

#[test]
fn password_disabled_blocks_typing() -> Result<(), String> {
    let mut field = Md3PasswordField::new("Senha").with_disabled(true);
    let r = std_layout(&mut field, 320.0)?;
    assert!(field.is_disabled());
    focus(&mut field, r);
    let _ = KeyDsl::send(&mut field, r, &KeyDsl::type_text("abc"));
    assert_eq!(field.text(), "", "the inner field blocks typing");
    Ok(())
}

#[test]
fn chips_disabled_blocks_input() -> Result<(), String> {
    let mut chips = Md3ChipsField::new("Etiquetas")
        .with_values(vec!["ana".to_owned()])
        .with_disabled(true);
    let r = std_layout(&mut chips, 480.0)?;
    assert!(chips.is_disabled());
    focus(&mut chips, r);
    let _ = KeyDsl::send(&mut chips, r, &KeyDsl::type_text("bob,"));
    assert_eq!(
        chips.values().len(),
        1,
        "no new chip with the field disabled"
    );
    assert_eq!(chips.input_text(), "");
    Ok(())
}

#[test]
fn selectable_tile_disabled_ignores_activation() -> Result<(), String> {
    let hits = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&hits);
    let mut tile = Md3SelectableTile::new("Plano")
        .with_disabled(true)
        .with_on_activate(move || counter.set(counter.get() + 1));
    let r = std_layout(&mut tile, 140.0)?;
    assert!(tile.is_disabled());
    let (x, y) = center(r);
    click(&mut tile, r, x, y);
    assert_eq!(hits.get(), 0, "a disabled tile does not activate");
    let node = tile.accessibility_node(r).ok_or("no node")?;
    assert!(node.is_disabled);
    Ok(())
}

#[test]
fn date_and_time_pickers_disabled_ignore_pointer() -> Result<(), String> {
    let mut date = Md3DatePicker::new(2026, 10).with_disabled(true);
    let r = std_layout(&mut date, 320.0)?;
    let (x, y) = center(r);
    assert_eq!(click(&mut date, r, x, y), EventResponse::Ignored);
    assert!(date.is_disabled());

    let mut time = Md3TimePicker::new(10, 30, false).with_disabled(true);
    let r = std_layout(&mut time, 320.0)?;
    let (x, y) = center(r);
    assert_eq!(click(&mut time, r, x, y), EventResponse::Ignored);
    assert!(time.is_disabled());
    Ok(())
}

#[test]
fn color_picker_disabled_ignores_selection() -> Result<(), String> {
    let mut picker = Md3ColorPicker::default().with_disabled(true);
    let before = picker.selected_tone_index;
    let r = std_layout(&mut picker, 480.0)?;
    let (x, y) = center(r);
    assert_eq!(click(&mut picker, r, x, y), EventResponse::Ignored);
    assert_eq!(picker.selected_tone_index, before);
    assert!(picker.is_disabled());
    let node = picker.accessibility_node(r).ok_or("no node")?;
    assert!(node.is_disabled);
    assert!(!Md3ColorPicker::default().with_enabled(true).is_disabled());
    Ok(())
}

#[test]
fn otp_with_value_fills_the_cells() {
    let otp = Md3OtpField::new(4).with_value("12a3");
    assert_eq!(
        otp.value(),
        "123",
        "letters are dropped by the digit pattern"
    );
}

#[test]
fn otp_bound_value_follows_the_signal() -> Result<(), String> {
    let source = Signal::new(String::from("12"));
    let mut otp = Md3OtpField::new(4).with_value(source);
    let _ = std_layout(&mut otp, 320.0)?;
    assert!(!otp.tick_idle(), "a field with a signal is never idle");
    source.set(String::from("9876"));
    assert!(otp.tick(FRAME));
    assert_eq!(otp.value(), "9876");
    Ok(())
}

#[test]
fn number_field_with_value_clamps_and_follows_signal() -> Result<(), String> {
    let fixed = Md3NumberField::new("Quantidade", 0.0)
        .with_range(0.0, 10.0)
        .with_value(50.0);
    assert_eq!(fixed.value(), 10.0, "the initial value respects the limit");

    let source = Signal::new(3.0_f64);
    let mut bound = Md3NumberField::new("Quantidade", 0.0).with_value(source);
    let _ = std_layout(&mut bound, 320.0)?;
    source.set(7.0);
    assert!(bound.tick(FRAME));
    assert_eq!(bound.value(), 7.0);
    Ok(())
}

#[test]
fn search_bar_with_value_prop_follows_signal() -> Result<(), String> {
    let source = Signal::new(String::from("gato"));
    let mut bar = Md3SearchBar::new("Buscar").with_value_prop(source);
    assert_eq!(bar.query(), "gato");
    let _ = std_layout(&mut bar, 320.0)?;
    assert!(!bar.tick_idle(), "a bar with a signal is never idle");
    source.set(String::from("cao"));
    assert!(bar.tick(FRAME));
    assert_eq!(bar.query(), "cao");
    Ok(())
}

#[test]
fn text_area_with_value_prop_follows_signal() -> Result<(), String> {
    let source = Signal::new(String::from("line"));
    let mut area = Md3TextArea::new("Notas").with_value_prop(source);
    assert_eq!(area.text(), "line");
    let _ = std_layout(&mut area, 320.0)?;
    source.set(String::from("other"));
    assert!(area.tick(FRAME));
    assert_eq!(area.text(), "other");
    Ok(())
}

#[test]
fn autocomplete_with_value_prop_follows_signal() -> Result<(), String> {
    let source = Signal::new(String::from("Bra"));
    let mut field = Md3Autocomplete::new("Country").with_value_prop(source);
    assert_eq!(field.text(), "Bra");
    let _ = std_layout(&mut field, 320.0)?;
    source.set(String::from("Chi"));
    let _ = field.tick(FRAME);
    assert_eq!(field.text(), "Chi");
    Ok(())
}
