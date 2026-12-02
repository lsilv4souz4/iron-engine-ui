//! The screen reader activates and highlights suggestions of
//! `Md3Autocomplete` through the virtual nodes (`AccessibilityItem`).

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{match_range, Md3Autocomplete, Suggestion, SuggestionSource};

const COUNTRIES: [&str; 3] = ["Brasil", "Bolívia", "Bélgica"];

fn open_field(picked: Rc<RefCell<Vec<String>>>) -> Result<(Md3Autocomplete, LayoutRect), String> {
    let source = SuggestionSource::sync(|q| {
        COUNTRIES
            .iter()
            .filter(|c| match_range(c, q).is_some())
            .map(|c| Suggestion::new(*c))
            .collect()
    });
    let mut a = Md3Autocomplete::new("Country")
        .with_delay_ms(0)
        .with_source(source)
        .with_on_select(move |s| picked.borrow_mut().push(s.value.clone()));
    let r = std_layout(&mut a, 320.0)?;
    a.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("b"));
    if !a.is_open() {
        return Err("list closed".into());
    }
    Ok((a, r))
}

fn item(target: WidgetId, activate: bool) -> DomEvent {
    DomEvent::new(DomEventKind::AccessibilityItem { target, activate })
}

#[test]
fn screen_reader_click_on_a_suggestion_accepts_it() -> Result<(), String> {
    let picked = Rc::new(RefCell::new(Vec::new()));
    let (mut a, r) = open_field(picked.clone())?;
    let id = a.option_id(1).ok_or("no node for option 1")?;
    let response = a.handle_event(&item(id, true), r);
    assert_eq!(response, EventResponse::Consumed);
    assert_eq!(a.text(), "Bolívia");
    assert!(!a.is_open());
    assert_eq!(*picked.borrow(), vec!["Bolívia".to_owned()]);
    Ok(())
}

#[test]
fn screen_reader_focus_on_a_suggestion_highlights_it() -> Result<(), String> {
    let (mut a, r) = open_field(Rc::new(RefCell::new(Vec::new())))?;
    let id = a.option_id(2).ok_or("no node for option 2")?;
    assert_eq!(a.handle_event(&item(id, false), r), EventResponse::Consumed);
    assert_eq!(a.highlighted(), Some(2));
    assert!(a.is_open());
    let stranger = WidgetId::next();
    assert_eq!(
        a.handle_event(&item(stranger, true), r),
        EventResponse::Ignored
    );
    Ok(())
}
