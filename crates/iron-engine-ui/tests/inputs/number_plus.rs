//! The number field's key filter admits
//! `+`, and the parser must accept a single leading `+`, as it does with `-`.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::locale::{Locale, NumberFormat};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3NumberField;

#[test]
fn parser_accepts_single_leading_plus() {
    let pt = NumberFormat::for_locale(Locale::PtBr);
    assert_eq!(pt.parse("+12,5"), Some(12.5));
    assert_eq!(pt.parse("+ 12,5"), Some(12.5));
    assert_eq!(pt.parse("+0"), Some(0.0));
    assert_eq!(pt.parse("-12,5"), Some(-12.5));
    let en = NumberFormat::for_locale(Locale::EnUs);
    assert_eq!(en.parse("+1,234.5"), Some(1234.5));
}

#[test]
fn parser_rejects_misplaced_or_repeated_plus() {
    let pt = NumberFormat::for_locale(Locale::PtBr);
    assert_eq!(pt.parse("+"), None);
    assert_eq!(pt.parse("++5"), None);
    assert_eq!(pt.parse("+-5"), None);
    assert_eq!(pt.parse("-+5"), None);
    assert_eq!(pt.parse("5+"), None);
    assert_eq!(pt.parse("1+2"), None);
}

#[test]
fn number_field_typed_plus_commits_positive_value() -> Result<(), String> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    let mut f = Md3NumberField::new("Valor", 0.0)
        .with_step(0.1)
        .with_format(NumberFormat::for_locale(Locale::PtBr))
        .with_on_change(move |v: f64| sink.borrow_mut().push(v));
    let r = std_layout(&mut f, 320.0)?;
    f.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    f.handle_event(&KeyDsl::press("Ctrl+A")?, r);
    f.handle_event(&key(BACKSPACE), r);
    KeyDsl::send(&mut f, r, &KeyDsl::type_text("+12,5"));
    assert_eq!(f.handle_event(&key(ENTER), r), EventResponse::Consumed);
    assert!(!f.is_invalid());
    assert_eq!(f.value(), 12.5);
    assert_eq!(*log.borrow(), vec![12.5]);
    Ok(())
}
