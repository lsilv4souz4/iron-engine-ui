//! Progress indicators (flat and wavy), loading
//! indicator, badges, tooltips, button groups, split button and lists. Each
//! component is verified for layout/touch target, states by pointer and
//! keyboard, disabled ignoring input, callbacks once, accessibility
//! node and rest (including with reduced motion).

use crate::support::widgets::close;
use crate::support::widgets::key;
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_ui::core::accessibility::{
    AccessibilityRole, AccessibilityTree, AccessibleToggled,
};
use iron_engine_ui::core::interaction::WidgetHitBox;
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::badge::{BADGE_LARGE_DP, BADGE_SMALL_DP};
use iron_engine_ui::widgets::button_group::BUTTON_GROUP_EXPANDED_RATIO;
use iron_engine_ui::widgets::list::{LIST_ONE_LINE_DP, LIST_THREE_LINE_DP, LIST_TWO_LINE_DP};
use iron_engine_ui::widgets::loading_indicator::LOADING_CONTAINER_DP;
use iron_engine_ui::widgets::tooltip::{RICH_TOOLTIP_MAX_WIDTH_DP, TOOLTIP_SHOW_DELAY};
use iron_engine_ui::widgets::MIN_TOUCH_TARGET_DP;
use md3_icons::Md3IconPaths;

const ENTER: u32 = 13;
const ESCAPE: u32 = 27;
const SPACE: u32 = 32;
const END: u32 = 35;
const HOME: u32 = 36;
const LEFT: u32 = 37;
const UP: u32 = 38;
const RIGHT: u32 = 39;
const DOWN: u32 = 40;
const FRAME: f32 = 1.0 / 60.0;

fn center(r: LayoutRect) -> (f32, f32) {
    (r.x + r.width * 0.5, r.y + r.height * 0.5)
}

fn click(w: &mut dyn Widget, rect: LayoutRect, x: f32, y: f32) -> EventResponse {
    w.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
    w.handle_event(&DomEvent::pointer_up(x, y, 0), rect);
    w.handle_event(&DomEvent::click(x, y), rect)
}

fn layout_with(
    w: &mut dyn Widget,
    width: f32,
    reduced: Option<bool>,
) -> Result<LayoutRect, String> {
    let mut engine = LayoutEngine::new();
    engine.reduced_motion = reduced;
    let ctx = CssContext::new(width, 800.0);
    let node = w.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, width, 800.0)
        .map_err(|e| e.to_string())?;
    engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .ok_or_else(|| "missing layout".to_string())
}

fn std_layout(w: &mut dyn Widget, width: f32) -> Result<LayoutRect, String> {
    layout_with(w, width, None)
}

/// Frames at 60 Hz that cover one ripple wave with the default theme.
const WAVE_FRAMES: usize = 30;

/// Ticks at 60 Hz until idle; returns the number of frames or None.
fn settle(w: &mut dyn Widget) -> Option<usize> {
    (0..1200).find(|_| !w.tick(FRAME))
}

fn paint(w: &dyn Widget, rect: LayoutRect) -> (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>) {
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    w.render(rect, rect, &theme, &mut prims);
    w.render_text(rect, rect, &theme, &mut text);
    (prims, text)
}

fn paint_overlay(
    w: &dyn Widget,
    rect: LayoutRect,
    viewport: LayoutRect,
) -> (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>) {
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    w.render_overlay(rect, viewport, &theme, &mut prims);
    w.render_overlay_text(rect, viewport, &theme, &mut text);
    (prims, text)
}

/// Paints with an empty clip: the widget is scrolled out of view.
fn paint_offscreen(w: &dyn Widget, rect: LayoutRect) {
    let theme = ThemeManager::default();
    w.render(
        rect,
        LayoutRect::new(0.0, -500.0, 10.0, 10.0),
        &theme,
        &mut Vec::new(),
    );
}

fn counter() -> (Rc<Cell<u32>>, Rc<Cell<u32>>) {
    let c = Rc::new(Cell::new(0));
    (c.clone(), c)
}

fn draw_tree(root: &mut Box<dyn Widget>, width: f32, height: f32) -> LayoutBoxes {
    let theme = ThemeManager::default();
    let mut engine = LayoutEngine::new();
    let mut hits: Vec<WidgetHitBox> = Vec::new();
    let mut boxes = LayoutBoxes::default();
    render_widget_tree(
        root,
        &mut engine,
        &CssContext::new(width, height),
        &theme,
        width,
        height,
        &mut RenderOutput::new(
            &mut vec![],
            &mut vec![],
            &mut vec![],
            &mut vec![],
            &mut hits,
            &mut boxes,
        ),
    );
    boxes
}

// ---------------------------------------------------------- linear progress

