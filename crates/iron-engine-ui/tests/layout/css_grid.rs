//! CSS grid through the widget tree. Each test lays a `GridContainer`
//! out with `render_widget_tree` and reads the child rects from the box map.

use iron_engine_ui::layout::engine::LayoutBoxes;
use std::collections::BTreeSet;

use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::{CssContext, CssValue};
use iron_engine_ui::css::{GridItem, GridStyle, GridTrack, TrackBreadth, TrackSize};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;

type Boxes = LayoutBoxes;

/// A fixed-height cell. `width: None` keeps `auto`, so the grid stretches it.
fn cell(width: Option<f32>, height: f32) -> FlexContainer {
    FlexContainer::new(FlexDivStyle {
        width: width.map_or(CssValue::Auto, CssValue::Dp),
        height: CssValue::Dp(height),
        ..FlexDivStyle::default()
    })
}

/// A grid whose box is `width` dp wide (the root of the test tree).
fn grid_root(mut style: GridStyle, width: f32) -> GridContainer {
    style.base.width = CssValue::Dp(width);
    GridContainer::new(style)
}

fn layout_with(root: &mut Box<dyn Widget>, engine: &mut LayoutEngine, ctx: &CssContext) -> Boxes {
    let (mut p, mut t, mut op, mut ot, mut h, mut b) = Default::default();
    let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut h, &mut b);
    render_widget_tree(
        root,
        engine,
        ctx,
        &ThemeManager::default(),
        1000.0,
        1000.0,
        &mut out,
    );
    b
}

fn layout(root: &mut Box<dyn Widget>, width: f32) -> Boxes {
    layout_with(
        root,
        &mut LayoutEngine::default(),
        &CssContext::new(width, 1000.0),
    )
}

fn rect(boxes: &Boxes, id: WidgetId) -> LayoutRect {
    boxes.get(&id).copied().unwrap_or_default()
}

/// the engine rounds layout to whole pixels, so edges may be off by up to 1.
fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.0
}

/// Grid of `n` fixed-height auto-placed cells; returns the root and the ids.
fn cells_grid(
    style: GridStyle,
    width: f32,
    n: usize,
    height: f32,
) -> (Box<dyn Widget>, Vec<WidgetId>) {
    let mut ids = Vec::new();
    let mut grid = grid_root(style, width);
    for _ in 0..n {
        let c = cell(None, height);
        ids.push(c.id());
        grid = grid.with_child(c);
    }
    (Box::new(grid), ids)
}

#[test]
fn three_columns_place_cells_row_major_with_gap() {
    let (mut root, ids) = cells_grid(GridStyle::columns(3).with_gap(10.0), 320.0, 10, 40.0);
    let boxes = layout(&mut root, 320.0);
    let col_w = (320.0 - 20.0) / 3.0;
    for (i, id) in ids.iter().enumerate() {
        let r = rect(&boxes, *id);
        let (col, row) = ((i % 3) as f32, (i / 3) as f32);
        assert!(
            approx(r.width, col_w),
            "cell {i} width {} != {col_w}",
            r.width
        );
        assert!(approx(r.x, col * (col_w + 10.0)), "cell {i} x {}", r.x);
        assert!(
            approx(r.y, row * 50.0),
            "cell {i} y {} != {}",
            r.y,
            row * 50.0
        );
        assert!(approx(r.height, 40.0), "cell {i} height {}", r.height);
    }
}

#[test]
fn auto_fill_catalog_column_count_follows_width() {
    // columns = floor((w + gap) / (min + gap)), min 160 dp, gap 12 dp.
    for (width, expected) in [(360.0_f32, 2usize), (700.0, 4), (1000.0, 5), (1400.0, 8)] {
        let (mut root, ids) =
            cells_grid(GridStyle::auto_fill(160.0).with_gap(12.0), width, 12, 30.0);
        let boxes = layout(&mut root, width);
        let rects: Vec<LayoutRect> = ids.iter().map(|id| rect(&boxes, *id)).collect();
        let columns = ((width + 12.0) / 172.0).floor() as usize;
        assert_eq!(columns, expected, "formula check for width {width}");
        let xs: BTreeSet<i64> = rects
            .iter()
            .take(columns)
            .map(|r| r.x.round() as i64)
            .collect();
        assert_eq!(xs.len(), columns, "width {width}: distinct x in first row");
        let cell_w = (width - 12.0 * (columns as f32 - 1.0)) / columns as f32;
        for (i, r) in rects.iter().enumerate() {
            let first = rects[(i / columns) * columns];
            assert!(
                approx(r.y, first.y),
                "width {width}: cell {i} shares its row y"
            );
            assert!(
                approx(r.width, cell_w),
                "width {width}: cell {i} width {} != {cell_w}",
                r.width
            );
            assert!(
                r.width >= 160.0 - 0.01,
                "width {width}: cell {i} narrower than 160"
            );
        }
    }
}

