//! Numeric field (`Md3NumberField`, SpinButton role) with range,
//! step, − and + buttons and local `NumberFormat`.

use crate::support;
use crate::support::widgets::focus;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::locale::{Locale, NumberFormat};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3NumberField, TextFieldVariant};

fn blur(w: &mut dyn Widget, r: LayoutRect) {
    w.handle_event(&DomEvent::new(DomEventKind::Blur), r);
}

fn select_all_and_type(w: &mut dyn Widget, r: LayoutRect, text: &str) -> Result<(), String> {
    w.handle_event(&KeyDsl::press("Ctrl+A")?, r);
    w.handle_event(&key(BACKSPACE), r);
    KeyDsl::send(w, r, &KeyDsl::type_text(text));
    Ok(())
}

fn recorder() -> (Rc<RefCell<Vec<f64>>>, impl Fn(f64) + 'static) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    (log, move |v| sink.borrow_mut().push(v))
}

#[test]
fn pt_br_grouped_decimal_parses_to_1234_5() -> Result<(), String> {
    let (log, sink) = recorder();
    let mut f = Md3NumberField::new("Valor", 0.0)
        .with_step(0.1)
        .with_format(NumberFormat::for_locale(Locale::PtBr))
        .with_on_change(sink);
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    select_all_and_type(&mut f, r, "1.234,5")?;
    assert!(log.borrow().is_empty(), "typing does not commit");
    assert!(!f.is_invalid());
    assert_eq!(f.handle_event(&key(ENTER), r), EventResponse::Consumed);
    assert_eq!(f.value(), 1234.5);
    assert_eq!(f.text(), "1.234,5");
    assert_eq!(*log.borrow(), vec![1234.5]);
    Ok(())
}

#[test]
fn apg_keyboard_complete() -> Result<(), String> {
    let (log, sink) = recorder();
    let mut f = Md3NumberField::new("Quantidade", 5.0)
        .with_range(0.0, 50.0)
        .with_on_change(sink);
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    for (k, expected) in [
        (UP, 6.0),
        (DOWN, 5.0),
        (PAGE_UP, 15.0),
        (PAGE_DOWN, 5.0),
        (END, 50.0),
        (UP, 50.0),
        (HOME, 0.0),
        (DOWN, 0.0),
    ] {
        assert_eq!(f.handle_event(&key(k), r), EventResponse::Consumed);
        assert_eq!(f.value(), expected, "key {k}");
    }
    assert_eq!(f.text(), "0");
    // on_change only for real changes (not at the limits).
    assert_eq!(*log.borrow(), vec![6.0, 5.0, 15.0, 5.0, 50.0, 0.0]);
    // Without a range Home/End move the caret (not handled by the spinbutton).
    let mut free = Md3NumberField::new("Livre", 3.0);
    let r = std_layout(&mut free, 320.0)?;
    focus(&mut free, r);
    free.handle_event(&key(HOME), r);
    assert_eq!(free.value(), 3.0);
    assert_eq!(free.field().cursor_pos(), 0);
    // Unfocused fields ignore the arrows.
    let mut idle = Md3NumberField::new("X", 1.0);
    let r = std_layout(&mut idle, 320.0)?;
    assert_eq!(idle.handle_event(&key(UP), r), EventResponse::Ignored);
    assert_eq!(idle.value(), 1.0);
    Ok(())
}

#[test]
fn rounds_to_step_on_blur_and_clamps() -> Result<(), String> {
    let (log, sink) = recorder();
    let mut f = Md3NumberField::new("Peso", 1.0)
        .with_range(0.0, 10.0)
        .with_step(0.5)
        .with_format(NumberFormat::for_locale(Locale::PtBr))
        .with_on_change(sink);
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    select_all_and_type(&mut f, r, "2,7")?;
    assert_eq!(f.value(), 1.0, "not committed while typing");
    blur(&mut f, r);
    assert_eq!(f.value(), 2.5);
    assert_eq!(f.text(), "2,5");
    // Clamp above the maximum and below the minimum.
    focus(&mut f, r);
    select_all_and_type(&mut f, r, "99")?;
    f.handle_event(&key(ENTER), r);
    assert_eq!(f.value(), 10.0);
    select_all_and_type(&mut f, r, "-3")?;
    blur(&mut f, r);
    assert_eq!(f.value(), 0.0);
    assert_eq!(*log.borrow(), vec![2.5, 10.0, 0.0]);
    // Arrows from a typed (uncommitted) value step from it.
    focus(&mut f, r);
    select_all_and_type(&mut f, r, "4")?;
    f.handle_event(&key(UP), r);
    assert_eq!(f.value(), 4.5);
    // Empty text restores the value on blur.
    select_all_and_type(&mut f, r, "")?;
    blur(&mut f, r);
    assert_eq!(f.text(), "4,5");
    // Builder clamps and snaps the initial value; decimal steps stay clean.
    let g = Md3NumberField::new("G", 0.3)
        .with_step(0.1)
        .with_range(0.0, 0.25);
    assert_eq!(g.value(), 0.25);
    let mut h = Md3NumberField::new("H", 0.1).with_step(0.1);
    let r = std_layout(&mut h, 320.0)?;
    focus(&mut h, r);
    h.handle_event(&key(UP), r);
    h.handle_event(&key(UP), r);
    assert_eq!(h.value(), 0.3);
    Ok(())
}

