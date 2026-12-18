//! Rich tooltip with actions (`TooltipContent::with_action`) and the
//! persistent tooltip (`Md3TooltipBox::with_persistent`): the dialog role,
//! Tab into the actions and out past the last one, Escape back to the
//! anchor, an action closing the tooltip, the hover area between anchor and
//! tooltip, and the press outside.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::coords::LogicalPoint;
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Button, Md3TooltipBox, TooltipContent};

const W: f32 = 800.0;
const H: f32 = 600.0;

/// A page with the tooltip's anchor at (200, 300) and another button
/// below it; returns the page, the anchor and the other button's ids.
fn page(tip: Md3TooltipBox, other: Md3Button) -> Box<dyn Widget> {
    Box::new(
        FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0))
                .with_padding(300.0, 0.0, 0.0, 200.0)
                .with_gap(120.0),
        )
        .with_child(tip)
        .with_child(other),
    )
}

fn tip_of(root: &dyn Widget, anchor: WidgetId) -> Result<&Md3TooltipBox, String> {
    iron_engine_ui::core::widget::find_widget(root, anchor)
        .and_then(|w| w.downcast_ref::<Md3TooltipBox>())
        .ok_or_else(|| "tooltip not found".to_string())
}

/// Ticks once and draws, then lets the manager apply focus requests.
fn step(root: &mut Box<dyn Widget>, manager: &mut InteractionManager) -> Frame {
    root.tick(FRAME);
    let frame = Frame::draw(root, W, H);
    manager.reconcile_keyboard_focus(root, &frame.hits, &frame.boxes);
    frame
}

/// A tooltip with a title and two actions, shown at once.
fn sync_tip(calls: &Rc<Cell<u32>>) -> (Md3TooltipBox, WidgetId) {
    let anchor = Md3Button::new("Sync", ButtonVariant::Outlined);
    let id = anchor.id;
    let c = calls.clone();
    let content = TooltipContent::rich(Some("Sync".into()), "Files are synced hourly.")
        .with_action("Learn more", || {})
        .with_action("Sync now", move || c.set(c.get() + 1));
    (Md3TooltipBox::new(anchor, content).with_delay(0.0), id)
}

#[test]
fn with_action_keeps_two_and_ignores_plain() {
    let rich = TooltipContent::rich(None, "t")
        .with_action("a", || {})
        .with_action("b", || {})
        .with_action("c", || {});
    let labels: Vec<&str> = rich.actions().iter().map(|a| a.label()).collect();
    assert_eq!(labels, ["a", "b"], "MD3: at most two actions");
    let plain = TooltipContent::plain("t").with_action("a", || {});
    assert!(plain.actions().is_empty(), "a plain tooltip has no actions");
}