#[test]
fn linear_progress_has_track_gap_stop_indicator_and_range() -> Result<(), String> {
    let mut p = Md3LinearProgressIndicator::determinate("Download", 0.5);
    let rect = std_layout(&mut p, 400.0)?;
    assert_eq!((rect.width, rect.height), (400.0, 4.0));
    assert!(!p.is_hit_testable() && !p.is_focusable());
    let g = p.geometry(rect);
    assert_eq!(g.active.len(), 1);
    assert!(close(g.active[0].1 - g.active[0].0, 200.0));
    assert_eq!(g.track.len(), 1);
    assert!(close(g.track[0].0 - g.active[0].1, 4.0), "4 dp track gap");
    assert!(close(g.track[0].1, 400.0));
    let stop = g.stop.ok_or("stop indicator")?;
    assert_eq!((stop.width, stop.height), (4.0, 4.0));
    assert!(close(stop.x + stop.width, 400.0));
    let (prims, _) = paint(&p, rect);
    assert_eq!(prims.len(), 3, "track, stop and active indicator");
    let node = p.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::ProgressBar);
    assert_eq!(node.label.as_deref(), Some("Download"));
    let range = node.range.ok_or("range")?;
    assert_eq!((range.value, range.min, range.max), (50.0, 0.0, 100.0));
    // Full: no track and no stop indicator left.
    p.set_progress(1.0);
    assert!(settle(&mut p).is_some());
    let g = p.geometry(rect);
    assert!(g.track.is_empty() && g.stop.is_none());
    Ok(())
}

#[test]
fn linear_progress_animates_value_changes_and_settles() -> Result<(), String> {
    let mut p = Md3LinearProgressIndicator::determinate("Copy", 0.2);
    let rect = std_layout(&mut p, 300.0)?;
    assert!(!p.tick(FRAME), "idle at rest");
    p.set_progress(0.8);
    p.set_progress(f32::NAN);
    assert_eq!(p.progress(), Some(0.8));
    assert!(p.tick(FRAME), "the value change animates");
    assert!(p.displayed_progress().is_some_and(|v| v < 0.8));
    assert!(settle(&mut p).is_some());
    assert!(p.displayed_progress().is_some_and(|v| close(v, 0.8)));
    // Reduced motion snaps.
    let mut r = Md3LinearProgressIndicator::determinate("Copy", 0.2);
    layout_with(&mut r, 300.0, Some(true))?;
    r.set_progress(0.6);
    assert!(!r.tick(FRAME));
    assert_eq!(r.displayed_progress(), Some(0.6));
    let _ = rect;
    Ok(())
}

#[test]
fn linear_wavy_progress_amplitude_wavelength_and_idle_rules() -> Result<(), String> {
    let mut p = Md3LinearProgressIndicator::determinate("Sending", 0.5).with_wavy(true);
    let rect = std_layout(&mut p, 400.0)?;
    assert_eq!(rect.height, 10.0, "10 dp wave container");
    assert!(close(p.current_amplitude(), 3.0));
    // The wave travels while visible.
    paint(&p, rect);
    assert!(p.is_animating());
    assert!(p.tick(FRAME));
    let (prims, _) = paint(&p, rect);
    assert!(prims.len() > 50, "wavy stroke made of round dots");
    let ys: Vec<f32> = prims.iter().map(|q| q.bounds[1]).collect();
    let spread =
        ys.iter().copied().fold(f32::MIN, f32::max) - ys.iter().copied().fold(f32::MAX, f32::min);
    assert!(spread > 4.0, "the active stroke oscillates");
    // Scrolled out of view: no more work.
    paint_offscreen(&p, rect);
    assert!(!p.tick(FRAME));
    // Reduced motion: static.
    paint(&p, rect);
    p.set_reduced_motion(true);
    assert!(!p.tick(FRAME));
    // Flat near the ends (Compose amplitude rule).
    let mut low = Md3LinearProgressIndicator::determinate("Sending", 0.05).with_wavy(true);
    std_layout(&mut low, 400.0)?;
    assert_eq!(low.current_amplitude(), 0.0);
    assert!(!low.tick(FRAME), "flat wave does not travel");
    let mut custom = Md3LinearProgressIndicator::determinate("Sending", 0.5)
        .with_wavy(true)
        .with_amplitude(2.0)
        .with_wavelength(24.0);
    std_layout(&mut custom, 400.0)?;
    assert!(close(custom.current_amplitude(), 2.0));
    Ok(())
}

