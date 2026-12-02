//! Dedicated tests: button, FAB and icon button. Covers keyboard
//! (Enter/Space), accessibility (role, label, state) and idleness after
//! settling.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Button, Md3Fab, Md3IconButton};

const W: f32 = 400.0;
const H: f32 = 200.0;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W, H)
}

fn focus(w: &mut dyn Widget) {
    w.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
}

fn press(w: &mut dyn Widget, code: u32) {
    w.handle_event(&key(code), rect());
}

#[test]
fn button_enter_activates_click_and_disabled_ignores_it() -> Result<(), String> {
    let clicks = Rc::new(Cell::new(0_u32));
    let c = clicks.clone();
    let mut b =
        Md3Button::new("Save", ButtonVariant::Filled).with_on_click(move || c.set(c.get() + 1));
    std_layout(&mut b, W)?;
    focus(&mut b);
    press(&mut b, ENTER);
    assert_eq!(clicks.get(), 1, "Enter activates the focused button");

    let off = Rc::new(Cell::new(0_u32));
    let o = off.clone();
    let mut d = Md3Button::new("Save", ButtonVariant::Filled)
        .with_disabled(true)
        .with_on_click(move || o.set(o.get() + 1));
    std_layout(&mut d, W)?;
    focus(&mut d);
    press(&mut d, ENTER);
    assert_eq!(off.get(), 0, "disabled does not fire");
    Ok(())
}

#[test]
fn button_a11y_node_has_button_role_label_focus_and_disabled_state() -> Result<(), String> {
    let mut b = Md3Button::new("Save", ButtonVariant::Filled);
    let r = std_layout(&mut b, W)?;
    let node = A11yQuery::of_widget(&b, r);
    let found = node
        .by_role(AccessibilityRole::Button)
        .first()
        .copied()
        .ok_or("button without node")?;
    assert_eq!(found.label.as_deref(), Some("Save"));
    assert!(found.is_focusable && !found.is_disabled);
    focus(&mut b);
    let focused = A11yQuery::of_widget(&b, r);
    assert!(focused.focused().is_some(), "focus shows in the tree");

    let mut d = Md3Button::new("Save", ButtonVariant::Filled).with_disabled(true);
    let r = std_layout(&mut d, W)?;
    let node = A11yQuery::of_widget(&d, r);
    let disabled = node
        .by_role(AccessibilityRole::Button)
        .first()
        .copied()
        .ok_or("disabled button without node")?;
    assert!(disabled.is_disabled, "disabled state on the node");
    Ok(())
}

#[test]
fn fab_label_role_and_enter_click() -> Result<(), String> {
    let clicks = Rc::new(Cell::new(0_u32));
    let c = clicks.clone();
    let mut fab = Md3Fab::regular(md3_icons::Md3IconPaths::ADD, "Create")
        .with_on_click(move || c.set(c.get() + 1));
    let r = std_layout(&mut fab, W)?;
    let q = A11yQuery::of_widget(&fab, r);
    let node = q
        .by_role(AccessibilityRole::Button)
        .first()
        .copied()
        .ok_or("FAB without node")?;
    assert_eq!(node.label.as_deref(), Some("Create"));
    focus(&mut fab);
    press(&mut fab, ENTER);
    assert_eq!(clicks.get(), 1, "Enter activates the FAB");
    Ok(())
}

#[test]
fn icon_button_space_toggles_selected_state() -> Result<(), String> {
    let toggles = Rc::new(Cell::new(0_u32));
    let t = toggles.clone();
    let mut ib = Md3IconButton::new("", "Favorite")
        .toggleable(Some("star"), false)
        .with_on_toggle(move |_| t.set(t.get() + 1));
    let r = std_layout(&mut ib, W)?;
    assert!(!ib.is_selected());
    focus(&mut ib);
    press(&mut ib, SPACE);
    assert!(ib.is_selected(), "Space selects the icon button");
    assert_eq!(toggles.get(), 1);
    let q = A11yQuery::of_widget(&ib, r);
    let node = q
        .by_role(AccessibilityRole::Button)
        .first()
        .copied()
        .ok_or("icon button without node")?;
    assert_eq!(node.label.as_deref(), Some("Favorite"));
    Ok(())
}

#[test]
fn buttons_are_idle_once_settled() -> Result<(), String> {
    let mut b = Md3Button::new("Save", ButtonVariant::Filled);
    assert_idle(&mut b, rect())?;
    let mut fab = Md3Fab::regular(md3_icons::Md3IconPaths::ADD, "New");
    assert_idle(&mut fab, rect())?;
    let mut ib = Md3IconButton::new("", "Play");
    assert_idle(&mut ib, rect())
}
