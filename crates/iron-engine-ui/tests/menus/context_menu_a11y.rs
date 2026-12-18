//! Context menu accessibility tree. The `Menu` node
//! publishes `active_descendant` pointing to the lit item at the deepest open
//! level; the items are virtual nodes with a typed role, `toggled`,
//! position in the set (separators excluded) and `has_popup`/`expanded` on
//! submenus; each open submenu becomes a `Menu` node followed by its items.
//! The ids are stable per index path. A menu another widget opens (a
//! message's actions, a breadcrumb's "…") is controlled by its trigger and
//! its lit item is the focused node's active descendant.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleToggled};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    BreadcrumbItem, CalendarDate, ChatAuthor, ChatMessage, ChatTimestamp, Md3Breadcrumb,
    Md3ChatBubble, Md3ContextMenu, Md3MenuButton, Md3MenuItem,
};

const W: f32 = 400.0;
const H: f32 = 300.0;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W, H)
}

fn focus(w: &mut dyn Widget) {
    w.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
}

fn press(w: &mut dyn Widget, code: u32) {
    w.handle_event(&key(code), rect());
}

fn labelled<'a>(nodes: &'a [&AccessibleNode], label: &str) -> Option<&'a AccessibleNode> {
    nodes
        .iter()
        .copied()
        .find(|n| n.label.as_deref() == Some(label))
}

fn all_nodes(q: &A11yQuery) -> Vec<&AccessibleNode> {
    let mut nodes: Vec<&AccessibleNode> = q.tree.nodes.values().collect();
    nodes.sort_by_key(|n| n.id.0);
    nodes
}

fn count_label(q: &A11yQuery, label: &str) -> usize {
    all_nodes(q)
        .into_iter()
        .filter(|n| n.label.as_deref() == Some(label))
        .count()
}

#[test]
fn context_menu_typed_items_toggled_and_positions() -> Result<(), String> {
    let mut ctx = Md3ContextMenu::new(vec![
        Md3MenuItem::checkbox("a", "A", true),
        Md3MenuItem::separator(),
        Md3MenuItem::radio("b", "B", false),
        Md3MenuItem::new("c", "C"),
    ]);
    ctx.show(20.0, 20.0);
    let q = A11yQuery::of_widget(&ctx, ctx.bounds());

    assert_eq!(q.by_role(AccessibilityRole::MenuItemCheckBox).len(), 1);
    assert_eq!(q.by_role(AccessibilityRole::MenuItemRadio).len(), 1);
    assert_eq!(q.by_role(AccessibilityRole::MenuItem).len(), 1);

    let checkbox = q
        .by_role(AccessibilityRole::MenuItemCheckBox)
        .first()
        .copied()
        .ok_or("checkbox has no node")?;
    assert_eq!(
        checkbox.toggled,
        Some(AccessibleToggled::True),
        "checkbox is checked"
    );

    let radio = q
        .by_role(AccessibilityRole::MenuItemRadio)
        .first()
        .copied()
        .ok_or("radio has no node")?;
    assert_eq!(
        radio.toggled,
        Some(AccessibleToggled::False),
        "radio is unchecked"
    );

    // Items (without the Menu root or the separator) take positions 1..3 of 3.
    let mut positions: Vec<(Option<usize>, Option<usize>)> = all_nodes(&q)
        .into_iter()
        .filter(|n| n.role != AccessibilityRole::Menu && n.role != AccessibilityRole::Separator)
        .map(|n| (n.pos_in_set, n.set_size))
        .collect();
    positions.sort();
    assert_eq!(
        positions,
        vec![(Some(1), Some(3)), (Some(2), Some(3)), (Some(3), Some(3))],
        "positions 1..3 of 3, without the separator"
    );

    // The separator has its own node, not focusable and with no position in the set.
    let separators: Vec<&AccessibleNode> = q.by_role(AccessibilityRole::Separator);
    assert_eq!(separators.len(), 1, "one Separator node");
    let sep = separators[0];
    assert!(!sep.is_focusable, "the separator does not receive focus");
    assert_eq!(sep.pos_in_set, None, "separator has no pos_in_set");
    assert_eq!(sep.set_size, None, "separator has no set_size");

    // Menu root + three items + separator.
    assert_eq!(q.tree.nodes.len(), 5, "root, three items and the separator");
    Ok(())
}

