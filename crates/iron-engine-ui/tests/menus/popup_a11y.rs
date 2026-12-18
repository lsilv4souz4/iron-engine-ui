//! Popup and `Menu` node of the menu button, stable
//! ids of the submenus, real tooltip rectangle and the rating's focus
//! ring (only when focused).

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleHasPopup};
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;

fn nested_items() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::new("p", "Parent").with_submenu(vec![
            Md3MenuItem::new("x", "Child X"),
            Md3MenuItem::new("y", "Child Y"),
        ]),
        Md3MenuItem::new("q", "Other"),
    ]
}

fn key_event(code: KeyCode) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code.vk(),
        shift: false,
        ctrl: false,
        alt: false,
    })
}

#[test]
fn menu_button_exposes_popup_and_menu_container_when_open() -> Result<(), String> {
    let menu = Md3MenuButton::new("Actions", nested_items());
    let id = menu.id();
    let mut root: Box<dyn Widget> = Box::new(menu);
    let f = Frame::draw(&mut root, 400.0, 300.0);
    let r = f.boxes[&id];
    let closed = A11yQuery::of_frame(root.as_ref(), &f);
    let button = closed.tree.nodes.get(&id).ok_or("button has no node")?;
    assert_eq!(button.has_popup, Some(AccessibleHasPopup::Menu));
    assert_eq!(button.expanded, Some(false));
    assert!(closed.by_role(AccessibilityRole::Menu).is_empty());

    click(root.as_mut(), r, r.x + 10.0, r.y + 10.0);
    let f = Frame::draw(&mut root, 400.0, 300.0);
    let open = A11yQuery::of_frame(root.as_ref(), &f);
    let menus = open.by_role(AccessibilityRole::Menu);
    assert_eq!(menus.len(), 1, "one Menu node when open");
    let items = open.by_role(AccessibilityRole::MenuItem);
    assert_eq!(items.len(), 2);
    assert!(
        items
            .iter()
            .all(|i| open.parent_of(i.id).map(|p| p.id) == Some(menus[0].id)),
        "the Menu holds its items"
    );
    open.assert_tree_valid()?;
    assert_eq!(
        open.tree.nodes.get(&id).and_then(|n| n.expanded),
        Some(true)
    );
    Ok(())
}

#[test]
fn submenu_item_ids_are_stable_across_reopen() -> Result<(), String> {
    let menu = Md3MenuButton::new("Actions", nested_items());
    let id = menu.id();
    let mut root: Box<dyn Widget> = Box::new(menu);
    let rect = Frame::draw(&mut root, 400.0, 300.0).boxes[&id];
    let mut child_ids = Vec::new();
    for _ in 0..2 {
        click(root.as_mut(), rect, rect.x + 10.0, rect.y + 10.0);
        root.handle_event(&key_event(KeyCode::ArrowDown), rect);
        root.handle_event(&key_event(KeyCode::ArrowRight), rect);
        let f = Frame::draw(&mut root, 400.0, 300.0);
        let query = A11yQuery::of_frame(root.as_ref(), &f);
        let child = query
            .by_role(AccessibilityRole::MenuItem)
            .into_iter()
            .find(|n| n.label.as_deref() == Some("Child X"))
            .map(|n| n.id)
            .ok_or("submenu has no item Child X")?;
        child_ids.push(child);
        root.handle_event(&key_event(KeyCode::Escape), rect);
        Frame::draw(&mut root, 400.0, 300.0);
    }
    assert_eq!(
        child_ids[0], child_ids[1],
        "the submenu id does not change on reopen"
    );
    Ok(())
}

#[test]
fn tooltip_node_uses_the_placed_rect_not_an_empty_one() -> Result<(), String> {
    let mut tip = Md3TooltipBox::new(
        Md3Button::new("Ok", ButtonVariant::Filled),
        TooltipContent::plain("Test tip"),
    );
    tip.show();
    let mut root: Box<dyn Widget> = Box::new(tip);
    let frame = Frame::draw(&mut root, 400.0, 300.0);
    let anchor = frame.boxes[&root.id()];
    let query = A11yQuery::of_frame(root.as_ref(), &frame);
    let node = query
        .tree
        .nodes
        .values()
        .find(|n| n.role == AccessibilityRole::Tooltip)
        .ok_or("tooltip has no node")?;
    assert!(
        node.bounds.width > 0.0 && node.bounds.height > 0.0,
        "bounds {:?} anchor {:?}",
        node.bounds,
        anchor
    );
    let b = node.bounds;
    let below = b.y >= anchor.y + anchor.height;
    let above = b.y + b.height <= anchor.y;
    assert!(below || above, "the tip does not overlap the anchor");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs fresh thread-local state; wasm32 runs every test on one thread (passes alone)"
)]
fn rating_draws_focus_ring_only_when_focused() -> Result<(), String> {
    let rating = Md3Rating::new("Rating", 0.0);
    let id = rating.id();
    let mut root: Box<dyn Widget> = Box::new(rating);
    let unfocused = Frame::draw(&mut root, 320.0, 80.0);
    let rect = unfocused.boxes[&id];
    let base = unfocused.instances.len();
    root.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let focused = Frame::draw(&mut root, 320.0, 80.0);
    assert_eq!(focused.instances.len(), base + 1, "ring only with focus");
    root.handle_event(&DomEvent::new(DomEventKind::Blur), rect);
    let blurred = Frame::draw(&mut root, 320.0, 80.0);
    assert_eq!(blurred.instances.len(), base);
    Ok(())
}