#[test]
fn invalid_text_state() -> Result<(), String> {
    let (log, sink) = recorder();
    let mut f = Md3NumberField::new("Valor", 7.0)
        .with_format(NumberFormat::for_locale(Locale::EnUs))
        .with_on_change(sink);
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    // en-US: "1,5" is not 15 (bad group position) — invalid.
    select_all_and_type(&mut f, r, "1,5")?;
    assert!(f.is_invalid());
    let q = A11yQuery::of_widget(&f, r);
    let node = q.by_role(AccessibilityRole::SpinButton);
    assert!(node.first().ok_or("spin")?.is_invalid);
    blur(&mut f, r);
    assert!(f.is_invalid(), "stays invalid after blur");
    assert_eq!(f.value(), 7.0);
    assert!(log.borrow().is_empty());
    // Fixing the text clears the error.
    focus(&mut f, r);
    select_all_and_type(&mut f, r, "1,500")?;
    assert!(!f.is_invalid());
    f.handle_event(&key(ENTER), r);
    assert_eq!(f.value(), 1500.0);
    Ok(())
}

#[test]
fn currency_and_percent_formats() -> Result<(), String> {
    let mut price = Md3NumberField::new("Price", 1234.5)
        .with_step(0.01)
        .with_format(NumberFormat::currency(Locale::PtBr));
    let r = std_layout(&mut price, 320.0)?;
    assert_eq!(price.text(), "1.234,50");
    assert_eq!(price.field().prefix(), "R$");
    assert_eq!(price.value_text(), "R$\u{a0}1.234,50");
    focus(&mut price, r);
    select_all_and_type(&mut price, r, "R$ 10,999")?;
    blur(&mut price, r);
    assert_eq!(price.value(), 11.0);
    assert_eq!(price.text(), "11,00");

    let mut pct = Md3NumberField::new("Desconto", 0.15)
        .with_range(0.0, 1.0)
        .with_step(0.01)
        .with_format(NumberFormat::percent(Locale::PtBr));
    let r = std_layout(&mut pct, 320.0)?;
    assert_eq!(pct.text(), "15");
    assert_eq!(pct.field().suffix(), "%");
    focus(&mut pct, r);
    pct.handle_event(&key(UP), r);
    assert_eq!(pct.value(), 0.16);
    assert_eq!(pct.text(), "16");
    select_all_and_type(&mut pct, r, "40")?;
    pct.handle_event(&key(ENTER), r);
    assert_eq!(pct.value(), 0.4);
    // Explicit prefix/suffix override the format's.
    let kg = Md3NumberField::new("Peso", 2.0).with_suffix("kg");
    assert_eq!(kg.field().suffix(), "kg");
    Ok(())
}