#[test]
fn context_menu_submenu_expands_and_ids_are_stable() -> Result<(), String> {
    let mut ctx = Md3ContextMenu::new(vec![
        Md3MenuItem::new("plano", "Plan"),
        Md3MenuItem::new("mais", "More")
            .with_submenu(vec![Md3MenuItem::new("x", "X"), Md3MenuItem::new("y", "Y")]),
    ]);
    ctx.show(20.0, 20.0);
    std_layout(&mut ctx, W)?;
    focus(&mut ctx);

    // Go down until "More" is lit (index 1), without depending on the internal order.
    for _ in 0..4 {
        if ctx.hovered_index() == Some(1) {
            break;
        }
        press(&mut ctx, DOWN);
    }
    if ctx.hovered_index() != Some(1) {
        return Err("\"More\" did not light up".into());
    }
    press(&mut ctx, RIGHT);

    let q = A11yQuery::of_widget(&ctx, ctx.bounds());
    let mais = q.by_label("More").ok_or("More item has no node")?;
    assert_eq!(mais.expanded, Some(true), "an open submenu sets expanded");
    assert_eq!(
        q.by_role(AccessibilityRole::Menu).len(),
        2,
        "root and nested submenu"
    );
    let nodes = all_nodes(&q);
    let items: Vec<&AccessibleNode> = nodes
        .iter()
        .copied()
        .filter(|n| n.role != AccessibilityRole::Menu)
        .collect();
    let x = labelled(&items, "X").ok_or("submenu item X has no node")?;
    labelled(&items, "Y").ok_or("submenu item Y has no node")?;
    labelled(&items, "Plan").ok_or("Plan item has no node")?;

    let root_active = q
        .active_descendant_of(ctx.id)
        .ok_or("root has no active descendant")?;
    assert_eq!(root_active.id, x.id, "the active descendant is item X");

    let first_ids: Vec<WidgetId> = all_nodes(&q).iter().map(|n| n.id).collect();
    let q2 = A11yQuery::of_widget(&ctx, ctx.bounds());
    let second_ids: Vec<WidgetId> = all_nodes(&q2).iter().map(|n| n.id).collect();
    assert_eq!(first_ids, second_ids, "stable ids across frames");
    Ok(())
}

#[test]
fn menu_button_tree_has_one_menu_and_no_duplicate_items() -> Result<(), String> {
    let items = vec![
        Md3MenuItem::new("copiar", "Copy"),
        Md3MenuItem::new("colar", "Paste"),
    ];
    let mut root: Box<dyn Widget> = Box::new(Md3MenuButton::new("Options", items));
    Frame::draw(&mut root, W, H);
    focus(root.as_mut());
    press(root.as_mut(), ENTER);
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);

    assert!(
        !q.by_role(AccessibilityRole::Button).is_empty(),
        "menu button node"
    );
    assert_eq!(
        q.by_role(AccessibilityRole::Menu).len(),
        1,
        "one Menu container"
    );
    assert_eq!(count_label(&q, "Copy"), 1, "\"Copy\" appears once");
    assert_eq!(count_label(&q, "Paste"), 1, "\"Paste\" appears once");
    Ok(())
}

#[test]
fn context_menu_with_submenu_is_idle_once_settled() -> Result<(), String> {
    let mut ctx = Md3ContextMenu::new(vec![
        Md3MenuItem::new("plano", "Plan"),
        Md3MenuItem::new("mais", "More")
            .with_submenu(vec![Md3MenuItem::new("x", "X"), Md3MenuItem::new("y", "Y")]),
    ]);
    ctx.show(20.0, 20.0);
    std_layout(&mut ctx, W)?;
    focus(&mut ctx);
    press(&mut ctx, DOWN);
    press(&mut ctx, DOWN);
    press(&mut ctx, RIGHT);
    assert_idle(&mut ctx, rect())
}

/// The label of the node `label` nests in.
fn parent_label(q: &A11yQuery, label: &str) -> Result<Option<String>, String> {
    let node = q.by_label(label).ok_or(format!("{label} has no node"))?;
    Ok(q.parent_of(node.id).and_then(|p| p.label.clone()))
}

