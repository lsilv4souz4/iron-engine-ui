//! Engine features exposed through the public style API, each
//! checked from the style to the final rect: the `safe` alignment keyword,
//! the reference baseline, `fit-content(<length>)` tracks and named grid
//! areas.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::css::{
    AlignItems, CssContext, CssValue, FlexDivStyle, GridItem, GridStyle, GridTrack, JustifyContent,
    Length, SafeAlignment, TrackSize,
};
use iron_engine_core::layout::{AlignSelf, LayoutEngine, LayoutError, NodeId};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn ctx() -> CssContext {
    CssContext::new(800.0, 600.0)
}

fn sized(width: f32, height: f32) -> FlexDivStyle {
    FlexDivStyle::col()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(height))
        .with_flex_shrink(0.0)
}

fn rect(engine: &LayoutEngine, node: NodeId) -> Result<[f32; 4], LayoutError> {
    engine
        .node_layout(node)
        .map(|l| [l.x, l.y, l.width, l.height])
        .ok_or(LayoutError::InvalidNode)
}

/// A 100 dp row centring one 150 dp child: returns the child's x.
fn centred_overflow(safe: SafeAlignment) -> Result<f32, LayoutError> {
    let ctx = ctx();
    let mut engine = LayoutEngine::new();
    let row = FlexDivStyle::row()
        .with_width(CssValue::Dp(100.0))
        .with_height(CssValue::Dp(50.0))
        .with_justify_content(JustifyContent::Center)
        .with_safe(safe);
    let row = engine.create_flex_node(&row, &ctx)?;
    let child = engine.create_flex_node(&sized(150.0, 20.0), &ctx)?;
    engine.set_children(row, &[child])?;
    engine.compute_layout(row, 100.0, 50.0)?;
    Ok(rect(&engine, child)?[0])
}

#[test]
fn safe_justify_content_never_overflows_the_start() -> TestResult {
    // Unsafe (the default): centred, 25 dp cut off on the left.
    assert_eq!(centred_overflow(SafeAlignment::default())?, -25.0);
    let safe = SafeAlignment {
        justify_content: true,
        ..SafeAlignment::default()
    };
    assert_eq!(centred_overflow(safe)?, 0.0);
    Ok(())
}

/// A column 100 dp wide, 200 tall, holding one 150 dp wide child aligned
/// at `align`; `safe` on the container's `align-items`, `rtl` for direction.
fn cross_overflow(align: AlignItems, safe: bool, rtl: bool) -> Result<f32, LayoutError> {
    let ctx = if rtl {
        ctx().with_direction(iron_engine_core::core::theme::TextDirection::Rtl)
    } else {
        ctx()
    };
    let mut engine = LayoutEngine::new();
    let col = FlexDivStyle::col()
        .with_width(CssValue::Dp(100.0))
        .with_height(CssValue::Dp(200.0))
        .with_align_items(align)
        .with_safe(SafeAlignment {
            align_items: safe,
            ..SafeAlignment::default()
        });
    let col = engine.create_flex_node(&col, &ctx)?;
    let child = engine.create_flex_node(&sized(150.0, 20.0), &ctx)?;
    engine.set_children(col, &[child])?;
    engine.compute_layout(col, 100.0, 200.0)?;
    Ok(rect(&engine, child)?[0])
}

#[test]
fn safe_align_items_in_a_flex_column_falls_back_to_start() -> TestResult {
    assert_eq!(cross_overflow(AlignItems::Center, false, false)?, -25.0);
    assert_eq!(cross_overflow(AlignItems::Center, true, false)?, 0.0);
    assert_eq!(cross_overflow(AlignItems::FlexEnd, false, false)?, -50.0);
    assert_eq!(cross_overflow(AlignItems::FlexEnd, true, false)?, 0.0);
    // In RTL the cross axis of a column starts on the right: the safe
    // fallback keeps the right edge in view.
    assert_eq!(cross_overflow(AlignItems::Center, true, true)?, -50.0);
    Ok(())
}

