//! Dedicated tests: `Md3Select`.
//! Arrows open and move the highlight, Enter/Space confirm, Escape closes without
//! changing the selection; the role is ComboBox with a value and expansion state.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3Select;

fn select() -> Md3Select {
    Md3Select::new("Cidade", ["Lisboa", "Porto", "Faro"])
}

#[test]
fn down_arrow_opens_then_moves_highlight() -> Result<(), String> {
    let mut s = select();
    let rect = std_layout(&mut s, 280.0)?;
    s.handle_event(&key(DOWN), rect);
    assert!(s.is_open(), "Down arrow opens the list");
    assert_eq!(s.highlighted_index(), Some(0));
    s.handle_event(&key(DOWN), rect);
    assert_eq!(s.highlighted_index(), Some(1), "arrow moves the highlight");
    assert_eq!(s.selected_index(), None, "highlighting does not select");
    Ok(())
}

#[test]
fn enter_commits_highlighted_option_and_fires_change() -> Result<(), String> {
    let picked = Rc::new(Cell::new(usize::MAX));
    let sink = picked.clone();
    let mut s = select().with_on_change(move |i| sink.set(i));
    let rect = std_layout(&mut s, 280.0)?;
    s.handle_event(&key(DOWN), rect);
    s.handle_event(&key(DOWN), rect);
    s.handle_event(&key(ENTER), rect);
    assert_eq!(s.selected_index(), Some(1), "Enter confirma o destaque");
    assert_eq!(picked.get(), 1, "on_change receives the index");
    assert!(!s.is_open(), "confirming closes the list");
    Ok(())
}

#[test]
fn escape_closes_without_changing_selection() -> Result<(), String> {
    let mut s = select().with_options(["Lisboa", "Porto", "Faro"]);
    let rect = std_layout(&mut s, 280.0)?;
    s.handle_event(&key(DOWN), rect);
    s.handle_event(&key(DOWN), rect);
    s.handle_event(&key(ESCAPE), rect);
    assert!(!s.is_open(), "Escape closes");
    assert_eq!(
        s.selected_index(),
        None,
        "Escape does not change the selection"
    );
    Ok(())
}

#[test]
fn accessibility_exposes_combobox_value_and_expanded_state() -> Result<(), String> {
    let mut s = select();
    s.set_selected_index(Some(2)).map_err(|e| e.to_string())?;
    let rect = std_layout(&mut s, 280.0)?;
    let closed = A11yQuery::of_widget(&s, rect);
    let node = closed
        .by_role(AccessibilityRole::ComboBox)
        .first()
        .copied()
        .ok_or("no ComboBox node")?;
    assert_eq!(node.label.as_deref(), Some("Cidade"));
    assert_eq!(node.value.as_deref(), Some("Faro"));
    assert_eq!(node.expanded, Some(false));
    s.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    s.handle_event(&key(DOWN), rect);
    let open = A11yQuery::of_widget(&s, rect);
    assert_eq!(
        open.by_role(AccessibilityRole::ComboBox)
            .first()
            .and_then(|n| n.expanded),
        Some(true)
    );
    assert_eq!(open.by_role(AccessibilityRole::ListBoxOption).len(), 3);
    open.assert_tree_valid()?;
    Ok(())
}

#[test]
fn closed_select_is_idle_after_first_draw() -> Result<(), String> {
    let mut s = select();
    let rect = std_layout(&mut s, 280.0)?;
    assert_idle(&mut s, rect)
}
