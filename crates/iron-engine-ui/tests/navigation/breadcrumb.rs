//! Breadcrumb (`Md3Breadcrumb`). Eight items at 300 px show the
//! first, "…" and the last two; the menu leads to a hidden item; the last is the
//! current page (`current = page`); the keyboard is roving with a single Tab stop;
//! and the size matrix settles with no work at rest.

use crate::support;
use crate::support::widgets::focus;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleCurrent};
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{BreadcrumbItem, Md3Breadcrumb};

const WIDTH: f32 = 300.0;
const END: u32 = 35;
const HOME: u32 = 36;
const ESCAPE: u32 = 27;
const LABELS: [&str; 8] = [
    "Start",
    "Clients",
    "Contracts",
    "Projects",
    "Tickets",
    "People",
    "May",
    "Details",
];

/// Breadcrumb with a record of the indices chosen in `on_navigate`.
fn trail(labels: &[&str]) -> (Md3Breadcrumb, Rc<RefCell<Vec<usize>>>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    let items = labels.iter().map(|l| BreadcrumbItem::new(*l)).collect();
    let w = Md3Breadcrumb::new(items).with_on_navigate(move |i| seen.borrow_mut().push(i));
    (w, log)
}

/// Layout and one overlay frame: the menu only positions itself against the window
/// (viewport) that painting registers.
fn laid_out(w: &mut Md3Breadcrumb, width: f32) -> Result<LayoutRect, String> {
    let r = std_layout(w, width)?;
    let window = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    w.render_overlay(r, window, &ThemeManager::default(), &mut prims);
    w.render_overlay_text(r, window, &ThemeManager::default(), &mut text);
    Ok(r)
}

fn press(w: &mut dyn Widget, r: LayoutRect, code: u32) -> EventResponse {
    w.handle_event(&key(code), r)
}

/// Label of the node pointed to by the breadcrumb's `active_descendant`.
fn active_label(w: &Md3Breadcrumb, r: LayoutRect) -> Option<String> {
    let q = A11yQuery::of_widget(w, r);
    let nav = q.by_role(AccessibilityRole::Navigation);
    let owner = nav.first()?.id;
    q.active_descendant_of(owner).and_then(|n| n.label.clone())
}

fn center_of(w: &Md3Breadcrumb, r: LayoutRect, label: &str) -> Result<(f32, f32), String> {
    let q = A11yQuery::of_widget(w, r);
    let node = q
        .by_label(label)
        .ok_or_else(|| format!("no node {label}"))?;
    Ok(center(node.bounds))
}

#[test]
fn eight_items_at_300px_show_first_overflow_and_last_two() -> Result<(), String> {
    let (mut w, _) = trail(&LABELS);
    let r = laid_out(&mut w, WIDTH)?;
    assert_eq!(w.visible(WIDTH), vec![Some(0), None, Some(6), Some(7)]);
    assert_eq!(w.hidden(WIDTH), vec![1, 2, 3, 4, 5]);

    let q = A11yQuery::of_widget(&w, r);
    let links: Vec<&str> = q
        .by_role(AccessibilityRole::Link)
        .iter()
        .filter_map(|n| n.label.as_deref())
        .collect();
    assert_eq!(links, ["Start", "May", "Details"]);
    let nav = q.by_role(AccessibilityRole::Navigation);
    assert_eq!(nav.len(), 1, "a single navigation group");
    assert_eq!(nav[0].label.as_deref(), Some("Breadcrumb navigation"));
    let overflow = q.by_role(AccessibilityRole::Button);
    assert_eq!(overflow.len(), 1, "the \"…\" button is the only button");
    assert!(
        overflow[0].bounds.height >= 48.0,
        "48 dp touch target, measured {}",
        overflow[0].bounds.height
    );
    Ok(())
}

#[test]
fn short_trail_keeps_every_item_and_no_overflow() -> Result<(), String> {
    let (mut w, _) = trail(&LABELS[..3]);
    let r = laid_out(&mut w, WIDTH)?;
    assert_eq!(w.visible(WIDTH), vec![Some(0), Some(1), Some(2)]);
    let q = A11yQuery::of_widget(&w, r);
    assert_eq!(q.by_role(AccessibilityRole::Button).len(), 0);
    Ok(())
}

