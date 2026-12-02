//! Anchored popover (`Md3Popover`): placement by `Anchored` with
//! flipping, focus that enters the content and returns to the trigger, Escape and
//! outside click, arrow, `Dialog`/`Tooltip` roles, matrix and open rest.

use crate::support;
use crate::support::widgets::hit_at;
use support::*;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleHasPopup};
use iron_engine_ui::core::anchored::{AnchorAlign, AnchorSide, Anchored, PhysicalSide};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3Popover, PopoverController, PopoverTrigger, POPOVER_ARROW_DP, POPUP_DISMISS_Z,
};

type Pop = Md3Popover<Md3Button>;

const W: f32 = 800.0;
const H: f32 = 600.0;

fn block(w: f32, h: f32) -> FlexContainer {
    FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(w))
            .with_height(CssValue::Dp(h)),
    )
}

/// Content with two buttons; returns it and the buttons' ids.
fn form() -> (FlexContainer, WidgetId, WidgetId) {
    let ok = Md3Button::new("Apply", ButtonVariant::Filled);
    let cancel = Md3Button::new("Cancel", ButtonVariant::Text);
    let ids = (ok.id, cancel.id);
    (
        FlexContainer::new(FlexDivStyle::col().with_gap(8.0))
            .with_child(Md3Text::new("Filters"))
            .with_child(ok)
            .with_child(cancel),
        ids.0,
        ids.1,
    )
}

/// The popover inside a page that puts the trigger at (`x`, `y`).
fn page(popover: Pop, x: f32, y: f32) -> Box<dyn Widget> {
    Box::new(
        FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0))
                .with_padding(y, 0.0, 0.0, x),
        )
        .with_child(popover),
    )
}

fn pop(root: &dyn Widget, anchor: WidgetId) -> Result<&Pop, String> {
    iron_engine_ui::core::widget::find_widget(root, anchor)
        .and_then(|w| w.downcast_ref::<Pop>())
        .ok_or_else(|| "popover not found".to_string())
}

/// Ticks and draws until the tree rests.
fn run(root: &mut Box<dyn Widget>) -> Result<Frame, String> {
    for _ in 0..600 {
        let active = root.tick(FRAME);
        let frame = Frame::draw(root, W, H);
        if !active {
            return Ok(frame);
        }
    }
    Err("did not settle in 600 frames".into())
}

#[test]
fn focus_enters_the_content_and_escape_returns_it_to_the_trigger() -> Result<(), String> {
    let trigger = Md3Button::new("Filter", ButtonVariant::Outlined);
    let anchor = trigger.id;
    let (content, ok, _) = form();
    let (opened, on_open) = counter();
    let (closed, on_close) = counter();
    let mut root = page(
        Md3Popover::new(trigger, content)
            .with_label("Filters")
            .with_on_open(move || on_open.set(on_open.get() + 1))
            .with_on_close(move || on_close.set(on_close.get() + 1)),
        100.0,
        100.0,
    );
    let frame = Frame::draw(&mut root, W, H);
    let mut manager = InteractionManager::new();
    manager.set_keyboard_focus(Some(anchor), &mut root, &frame.boxes);

    // Enter on the trigger opens; the first focusable widget takes focus
    // after the layout that mounts the content.
    manager.dispatch_keyboard_event(&key(ENTER), &mut root, &frame.hits, &frame.boxes);
    assert!(pop(root.as_ref(), anchor)?.is_open());
    root.tick(FRAME);
    let frame = Frame::draw(&mut root, W, H);
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert_eq!(manager.focused_widget, Some(ok), "focus enters the popover");
    assert_eq!(opened.get(), 1);

    // Escape inside the content closes and gives focus back to the trigger.
    manager.dispatch_keyboard_event(&key(ESCAPE), &mut root, &frame.hits, &frame.boxes);
    assert!(!pop(root.as_ref(), anchor)?.is_open(), "Escape closes");
    root.tick(FRAME);
    let frame = Frame::draw(&mut root, W, H);
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        manager.focused_widget,
        Some(anchor),
        "focus returns to the trigger"
    );
    assert_eq!(closed.get(), 1);
    let frame = run(&mut root)?;
    assert!(
        !frame.hits.iter().any(|h| h.id == ok),
        "closed content leaves"
    );
    Ok(())
}