#[test]
fn safe_justify_content_in_a_reversed_row_falls_back_to_start_not_flex_start() -> TestResult {
    let ctx = ctx();
    let mut engine = LayoutEngine::new();
    let row = FlexDivStyle::row_reverse()
        .with_width(CssValue::Dp(100.0))
        .with_height(CssValue::Dp(50.0))
        .with_justify_content(JustifyContent::Center)
        .with_safe(SafeAlignment {
            justify_content: true,
            ..SafeAlignment::default()
        });
    let row = engine.create_flex_node(&row, &ctx)?;
    let child = engine.create_flex_node(&sized(150.0, 20.0), &ctx)?;
    engine.set_children(row, &[child])?;
    engine.compute_layout(row, 100.0, 50.0)?;
    // `start` of an LTR row is the left: the overflow goes to the right.
    assert_eq!(rect(&engine, child)?[0], 0.0);
    Ok(())
}

#[test]
fn safe_align_self_in_a_grid_area() -> TestResult {
    let ctx = ctx();
    let mut engine = LayoutEngine::new();
    let grid = GridStyle::new()
        .with_columns(vec![GridTrack::repeat(2, vec![TrackSize::dp(100.0)])])
        .with_rows(vec![GridTrack::Single(TrackSize::dp(40.0))]);
    let grid = engine.create_grid_node(&grid, &ctx);
    let mut place = |item: GridItem| -> Result<NodeId, LayoutError> {
        let node = engine.create_flex_node(&sized(20.0, 60.0), &ctx)?;
        let mut style = engine.node_style(node).ok_or(LayoutError::InvalidNode)?;
        item.apply(&mut style);
        engine.set_style(node, style)?;
        Ok(node)
    };
    let unsafe_item = place(GridItem::new().with_align_self(AlignSelf::Center))?;
    let safe_item = place(
        GridItem::new()
            .with_align_self(AlignSelf::Center)
            .with_safe_self(false, true),
    )?;
    engine.set_children(grid, &[unsafe_item, safe_item])?;
    engine.compute_layout(grid, 800.0, 600.0)?;
    // Auto-placed side by side in the single 40 dp row; 60 dp tall items.
    assert_eq!(rect(&engine, unsafe_item)?[1], -10.0);
    assert_eq!(rect(&engine, safe_item)?[1], 0.0);
    Ok(())
}

/// An outer baseline row holding a 10 dp box and an inner row of a 20 dp
/// and a 40 dp box; returns the 10 dp box's y.
fn baseline_of_inner_row(reference_on_second: bool) -> Result<f32, LayoutError> {
    let ctx = ctx();
    let mut engine = LayoutEngine::new();
    let outer = FlexDivStyle::row()
        .with_width(CssValue::Dp(300.0))
        .with_height(CssValue::Dp(100.0))
        .with_align_items(AlignItems::Baseline);
    let outer = engine.create_flex_node(&outer, &ctx)?;
    let small = engine.create_flex_node(&sized(10.0, 10.0), &ctx)?;
    let inner = engine.create_flex_node(
        &FlexDivStyle::row()
            .with_align_items(AlignItems::FlexStart)
            .with_flex_shrink(0.0),
        &ctx,
    )?;
    let first = engine.create_flex_node(&sized(20.0, 20.0), &ctx)?;
    let second = engine.create_flex_node(
        &sized(20.0, 40.0).with_reference_baseline(reference_on_second),
        &ctx,
    )?;
    engine.set_children(inner, &[first, second])?;
    engine.set_children(outer, &[small, inner])?;
    engine.compute_layout(outer, 300.0, 100.0)?;
    Ok(rect(&engine, small)?[1])
}

#[test]
fn reference_baseline_picks_the_child_that_gives_the_baseline() -> TestResult {
    // Without it the inner row's baseline is its first child's (20 dp), so
    // the 10 dp box sits 10 dp down; with it, the second child's (40 dp).
    assert_eq!(baseline_of_inner_row(false)?, 10.0);
    assert_eq!(baseline_of_inner_row(true)?, 30.0);
    Ok(())
}