#[test]
fn linear_indeterminate_runs_only_while_visible_and_running() -> Result<(), String> {
    let mut p = Md3LinearProgressIndicator::indeterminate("Loading");
    let rect = std_layout(&mut p, 400.0)?;
    paint(&p, rect);
    let before = p.geometry(rect).active;
    assert!(p.tick(0.3));
    assert_ne!(p.geometry(rect).active, before, "segments move");
    let node = p.accessibility_node(rect).ok_or("node")?;
    assert!(node.range.is_none());
    assert_eq!(node.value.as_deref(), Some("Indeterminate"));
    paint_offscreen(&p, rect);
    assert!(!p.tick(FRAME), "off screen it stops");
    paint(&p, rect);
    assert!(p.tick(FRAME));
    p.set_reduced_motion(true);
    assert!(!p.tick(FRAME), "reduced motion is static");
    let g = p.geometry(rect);
    assert_eq!(g.active.len(), 1);
    assert!(
        close(g.active[0].1 - g.active[0].0, 160.0),
        "static 40% segment"
    );
    // Bound to a controller: only while running.
    let progress = ProgressController::default();
    progress.set_indeterminate(true);
    let mut bound = Md3LinearProgressIndicator::bound("Task", progress.clone());
    let rect = std_layout(&mut bound, 400.0)?;
    paint(&bound, rect);
    assert!(!bound.tick(FRAME), "paused controller");
    progress.set_running(true);
    assert!(bound.tick(FRAME));
    assert!(bound.tick(FRAME));
    progress.set_indeterminate(false);
    progress.set_value(0.4);
    assert!(bound.tick(FRAME));
    assert_eq!(bound.progress(), Some(0.4));
    progress.set_running(false);
    assert!(settle(&mut bound).is_some());
    Ok(())
}

// -------------------------------------------------------- circular progress

#[test]
fn circular_progress_sizes_gap_and_animation_rules() -> Result<(), String> {
    let mut flat = Md3CircularProgressIndicator::determinate("Syncing", 0.25);
    let rect = std_layout(&mut flat, 400.0)?;
    assert_eq!((rect.width, rect.height), (40.0, 40.0));
    let g = flat.geometry(rect);
    assert!(close(g.radius, 18.0));
    assert_eq!(g.active, vec![(0.0, 0.25)]);
    let gap = (4.0 + 4.0) / (std::f32::consts::TAU * 18.0);
    assert_eq!(g.track.len(), 1);
    assert!((g.track[0].0 - (0.25 + gap)).abs() < 1e-4);
    assert!((g.track[0].1 - (0.75 - 2.0 * gap)).abs() < 1e-4);
    assert!(!flat.tick(FRAME));
    let range = flat
        .accessibility_node(rect)
        .and_then(|n| n.range)
        .ok_or("range")?;
    assert_eq!(range.value, 25.0);

    let mut wavy = Md3CircularProgressIndicator::determinate("Syncing", 0.5).with_wavy(true);
    let rect = std_layout(&mut wavy, 400.0)?;
    assert_eq!(rect.width, 48.0, "48 dp wavy container");
    assert!(close(wavy.current_amplitude(), 1.6));
    paint(&wavy, rect);
    assert!(wavy.tick(FRAME));
    wavy.set_reduced_motion(true);
    assert!(!wavy.tick(FRAME));

    let mut spin = Md3CircularProgressIndicator::indeterminate("Please wait");
    let rect = std_layout(&mut spin, 400.0)?;
    paint(&spin, rect);
    let a = spin.geometry(rect).active;
    assert!(spin.tick(0.2));
    assert_ne!(spin.geometry(rect).active, a);
    paint_offscreen(&spin, rect);
    assert!(!spin.tick(FRAME));
    let mut reduced = Md3CircularProgressIndicator::indeterminate("Please wait");
    let rect = layout_with(&mut reduced, 400.0, Some(true))?;
    paint(&reduced, rect);
    assert!(!reduced.tick(FRAME), "static under reduced motion");
    assert_eq!(reduced.geometry(rect).active, vec![(0.0, 0.3)]);
    Ok(())
}

// -------------------------------------------------------- loading indicator

#[test]
fn loading_indicator_morphs_with_bounded_frames_and_rests() -> Result<(), String> {
    let mut l = Md3LoadingIndicator::new("Loading messages");
    let rect = std_layout(&mut l, 400.0)?;
    assert_eq!(
        (rect.width, rect.height),
        (LOADING_CONTAINER_DP, LOADING_CONTAINER_DP)
    );
    paint(&l, rect);
    let first = l.path().to_string();
    let mut frames = std::collections::HashSet::new();
    for _ in 0..(60 * 20) {
        assert!(l.tick(FRAME));
        frames.insert(l.frame());
    }
    assert_ne!(l.path(), first, "the shape morphs");
    assert!(
        frames.len() <= 7 * 24,
        "bounded atlas footprint: {}",
        frames.len()
    );
    let (_, text) = paint(&l, rect);
    assert!(text.iter().any(|t| t.vector_data().is_some()));
    let node = l.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::ProgressBar);
    assert_eq!(node.value.as_deref(), Some("Loading"));
    paint_offscreen(&l, rect);
    assert!(!l.tick(FRAME));
    paint(&l, rect);
    l.set_reduced_motion(true);
    assert!(!l.tick(FRAME), "reduced motion shows a static shape");

    let running = Rc::new(Cell::new(false));
    let mut gated = Md3LoadingIndicator::new("Network")
        .with_variant(LoadingIndicatorVariant::Contained)
        .with_running_flag(running.clone());
    let rect = std_layout(&mut gated, 400.0)?;
    let (prims, _) = paint(&gated, rect);
    assert_eq!(prims.len(), 1, "round container");
    assert!(!gated.tick(FRAME));
    running.set(true);
    assert!(gated.tick(FRAME));

    let mut det = Md3LoadingIndicator::determinate("Upload", 0.3);
    std_layout(&mut det, 400.0)?;
    assert!(!det.tick(FRAME));
    let before = det.path().to_string();
    det.set_progress(0.9);
    assert_ne!(det.path(), before);
    assert_eq!(
        det.accessibility_node(rect)
            .and_then(|n| n.range)
            .map(|r| r.value.round()),
        Some(90.0)
    );
    Ok(())
}