/// Escape closes; the closing tick asks to give focus back to the trigger
/// after the next layout. A click on another field before that layout is
/// the user's choice and wins over the restore (Radix `onCloseAutoFocus`).
#[test]
fn a_click_before_the_next_layout_wins_over_the_focus_restore() -> Result<(), String> {
    let trigger = Md3Button::new("Filter", ButtonVariant::Outlined);
    let anchor = trigger.id;
    let other = Md3Button::new("Other", ButtonVariant::Outlined);
    let other_id = other.id;
    let (content, ok, _) = form();
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0))
                .with_padding(100.0, 0.0, 0.0, 100.0)
                .with_gap(200.0),
        )
        .with_child(Md3Popover::new(trigger, content).with_label("Filters"))
        .with_child(other),
    );
    let frame = Frame::draw(&mut root, W, H);
    let mut manager = InteractionManager::new();
    manager.set_keyboard_focus(Some(anchor), &mut root, &frame.boxes);
    manager.dispatch_keyboard_event(&key(ENTER), &mut root, &frame.hits, &frame.boxes);
    root.tick(FRAME);
    let frame = Frame::draw(&mut root, W, H);
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert_eq!(manager.focused_widget, Some(ok), "focus enters the popover");

    manager.dispatch_keyboard_event(&key(ESCAPE), &mut root, &frame.hits, &frame.boxes);
    root.tick(FRAME); // the closing transition asks for the trigger
                      // The trigger is not focusable at this layout (as when it sits under a
                      // surface still closing): the request is kept for the next layouts.
    let frame = Frame::draw(&mut root, W, H);
    let without_trigger: Vec<_> = frame
        .hits
        .iter()
        .filter(|h| h.id != anchor)
        .cloned()
        .collect();
    manager.reconcile_keyboard_focus(&mut root, &without_trigger, &frame.boxes);
    assert!(
        iron_engine_ui::core::interaction::pending_focus_request().is_some(),
        "request kept"
    );
    let r = *frame.boxes.get(&other_id).ok_or("other has no box")?;
    let (x, y) = center(r);
    let p = iron_engine_ui::core::coords::LogicalPoint::new(x, y);
    manager.on_pointer_down(p, 0, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_up(p, 0, &frame.hits, &mut root, &frame.boxes);
    assert_eq!(
        manager.focused_widget,
        Some(other_id),
        "the click focuses B"
    );
    for _ in 0..5 {
        root.tick(FRAME);
        let frame = Frame::draw(&mut root, W, H);
        manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
        assert_eq!(
            manager.focused_widget,
            Some(other_id),
            "the user's focus wins over the restore"
        );
    }
    Ok(())
}

#[test]
fn content_without_focusable_widgets_focuses_the_surface() -> Result<(), String> {
    let trigger = Md3Button::new("Info", ButtonVariant::Text);
    let anchor = trigger.id;
    let controller = PopoverController::new();
    let mut root = page(
        Md3Popover::new(trigger, Md3Text::new("Read only"))
            .with_trigger(PopoverTrigger::Manual)
            .with_controller(controller.clone()),
        50.0,
        50.0,
    );
    let frame = Frame::draw(&mut root, W, H);
    let mut manager = InteractionManager::new();
    manager.set_keyboard_focus(Some(anchor), &mut root, &frame.boxes);
    // Manual: a click on the trigger does not open.
    let r = frame.boxes[&anchor];
    let (x, y) = center(r);
    root.dispatch_event_to_target(anchor, &DomEvent::click(x, y), r);
    assert!(!controller.is_open());
    controller.open();
    root.tick(FRAME);
    let frame = Frame::draw(&mut root, W, H);
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    let surface = pop(root.as_ref(), anchor)?.surface_id();
    assert_eq!(manager.focused_widget, Some(surface));
    controller.close();
    root.tick(FRAME);
    let frame = Frame::draw(&mut root, W, H);
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert_eq!(manager.focused_widget, Some(anchor));
    Ok(())
}

