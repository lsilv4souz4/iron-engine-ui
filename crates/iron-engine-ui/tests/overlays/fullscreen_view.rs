#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `FullscreenView` presents the child in the whole window (top
//! layer, trapped focus, Dialog in the semantic tree) and returns it to its inline
//! place without rebuilding it. Escape exits and returns focus.

use crate::support;
use crate::support::widgets::hit_at;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::conductor::{HeadlessHost, MainContext};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::core::widget::find_widget;
use iron_engine_ui::prelude::*;

const W: f32 = 800.0;
const H: f32 = 600.0;

/// Ids of the widgets in the test tree.
struct Ids {
    base: WidgetId,
    play: WidgetId,
    pause: WidgetId,
    view: WidgetId,
}

/// Base (focused), and the 200x120 `FullscreenView` with "Play" and "Pause".
/// `configure` adjusts the view (label, motion, window).
fn tree(
    controller: FullscreenController,
    configure: impl FnOnce(FullscreenView) -> FullscreenView,
) -> (Box<dyn Widget>, Ids) {
    let base = Md3Button::new("Base", ButtonVariant::Outlined);
    let play = Md3Button::new("Play", ButtonVariant::Filled);
    let pause = Md3Button::new("Pause", ButtonVariant::Outlined);
    let ids_base = base.id;
    let ids_play = play.id;
    let ids_pause = pause.id;
    let inner = FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0))
            .with_gap(8.0),
    )
    .with_child(play)
    .with_child(pause);
    let slot = FlexDivStyle::col()
        .with_width(CssValue::Px(200.0))
        .with_height(CssValue::Px(120.0));
    let view = configure(
        FullscreenView::new(inner, controller)
            .with_id(WidgetId::from_key("preview"))
            .with_layout_style(slot),
    );
    let view_id = view.id();
    let root: Box<dyn Widget> = Box::new(
        FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
        )
        .with_child(base)
        .with_child(view),
    );
    (
        root,
        Ids {
            base: ids_base,
            play: ids_play,
            pause: ids_pause,
            view: view_id,
        },
    )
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

/// Whether `inner` lies inside `outer` (with a half-pixel tolerance).
fn inside(outer: LayoutRect, inner: LayoutRect) -> bool {
    const EPS: f32 = 0.5;
    inner.x >= outer.x - EPS
        && inner.y >= outer.y - EPS
        && inner.x + inner.width <= outer.x + outer.width + EPS
        && inner.y + inner.height <= outer.y + outer.height + EPS
}

fn window() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W, H)
}

struct Harness {
    root: Box<dyn Widget>,
    manager: InteractionManager,
    frame: Frame,
}

impl Harness {
    fn new(root: Box<dyn Widget>, focus: WidgetId) -> Self {
        let mut root = root;
        let frame = Frame::draw(&mut root, W, H);
        let mut manager = InteractionManager::new();
        manager.set_keyboard_focus(Some(focus), &mut root, &frame.boxes);
        Self {
            root,
            manager,
            frame,
        }
    }

    fn settle(&mut self) -> Result<(), String> {
        self.frame = run(&mut self.root)?;
        self.manager
            .reconcile_keyboard_focus(&mut self.root, &self.frame.hits, &self.frame.boxes);
        Ok(())
    }

    fn key(&mut self, code: u32) {
        self.manager.dispatch_keyboard_event(
            &key(code),
            &mut self.root,
            &self.frame.hits,
            &self.frame.boxes,
        );
    }

    fn focused(&self) -> Option<WidgetId> {
        self.manager.focused_widget
    }
}