// ------------------------------------------------------------------- badges

#[test]
fn badge_counts_cap_and_placement() -> Result<(), String> {
    let button = Md3IconButton::new(Md3IconPaths::NOTIFICATIONS, "Notifications");
    let id = button.id;
    let mut b = Md3BadgedBox::new(button, BadgeContent::Count(1000));
    assert_eq!(b.id(), id, "transparent wrapper");
    let rect = std_layout(&mut b, 400.0)?;
    assert_eq!(
        (rect.width, rect.height),
        (MIN_TOUCH_TARGET_DP, MIN_TOUCH_TARGET_DP)
    );
    assert_eq!(b.badge_text().as_deref(), Some("999+"));
    let badge = b.badge_rect(rect).ok_or("badge")?;
    assert_eq!(badge.height, BADGE_LARGE_DP);
    assert!(badge.width >= BADGE_LARGE_DP);
    let icon_right = rect.x + (rect.width + 24.0) * 0.5;
    let icon_top = rect.y + (rect.height - 24.0) * 0.5;
    assert!(close(badge.x, icon_right - 12.0));
    assert!(close(badge.y, icon_top - 2.0));
    let (prims, text) = paint_overlay(&b, rect, rect);
    assert_eq!(prims.len(), 1);
    assert!(text.iter().any(|t| t.text == "999+"));

    b.set_badge(Some(BadgeContent::Dot));
    let dot = b.badge_rect(rect).ok_or("dot")?;
    assert_eq!((dot.width, dot.height), (BADGE_SMALL_DP, BADGE_SMALL_DP));
    assert!(close(dot.x, icon_right - 6.0) && close(dot.y, icon_top));
    b.set_badge(Some(BadgeContent::Count(0)));
    assert!(b.badge_rect(rect).is_none());
    let mut small = Md3BadgedBox::new(
        Md3Icon::from_path(Md3IconPaths::HOME),
        BadgeContent::Count(42),
    )
    .with_max_count(9);
    std_layout(&mut small, 400.0)?;
    assert_eq!(small.badge_text().as_deref(), Some("9+"));
    Ok(())
}

#[test]
fn badged_icon_button_keeps_input_focus_and_semantics() -> Result<(), String> {
    let (clicks, c) = counter();
    let button = Md3IconButton::new(Md3IconPaths::NOTIFICATIONS, "Notifications")
        .with_on_click(move || c.set(c.get() + 1));
    let mut b = Md3BadgedBox::new(button, BadgeContent::Count(3))
        .with_accessible_description("3 new notifications");
    let rect = std_layout(&mut b, 400.0)?;
    assert!(b.is_focusable() && b.is_hit_testable());
    let (x, y) = center(rect);
    assert_eq!(click(&mut b, rect, x, y), EventResponse::Consumed);
    assert_eq!(b.handle_event(&key(ENTER), rect), EventResponse::Consumed);
    assert_eq!(clicks.get(), 2, "one callback per activation");
    let node = b.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Button);
    assert_eq!(node.label.as_deref(), Some("Notifications"));
    assert_eq!(node.description.as_deref(), Some("3 new notifications"));
    // In a real tree the node keeps the child's id and box.
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(b));
    let boxes = draw_tree(&mut root, 400.0, 300.0);
    let tree = AccessibilityTree::build_from_tree(root.as_ref(), &boxes);
    let ids: Vec<_> = tree
        .nodes
        .values()
        .filter(|n| n.role == AccessibilityRole::Button)
        .collect();
    assert_eq!(ids.len(), 1);
    assert_eq!(ids[0].description.as_deref(), Some("3 new notifications"));
    assert!(settle(root.as_mut()).is_some());
    Ok(())
}

// ----------------------------------------------------------------- tooltips