#[test]
fn last_item_is_the_current_page_and_not_a_hidden_link_target() -> Result<(), String> {
    let (mut w, log) = trail(&LABELS);
    let r = laid_out(&mut w, WIDTH)?;
    let q = A11yQuery::of_widget(&w, r);
    let last = q.by_label("Details").ok_or("no node Details")?;
    assert!(matches!(last.current, Some(AccessibleCurrent::Page)));
    let first = q.by_label("Start").ok_or("no node Start")?;
    assert!(first.current.is_none(), "only the current page has current");

    focus(&mut w, r);
    assert!(w.is_focusable());
    press(&mut w, r, END);
    press(&mut w, r, 13);
    assert!(
        log.borrow().is_empty(),
        "the current page does not navigate"
    );
    Ok(())
}

#[test]
fn keyboard_roves_over_one_tab_stop_and_enter_navigates() -> Result<(), String> {
    let (mut w, log) = trail(&LABELS);
    let r = laid_out(&mut w, WIDTH)?;
    focus(&mut w, r);
    assert_eq!(active_label(&w, r).as_deref(), Some("Start"));

    press(&mut w, r, RIGHT);
    assert_eq!(
        active_label(&w, r).as_deref(),
        Some("Show hidden items"),
        "Right goes to the \"…\" button"
    );
    press(&mut w, r, LEFT);
    assert_eq!(active_label(&w, r).as_deref(), Some("Start"));

    press(&mut w, r, END);
    assert_eq!(active_label(&w, r).as_deref(), Some("Details"));
    press(&mut w, r, HOME);
    assert_eq!(active_label(&w, r).as_deref(), Some("Start"));

    assert_eq!(press(&mut w, r, 13), EventResponse::Consumed);
    assert_eq!(*log.borrow(), vec![0], "Enter on the first item navigates");
    Ok(())
}

#[test]
fn overflow_menu_opens_from_keyboard_and_navigates_to_a_hidden_item() -> Result<(), String> {
    let (mut w, log) = trail(&LABELS);
    let r = laid_out(&mut w, WIDTH)?;
    focus(&mut w, r);
    press(&mut w, r, RIGHT);
    press(&mut w, r, 13);
    assert!(w.is_menu_open(), "Enter on the \"…\" button opens the menu");

    let q = A11yQuery::of_widget(&w, r);
    let items: Vec<&str> = q
        .by_role(AccessibilityRole::MenuItem)
        .iter()
        .filter_map(|n| n.label.as_deref())
        .collect();
    assert_eq!(
        items,
        ["Clients", "Contracts", "Projects", "Tickets", "People"]
    );

    // First item highlighted; Down goes to "Contracts" (index 2).
    press(&mut w, r, DOWN);
    press(&mut w, r, 13);
    assert!(!w.is_menu_open(), "choosing closes the menu");
    assert_eq!(*log.borrow(), vec![2]);
    Ok(())
}

#[test]
fn escape_closes_the_menu_without_navigating() -> Result<(), String> {
    let (mut w, log) = trail(&LABELS);
    let r = laid_out(&mut w, WIDTH)?;
    focus(&mut w, r);
    press(&mut w, r, RIGHT);
    press(&mut w, r, 13);
    assert!(w.is_menu_open());
    press(&mut w, r, ESCAPE);
    assert!(!w.is_menu_open());
    assert!(log.borrow().is_empty());
    Ok(())
}

#[test]
fn pointer_opens_the_overflow_menu_and_picks_a_hidden_item() -> Result<(), String> {
    let (mut w, log) = trail(&LABELS);
    let r = laid_out(&mut w, WIDTH)?;
    let (x, y) = center_of(&w, r, OVERFLOW_LABEL)?;
    click(&mut w, r, x, y);
    assert!(w.is_menu_open(), "clicking the \"…\" button opens the menu");

    let (x, y) = center_of(&w, r, "Projects")?;
    click(&mut w, r, x, y);
    assert!(!w.is_menu_open());
    assert_eq!(*log.borrow(), vec![3]);
    Ok(())
}

