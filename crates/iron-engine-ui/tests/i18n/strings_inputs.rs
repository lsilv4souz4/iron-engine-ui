//! Fixed texts of the input widgets in the theme's
//! locale. With `en-US` the accessible names come out in English; with the
//! default theme they stay in pt-BR, byte for byte.

use crate::support;
use crate::support::widgets::english;
use crate::support::widgets::layout_in;
use support::A11yQuery;

use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::widgets::{Md3NumberField, Md3OtpField, Md3PasswordField, Md3Steps};

/// The pt-BR theme: the library default is en-US, so Portuguese is explicit.
fn pt_theme() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_locale_tag("pt-BR");
    theme
}

#[test]
fn en_us_otp_field_names_group_and_digits() -> Result<(), String> {
    let theme = english();
    let mut otp = Md3OtpField::new(3);
    let rect = layout_in(&mut otp, &theme)?;
    let query = A11yQuery::of_widget(&otp, rect);
    assert!(query.by_label("Verification code").is_some());
    assert!(query.by_label("Digit 1 of 3").is_some());
    assert!(query.by_label("Digit 3 of 3").is_some());
    Ok(())
}

#[test]
fn default_theme_keeps_pt_br_otp_names() -> Result<(), String> {
    let theme = pt_theme();
    let mut otp = Md3OtpField::new(2);
    let rect = layout_in(&mut otp, &theme)?;
    let query = A11yQuery::of_widget(&otp, rect);
    assert!(query.by_label("Código de verificação").is_some());
    assert!(query.by_label("Dígito 2 de 2").is_some());
    Ok(())
}

#[test]
fn en_us_number_field_names_its_stepper_buttons() -> Result<(), String> {
    let theme = english();
    let mut field = Md3NumberField::new("Quantity", 2.0).with_range(0.0, 10.0);
    let rect = layout_in(&mut field, &theme)?;
    let query = A11yQuery::of_widget(&field, rect);
    assert!(query.by_label("Increase").is_some());
    assert!(query.by_label("Decrease").is_some());
    Ok(())
}

#[test]
fn en_us_steps_describe_their_state() -> Result<(), String> {
    let theme = english();
    let mut steps = Md3Steps::new("Checkout", vec!["Cart", "Payment"]);
    let rect = layout_in(&mut steps, &theme)?;
    let query = A11yQuery::of_widget(&steps, rect);
    let current = query.by_label("Cart").and_then(|n| n.value.clone());
    let pending = query.by_label("Payment").and_then(|n| n.value.clone());
    assert_eq!(current.as_deref(), Some("Current"));
    assert_eq!(pending.as_deref(), Some("Pending"));
    Ok(())
}

#[test]
fn en_us_password_meter_uses_english_strength_text() -> Result<(), String> {
    let theme = english();
    let mut field = Md3PasswordField::new("Password");
    let rect = layout_in(&mut field, &theme)?;
    let query = A11yQuery::of_widget(&field, rect);
    let meter = query
        .by_label("Password strength")
        .and_then(|n| n.value.clone())
        .ok_or_else(|| "missing meter".to_string())?;
    assert!(meter.starts_with("Strength: "), "meter value was {meter:?}");
    Ok(())
}
