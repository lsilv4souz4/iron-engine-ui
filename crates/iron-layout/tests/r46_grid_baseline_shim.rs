//! The baseline shim of a grid item counts as one more margin in
//! its minimum contribution. The cases are the ones of the web-platform
//! test `css-grid/layout-algorithm/grid-minimum-contribution-baseline-shim`:
//! two items of 25 points of content, one with 25 of padding on top and its
//! baseline at its bottom, the other with 25 of padding below and its
//! baseline at its top, in a row `minmax(auto, <cap>)`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AlignItems, AvailableSpace, Display, Edge, GridAutoFlow, GridLine, GridPlacement, GridTemplate,
    LayoutError, LayoutTree, Length, MaxTrack, MinTrack, PositionType, Size, Style, TrackListItem,
    TrackSize,
};

fn row_height(cap: MaxTrack) -> Result<(f32, f32), LayoutError> {
    let mut tree = LayoutTree::new();
    let mut item = |edge: Edge, baseline: f32| -> Result<_, LayoutError> {
        let mut style = Style::default();
        style.padding.set(edge, Length::Points(25.0));
        let id = tree.new_node(style);
        tree.set_measure(id, Some(Box::new(|_, _| Size::new(25.0, 25.0))))?;
        tree.set_baseline(id, Some(Box::new(move |_, _| baseline)))?;
        Ok(id)
    };
    let first = item(Edge::Top, 50.0)?;
    let second = item(Edge::Bottom, 0.0)?;
    let grid = tree.new_node(Style {
        display: Display::Grid,
        align_items: AlignItems::Baseline,
        size: Size::new(Length::Points(0.0), Length::Points(0.0)),
        ..Style::default()
    });
    tree.set_grid_template(
        grid,
        Some(GridTemplate {
            columns: vec![
                TrackListItem::Track(TrackSize::points(50.0)),
                TrackListItem::Track(TrackSize::points(50.0)),
            ],
            rows: vec![TrackListItem::Track(TrackSize::minmax(MinTrack::Auto, cap))],
            auto_columns: Vec::new(),
            auto_rows: Vec::new(),
            auto_flow: GridAutoFlow::Row,
            areas: Vec::new(),
        }),
    )?;
    // What shows the row: an absolute box over the area of row 1.
    let mut area = Style {
        position_type: PositionType::Absolute,
        grid_row: GridPlacement {
            start: GridLine::Line(1),
            end: GridLine::Line(2),
        },
        grid_column: GridPlacement {
            start: GridLine::Line(1),
            end: GridLine::Line(3),
        },
        ..Style::default()
    };
    for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
        area.inset.set(edge, Length::Points(0.0));
    }
    let area = tree.new_node(area);
    tree.set_children(grid, &[first, second, area])?;
    tree.compute_layout(
        grid,
        Size::new(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
    )?;
    Ok((tree.layout(second)?.y, tree.layout(area)?.height))
}

/// The row is the padding plus the shim (75) when its maximum is below
/// that, the maximum up to 100, and 100 (content, padding and shim) above.
/// The second item sits on its shim in every case.
#[test]
fn the_row_keeps_the_padding_and_the_shim_under_every_maximum() -> Result<(), LayoutError> {
    let cases = [
        (0.0, 75.0),
        (75.0, 75.0),
        (88.0, 88.0),
        (100.0, 100.0),
        (150.0, 100.0),
    ];
    for (cap, row) in cases {
        assert_eq!(row_height(MaxTrack::Points(cap))?, (50.0, row), "cap {cap}");
    }
    assert_eq!(row_height(MaxTrack::Auto)?, (50.0, 100.0));
    Ok(())
}