/// A grid with one `fit-content(limit)` column and a `1fr` column, and an
/// item of `content` dp in the first: returns the first column's width.
fn fit_content_column(limit: Length, content: f32) -> Result<f32, LayoutError> {
    let ctx = ctx();
    let mut engine = LayoutEngine::new();
    let grid = GridStyle::new()
        .with_columns(vec![
            GridTrack::Single(TrackSize::fit_content(limit)),
            GridTrack::Single(TrackSize::fr(1.0)),
        ])
        .with_base(
            FlexDivStyle::col()
                .with_width(CssValue::Dp(400.0))
                .with_height(CssValue::Dp(50.0)),
        );
    let grid = engine.create_grid_node(&grid, &ctx);
    // A flex column of fixed-width content: its max-content width is
    // `content`, and it stretches to the column. `min-width: 0` drops its
    // content-based minimum, which a fit-content track does not cap.
    let mut item_style = FlexDivStyle::col();
    item_style.min_width = CssValue::Dp(0.0);
    let item = engine.create_flex_node(&item_style, &ctx)?;
    let content_node = engine.create_flex_node(&sized(content, 10.0), &ctx)?;
    engine.set_children(item, &[content_node])?;
    engine.set_children(grid, &[item])?;
    engine.compute_layout(grid, 800.0, 600.0)?;
    Ok(rect(&engine, item)?[2])
}

#[test]
fn fit_content_track_grows_with_its_content_up_to_the_limit() -> TestResult {
    assert_eq!(fit_content_column(Length::Points(150.0), 80.0)?, 80.0);
    assert_eq!(fit_content_column(Length::Points(150.0), 300.0)?, 150.0);
    // The limit may be a percentage of the grid (25% of 400).
    assert_eq!(fit_content_column(Length::Percent(25.0), 300.0)?, 100.0);

    // The `dp` shortcut is the same as points.
    assert_eq!(
        TrackSize::fit_content_dp(150.0),
        TrackSize::fit_content(Length::Points(150.0))
    );
    Ok(())
}

#[test]
fn named_areas_place_items_by_name() -> TestResult {
    let ctx = ctx();
    let mut engine = LayoutEngine::new();
    let grid = GridStyle::new()
        .with_columns(vec![
            GridTrack::Single(TrackSize::dp(100.0)),
            GridTrack::Single(TrackSize::dp(200.0)),
        ])
        .with_rows(vec![
            GridTrack::Single(TrackSize::dp(40.0)),
            GridTrack::Single(TrackSize::dp(160.0)),
        ])
        .with_areas(&["header header", "nav main"])?;
    let grid = engine.create_grid_node(&grid, &ctx);
    let mut place = |area: &str| -> Result<NodeId, LayoutError> {
        let node = engine.create_flex_node(&FlexDivStyle::col(), &ctx)?;
        let mut style = engine.node_style(node).ok_or(LayoutError::InvalidNode)?;
        GridItem::area(area).apply(&mut style);
        engine.set_style(node, style)?;
        Ok(node)
    };
    // In reverse order, so the placement comes from the names alone.
    let main = place("main")?;
    let nav = place("nav")?;
    let header = place("header")?;
    engine.set_children(grid, &[main, nav, header])?;
    engine.compute_layout(grid, 800.0, 600.0)?;
    assert_eq!(rect(&engine, header)?, [0.0, 0.0, 300.0, 40.0]);
    assert_eq!(rect(&engine, nav)?, [0.0, 40.0, 100.0, 160.0]);
    assert_eq!(rect(&engine, main)?, [100.0, 40.0, 200.0, 160.0]);
    Ok(())
}

#[test]
fn invalid_areas_are_reported() {
    assert!(GridStyle::new().with_areas(&["a b", "c"]).is_err());
    assert!(GridStyle::new().with_areas(&["a b a"]).is_err());
}