#[test]
fn placement_flips_when_the_requested_side_does_not_fit() -> Result<(), String> {
    for (y, side, flipped) in [
        (40.0, PhysicalSide::Bottom, false),
        (500.0, PhysicalSide::Top, true),
    ] {
        let trigger = Md3Button::new("Open", ButtonVariant::Filled);
        let anchor = trigger.id;
        let controller = PopoverController::new();
        controller.open();
        let mut root = page(
            Md3Popover::new(trigger, block(200.0, 160.0))
                .with_controller(controller)
                .with_trigger(PopoverTrigger::Manual),
            300.0,
            y,
        );
        let frame = run(&mut root)?;
        let p = pop(root.as_ref(), anchor)?;
        let placement = p.placement();
        let a = frame.boxes[&anchor];
        assert_eq!(placement.side, side, "y={y}");
        assert_eq!(placement.flipped, flipped, "y={y}");
        // Natural size: the content plus 12 dp of padding on each side.
        assert!((placement.rect.width - 224.0).abs() < 0.5, "{placement:?}");
        assert!((placement.rect.height - 184.0).abs() < 0.5, "{placement:?}");
        if flipped {
            assert!(placement.rect.y + placement.rect.height <= a.y - 3.9);
        } else {
            assert!(placement.rect.y >= a.y + a.height + 3.9);
        }
        assert!(placement.rect.y >= 8.0 && placement.rect.y + placement.rect.height <= H - 8.0);
        // The rule matches Anchored directly.
        let expected = Anchored::MENU.resolve(
            a,
            (224.0, 184.0),
            LayoutRect::new(8.0, 8.0, W - 16.0, H - 16.0),
            false,
        );
        assert_eq!(expected.rect, placement.rect);
    }
    // A custom side: at the end, centered.
    let trigger = Md3Button::new("Open", ButtonVariant::Filled);
    let anchor = trigger.id;
    let controller = PopoverController::new();
    controller.open();
    let mut root = page(
        Md3Popover::new(trigger, block(100.0, 60.0))
            .with_controller(controller)
            .with_side(AnchorSide::End, AnchorAlign::Center)
            .with_arrow(true),
        100.0,
        200.0,
    );
    let frame = run(&mut root)?;
    let a = frame.boxes[&anchor];
    let placement = pop(root.as_ref(), anchor)?.placement();
    assert_eq!(placement.side, PhysicalSide::Right);
    assert!(
        (placement.rect.x - (a.x + a.width + 4.0 + POPOVER_ARROW_DP)).abs() < 0.01,
        "the arrow makes room: {placement:?}"
    );
    assert!(
        frame
            .overlay_text
            .iter()
            .any(|t| t.owned_icon_path.is_some()),
        "the arrow is painted"
    );
    Ok(())
}

#[test]
fn click_toggles_light_dismiss_closes_and_the_animation_springs() -> Result<(), String> {
    let trigger = Md3Button::new("Open", ButtonVariant::Filled);
    let anchor = trigger.id;
    let (content, ok, _) = form();
    let mut root = page(Md3Popover::new(trigger, content), 100.0, 100.0);
    let frame = Frame::draw(&mut root, W, H);
    let r = frame.boxes[&anchor];
    let (x, y) = center(r);
    root.dispatch_event_to_target(anchor, &DomEvent::click(x, y), r);
    assert!(pop(root.as_ref(), anchor)?.is_open());
    // The reveal springs over several frames.
    let mut values = Vec::new();
    for _ in 0..4 {
        root.tick(FRAME);
        values.push(pop(root.as_ref(), anchor)?.reveal_value());
    }
    assert!(values[0] > 0.0 && values[0] < 1.0, "{values:?}");
    let frame = run(&mut root)?;
    assert!((pop(root.as_ref(), anchor)?.reveal_value() - 1.0).abs() < 1e-3);
    // The surface is painted in surface_container with elevation.
    let theme = ThemeManager::default();
    let surface_color = theme.scheme().surface_container.to_linear_f32_rgba();
    assert!(frame
        .overlay_instances
        .iter()
        .any(|i| i.bg_color == surface_color && i.shadow_data != [0.0; 4]));
    // A click inside the content does not close.
    let ok_rect = frame.boxes[&ok];
    let (ox, oy) = center(ok_rect);
    assert_eq!(hit_at(&frame, ox, oy), Some(ok));
    // Outside both: the light-dismiss box (the trigger's id) closes.
    let dismiss = frame
        .hits
        .iter()
        .find(|h| h.z_layer == POPUP_DISMISS_Z)
        .ok_or("light dismiss box")?;
    assert_eq!(dismiss.id, anchor);
    assert_eq!(hit_at(&frame, 700.0, 500.0), Some(anchor));
    let response = root.dispatch_event_to_target(anchor, &DomEvent::click(700.0, 500.0), r);
    assert_eq!(response, EventResponse::Consumed);
    assert!(!pop(root.as_ref(), anchor)?.is_open());
    // Clicking the trigger again reopens, and once more closes.
    run(&mut root)?;
    root.dispatch_event_to_target(anchor, &DomEvent::click(x, y), r);
    assert!(pop(root.as_ref(), anchor)?.is_open());
    let frame = run(&mut root)?;
    let r = frame.boxes[&anchor];
    root.dispatch_event_to_target(anchor, &DomEvent::click(x, y), r);
    assert!(!pop(root.as_ref(), anchor)?.is_open());
    Ok(())
}