#[test]
fn plain_tooltip_shows_after_hover_delay_and_dismisses() -> Result<(), String> {
    // The delay is measured on the clock (virtual here), not by summing dt.
    let rt = iron_engine_ui::core::conductor::TestRuntime::new();
    let secs = std::time::Duration::from_secs_f32;
    let mut t = Md3TooltipBox::new(
        Md3IconButton::new(Md3IconPaths::SHARE, "Share"),
        TooltipContent::plain("Share link"),
    );
    let viewport = LayoutRect::new(0.0, 0.0, 400.0, 400.0);
    let rect = std_layout(&mut t, 400.0)?;
    let rect = LayoutRect::new(100.0, 100.0, rect.width, rect.height);
    assert!(!t.tick(FRAME), "idle without hover");
    let (x, y) = center(rect);
    t.handle_event(&DomEvent::pointer_move(x, y), rect);
    assert!(t.is_pending() && !t.is_shown());
    rt.advance(secs(TOOLTIP_SHOW_DELAY * 0.5));
    assert!(t.tick(FRAME), "no host: the delay is polled");
    assert!(!t.is_shown());
    rt.advance(secs(TOOLTIP_SHOW_DELAY * 0.5));
    t.tick(FRAME);
    assert!(t.is_shown());
    let tip = t.tooltip_rect(rect, viewport);
    assert!(tip.height >= 24.0 && tip.width <= 200.0);
    assert!(
        close(tip.y + tip.height + 4.0, rect.y),
        "4 dp above the anchor"
    );
    let (prims, text) = paint_overlay(&t, rect, viewport);
    assert_eq!(prims.len(), 1);
    assert!(text.iter().any(|c| c.text.contains("Share")));
    let nodes = t.virtual_accessibility_nodes(rect);
    assert!(nodes
        .iter()
        .any(|n| n.role == AccessibilityRole::Tooltip && n.label.as_deref() == Some("Share link")));
    assert!(settle(&mut t).is_some());
    // Escape dismisses and is consumed.
    assert_eq!(t.handle_event(&key(ESCAPE), rect), EventResponse::Consumed);
    assert!(!t.is_shown());
    assert!(settle(&mut t).is_some());
    assert!(t.virtual_accessibility_nodes(rect).is_empty());
    // Leaving with the pointer dismisses a pending tooltip too.
    t.handle_event(&DomEvent::new(DomEventKind::PointerLeave), rect);
    t.handle_event(&DomEvent::pointer_move(x, y), rect);
    assert!(t.is_pending());
    t.handle_event(&DomEvent::new(DomEventKind::PointerLeave), rect);
    assert!(!t.is_pending() && !t.tick(1.0));
    // Pressing the anchor suppresses the tooltip until the pointer leaves.
    t.handle_event(&DomEvent::pointer_move(x, y), rect);
    t.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
    assert!(!t.is_pending());
    t.tick(1.0);
    assert!(!t.is_shown());
    // Near the top edge it flips below the anchor.
    let top = LayoutRect::new(100.0, 0.0, rect.width, rect.height);
    assert!(t.tooltip_rect(top, viewport).y >= top.y + top.height);
    Ok(())
}

#[test]
fn tooltip_keyboard_focus_description_and_rich_layout() -> Result<(), String> {
    let (clicks, c) = counter();
    let mut t = Md3TooltipBox::new(
        Md3IconButton::new(Md3IconPaths::INFO, "Details").with_on_click(move || c.set(c.get() + 1)),
        TooltipContent::rich(
            Some("Storage".into()),
            "Files are available offline after the first full sync.",
        ),
    );
    let rect = std_layout(&mut t, 400.0)?;
    let node = t.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.label.as_deref(), Some("Details"));
    assert!(node
        .description
        .as_deref()
        .is_some_and(|d| d.starts_with("Storage. Files are")));
    let rt = iron_engine_ui::core::conductor::TestRuntime::new();
    t.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    assert!(t.is_pending());
    rt.advance(std::time::Duration::from_secs_f32(
        TOOLTIP_SHOW_DELAY + 0.01,
    ));
    t.tick(FRAME);
    assert!(t.is_shown());
    let viewport = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let tip = t.tooltip_rect(LayoutRect::new(300.0, 300.0, 48.0, 48.0), viewport);
    assert!(tip.width <= RICH_TOOLTIP_MAX_WIDTH_DP && tip.width > 200.0);
    // Activation still reaches the anchor once.
    assert_eq!(t.handle_event(&key(SPACE), rect), EventResponse::Consumed);
    assert_eq!(clicks.get(), 1);
    t.handle_event(&DomEvent::new(DomEventKind::Blur), rect);
    assert!(!t.is_shown());
    assert!(settle(&mut t).is_some());
    // Reduced motion: no fade, still a timed delay that ends idle.
    let mut r = Md3TooltipBox::new(
        Md3Icon::from_path(Md3IconPaths::HOME),
        TooltipContent::plain("Home"),
    );
    layout_with(&mut r, 400.0, Some(true))?;
    r.show();
    assert!(!r.tick(FRAME));
    Ok(())
}

// ------------------------------------------------------------- button group

fn group_items() -> Vec<ButtonGroupItem> {
    vec![
        ButtonGroupItem::text("Day"),
        ButtonGroupItem::text("Week"),
        ButtonGroupItem::text("Month"),
    ]
}