const OVERFLOW_LABEL: &str = "Show hidden items";

#[test]
fn matrix_settles_with_zero_idle_work() -> Result<(), String> {
    let cases: [(usize, f32, usize); 6] = [
        (8, 300.0, 4),
        (8, 600.0, 4),
        (3, 300.0, 4),
        (2, 120.0, 4),
        (0, 300.0, 4),
        (12, 200.0, 6),
    ];
    for (n, width, max) in cases {
        let labels: Vec<String> = (0..n).map(|i| format!("Level {i}")).collect();
        let items = labels
            .iter()
            .map(|l| BreadcrumbItem::new(l.as_str()))
            .collect();
        let mut w = Md3Breadcrumb::new(items).with_max_visible(max);
        let r = laid_out(&mut w, width)?;
        assert_idle(&mut w, r).map_err(|e| format!("n={n} width={width}: {e}"))?;

        if !w.hidden(width).is_empty() {
            focus(&mut w, r);
            press(&mut w, r, RIGHT);
            press(&mut w, r, 13);
            assert_idle(&mut w, r).map_err(|e| format!("menu n={n} width={width}: {e}"))?;
        }
    }
    Ok(())
}

/// An item with an address is a real link: its node carries the
/// URL (the web mirror makes it an `<a href>`), and Ctrl+click or the
/// middle button open it in a new tab instead of navigating here.
#[test]
fn items_with_an_address_open_in_a_new_tab_with_ctrl_or_the_middle_button() -> Result<(), String> {
    let navigated = Rc::new(RefCell::new(Vec::new()));
    let opened = Rc::new(RefCell::new(Vec::new()));
    let (seen, tabs) = (navigated.clone(), opened.clone());
    let mut w = Md3Breadcrumb::new(vec![
        BreadcrumbItem::new("Start").with_href("/"),
        BreadcrumbItem::new("Clients"),
        BreadcrumbItem::new("Details").with_href("/clientes/7"),
    ])
    .with_on_navigate(move |i| seen.borrow_mut().push(i))
    .with_on_open_in_new_tab(move |i| tabs.borrow_mut().push(i));
    let r = laid_out(&mut w, 600.0)?;
    let q = A11yQuery::of_widget(&w, r);
    let url = |label: &str| q.by_label(label).and_then(|n| n.link_url.clone());
    assert_eq!(url("Start").as_deref(), Some("/"));
    assert_eq!(url("Clients"), None, "no address, no URL");
    assert_eq!(
        url("Details"),
        None,
        "the current page is not a link target"
    );

    let (x, y) = center_of(&w, r, "Start")?;
    // Ctrl+click: a new tab, no navigation here.
    w.handle_event(&DomEvent::pointer_down(x, y, 0), r);
    w.handle_event(&DomEvent::pointer_up(x, y, 0), r);
    w.handle_event(&DomEvent::click(x, y).with_modifiers(true, false, false), r);
    assert_eq!(*opened.borrow(), vec![0]);
    assert!(navigated.borrow().is_empty());
    // Middle button (down and up, no click).
    w.handle_event(&DomEvent::pointer_down(x, y, 1), r);
    w.handle_event(&DomEvent::pointer_up(x, y, 1), r);
    assert_eq!(*opened.borrow(), vec![0, 0]);
    // A plain click still navigates.
    click(&mut w, r, x, y);
    assert_eq!(*navigated.borrow(), vec![0]);
    // Without an address Ctrl+click navigates as before.
    let (x, y) = center_of(&w, r, "Clients")?;
    w.handle_event(&DomEvent::click(x, y).with_modifiers(true, false, false), r);
    w.handle_event(&DomEvent::pointer_down(x, y, 1), r);
    w.handle_event(&DomEvent::pointer_up(x, y, 1), r);
    assert_eq!(*navigated.borrow(), vec![0, 1]);
    assert_eq!(*opened.borrow(), vec![0, 0]);
    Ok(())
}
