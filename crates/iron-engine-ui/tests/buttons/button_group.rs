//! Dedicated tests: `Md3ButtonGroup`.
//! Arrows and Home/End move focus, Enter/Space activate (on_click) and single
//! or multiple selection shows up in the role and state of each button.

use crate::support;
use support::*;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    ButtonGroupItem, ButtonGroupSelection, ButtonGroupVariant, Md3ButtonGroup,
};

fn items() -> Vec<ButtonGroupItem> {
    ["One", "Two", "Three"]
        .into_iter()
        .map(ButtonGroupItem::text)
        .collect()
}

#[test]
fn arrows_and_home_end_move_focus() -> Result<(), String> {
    let mut g = Md3ButtonGroup::new("Actions", items(), ButtonGroupVariant::Standard);
    let rect = std_layout(&mut g, 360.0)?;
    g.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    g.handle_event(&key(RIGHT), rect);
    assert_eq!(g.focus_index(), 1, "Right advances");
    g.handle_event(&key(END), rect);
    assert_eq!(g.focus_index(), 2, "End goes to the last");
    g.handle_event(&key(HOME), rect);
    assert_eq!(g.focus_index(), 0, "Home goes to the first");
    g.handle_event(&key(LEFT), rect);
    assert_eq!(g.focus_index(), 2, "Left at the start wraps to the end");
    Ok(())
}

#[test]
fn enter_fires_click_with_the_focused_index() -> Result<(), String> {
    let clicked = Rc::new(Cell::new(usize::MAX));
    let sink = clicked.clone();
    let mut g = Md3ButtonGroup::new("Actions", items(), ButtonGroupVariant::Connected)
        .with_on_click(move |i| sink.set(i));
    let rect = std_layout(&mut g, 360.0)?;
    g.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    g.handle_event(&key(RIGHT), rect);
    g.handle_event(&key(ENTER), rect);
    assert_eq!(clicked.get(), 1, "Enter activates the focused button");
    Ok(())
}

#[test]
fn single_selection_keeps_one_pressed_button() -> Result<(), String> {
    let seen = Rc::new(RefCell::new(Vec::<usize>::new()));
    let sink = seen.clone();
    let mut g = Md3ButtonGroup::new("Actions", items(), ButtonGroupVariant::Standard)
        .with_selection(ButtonGroupSelection::Single)
        .with_on_change(move |sel| *sink.borrow_mut() = sel.to_vec());
    let rect = std_layout(&mut g, 360.0)?;
    g.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    g.handle_event(&key(SPACE), rect);
    assert_eq!(g.selected_indices(), vec![0]);
    g.handle_event(&key(RIGHT), rect);
    g.handle_event(&key(SPACE), rect);
    assert_eq!(g.selected_indices(), vec![1], "single selection switches");
    Ok(())
}

#[test]
fn accessibility_publishes_group_and_positions() -> Result<(), String> {
    let mut g = Md3ButtonGroup::new("Actions", items(), ButtonGroupVariant::Standard)
        .with_selection(ButtonGroupSelection::Single)
        .with_selected_indices(vec![2]);
    let rect = std_layout(&mut g, 360.0)?;
    let q = A11yQuery::of_widget(&g, rect);
    let radios = q.by_role(AccessibilityRole::RadioButton);
    assert_eq!(radios.len(), 3, "single selection exposes radios");
    let picked = radios
        .iter()
        .find(|n| n.selected == Some(true))
        .and_then(|n| n.label.clone());
    assert_eq!(picked.as_deref(), Some("Three"));
    q.assert_tree_valid()
}

#[test]
fn bound_indices_follow_the_signal_and_a_user_change_writes_them() -> Result<(), String> {
    let chosen = Signal::new(vec![0_usize, 2]);
    let mut g = Md3ButtonGroup::new("Actions", items(), ButtonGroupVariant::Standard)
        .with_selection(ButtonGroupSelection::Multi)
        .with_selected_indices(chosen);
    assert_eq!(g.selected_indices(), vec![0, 2], "the initial value");
    let rect = std_layout(&mut g, 360.0)?;
    chosen.set(vec![1]);
    g.tick(0.016);
    assert_eq!(g.selected_indices(), vec![1], "the signal moves the group");
    g.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    g.handle_event(&key(SPACE), rect);
    assert_eq!(g.selected_indices(), vec![0, 1]);
    assert_eq!(chosen.get(), vec![0, 1], "two-way");
    Ok(())
}

#[test]
fn button_group_is_idle_after_first_draw() -> Result<(), String> {
    let mut g = Md3ButtonGroup::new("Actions", items(), ButtonGroupVariant::Connected);
    let rect = std_layout(&mut g, 360.0)?;
    assert_idle(&mut g, rect)
}