#[test]
fn enter_exit_and_geometry() -> Result<(), String> {
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v);
    let mut h = Harness::new(root, ids.base);

    let slot = h
        .frame
        .boxes
        .get(&ids.view)
        .copied()
        .ok_or("view has no box")?;
    assert!((slot.width - 200.0).abs() < 0.5, "inline width: {slot:?}");
    assert!((slot.height - 120.0).abs() < 0.5, "inline height: {slot:?}");
    let inline_play = h.frame.boxes.get(&ids.play).copied().ok_or("play")?;
    assert!(
        inside(slot, inline_play),
        "play inside the slot: {inline_play:?}"
    );

    controller.enter();
    h.settle()?;
    assert!(controller.is_active());
    let top = hit_at(&h.frame, 790.0, 590.0).ok_or("nothing in the corner")?;
    assert!(
        top == ids.view || top == ids.play || top == ids.pause,
        "the corner belongs to the overlay: {top:?}"
    );
    let shown = h
        .frame
        .boxes
        .get(&ids.play)
        .copied()
        .ok_or("play presented")?;
    assert!(
        (shown.x, shown.y) != (inline_play.x, inline_play.y),
        "play moves: {shown:?} vs {inline_play:?}"
    );
    assert!(inside(window(), shown), "play inside the window: {shown:?}");

    controller.toggle();
    assert!(!controller.is_active());
    h.settle()?;
    let back = h
        .frame
        .boxes
        .get(&ids.play)
        .copied()
        .ok_or("play is back")?;
    assert_eq!(
        (back.x, back.y),
        (inline_play.x, inline_play.y),
        "returns to inline"
    );
    assert!(inside(slot, back), "back in the slot: {back:?}");
    Ok(())
}

#[test]
fn escape_exits_and_restores_focus() -> Result<(), String> {
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v);
    let mut h = Harness::new(root, ids.base);
    assert_eq!(h.focused(), Some(ids.base), "Base starts focused");

    controller.enter();
    h.settle()?;
    let cycle = [ids.view, ids.play, ids.pause];
    let first = h.focused().ok_or("no focus on enter")?;
    assert!(cycle.contains(&first), "focus enters the view: {first:?}");

    let mut seen = vec![first];
    for _ in 0..cycle.len() {
        h.key(TAB);
        let now = h.focused().ok_or("Tab lost focus")?;
        assert!(cycle.contains(&now), "Tab does not leave the view: {now:?}");
        seen.push(now);
    }
    assert_eq!(seen.last(), Some(&first), "Tab wraps around: {seen:?}");

    h.key(ESCAPE);
    assert!(!controller.is_active(), "Escape exits");
    h.settle()?;
    assert_eq!(h.focused(), Some(ids.base), "focus returns to Base");
    Ok(())
}

#[test]
fn identity_preserved() -> Result<(), String> {
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v);
    assert_eq!(ids.view, WidgetId::from_key("preview"));
    let mut h = Harness::new(root, ids.base);

    controller.enter();
    h.settle()?;
    assert!(
        find_widget(h.root.as_ref(), ids.play).is_some(),
        "the Play button exists in the presentation"
    );
    controller.exit();
    h.settle()?;
    assert!(
        find_widget(h.root.as_ref(), ids.play).is_some(),
        "the Play button exists after exiting"
    );
    assert!(find_widget(h.root.as_ref(), ids.pause).is_some());
    assert!(find_widget(h.root.as_ref(), ids.view).is_some());
    Ok(())
}

#[test]
fn window_fullscreen_request() -> Result<(), String> {
    let mut host = HeadlessHost::new();
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v.with_window_fullscreen(true));
    let mut h = Harness::new(root, ids.base);
    assert!(!host.is_fullscreen());

    controller.enter();
    h.settle()?;
    let _ = host.drain();
    assert!(
        host.is_fullscreen(),
        "entering asks the window for fullscreen"
    );

    controller.exit();
    h.settle()?;
    let _ = host.drain();
    assert!(
        !host.is_fullscreen(),
        "exiting returns the window to its previous state"
    );
    Ok(())
}

#[test]
fn window_fullscreen_restores_previous_state() -> Result<(), String> {
    let mut host = HeadlessHost::new();
    host.set_fullscreen(true);
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v.with_window_fullscreen(true));
    let mut h = Harness::new(root, ids.base);

    controller.enter();
    h.settle()?;
    let _ = host.drain();
    assert!(host.is_fullscreen());

    controller.exit();
    h.settle()?;
    let _ = host.drain();
    assert!(host.is_fullscreen(), "it was already fullscreen: stays");
    Ok(())
}

