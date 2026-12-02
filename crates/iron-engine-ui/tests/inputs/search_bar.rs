//! Dedicated tests: `Md3SearchBar`.
//! Enter submits the query, Escape collapses the search view, the ComboBox role
//! publishes the query as its value and the bar settles with no work at rest.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3SearchBar;

#[test]
fn enter_submits_the_query_to_the_callback() -> Result<(), String> {
    let sent = Rc::new(RefCell::new(String::new()));
    let sink = sent.clone();
    let mut bar = Md3SearchBar::new("Buscar")
        .with_value("rust")
        .with_on_submit(move |q| *sink.borrow_mut() = q.to_string());
    let rect = std_layout(&mut bar, 600.0)?;
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    // The first Enter opens the search view; the second sends the query.
    bar.handle_event(&key(ENTER), rect);
    assert!(bar.is_expanded(), "Enter opens the view");
    bar.handle_event(&key(ENTER), rect);
    assert_eq!(sent.borrow().as_str(), "rust", "Enter envia a consulta");
    assert!(!bar.is_expanded(), "enviar recolhe a view");
    Ok(())
}

#[test]
fn escape_collapses_an_expanded_search_view() -> Result<(), String> {
    let mut bar = Md3SearchBar::new("Buscar").with_value("abc");
    let rect = std_layout(&mut bar, 600.0)?;
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    bar.set_expanded(true);
    assert!(bar.is_expanded());
    bar.handle_event(&key(ESCAPE), rect);
    assert!(!bar.is_expanded(), "Escape recolhe");
    assert_eq!(bar.query(), "abc", "Escape does not clear the query");
    Ok(())
}

#[test]
fn typed_letters_are_consumed_as_query_text() -> Result<(), String> {
    let mut bar = Md3SearchBar::new("Buscar").with_value("a");
    let rect = std_layout(&mut bar, 600.0)?;
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    KeyDsl::send(&mut bar, rect, &KeyDsl::type_text("b"));
    assert_eq!(bar.query(), "ab", "typing inserts text");
    Ok(())
}

#[test]
fn accessibility_publishes_combobox_with_query_as_value() -> Result<(), String> {
    let mut bar = Md3SearchBar::new("Buscar").with_value("ferro");
    let rect = std_layout(&mut bar, 600.0)?;
    let q = A11yQuery::of_widget(&bar, rect);
    let node = q
        .by_role(AccessibilityRole::ComboBox)
        .first()
        .copied()
        .ok_or("no ComboBox node")?;
    assert_eq!(node.value.as_deref(), Some("ferro"));
    assert_eq!(node.expanded, Some(false));
    q.assert_tree_valid()
}

#[test]
fn search_bar_is_idle_after_first_draw() -> Result<(), String> {
    let mut bar = Md3SearchBar::new("Buscar");
    let rect = std_layout(&mut bar, 600.0)?;
    assert_idle(&mut bar, rect)
}
