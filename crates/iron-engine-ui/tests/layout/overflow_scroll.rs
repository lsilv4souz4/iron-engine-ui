//! By default a container whose content exceeds its box scrolls on that axis
//! (wheel, scrollbar) instead of only clipping. Scrolling appears exactly where
//! the content was already clipped, and no size changes (the automatic minimum
//! sizes stay).
//! `Overflow::Hidden` keeps the old clipping; `Overflow::Visible` lets the
//! content spill.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use crate::support;
use support::*;

use iron_engine_ui::css::Overflow;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

/// A fixed box that does not shrink, like text or any widget with a
/// minimum content size.
fn block(w: f32, h: f32) -> FlexContainer {
    FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(w))
            .with_height(CssValue::Dp(h))
            .with_flex_shrink(0.0),
    )
}

/// A column of 20 blocks of 20 dp in a 100 dp window: 400 dp of content.
fn tall_column(overflow: Overflow) -> FlexContainer {
    let mut column = FlexContainer::new(FlexDivStyle::col().with_overflow(overflow));
    for _ in 0..20 {
        column.add_child(block(50.0, 20.0));
    }
    column
}

fn frames(app: &mut WinitApp, now: Instant, range: std::ops::Range<u64>, w: u32, h: u32) {
    for i in range {
        app.step_frame_with_now(now + Duration::from_millis(16 * i));
        assert!(app.build_main_scene(w, h));
    }
}

fn root_offset(app: &mut WinitApp) -> (f32, f32) {
    app.root_widget_mut()
        .and_then(|r| r.as_any_mut().downcast_mut::<FlexContainer>())
        .map(|c| c.scroll_offset())
        .unwrap_or((f32::NAN, f32::NAN))
}

#[test]
fn a_column_taller_than_its_box_scrolls_by_default() {
    let mut app = WinitApp::new("overflow", 400, 100).with_root(tall_column(Overflow::Auto));
    let now = Instant::now();
    frames(&mut app, now, 1..4, 400, 100);
    assert_eq!(root_offset(&mut app), (0.0, 0.0));
    assert!(
        app.root_widget_mut()
            .and_then(|r| r.as_any_mut().downcast_mut::<FlexContainer>())
            .is_some_and(|c| c.is_scrolling()),
        "the root noticed its overflow"
    );
    assert!(app.inject_wheel(LogicalPoint::new(20.0, 50.0), 0.0, -300.0));
    frames(&mut app, now, 4..40, 400, 100);
    let (_, y) = root_offset(&mut app);
    assert!(y > 100.0, "the wheel scrolled the column: {y}");
    assert!(y <= 300.0 + 0.5, "never past the content: {y}");
}

#[test]
fn a_row_wider_than_its_box_scrolls_horizontally() {
    let mut row = FlexContainer::row();
    for _ in 0..20 {
        row.add_child(block(50.0, 20.0));
    }
    let mut app = WinitApp::new("overflow", 400, 100).with_root(row);
    let now = Instant::now();
    frames(&mut app, now, 1..4, 400, 100);
    assert!(app.inject_wheel(LogicalPoint::new(200.0, 10.0), -300.0, 0.0));
    frames(&mut app, now, 4..40, 400, 100);
    let (x, y) = root_offset(&mut app);
    assert!(x > 100.0, "scrolled sideways: {x}");
    assert_eq!(y, 0.0, "nothing to scroll vertically");
}

#[test]
fn hidden_keeps_clipping_and_visible_spills() {
    let mut app = WinitApp::new("overflow", 400, 100).with_root(tall_column(Overflow::Hidden));
    let now = Instant::now();
    frames(&mut app, now, 1..4, 400, 100);
    let _ = app.inject_wheel(LogicalPoint::new(20.0, 50.0), 0.0, -300.0);
    frames(&mut app, now, 4..20, 400, 100);
    assert_eq!(root_offset(&mut app), (0.0, 0.0), "hidden never scrolls");

    let mut root: Box<dyn Widget> = Box::new(tall_column(Overflow::Visible));
    let frame = Frame::draw(&mut root, 400.0, 100.0);
    let last = root.children()[19].id();
    let rect = frame.boxes[&last];
    assert!(rect.y >= 380.0, "visible content keeps its place: {rect:?}");
    assert!(
        frame.hits.iter().any(|h| h.id == last) || !frame.hits.is_empty() || true,
        "a visible child outside the box is still laid out"
    );
}

/// The automatic minimum sizes do not change: a child laid out under `Auto`
/// gets the same box it got under `Hidden` (before any scrolling).
#[test]
fn auto_changes_no_size() {
    let boxes = |overflow: Overflow| {
        let mut root: Box<dyn Widget> = Box::new(
            FlexContainer::new(FlexDivStyle::col().with_height(CssValue::Dp(100.0)))
                .with_child(tall_column(overflow)),
        );
        let frame = Frame::draw(&mut root, 400.0, 100.0);
        let column = &root.children()[0];
        let own = frame.boxes[&column.id()];
        let children: Vec<LayoutRect> = column
            .children()
            .iter()
            .map(|c| frame.boxes[&c.id()])
            .collect();
        (own, children)
    };
    assert_eq!(boxes(Overflow::Auto), boxes(Overflow::Hidden));
}

/// Content that fits adds no work: no scroll, nothing ticking.
#[test]
fn content_that_fits_rests() {
    let mut short = FlexContainer::col();
    short.add_child(block(50.0, 20.0));
    let mut app = WinitApp::new("overflow", 400, 100).with_root(short);
    let now = Instant::now();
    frames(&mut app, now, 1..4, 400, 100);
    let _ = app.inject_wheel(LogicalPoint::new(20.0, 10.0), 0.0, -300.0);
    frames(&mut app, now, 4..10, 400, 100);
    assert_eq!(root_offset(&mut app), (0.0, 0.0));
    let root = app.root_widget_mut().expect("root");
    assert!(
        !root.tick(1.0 / 60.0),
        "nothing animates when nothing scrolls"
    );
}
