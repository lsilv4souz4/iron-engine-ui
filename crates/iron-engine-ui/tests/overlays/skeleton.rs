//! Loading skeleton (`Md3Skeleton`) and interface blocking
//! (`Md3BlockUi`). Reduced motion and clipping stop the shimmer; a blocked
//! block refuses click and Tab and sets `busy`; unblocking restores everything; the
//! metrics matrix settles with no frames at rest.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::coords::LogicalPoint;
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3BlockUi, Md3Skeleton};

const WIDTH: f32 = 360.0;
const HEIGHT: f32 = 300.0;

/// Button with a click counter, already inside a block.
fn blocked_button(
    blocked: Prop<bool>,
    indicator: bool,
) -> (Box<dyn Widget>, WidgetId, Rc<Cell<u32>>) {
    let (clicks, c) = counter();
    let button =
        Md3Button::new("Save", ButtonVariant::Filled).with_on_click(move || c.set(c.get() + 1));
    let id = button.id();
    let block = Md3BlockUi::new(button)
        .with_blocked(blocked)
        .with_message("Saving...")
        .with_indicator(indicator);
    (Box::new(block), id, clicks)
}

fn centre_of(frame: &Frame, id: WidgetId) -> Result<LogicalPoint, String> {
    let r = frame.boxes.get(&id).ok_or("no box for the button")?;
    let (x, y) = center(*r);
    Ok(LogicalPoint::new(x, y))
}

/// Complete click (pointer down and up) through the interaction
/// manager, as the host does, using the frame's hit boxes.
fn click_at(root: &mut Box<dyn Widget>, frame: &Frame, at: LogicalPoint) {
    let mut im = InteractionManager::new();
    im.on_pointer_down(at, 0, &frame.hits, root, &frame.boxes);
    im.on_pointer_up(at, 0, &frame.hits, root, &frame.boxes);
}

#[test]
fn skeleton_with_reduced_motion_never_ticks() -> Result<(), String> {
    let mut s = Md3Skeleton::text(3);
    let r = std_layout(&mut s, WIDTH)?;
    paint(&s, r);
    assert!(s.tick(FRAME), "visible and painted: the shimmer animates");
    s.set_reduced_motion(true);
    paint(&s, r);
    assert!(!s.tick(FRAME), "reduced motion: tick must be false");
    assert!(!s.is_animating());
    Ok(())
}

#[test]
fn skeleton_off_screen_or_hidden_does_not_tick() -> Result<(), String> {
    let mut s = Md3Skeleton::list_item();
    let r = std_layout(&mut s, WIDTH)?;
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    // Clip with no area: the widget is off screen.
    s.render(r, LayoutRect::new(0.0, 0.0, 0.0, 0.0), &theme, &mut prims);
    s.render_text(r, LayoutRect::new(0.0, 0.0, 0.0, 0.0), &theme, &mut text);
    assert!(!s.tick(FRAME), "outside the clip it produces no frames");
    paint(&s, r);
    assert!(s.tick(FRAME));
    s.set_visible(false);
    assert!(!s.tick(FRAME), "set_visible(false) pauses the shimmer");
    s.set_visible(true);
    assert!(s.tick(FRAME));
    Ok(())
}

#[test]
fn skeleton_without_animation_is_static_and_busy_group() -> Result<(), String> {
    let mut s = Md3Skeleton::rect(120.0, 40.0).with_animation(false);
    let r = std_layout(&mut s, WIDTH)?;
    paint(&s, r);
    assert!(!s.tick(FRAME));
    let q = A11yQuery::of_widget(&s, r);
    let groups = q.by_role(AccessibilityRole::Group);
    assert_eq!(groups.len(), 1, "a single busy group");
    assert_eq!(groups[0].label.as_deref(), Some("Loading"));
    assert!(groups[0].busy, "the skeleton is busy");
    Ok(())
}

#[test]
fn blocked_ui_refuses_click_and_tab_into_child() -> Result<(), String> {
    let blocked = Prop::from(true);
    let (mut root, id, clicks) = blocked_button(blocked, true);
    let frame = Frame::draw(&mut root, WIDTH, HEIGHT);
    let at = centre_of(&frame, id)?;

    click_at(&mut root, &frame, at);
    assert_eq!(
        clicks.get(),
        0,
        "a click on the blocked content is swallowed"
    );

    let mut im = InteractionManager::new();
    im.dispatch_keyboard_event(&key(TAB), &mut root, &frame.hits, &frame.boxes);
    let (forward, backward) =
        InteractionManager::tab_targets(root.as_ref(), &frame.hits, &frame.boxes, None);
    assert!(
        !forward && !backward,
        "Tab does not enter the blocked content"
    );
    im.dispatch_keyboard_event(&key(ENTER), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        clicks.get(),
        0,
        "Enter without focus does not activate the button"
    );
    Ok(())
}

