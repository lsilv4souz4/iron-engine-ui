//! Navigation bar, rail and drawer.
//! Arrows and Enter, `Navigation` role and selected destination, and idleness.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    DrawerEntry, Md3NavigationBar, Md3NavigationDrawer, Md3NavigationRail, NavDestination,
};

const W: f32 = 480.0;
const H: f32 = 120.0;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W, H)
}

fn destinations() -> Vec<NavDestination> {
    vec![
        NavDestination::new("Home", "home"),
        NavDestination::new("Search", "search"),
        NavDestination::new("Profile", "person"),
    ]
}

fn focus(w: &mut dyn Widget) {
    w.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
}

fn press(w: &mut dyn Widget, code: u32) {
    w.handle_event(&key(code), rect());
}

#[test]
fn navigation_bar_arrows_move_focus_and_enter_selects() -> Result<(), String> {
    let picked = Rc::new(RefCell::new(Vec::new()));
    let p = picked.clone();
    let mut bar = Md3NavigationBar::new("Main", destinations())
        .with_selected(0)
        .with_on_selected(move |i| p.borrow_mut().push(i));
    std_layout(&mut bar, W)?;
    focus(&mut bar);
    press(&mut bar, RIGHT);
    assert_eq!(bar.focus_index(), 1, "Right moves focus forward");
    press(&mut bar, ENTER);
    assert_eq!(bar.selected(), 1, "Enter selects the focused destination");
    assert_eq!(picked.borrow().as_slice(), &[1]);
    Ok(())
}

#[test]
fn navigation_bar_a11y_exposes_navigation_landmark_and_destinations() -> Result<(), String> {
    let mut bar = Md3NavigationBar::new("Main", destinations()).with_selected(1);
    let r = std_layout(&mut bar, W)?;
    let q = A11yQuery::of_widget(&bar, r);
    let nav = q
        .by_role(AccessibilityRole::Navigation)
        .first()
        .copied()
        .ok_or("bar has no Navigation role")?;
    assert_eq!(nav.label.as_deref(), Some("Main"));
    assert!(q.by_label("Home").is_some(), "destination with a label");
    q.assert_tree_valid()
}

#[test]
fn navigation_rail_down_arrow_and_enter_select_destination() -> Result<(), String> {
    let mut rail = Md3NavigationRail::new("Rail", destinations()).with_selected(0);
    std_layout(&mut rail, W)?;
    focus(&mut rail);
    press(&mut rail, DOWN);
    assert_eq!(
        rail.focus_index(),
        1,
        "Down moves forward in the vertical rail"
    );
    press(&mut rail, ENTER);
    assert_eq!(rail.selected(), 1);
    Ok(())
}

#[test]
fn navigation_drawer_destinations_keep_selection_and_expose_navigation() -> Result<(), String> {
    let entries: Vec<DrawerEntry> = Md3NavigationDrawer::destinations_only(destinations());
    let mut drawer = Md3NavigationDrawer::standard("Menu", entries).with_selected(2);
    let r = std_layout(&mut drawer, W)?;
    assert_eq!(drawer.selected(), 2);
    let q = A11yQuery::of_widget(&drawer, r);
    assert!(
        !q.by_role(AccessibilityRole::Navigation).is_empty(),
        "the drawer exposes navigation"
    );
    Ok(())
}

#[test]
fn navigation_widgets_are_idle_once_settled() -> Result<(), String> {
    let mut bar = Md3NavigationBar::new("Main", destinations());
    assert_idle(&mut bar, rect())?;
    let mut rail = Md3NavigationRail::new("Rail", destinations());
    assert_idle(&mut rail, rect())?;
    let entries = Md3NavigationDrawer::destinations_only(destinations());
    let mut drawer = Md3NavigationDrawer::standard("Menu", entries);
    assert_idle(&mut drawer, rect())
}