#[test]
fn standard_button_group_widens_pressed_button_and_settles() -> Result<(), String> {
    let (clicks, c) = counter();
    let mut g = Md3ButtonGroup::new("Actions", group_items(), ButtonGroupVariant::Standard)
        .with_expressive_selection(true)
        .with_on_click(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut g, 800.0)?;
    assert_eq!(rect.height, MIN_TOUCH_TARGET_DP);
    let rests = g.button_rects(rect);
    assert_eq!(rests[0].height, 40.0);
    assert!(
        close(rests[1].x - (rests[0].x + rests[0].width), 12.0),
        "12 dp gap (Small)"
    );
    let total = |r: &[LayoutRect]| r[r.len() - 1].x + r[r.len() - 1].width - r[0].x;
    let (x, y) = center(rests[1]);
    g.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
    assert!(settle(&mut g).is_some());
    let pressed = g.button_rects(rect);
    assert!(close(
        pressed[1].width,
        rests[1].width * (1.0 + BUTTON_GROUP_EXPANDED_RATIO)
    ));
    assert!(pressed[0].width < rests[0].width && pressed[2].width < rests[2].width);
    assert!(
        close(total(&pressed), total(&rests)),
        "neighbours give the space"
    );
    assert!(
        g.corner_radii(1, 40.0, &md3_design::ThemeManager::default())[0] < 20.0,
        "pressed shape is squarer"
    );
    g.handle_event(&DomEvent::pointer_up(x, y, 0), rect);
    g.handle_event(&DomEvent::click(x, y), rect);
    assert_eq!(clicks.get(), 1);
    assert!(g.tick(FRAME));
    assert!(settle(&mut g).is_some());
    assert!(close(g.button_rects(rect)[1].width, rests[1].width));
    // Keyboard: arrows move, Enter activates the focused one.
    assert_eq!(
        g.focus_index(),
        1,
        "the clicked button takes the focus index"
    );
    g.handle_event(&key(RIGHT), rect);
    assert_eq!(g.focus_index(), 2);
    g.handle_event(&key(RIGHT), rect);
    assert_eq!(g.focus_index(), 0, "arrows wrap");
    g.handle_event(&key(LEFT), rect);
    assert_eq!(g.focus_index(), 2);
    g.handle_event(&key(HOME), rect);
    assert_eq!(g.focus_index(), 0);
    g.handle_event(&key(END), rect);
    g.handle_event(&key(ENTER), rect);
    assert_eq!(clicks.get(), 2);
    let node = g.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Toolbar);
    assert_eq!(node.active_descendant, Some(g.item_ids()[2]));
    // Reduced motion: the widening snaps.
    let mut r = Md3ButtonGroup::new("Actions", group_items(), ButtonGroupVariant::Standard);
    let rect = layout_with(&mut r, 800.0, Some(true))?;
    let (x, y) = center(r.button_rects(rect)[0]);
    r.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
    assert!(!r.tick(FRAME));
    Ok(())
}

#[test]
fn connected_button_group_selection_shapes_and_disabled() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = changes.clone();
    let mut g = Md3ButtonGroup::new("Period", group_items(), ButtonGroupVariant::Connected)
        .with_expressive_selection(true)
        .with_selection(ButtonGroupSelection::Single)
        .with_selected_indices(vec![0])
        .with_on_change(move |s| log.borrow_mut().push(s.to_vec()));
    let rect = std_layout(&mut g, 800.0)?;
    let rects = g.button_rects(rect);
    assert!(
        close(rects[1].x - (rects[0].x + rects[0].width), 2.0),
        "2 dp connected gap"
    );
    assert_eq!(
        g.corner_radii(0, 40.0, &md3_design::ThemeManager::default()),
        [20.0; 4],
        "selected is a pill"
    );
    assert_eq!(
        g.corner_radii(1, 40.0, &md3_design::ThemeManager::default()),
        [8.0; 4],
        "middle has small inner corners"
    );
    assert_eq!(
        g.corner_radii(2, 40.0, &md3_design::ThemeManager::default()),
        [8.0, 20.0, 20.0, 8.0]
    );
    let (x, y) = center(rects[2]);
    assert_eq!(click(&mut g, rect, x, y), EventResponse::Consumed);
    assert_eq!(g.selected_indices(), vec![2]);
    g.handle_event(&key(LEFT), rect);
    g.handle_event(&key(SPACE), rect);
    assert_eq!(*changes.borrow(), vec![vec![2], vec![1]]);
    assert_eq!(g.set_selected_indices(&[0]), Ok(()));
    assert_eq!(changes.borrow().len(), 2, "programmatic change is silent");
    let nodes = g.virtual_accessibility_nodes(rect);
    assert_eq!(
        g.accessibility_node(rect).map(|n| n.role),
        Some(AccessibilityRole::RadioGroup)
    );
    assert_eq!(nodes[0].role, AccessibilityRole::RadioButton);
    assert_eq!(nodes[0].selected, Some(true));
    let before = g.button_rects(rect);
    // An activation leaves a ripple wave that grows and fades (about 375 ms
    // with the theme's defaults); the control then rests by itself.
    assert!(
        settle(&mut g).is_some_and(|frames| frames <= WAVE_FRAMES),
        "the group rests once the wave is gone"
    );
    assert_eq!(
        g.button_rects(rect),
        before,
        "connected groups do not widen"
    );

    let mut multi = Md3ButtonGroup::new(
        "Formatting",
        vec![
            ButtonGroupItem::icon(Md3IconPaths::EDIT, "Edit"),
            ButtonGroupItem::icon(Md3IconPaths::SHARE, "Share"),
        ],
        ButtonGroupVariant::Connected,
    )
    .with_selection(ButtonGroupSelection::Multi);
    let rect = std_layout(&mut multi, 800.0)?;
    multi.handle_event(&key(ENTER), rect);
    multi.handle_event(&key(RIGHT), rect);
    multi.handle_event(&key(ENTER), rect);
    assert_eq!(multi.selected_indices(), vec![0, 1]);
    let nodes = multi.virtual_accessibility_nodes(rect);
    assert_eq!(nodes[1].toggled, Some(AccessibleToggled::True));
    assert_eq!(nodes[1].label.as_deref(), Some("Share"));

    let (clicks, c) = counter();
    let mut off = Md3ButtonGroup::new("Actions", group_items(), ButtonGroupVariant::Standard)
        .with_disabled(true)
        .with_on_click(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut off, 800.0)?;
    let (x, y) = center(off.button_rects(rect)[0]);
    assert_eq!(click(&mut off, rect, x, y), EventResponse::Ignored);
    assert_eq!(off.handle_event(&key(ENTER), rect), EventResponse::Ignored);
    assert_eq!(clicks.get(), 0);
    assert!(!off.is_focusable());
    Ok(())
}