#[test]
fn without_window_fullscreen_window_is_untouched() -> Result<(), String> {
    let mut host = HeadlessHost::new();
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v);
    let mut h = Harness::new(root, ids.base);

    controller.enter();
    h.settle()?;
    let _ = host.drain();
    assert!(
        !host.is_fullscreen(),
        "without with_window_fullscreen the window does not change"
    );
    controller.exit();
    h.settle()?;
    let _ = host.drain();
    assert!(!host.is_fullscreen());
    Ok(())
}

/// An app that rebuilds its tree on every change keeps the window
/// state in the controller, so the window is restored after a rebuild and
/// the OS transition happens once per enter/exit.
#[test]
fn window_fullscreen_survives_rebuild() -> Result<(), String> {
    let mut host = HeadlessHost::new();
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v.with_window_fullscreen(true));
    let mut h = Harness::new(root, ids.base);

    controller.enter();
    h.settle()?;
    let _ = host.drain();
    assert!(
        host.is_fullscreen(),
        "entering asks the window for fullscreen"
    );

    // Rebuild: a fresh tree with the same controller, already active.
    drop(h);
    let (root, ids) = tree(controller.clone(), |v| v.with_window_fullscreen(true));
    let mut h = Harness::new(root, ids.base);
    h.settle()?;
    assert_eq!(
        host.handle().pending(),
        0,
        "rebuilding does not repeat the window transition"
    );
    assert!(host.is_fullscreen());

    controller.exit();
    h.settle()?;
    let _ = host.drain();
    assert!(
        !host.is_fullscreen(),
        "after rebuilding, exiting restores the window"
    );
    Ok(())
}

#[test]
fn idle_when_resting() -> Result<(), String> {
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v);
    let mut h = Harness::new(root, ids.base);

    assert_idle(h.root.as_mut(), window())?;

    controller.enter();
    h.settle()?;
    assert_idle(h.root.as_mut(), window())?;

    controller.exit();
    h.settle()?;
    assert_idle(h.root.as_mut(), window())?;
    Ok(())
}

#[test]
fn accessibility_dialog_only_when_active() -> Result<(), String> {
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v);
    let mut h = Harness::new(root, ids.base);
    let q = A11yQuery::of_frame(h.root.as_ref(), &h.frame);
    assert!(
        q.by_role(AccessibilityRole::Dialog).is_empty(),
        "inactive: no dialog"
    );

    controller.enter();
    h.settle()?;
    let q = A11yQuery::of_frame(h.root.as_ref(), &h.frame);
    assert_eq!(q.by_role(AccessibilityRole::Dialog).len(), 1);
    assert!(q.by_label("Full screen").is_some(), "default en-US label");
    q.assert_tree_valid()?;
    Ok(())
}

#[test]
fn accessibility_custom_label() -> Result<(), String> {
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v.with_label("Preview"));
    let mut h = Harness::new(root, ids.base);
    controller.enter();
    h.settle()?;
    let q = A11yQuery::of_frame(h.root.as_ref(), &h.frame);
    assert!(q.by_label("Preview").is_some(), "custom label");
    Ok(())
}

#[test]
fn reduced_motion_settles_in_two_frames() -> Result<(), String> {
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v.with_animated_reveal(false));
    let mut h = Harness::new(root, ids.base);
    // Settle the Base focus animation before measuring the presentation.
    h.settle()?;
    controller.enter();
    let mut ticks = 0;
    while h.root.tick(FRAME) {
        ticks += 1;
        assert!(
            ticks <= 2,
            "reduced motion settles within 2 frames: {ticks}"
        );
    }
    h.frame = Frame::draw(&mut h.root, W, H);
    let shown = h.frame.boxes.get(&ids.play).copied().ok_or("play")?;
    assert!(inside(window(), shown));
    Ok(())
}

#[test]
fn global_reduced_motion_settles_within_the_short_fade() -> Result<(), String> {
    let controller = FullscreenController::new();
    let (root, ids) = tree(controller.clone(), |v| v);
    let mut h = Harness::new(root, ids.base);
    h.root.set_reduced_motion(true);
    controller.enter();
    // Reduced motion is a short fade of 0.15 s (9 frames at 60 Hz),
    // not a jump; it still settles and asks for no more frames.
    let mut ticks = 0;
    while h.root.tick(FRAME) {
        ticks += 1;
        assert!(ticks <= 12, "reduced motion settles within the short fade");
    }
    Ok(())
}