#[test]
fn accessibility_dialog_for_interactive_and_tooltip_for_passive() -> Result<(), String> {
    let trigger = Md3Button::new("Filter", ButtonVariant::Outlined);
    let anchor = trigger.id;
    let (content, _, _) = form();
    let mut root = page(
        Md3Popover::new(trigger, content).with_label("Filters"),
        100.0,
        100.0,
    );
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let node = q.tree.nodes.get(&anchor).ok_or("trigger")?;
    assert_eq!(node.has_popup, Some(AccessibleHasPopup::Dialog));
    assert_eq!(node.expanded, Some(false));
    assert!(q.by_role(AccessibilityRole::Dialog).is_empty());
    let r = frame.boxes[&anchor];
    let (x, y) = center(r);
    root.dispatch_event_to_target(anchor, &DomEvent::click(x, y), r);
    let frame = run(&mut root)?;
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let surface = pop(root.as_ref(), anchor)?.surface_id();
    let node = q.tree.nodes.get(&anchor).ok_or("trigger")?;
    assert_eq!(node.expanded, Some(true));
    assert_eq!(node.controls, vec![surface]);
    let dialog = q.tree.nodes.get(&surface).ok_or("surface")?;
    assert_eq!(dialog.role, AccessibilityRole::Dialog);
    assert_eq!(dialog.label.as_deref(), Some("Filters"));
    assert!(q.by_label("Apply").is_some(), "content in the tree");

    // Hover with plain text: a passive tooltip, no light dismiss, no popup state.
    let trigger = Md3Button::new("Help", ButtonVariant::Text);
    let anchor = trigger.id;
    let mut root = page(
        Md3Popover::new(trigger, Md3Text::new("Shortcut: Ctrl+F"))
            .with_trigger(PopoverTrigger::Hover)
            .with_placement(Anchored::TOOLTIP),
        200.0,
        200.0,
    );
    let frame = Frame::draw(&mut root, W, H);
    let r = frame.boxes[&anchor];
    let (x, y) = center(r);
    root.dispatch_event_to_target(
        anchor,
        &DomEvent::with_coords(DomEventKind::PointerEnter, x, y),
        r,
    );
    assert!(pop(root.as_ref(), anchor)?.is_open(), "hover opens");
    let frame = run(&mut root)?;
    assert!(pop(root.as_ref(), anchor)?.is_passive());
    assert!(!frame.hits.iter().any(|h| h.z_layer == POPUP_DISMISS_Z));
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let surface = pop(root.as_ref(), anchor)?.surface_id();
    assert_eq!(
        q.tree.nodes.get(&surface).map(|n| n.role),
        Some(AccessibilityRole::Tooltip)
    );
    assert_eq!(q.tree.nodes.get(&anchor).and_then(|n| n.has_popup), None);
    assert_eq!(
        pop(root.as_ref(), anchor)?.placement().side,
        PhysicalSide::Top
    );
    root.dispatch_event_to_target(
        anchor,
        &DomEvent::with_coords(DomEventKind::PointerLeave, 5.0, 5.0),
        r,
    );
    assert!(!pop(root.as_ref(), anchor)?.is_open(), "leaving closes");
    Ok(())
}

#[test]
fn open_and_static_is_idle() -> Result<(), String> {
    let trigger = Md3Button::new("Open", ButtonVariant::Filled);
    let anchor = trigger.id;
    let controller = PopoverController::new();
    let (content, _, _) = form();
    let mut root = page(
        Md3Popover::new(trigger, content).with_controller(controller.clone()),
        100.0,
        100.0,
    );
    controller.open();
    run(&mut root)?;
    for _ in 0..10 {
        assert!(!root.tick(FRAME), "open and still: tick is false");
        Frame::draw(&mut root, W, H);
    }
    assert!(pop(root.as_ref(), anchor)?.is_open());
    Ok(())
}

#[test]
fn matrix_and_idle() -> Result<(), String> {
    for case in matrix() {
        for open in [false, true] {
            let what = format!("open={open} {case:?}");
            let trigger = Md3Button::new("Open", ButtonVariant::Filled);
            let anchor = trigger.id;
            let controller = PopoverController::new();
            let (content, _, _) = form();
            let mut popover = Md3Popover::new(trigger, content)
                .with_controller(controller.clone())
                .with_arrow(true);
            if open {
                controller.open();
            }
            let r = layout(&mut popover, 400.0, case.metrics)?;
            let min = 40.0 + case.density.vertical_adjustment();
            assert!(r.height >= min - 0.01, "{what}: {}", r.height);
            assert_idle(&mut popover, r).map_err(|e| format!("{what}: {e}"))?;

            let mut theme = ThemeManager::default();
            theme.set_ui_metrics(case.metrics);
            let mut root = page(popover, 60.0, 60.0);
            let frame = Frame::draw_with(&mut root, W, H, &theme);
            A11yQuery::of_frame(root.as_ref(), &frame)
                .assert_tree_valid()
                .map_err(|e| format!("{what}: {e}"))?;
            let p = pop(root.as_ref(), anchor)?;
            if open {
                let placement = p.placement();
                assert!(
                    placement.rect.width > 0.0 && placement.rect.height > 0.0,
                    "{what}"
                );
            }
        }
    }
    Ok(())
}