#[test]
fn auto_fit_stretches_few_items_more_than_auto_fill() {
    let item_width = |style: GridStyle| -> f32 {
        let (mut root, ids) = cells_grid(style.with_gap(12.0), 1000.0, 2, 30.0);
        let boxes = layout(&mut root, 1000.0);
        rect(&boxes, ids[0]).width
    };
    let fill = item_width(GridStyle::auto_fill(160.0));
    let fit = item_width(GridStyle::new().with_columns(vec![GridTrack::auto_fit(vec![
        TrackSize::minmax(TrackBreadth::Dp(160.0), TrackBreadth::Fr(1.0)),
    ])]));
    // auto_fill keeps 5 tracks of (1000 - 4 * 12) / 5; auto_fit collapses the empty ones.
    assert!(
        approx(fill, (1000.0 - 48.0) / 5.0),
        "auto_fill width {fill}"
    );
    assert!(
        fit > fill,
        "auto_fit {fit} must be wider than auto_fill {fill}"
    );
}

#[test]
fn placement_column_and_row_spans() {
    // 4 columns of (310 - 3 * 10) / 4 = 70 dp, 10 dp gaps, 50 dp auto rows.
    // Both children have a definite column, so the auto-placement cursor
    // (sparse packing) never walks back to an earlier column.
    let spanning = cell(None, 20.0);
    let tall = cell(None, 20.0);
    let (span_id, tall_id) = (spanning.id(), tall.id());
    let grid = grid_root(
        GridStyle::columns(4)
            .with_gap(10.0)
            .with_auto_rows(vec![TrackSize::dp(50.0)]),
        310.0,
    )
    .with_placed_child(spanning, GridItem::new().column(2, 2))
    .with_placed_child(tall, GridItem::new().column(1, 1).row_span(2));
    let mut root: Box<dyn Widget> = Box::new(grid);
    let boxes = layout(&mut root, 310.0);

    // grid-column: 2 / span 2 -> columns 2 and 3, row 1.
    let s = rect(&boxes, span_id);
    assert!(approx(s.x, 80.0), "column 2 starts at 80: {}", s.x);
    assert!(approx(s.width, 150.0), "two columns + gap: {}", s.width);
    assert!(approx(s.y, 0.0), "row 1: {}", s.y);

    // grid-column: 1 and grid-row: span 2 -> column 1, rows 1 and 2.
    let t = rect(&boxes, tall_id);
    assert!(approx(t.x, 0.0), "column 1 at x 0: {}", t.x);
    assert!(approx(t.width, 70.0), "one column: {}", t.width);
    assert!(
        approx(t.height, 20.0),
        "fixed cell keeps its height: {}",
        t.height
    );
}

#[test]
fn fixed_dp_fr_and_minmax_tracks() {
    // 100 dp, then 1fr: the fr track takes the rest (300 - 100).
    let style = GridStyle::new().with_columns(vec![
        GridTrack::Single(TrackSize::dp(100.0)),
        GridTrack::Single(TrackSize::fr(1.0)),
    ]);
    let (mut root, ids) = cells_grid(style, 300.0, 2, 30.0);
    let boxes = layout(&mut root, 300.0);
    let (a, b) = (rect(&boxes, ids[0]), rect(&boxes, ids[1]));
    assert!(approx(a.width, 100.0), "dp track: {}", a.width);
    assert!(
        approx(b.x, 100.0) && approx(b.width, 200.0),
        "fr track: x {} w {}",
        b.x,
        b.width
    );

    // minmax(50 dp, 1fr) x 2 with no gap: each half of 300.
    let style = GridStyle::new().with_columns(vec![GridTrack::repeat(
        2,
        vec![TrackSize::minmax(
            TrackBreadth::Dp(50.0),
            TrackBreadth::Fr(1.0),
        )],
    )]);
    let (mut root, ids) = cells_grid(style, 300.0, 2, 30.0);
    let boxes = layout(&mut root, 300.0);
    assert!(approx(rect(&boxes, ids[0]).width, 150.0), "minmax half");
    assert!(
        approx(rect(&boxes, ids[1]).x, 150.0),
        "minmax second column"
    );
}