#[test]
fn buttons_click_and_accessibility() -> Result<(), String> {
    let (log, sink) = recorder();
    let mut f = Md3NumberField::new("Quantidade", 1.0)
        .with_range(0.0, 3.0)
        .with_on_change(sink);
    let r = std_layout(&mut f, 320.0)?;
    let (x, y) = center(f.increment_rect(r));
    assert_eq!(click(&mut f, r, x, y), EventResponse::Consumed);
    assert_eq!(f.value(), 2.0);
    assert!(f.field().is_focused(), "the button focuses the field");
    let (x, y) = center(f.decrement_rect(r));
    click(&mut f, r, x, y);
    assert_eq!(f.value(), 1.0);
    // Assistive technology activates the virtual buttons.
    f.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target: f.increment_id(),
            activate: true,
        }),
        r,
    );
    assert_eq!(f.value(), 2.0);
    // ... and sets the value.
    f.handle_event(
        &DomEvent::new(DomEventKind::AccessibilitySetValue("3".into())),
        r,
    );
    assert_eq!(f.value(), 3.0);
    assert_eq!(*log.borrow(), vec![2.0, 1.0, 2.0, 3.0]);

    let q = A11yQuery::of_widget(&f, r);
    q.assert_tree_valid()?;
    let spins = q.by_role(AccessibilityRole::SpinButton);
    let spin = spins.first().ok_or("spinbutton")?;
    assert_eq!(spin.label.as_deref(), Some("Quantidade"));
    assert_eq!(spin.value.as_deref(), Some("3"));
    let range = spin.range.ok_or("range")?;
    assert_eq!((range.value, range.min, range.max), (3.0, 0.0, 3.0));
    assert_eq!(range.step, Some(1.0));
    let plus = q.by_label("Increase").ok_or("plus")?;
    assert_eq!(plus.role, AccessibilityRole::Button);
    assert!(plus.is_disabled, "at the maximum");
    assert!(!q.by_label("Decrease").ok_or("minus")?.is_disabled);
    // Text of the value includes the format's prefix.
    let price = Md3NumberField::new("Price", 5.0).with_format(NumberFormat::currency(Locale::PtBr));
    let q = A11yQuery::of_widget(&price, r);
    let spins = q.by_role(AccessibilityRole::SpinButton);
    assert_eq!(
        spins.first().ok_or("spin")?.value.as_deref(),
        Some("R$\u{a0}5,00")
    );
    // Without buttons there are no virtual nodes.
    let bare = Md3NumberField::new("N", 1.0).with_buttons(false);
    assert!(A11yQuery::of_widget(&bare, r)
        .by_label("Increase")
        .is_none());
    Ok(())
}

#[test]
fn bound_value_follows_signal_and_writes_back() -> Result<(), String> {
    let signal = Signal::new(2.0_f64);
    let mut f = Md3NumberField::new("Ligado", signal).with_range(0.0, 10.0);
    let r = std_layout(&mut f, 320.0)?;
    signal.set(4.0);
    f.tick(FRAME);
    assert_eq!(f.value(), 4.0);
    assert_eq!(f.text(), "4");
    focus(&mut f, r);
    f.handle_event(&key(UP), r);
    assert_eq!(signal.get(), 5.0);
    Ok(())
}

#[test]
fn matrix_states_density_and_text_scale() -> Result<(), String> {
    let states = || {
        vec![
            (
                "simples",
                Md3NumberField::new("Qtd", 3.0).with_range(0.0, 9.0),
            ),
            (
                "moeda",
                Md3NumberField::new("Price", 49.9)
                    .with_step(0.01)
                    .with_format(NumberFormat::currency(Locale::PtBr)),
            ),
            (
                "percentual",
                Md3NumberField::new("Desc", 0.25)
                    .with_format(NumberFormat::percent(Locale::DeDe))
                    .with_step(0.01),
            ),
            (
                "no buttons",
                Md3NumberField::new("N", 1.0).with_buttons(false),
            ),
            (
                "desabilitado",
                Md3NumberField::new("D", 1.0).with_disabled(true),
            ),
        ]
    };
    for case in matrix() {
        for variant in [TextFieldVariant::Outlined, TextFieldVariant::Filled] {
            for focused in [false, true] {
                for (name, field) in states() {
                    let mut f = field.with_variant(variant);
                    let r = layout(&mut f, 320.0, case.metrics)?;
                    let what = format!("{name} {variant:?} focado={focused} {case:?}");
                    if focused {
                        focus(&mut f, r);
                        f.handle_event(&key(UP), r);
                    }
                    let body = f.field().body_rect(r);
                    assert!(body.y + body.height <= r.y + r.height + 0.01, "{what}");
                    for rect in [f.increment_rect(r), f.decrement_rect(r)] {
                        assert!(
                            rect.x >= r.x && rect.x + rect.width <= r.x + r.width,
                            "{what}"
                        );
                    }
                    let (_, text) = paint(&f, r);
                    assert!(
                        text.iter().any(|t| t.text.as_str() == f.text()),
                        "{what}: value painted"
                    );
                    A11yQuery::of_widget(&f, r)
                        .assert_tree_valid()
                        .map_err(|e| format!("{what}: {e}"))?;
                    assert_idle(&mut f, r).map_err(|e| format!("{what}: {e}"))?;
                }
            }
        }
    }
    Ok(())
}

#[test]
fn focused_field_settles() -> Result<(), String> {
    let mut f = Md3NumberField::new("Qtd", 1.0).with_range(0.0, 10.0);
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    f.handle_event(&key(UP), r);
    KeyDsl::send(&mut f, r, &KeyDsl::type_text("3"));
    assert_idle(&mut f, r)?;
    assert!(f.tick_idle());
    Ok(())
}