#[test]
fn menu_button_items_nest_inside_its_menu_and_submenu() -> Result<(), String> {
    // APG menu button: the items sit inside the `Menu` the button controls,
    // and an open submenu sits beside its item with its items inside it.
    let items = vec![
        Md3MenuItem::new("copy", "Copy"),
        Md3MenuItem::new("more", "More")
            .with_submenu(vec![Md3MenuItem::new("x", "X"), Md3MenuItem::new("y", "Y")]),
    ];
    let mut root: Box<dyn Widget> = Box::new(Md3MenuButton::new("Options", items));
    Frame::draw(&mut root, W, H);
    focus(root.as_mut());
    press(root.as_mut(), ENTER);
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let menus = q.by_role(AccessibilityRole::Menu);
    let menu = menus.first().ok_or("no Menu")?;
    let button = q
        .by_role(AccessibilityRole::Button)
        .first()
        .copied()
        .ok_or("no button")?;
    assert_eq!(
        button.controls,
        vec![menu.id],
        "the button controls the menu"
    );
    assert_eq!(parent_label(&q, "Copy")?.as_deref(), Some("Options"));
    assert_eq!(parent_label(&q, "More")?.as_deref(), Some("Options"));

    // Open the submenu of "More".
    let button_id = button.id;
    for _ in 0..3 {
        let frame = Frame::draw(&mut root, W, H);
        let q = A11yQuery::of_frame(root.as_ref(), &frame);
        let lit = q
            .active_descendant_of(button_id)
            .and_then(|a| a.label.clone());
        if lit.as_deref() == Some("More") {
            break;
        }
        press(root.as_mut(), DOWN);
    }
    press(root.as_mut(), RIGHT);
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    assert_eq!(
        q.by_role(AccessibilityRole::Menu).len(),
        2,
        "menu and submenu"
    );
    let sub = q
        .by_role(AccessibilityRole::Menu)
        .into_iter()
        .find(|m| m.label.as_deref() == Some("More"))
        .ok_or("no submenu named after its item")?;
    assert_eq!(
        q.parent_of(sub.id).and_then(|p| p.label.clone()).as_deref(),
        Some("Options"),
        "the submenu sits inside the menu, beside its item"
    );
    assert_eq!(parent_label(&q, "X")?.as_deref(), Some("More"));
    assert_eq!(parent_label(&q, "Y")?.as_deref(), Some("More"));
    Ok(())
}

#[test]
fn context_menu_submenu_items_nest_inside_the_submenu() -> Result<(), String> {
    let mut ctx = Md3ContextMenu::new(vec![
        Md3MenuItem::new("plano", "Plan"),
        Md3MenuItem::new("mais", "More")
            .with_submenu(vec![Md3MenuItem::new("x", "X"), Md3MenuItem::new("y", "Y")]),
    ]);
    ctx.show(20.0, 20.0);
    std_layout(&mut ctx, W)?;
    focus(&mut ctx);
    for _ in 0..4 {
        if ctx.hovered_index() == Some(1) {
            break;
        }
        press(&mut ctx, DOWN);
    }
    press(&mut ctx, RIGHT);
    let q = A11yQuery::of_widget(&ctx, ctx.bounds());
    q.assert_tree_valid()?;
    let plan = q.by_label("Plan").ok_or("no Plan")?;
    assert_eq!(q.parent_of(plan.id).map(|p| p.id), Some(ctx.id));
    let sub = q
        .by_role(AccessibilityRole::Menu)
        .into_iter()
        .find(|m| m.id != ctx.id)
        .ok_or("no submenu")?;
    assert_eq!(q.parent_of(sub.id).map(|p| p.id), Some(ctx.id));
    let x = q.by_label("X").ok_or("no X")?;
    assert_eq!(q.parent_of(x.id).map(|p| p.id), Some(sub.id));
    Ok(())
}