#[test]
fn unblocking_restores_click_and_tab_order() -> Result<(), String> {
    let blocked = Signal::new(true);
    let (mut root, id, clicks) = blocked_button(blocked.into(), true);
    let frame = Frame::draw(&mut root, WIDTH, HEIGHT);
    let at = centre_of(&frame, id)?;
    click_at(&mut root, &frame, at);
    assert_eq!(clicks.get(), 0);

    blocked.set(false);
    let frame = Frame::draw(&mut root, WIDTH, HEIGHT);
    let at = centre_of(&frame, id)?;
    click_at(&mut root, &frame, at);
    assert_eq!(clicks.get(), 1, "unblocked: the click reaches the button");
    let (forward, backward) =
        InteractionManager::tab_targets(root.as_ref(), &frame.hits, &frame.boxes, None);
    assert!(forward && backward, "Tab reaches the button again");
    Ok(())
}

#[test]
fn blocked_ui_is_busy_and_unblocked_has_no_busy_node() -> Result<(), String> {
    let blocked = Signal::new(true);
    let (mut root, _id, _clicks) = blocked_button(blocked.into(), true);
    let frame = Frame::draw(&mut root, WIDTH, HEIGHT);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let busy: Vec<_> = q
        .by_role(AccessibilityRole::Group)
        .into_iter()
        .filter(|n| n.busy)
        .collect();
    assert_eq!(busy.len(), 1, "a blocked block sets busy");
    assert_eq!(busy[0].label.as_deref(), Some("Saving..."));
    blocked.set(false);
    let frame = Frame::draw(&mut root, WIDTH, HEIGHT);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    assert!(
        q.by_role(AccessibilityRole::Group).iter().all(|n| !n.busy),
        "unblocked: no busy region"
    );
    Ok(())
}

#[test]
fn blocked_indicator_does_not_tick_when_not_painted() -> Result<(), String> {
    let (mut root, _id, _clicks) = blocked_button(Prop::from(true), true);
    let _ = Frame::draw(&mut root, WIDTH, HEIGHT);
    // Empty clip: the curtain and the indicator stay off screen.
    let theme = ThemeManager::default();
    let rect = LayoutRect::new(0.0, 0.0, WIDTH, HEIGHT);
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    root.render_overlay(
        rect,
        LayoutRect::new(0.0, 0.0, 0.0, 0.0),
        &theme,
        &mut prims,
    );
    root.render_overlay_text(rect, LayoutRect::new(0.0, 0.0, 0.0, 0.0), &theme, &mut text);
    assert!(
        !root.tick(FRAME),
        "an indicator off screen produces no frames"
    );
    Ok(())
}

#[test]
fn skeleton_matrix_is_idle_with_animation_disabled() -> Result<(), String> {
    for case in matrix() {
        let mut shapes: Vec<Box<dyn Widget>> = vec![
            Box::new(Md3Skeleton::text(3).with_animation(false)),
            Box::new(Md3Skeleton::list_item().with_animation(false)),
            Box::new(Md3Skeleton::rect(160.0, 64.0).with_animation(false)),
            Box::new(Md3Skeleton::circle(40.0).with_animation(false)),
        ];
        for s in &mut shapes {
            let r = layout(s.as_mut(), WIDTH, case.metrics)?;
            assert_idle(s.as_mut(), r)
                .map_err(|e| format!("{:?} {}: {e}", case.density, case.text_scale))?;
        }
    }
    Ok(())
}

#[test]
fn blocked_matrix_without_indicator_is_idle() -> Result<(), String> {
    for case in matrix() {
        let (mut root, _id, _clicks) = blocked_button(Prop::from(true), false);
        let r = layout(root.as_mut(), WIDTH, case.metrics)?;
        assert_idle(root.as_mut(), r)
            .map_err(|e| format!("{:?} {}: {e}", case.density, case.text_scale))?;
    }
    Ok(())
}