// ------------------------------------------------------------- split button

#[test]
fn split_button_parts_menu_state_and_keyboard() -> Result<(), String> {
    let (clicks, c) = counter();
    let menu = Rc::new(RefCell::new(Vec::new()));
    let log = menu.clone();
    let mut s = Md3SplitButton::new("Save", "More save options")
        .with_expressive_selection(true)
        .with_icon(Md3IconPaths::CHECK)
        .with_on_click(move || c.set(c.get() + 1))
        .with_on_menu_toggle(move |open| log.borrow_mut().push(open));
    let rect = std_layout(&mut s, 800.0)?;
    assert_eq!(rect.height, MIN_TOUCH_TARGET_DP);
    let (l, t) = s.part_rects(rect);
    assert_eq!((l.height, t.height), (40.0, 40.0));
    assert!(close(t.x - (l.x + l.width), 2.0));
    assert!(t.width >= MIN_TOUCH_TARGET_DP);
    assert_eq!(
        s.corner_radii(
            SplitButtonPart::Leading,
            &md3_design::ThemeManager::default()
        ),
        [20.0, 4.0, 4.0, 20.0]
    );
    let (x, y) = center(l);
    click(&mut s, rect, x, y);
    assert_eq!(clicks.get(), 1);
    let (x, y) = center(t);
    s.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
    assert_eq!(
        s.corner_radii(
            SplitButtonPart::Trailing,
            &md3_design::ThemeManager::default()
        )[0],
        12.0,
        "inner corner grows on press"
    );
    s.handle_event(&DomEvent::pointer_up(x, y, 0), rect);
    s.handle_event(&DomEvent::click(x, y), rect);
    assert!(s.is_expanded());
    assert_eq!(
        s.corner_radii(
            SplitButtonPart::Trailing,
            &md3_design::ThemeManager::default()
        ),
        [20.0; 4],
        "open menu button is round"
    );
    let (_, text) = paint(&s, rect);
    assert!(text
        .iter()
        .any(|c| c.icon_path == Some(Md3IconPaths::ARROW_DROP_UP)));
    let nodes = s.virtual_accessibility_nodes(rect);
    assert_eq!(nodes[1].expanded, Some(true));
    assert_eq!(nodes[1].label.as_deref(), Some("More save options"));
    s.handle_event(&key(LEFT), rect);
    assert_eq!(s.focused_part(), SplitButtonPart::Leading);
    s.handle_event(&key(ENTER), rect);
    s.handle_event(&key(RIGHT), rect);
    s.handle_event(&key(SPACE), rect);
    assert_eq!(clicks.get(), 2);
    assert_eq!(*menu.borrow(), vec![true, false]);
    s.set_expanded(true);
    assert_eq!(menu.borrow().len(), 2, "programmatic change is silent");
    assert_eq!(
        s.accessibility_node(rect).map(|n| n.role),
        Some(AccessibilityRole::Group)
    );
    // An activation leaves a ripple wave that grows and fades (about 375 ms
    // with the theme's defaults); the control then rests by itself.
    assert!(settle(&mut s).is_some_and(|frames| frames <= WAVE_FRAMES));
    let mut off = Md3SplitButton::new("Save", "More").with_disabled(true);
    let rect = std_layout(&mut off, 800.0)?;
    assert_eq!(off.handle_event(&key(ENTER), rect), EventResponse::Ignored);
    assert!(!off.is_focusable());
    Ok(())
}

// --------------------------------------------------------------------- lists