/// The tooltip with actions is a non-modal dialog named by its title; Tab
/// enters the actions, and Tab past the last one closes the tooltip and
/// returns to the anchor, from where Tab goes on with the page.
#[test]
fn tab_enters_the_actions_and_leaves_past_the_last() -> Result<(), String> {
    let calls = Rc::new(Cell::new(0));
    let (tip, anchor) = sync_tip(&calls);
    let other = Md3Button::new("Other", ButtonVariant::Filled);
    let other_id = other.id;
    let mut root = page(tip, other);
    let frame = Frame::draw(&mut root, W, H);
    let mut manager = InteractionManager::new();
    manager.set_keyboard_focus(Some(anchor), &mut root, &frame.boxes);
    assert!(tip_of(root.as_ref(), anchor)?.is_shown(), "focus shows it");
    step(&mut root, &mut manager);
    let frame = step(&mut root, &mut manager);
    assert_eq!(
        manager.focused_widget,
        Some(anchor),
        "opening never moves the focus"
    );
    let actions = tip_of(root.as_ref(), anchor)?.action_ids().to_vec();
    assert_eq!(actions.len(), 2);

    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let dialog = q
        .by_role(AccessibilityRole::Dialog)
        .first()
        .copied()
        .ok_or("no Dialog node")?;
    assert_eq!(dialog.label.as_deref(), Some("Sync"), "named by the title");
    assert!(
        q.by_role(AccessibilityRole::Tooltip).is_empty(),
        "with actions it is not a tooltip role"
    );

    manager.dispatch_keyboard_event(&key(TAB), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        manager.focused_widget,
        actions.first().copied(),
        "Tab enters"
    );
    let frame = step(&mut root, &mut manager);
    assert!(
        tip_of(root.as_ref(), anchor)?.is_shown(),
        "focus inside keeps it"
    );
    manager.dispatch_keyboard_event(&key(TAB), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(manager.focused_widget, actions.get(1).copied());
    let frame = step(&mut root, &mut manager);
    manager.dispatch_keyboard_event(&key(TAB), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        manager.focused_widget,
        Some(anchor),
        "past the last: anchor"
    );
    let mut frame = step(&mut root, &mut manager);
    assert!(
        !tip_of(root.as_ref(), anchor)?.is_shown(),
        "Tab past the last action closes it"
    );
    for _ in 0..60 {
        frame = step(&mut root, &mut manager);
    }
    manager.dispatch_keyboard_event(&key(TAB), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        manager.focused_widget,
        Some(other_id),
        "then Tab goes on with the page"
    );
    assert_eq!(calls.get(), 0);
    Ok(())
}

/// Escape inside the actions closes the tooltip and gives the focus back
/// to the anchor, where it does not reopen.
#[test]
fn escape_returns_to_the_anchor() -> Result<(), String> {
    let calls = Rc::new(Cell::new(0));
    let (tip, anchor) = sync_tip(&calls);
    let mut root = page(tip, Md3Button::new("Other", ButtonVariant::Filled));
    let frame = Frame::draw(&mut root, W, H);
    let mut manager = InteractionManager::new();
    manager.set_keyboard_focus(Some(anchor), &mut root, &frame.boxes);
    step(&mut root, &mut manager);
    let frame = step(&mut root, &mut manager);
    let actions = tip_of(root.as_ref(), anchor)?.action_ids().to_vec();
    manager.dispatch_keyboard_event(&key(TAB), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(manager.focused_widget, actions.first().copied());
    let frame = step(&mut root, &mut manager);
    manager.dispatch_keyboard_event(&key(ESCAPE), &mut root, &frame.hits, &frame.boxes);
    assert!(!tip_of(root.as_ref(), anchor)?.is_shown(), "Escape closes");
    for _ in 0..30 {
        step(&mut root, &mut manager);
    }
    assert_eq!(
        manager.focused_widget,
        Some(anchor),
        "focus back on the anchor"
    );
    assert!(
        !tip_of(root.as_ref(), anchor)?.is_shown(),
        "the returned focus does not reopen it"
    );
    Ok(())
}

/// The pointer may cross from the anchor onto the tooltip; leaving both
/// closes a tooltip that is not persistent.
#[test]
fn hover_moves_onto_the_tooltip_and_leaving_closes() -> Result<(), String> {
    let calls = Rc::new(Cell::new(0));
    let (tip, anchor) = sync_tip(&calls);
    let mut root = page(tip, Md3Button::new("Other", ButtonVariant::Filled));
    let mut manager = InteractionManager::new();
    let frame = Frame::draw(&mut root, W, H);
    let a = *frame.boxes.get(&anchor).ok_or("anchor has no box")?;
    let (ax, ay) = center(a);
    manager.on_cursor_moved(
        LogicalPoint::new(ax, ay),
        &frame.hits,
        &mut root,
        &frame.boxes,
    );
    assert!(tip_of(root.as_ref(), anchor)?.is_shown(), "hover shows it");
    let mut frame = step(&mut root, &mut manager);
    for _ in 0..30 {
        frame = step(&mut root, &mut manager);
    }
    let action = tip_of(root.as_ref(), anchor)?
        .action_ids()
        .first()
        .copied()
        .ok_or("no action")?;
    let r = *frame.boxes.get(&action).ok_or("the action has no box")?;
    // Through the gap above the anchor, then onto the action.
    for (x, y) in [(ax, a.y - 2.0), center(r)] {
        manager.on_cursor_moved(
            LogicalPoint::new(x, y),
            &frame.hits,
            &mut root,
            &frame.boxes,
        );
        frame = step(&mut root, &mut manager);
        assert!(
            tip_of(root.as_ref(), anchor)?.is_shown(),
            "moving onto the tooltip keeps it ({x}, {y})"
        );
    }
    manager.on_cursor_moved(
        LogicalPoint::new(700.0, 580.0),
        &frame.hits,
        &mut root,
        &frame.boxes,
    );
    step(&mut root, &mut manager);
    assert!(
        !tip_of(root.as_ref(), anchor)?.is_shown(),
        "leaving both closes"
    );
    assert_eq!(calls.get(), 0);
    Ok(())
}

/// A click on an action closes the tooltip and runs the callback.
#[test]
fn an_action_closes_and_runs() -> Result<(), String> {
    let calls = Rc::new(Cell::new(0));
    let (tip, anchor) = sync_tip(&calls);
    let mut root = page(tip, Md3Button::new("Other", ButtonVariant::Filled));
    let mut manager = InteractionManager::new();
    let frame = Frame::draw(&mut root, W, H);
    let a = *frame.boxes.get(&anchor).ok_or("anchor has no box")?;
    let (ax, ay) = center(a);
    manager.on_cursor_moved(
        LogicalPoint::new(ax, ay),
        &frame.hits,
        &mut root,
        &frame.boxes,
    );
    let mut frame = step(&mut root, &mut manager);
    for _ in 0..30 {
        frame = step(&mut root, &mut manager);
    }
    let action = tip_of(root.as_ref(), anchor)?
        .action_ids()
        .get(1)
        .copied()
        .ok_or("no second action")?;
    let r = *frame.boxes.get(&action).ok_or("the action has no box")?;
    let (x, y) = center(r);
    let p = LogicalPoint::new(x, y);
    manager.on_cursor_moved(p, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_down(p, 0, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_up(p, 0, &frame.hits, &mut root, &frame.boxes);
    assert_eq!(calls.get(), 1, "the action ran");
    step(&mut root, &mut manager);
    assert!(
        !tip_of(root.as_ref(), anchor)?.is_shown(),
        "the action closed it"
    );
    Ok(())
}

/// A persistent tooltip (plain here) stays when the pointer leaves and
/// closes on a press outside it.
#[test]
fn persistent_tooltip_stays_until_a_press_outside() -> Result<(), String> {
    let anchor = Md3Button::new("Info", ButtonVariant::Outlined);
    let id = anchor.id;
    let tip = Md3TooltipBox::new(anchor, TooltipContent::plain("Saved hourly"))
        .with_delay(0.0)
        .with_persistent(true);
    assert!(tip.is_persistent());
    let mut root = page(tip, Md3Button::new("Other", ButtonVariant::Filled));
    let mut manager = InteractionManager::new();
    let frame = Frame::draw(&mut root, W, H);
    let a = *frame.boxes.get(&id).ok_or("anchor has no box")?;
    let (ax, ay) = center(a);
    manager.on_cursor_moved(
        LogicalPoint::new(ax, ay),
        &frame.hits,
        &mut root,
        &frame.boxes,
    );
    let frame = step(&mut root, &mut manager);
    manager.on_cursor_moved(
        LogicalPoint::new(700.0, 580.0),
        &frame.hits,
        &mut root,
        &frame.boxes,
    );
    let frame = step(&mut root, &mut manager);
    assert!(
        tip_of(root.as_ref(), id)?.is_shown(),
        "leaving keeps a persistent one"
    );
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    assert!(
        !q.by_role(AccessibilityRole::Tooltip).is_empty(),
        "without actions it keeps the tooltip role"
    );
    let p = LogicalPoint::new(700.0, 580.0);
    manager.on_pointer_down(p, 0, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_up(p, 0, &frame.hits, &mut root, &frame.boxes);
    assert!(
        !tip_of(root.as_ref(), id)?.is_shown(),
        "a press outside closes it"
    );
    Ok(())
}

/// A persistent tooltip shown by the keyboard closes when the anchor
/// loses the focus to another widget.
#[test]
fn persistent_tooltip_closes_when_the_anchor_loses_focus() -> Result<(), String> {
    let anchor = Md3Button::new("Info", ButtonVariant::Outlined);
    let id = anchor.id;
    let tip = Md3TooltipBox::new(anchor, TooltipContent::plain("Saved hourly"))
        .with_delay(0.0)
        .with_persistent(true);
    let other = Md3Button::new("Other", ButtonVariant::Filled);
    let other_id = other.id;
    let mut root = page(tip, other);
    let frame = Frame::draw(&mut root, W, H);
    let mut manager = InteractionManager::new();
    manager.set_keyboard_focus(Some(id), &mut root, &frame.boxes);
    let frame = step(&mut root, &mut manager);
    assert!(tip_of(root.as_ref(), id)?.is_shown());
    manager.dispatch_keyboard_event(&key(TAB), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        manager.focused_widget,
        Some(other_id),
        "no trap: Tab moves on"
    );
    step(&mut root, &mut manager);
    assert!(!tip_of(root.as_ref(), id)?.is_shown(), "blur closes it");
    Ok(())
}

/// The page, the manager, the last frame, the anchor's and the button's ids.
type ShownPage = (
    Box<dyn Widget>,
    InteractionManager,
    Frame,
    WidgetId,
    WidgetId,
);

/// A page with a shown persistent plain tooltip, the pointer moved away
/// from it, and a button below counting its clicks.
fn shown_persistent(clicks: &Rc<Cell<u32>>) -> Result<ShownPage, String> {
    let anchor = Md3Button::new("Info", ButtonVariant::Outlined);
    let id = anchor.id;
    let tip = Md3TooltipBox::new(anchor, TooltipContent::plain("Saved hourly"))
        .with_delay(0.0)
        .with_persistent(true);
    let c = clicks.clone();
    let other =
        Md3Button::new("Other", ButtonVariant::Filled).with_on_click(move || c.set(c.get() + 1));
    let other_id = other.id;
    let mut root = page(tip, other);
    let mut manager = InteractionManager::new();
    let frame = Frame::draw(&mut root, W, H);
    let a = *frame.boxes.get(&id).ok_or("anchor has no box")?;
    let (ax, ay) = center(a);
    manager.on_cursor_moved(
        LogicalPoint::new(ax, ay),
        &frame.hits,
        &mut root,
        &frame.boxes,
    );
    let frame = step(&mut root, &mut manager);
    manager.on_cursor_moved(
        LogicalPoint::new(700.0, 580.0),
        &frame.hits,
        &mut root,
        &frame.boxes,
    );
    let frame = step(&mut root, &mut manager);
    if !tip_of(root.as_ref(), id)?.is_shown() {
        return Err("the persistent tooltip should stay shown".into());
    }
    Ok((root, manager, frame, id, other_id))
}

fn button_of(root: &dyn Widget, id: WidgetId) -> Result<&Md3Button, String> {
    iron_engine_ui::core::widget::find_widget(root, id)
        .and_then(|w| w.downcast_ref::<Md3Button>())
        .ok_or_else(|| "button not found".to_string())
}

/// The press that closes a persistent tooltip is not eaten: one press and
/// release on another button clicks it and closes the tooltip.
#[test]
fn a_press_on_another_button_clicks_it_and_closes_the_persistent_tooltip() -> Result<(), String> {
    let clicks = Rc::new(Cell::new(0));
    let (mut root, mut manager, frame, id, other) = shown_persistent(&clicks)?;
    let r = *frame.boxes.get(&other).ok_or("other has no box")?;
    let (x, y) = center(r);
    let p = LogicalPoint::new(x, y);
    manager.on_cursor_moved(p, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_down(p, 0, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_up(p, 0, &frame.hits, &mut root, &frame.boxes);
    assert_eq!(clicks.get(), 1, "the first click reaches the button");
    step(&mut root, &mut manager);
    assert!(
        !tip_of(root.as_ref(), id)?.is_shown(),
        "and the same press closed the tooltip"
    );
    Ok(())
}

/// A shown persistent tooltip never takes hover from the rest of the page.
#[test]
fn a_shown_persistent_tooltip_leaves_hover_to_the_page() -> Result<(), String> {
    let clicks = Rc::new(Cell::new(0));
    let (mut root, mut manager, frame, id, other) = shown_persistent(&clicks)?;
    let r = *frame.boxes.get(&other).ok_or("other has no box")?;
    let (x, y) = center(r);
    manager.on_cursor_moved(
        LogicalPoint::new(x, y),
        &frame.hits,
        &mut root,
        &frame.boxes,
    );
    assert_eq!(manager.hovered_widget, Some(other));
    assert!(
        button_of(root.as_ref(), other)?.is_hovered(),
        "the button is hovered"
    );
    step(&mut root, &mut manager);
    assert!(
        tip_of(root.as_ref(), id)?.is_shown(),
        "hovering elsewhere keeps a persistent tooltip"
    );
    Ok(())
}

/// A press on the tooltip itself (inside its watched area) keeps it open.
#[test]
fn a_press_inside_the_persistent_tooltip_keeps_it() -> Result<(), String> {
    let clicks = Rc::new(Cell::new(0));
    let (mut root, mut manager, frame, id, _) = shown_persistent(&clicks)?;
    let a = *frame.boxes.get(&id).ok_or("anchor has no box")?;
    let t = tip_of(root.as_ref(), id)?.tooltip_rect(a, LayoutRect::new(0.0, 0.0, W, H));
    let (x, y) = center(t);
    let p = LogicalPoint::new(x, y);
    manager.on_cursor_moved(p, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_down(p, 0, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_up(p, 0, &frame.hits, &mut root, &frame.boxes);
    step(&mut root, &mut manager);
    assert!(
        tip_of(root.as_ref(), id)?.is_shown(),
        "a press on the tooltip does not close it"
    );
    assert_eq!(clicks.get(), 0);
    Ok(())
}