#[test]
fn fixed_row_track_and_auto_rows() {
    // Explicit rows: 100 dp, then the rest. Cells: rows 1 and 2 of one column.
    let style = GridStyle::columns(1)
        .with_rows(vec![
            GridTrack::Single(TrackSize::dp(100.0)),
            GridTrack::Single(TrackSize::fr(1.0)),
        ])
        .with_gap(0.0);
    let (mut root, ids) = cells_grid(style, 100.0, 2, 10.0);
    let boxes = layout(&mut root, 100.0);
    assert!(approx(rect(&boxes, ids[0]).y, 0.0));
    assert!(
        approx(rect(&boxes, ids[1]).y, 100.0),
        "second row after 100 dp"
    );

    // grid-auto-rows: 50 dp for implicit rows.
    let (mut root, ids) = cells_grid(
        GridStyle::columns(2).with_auto_rows(vec![TrackSize::dp(50.0)]),
        200.0,
        4,
        10.0,
    );
    let boxes = layout(&mut root, 200.0);
    assert!(approx(rect(&boxes, ids[2]).y, 50.0), "implicit row 2 at 50");
    assert!(
        approx(rect(&boxes, ids[2]).height, 10.0),
        "fixed cell keeps its 10 dp"
    );
}

#[test]
fn dp_tracks_follow_the_same_units_as_flex_sizes() {
    // Layout works in logical units (dp), like FlexDivStyle sizes; the
    // window scale is applied when painting, so dp(100) stays 100 here.
    let style = GridStyle::new().with_columns(vec![
        GridTrack::Single(TrackSize::dp(100.0)),
        GridTrack::Single(TrackSize::fr(1.0)),
    ]);
    let (mut root, ids) = cells_grid(style, 640.0, 2, 30.0);
    let ctx = CssContext::new(640.0, 1000.0).with_scale_factor(2.0);
    let boxes = layout_with(&mut root, &mut LayoutEngine::default(), &ctx);
    assert!(
        approx(rect(&boxes, ids[0]).width, 100.0),
        "dp(100) at 2.0: {}",
        rect(&boxes, ids[0]).width
    );
}

#[test]
fn settled_grid_reuses_nodes_and_set_style_relayouts() -> Result<(), String> {
    let mut ids = Vec::new();
    let mut grid = grid_root(GridStyle::columns(3).with_gap(10.0), 320.0);
    for _ in 0..6 {
        let c = cell(None, 40.0);
        ids.push(c.id());
        grid = grid.with_child(c);
    }
    let mut root: Box<dyn Widget> = Box::new(grid);
    let mut engine = LayoutEngine::default();
    let ctx = CssContext::new(320.0, 1000.0);

    let first = layout_with(&mut root, &mut engine, &ctx);
    assert!(root.layout_clean(), "grid is clean after its first layout");
    let before = engine.stats();
    let second = layout_with(&mut root, &mut engine, &ctx);
    let spent = engine.stats().since(before);
    assert_eq!(spent.nodes_created, 0, "second pass creates no nodes");
    assert_eq!(spent.nodes_changed, 0, "second pass changes no nodes");
    assert_eq!(spent.solves, 0, "second pass solves nothing");
    for id in &ids {
        assert_eq!(
            rect(&first, *id),
            rect(&second, *id),
            "same rects when unchanged"
        );
    }

    // set_style with a different gap makes the grid dirty and moves the cells.
    let mut wider_gap = GridStyle::columns(3).with_gap(20.0);
    wider_gap.base.width = CssValue::Dp(320.0);
    let grid = root
        .as_any_mut()
        .downcast_mut::<GridContainer>()
        .ok_or("root is a GridContainer")?;
    grid.set_style(wider_gap);
    assert!(!root.layout_clean(), "set_style marks the layout dirty");
    let third = layout_with(&mut root, &mut engine, &ctx);
    let col_w = (320.0 - 40.0) / 3.0;
    assert!(
        approx(rect(&third, ids[1]).x, col_w + 20.0),
        "new gap: x {}",
        rect(&third, ids[1]).x
    );
    Ok(())
}