/// The trigger `trigger` of an open menu controls (`aria-controls`) the
/// `Menu` node, which is in the tree, and both the `Menu` and the focused
/// node `focused` point to the lit item. Returns the lit item's label.
fn lit_through_link(
    q: &A11yQuery,
    trigger: WidgetId,
    focused: WidgetId,
) -> Result<Option<String>, String> {
    q.assert_tree_valid()?;
    let node = q.tree.nodes.get(&trigger).ok_or("no trigger node")?;
    assert!(node.has_popup.is_some(), "the trigger has a popup");
    assert_eq!(node.expanded, Some(true), "the trigger is expanded");
    let [menu] = node.controls.as_slice() else {
        return Err(format!("the trigger controls {:?}", node.controls));
    };
    let menu = q
        .tree
        .nodes
        .get(menu)
        .ok_or("the controlled Menu is missing")?;
    assert_eq!(menu.role, AccessibilityRole::Menu);
    let from_menu = q.active_descendant_of(menu.id).map(|n| n.id);
    let from_focus = q.active_descendant_of(focused).map(|n| n.id);
    assert_eq!(
        from_menu, from_focus,
        "the Menu and the focused node agree on the lit item"
    );
    Ok(q.active_descendant_of(menu.id)
        .and_then(|n| n.label.clone()))
}

fn chat_message() -> ChatMessage {
    ChatMessage::text(
        "m1",
        ChatAuthor::new("ana", "Ana"),
        ChatTimestamp::new(CalendarDate::new(2026, 11, 4), 14, 5),
        "Hello!",
    )
}

#[test]
fn chat_bubble_actions_menu_is_controlled_and_follows_the_arrows() -> Result<(), String> {
    let mut bubble = Md3ChatBubble::new(&chat_message()).with_on_reply(|_| {});
    let rect = std_layout(&mut bubble, W)?;
    let id = bubble.id();
    let closed = A11yQuery::of_widget(&bubble, rect);
    let node = closed.tree.nodes.get(&id).ok_or("no bubble node")?;
    assert!(node.has_popup.is_some(), "the message has an actions menu");
    assert_eq!(node.expanded, Some(false));
    assert!(node.controls.is_empty(), "a closed menu is not controlled");

    bubble.open_menu();
    assert!(bubble.is_menu_open());
    let mut lit = Vec::new();
    for _ in 0..2 {
        bubble.dispatch_event_to_target(id, &key(DOWN), rect);
        let q = A11yQuery::of_widget(&bubble, rect);
        lit.push(lit_through_link(&q, id, id)?);
    }
    assert!(
        lit.iter().all(Option::is_some),
        "an item is lit after each arrow: {lit:?}"
    );
    assert_ne!(lit[0], lit[1], "the active descendant follows the arrows");
    assert!(lit.contains(&Some("Reply".to_owned())), "{lit:?}");
    Ok(())
}

#[test]
fn breadcrumb_overflow_menu_is_controlled_and_follows_the_arrows() -> Result<(), String> {
    let items = [
        "Start",
        "Clients",
        "Contracts",
        "Projects",
        "Tickets",
        "People",
        "May",
        "Details",
    ]
    .iter()
    .map(|l| BreadcrumbItem::new(*l))
    .collect();
    let mut w = Md3Breadcrumb::new(items);
    let r = std_layout(&mut w, 300.0)?;
    let window = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    w.render_overlay(r, window, &ThemeManager::default(), &mut prims);
    w.render_overlay_text(r, window, &ThemeManager::default(), &mut text);
    focus(&mut w);
    w.handle_event(&key(RIGHT), r);
    w.handle_event(&key(ENTER), r);
    assert!(w.is_menu_open(), "Enter on \"…\" opens the menu");

    let q = A11yQuery::of_widget(&w, r);
    let nav = q
        .by_role(AccessibilityRole::Navigation)
        .first()
        .map(|n| n.id)
        .ok_or("no Navigation")?;
    let overflow = q
        .by_role(AccessibilityRole::Button)
        .first()
        .map(|n| n.id)
        .ok_or("no \"…\" button")?;
    let mut lit = vec![lit_through_link(&q, overflow, nav)?];
    for _ in 0..2 {
        w.handle_event(&key(DOWN), r);
        let q = A11yQuery::of_widget(&w, r);
        lit.push(lit_through_link(&q, overflow, nav)?);
    }
    // The first hidden item is lit on opening; two arrows reach the third.
    assert_eq!(
        lit,
        [
            Some("Clients".to_owned()),
            Some("Contracts".to_owned()),
            Some("Projects".to_owned())
        ]
    );
    Ok(())
}