#[test]
fn list_item_heights_selection_and_keyboard() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = changes.clone();
    let (clicks, c) = counter();
    let mut list = Md3List::new(
        "Contacts",
        vec![
            ListItem::new("Ana").with_leading(ListLeading::Avatar("A".into())),
            ListItem::new("Bruno")
                .with_supporting("Online")
                .with_trailing(ListTrailing::Icon(Md3IconPaths::INFO)),
            ListItem::new("Carla").with_disabled(true),
            ListItem::new("Diego")
                .with_overline("Team")
                .with_supporting_two_lines(
                    "Reviewed the document and left comments in section two.",
                )
                .with_trailing(ListTrailing::Text("10:42".into())),
        ],
    )
    .with_selection(ListSelection::Single)
    .with_on_click(move |_| c.set(c.get() + 1))
    .with_on_change(move |s| log.borrow_mut().push(s.to_vec()));
    let rect = std_layout(&mut list, 400.0)?;
    let rows = list.item_rects(rect);
    assert_eq!(
        rows.iter().map(|r| r.height).collect::<Vec<_>>(),
        vec![
            LIST_ONE_LINE_DP,
            LIST_TWO_LINE_DP,
            LIST_ONE_LINE_DP,
            LIST_THREE_LINE_DP
        ]
    );
    assert_eq!(rect.height, rows.iter().map(|r| r.height).sum::<f32>());
    let (x, y) = center(rows[1]);
    assert_eq!(click(&mut list, rect, x, y), EventResponse::Consumed);
    assert_eq!(list.selected_indices(), vec![1]);
    // Disabled rows ignore input and are skipped by the arrows.
    let (x, y) = center(rows[2]);
    assert_eq!(click(&mut list, rect, x, y), EventResponse::Ignored);
    list.handle_event(&key(DOWN), rect);
    assert_eq!(list.focus_index(), 3);
    list.handle_event(&key(ENTER), rect);
    list.handle_event(&key(UP), rect);
    assert_eq!(list.focus_index(), 1);
    list.handle_event(&key(HOME), rect);
    assert_eq!(list.focus_index(), 0);
    list.handle_event(&key(END), rect);
    assert_eq!(list.focus_index(), 3);
    assert_eq!(*changes.borrow(), vec![vec![1], vec![3]]);
    assert_eq!(clicks.get(), 2);
    assert_eq!(list.set_selected_indices(&[0]), Ok(()));
    assert_eq!(changes.borrow().len(), 2);
    let (prims, text) = paint(&list, rect);
    assert!(!prims.is_empty());
    assert!(text.iter().any(|t| t.text == "Team"));
    assert!(text.iter().any(|t| t.text == "10:42"));
    let node = list.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::ListBox);
    let items = list.virtual_accessibility_nodes(rect);
    assert_eq!(items[0].role, AccessibilityRole::ListBoxOption);
    assert_eq!(items[0].selected, Some(true));
    assert!(items[2].is_disabled);
    assert_eq!(items[1].description.as_deref(), Some("Online"));
    // An activation leaves a ripple wave that grows and fades (about 375 ms
    // with the theme's defaults); the control then rests by itself.
    assert!(settle(&mut list).is_some_and(|frames| frames <= WAVE_FRAMES));

    let mut plain = Md3List::new("Folders", vec![ListItem::new("Documents")]);
    let rect = std_layout(&mut plain, 400.0)?;
    assert_eq!(
        plain.accessibility_node(rect).map(|n| n.role),
        Some(AccessibilityRole::List)
    );
    assert_eq!(
        plain.virtual_accessibility_nodes(rect)[0].role,
        AccessibilityRole::ListItem
    );
    assert!(plain.virtual_accessibility_nodes(rect)[0]
        .selected
        .is_none());
    Ok(())
}

/// Connected buttons stand 2 dp apart, so each one is a touch target by
/// itself; standard ones keep their 40 dp and grow into the gap.
#[test]
fn connected_icon_buttons_are_a_touch_target_wide() -> Result<(), String> {
    let icons = || {
        vec![
            ButtonGroupItem::icon(Md3IconPaths::EDIT, "Edit"),
            ButtonGroupItem::icon(Md3IconPaths::SHARE, "Share"),
            ButtonGroupItem::icon(Md3IconPaths::HOME, "Home"),
        ]
    };
    let widths = |g: &Md3ButtonGroup| g.natural_widths();
    let mut g = Md3ButtonGroup::new("Tools", icons(), ButtonGroupVariant::Standard);
    let rect = std_layout(&mut g, 800.0)?;
    assert_eq!(widths(&g), [40.0; 3]);
    assert!(g.button_rects(rect).iter().all(|r| close(r.width, 40.0)));
    g.set_variant(ButtonGroupVariant::Connected);
    let rect = std_layout(&mut g, 800.0)?;
    assert_eq!(widths(&g), [48.0; 3]);
    assert!(g.button_rects(rect).iter().all(|r| close(r.width, 48.0)));
    Ok(())
}
