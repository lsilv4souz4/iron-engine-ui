//! `subgrid` (CSS Grid level 2, inherited tracks): an item whose
//! template says `TrackListItem::Subgrid` on an axis lays its own items in
//! the parent's tracks it spans, with the parent's gap, and may name those
//! lines. Hand-worked layouts; the subgrid's content does not yet size the
//! parent's tracks directly (it counts as one item there).

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AvailableSpace, Display, GridLine, GridName, GridPlacement, GridTemplate, LayoutTree, Length,
    NodeId, Size, Style, TrackListItem, TrackSize,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// A style with a definite size and the given gaps.
fn sized(width: f32, height: f32, gap_column: f32, gap_row: f32) -> Style {
    Style {
        size: Size::new(Length::Points(width), Length::Points(height)),
        gap: iron_layout::Gap {
            column: Length::Points(gap_column),
            row: Length::Points(gap_row),
        },
        ..Style::default()
    }
}

fn definite(width: f32, height: f32) -> Size<AvailableSpace> {
    Size::new(
        AvailableSpace::Definite(width),
        AvailableSpace::Definite(height),
    )
}

fn grid_node(tree: &mut LayoutTree, style: Style, template: GridTemplate) -> TestResult<NodeId> {
    let id = tree.new_node(Style {
        display: Display::Grid,
        ..style
    });
    tree.set_grid_template(id, Some(template))?;
    Ok(id)
}

fn lines(start: i16, end: i16) -> GridPlacement {
    GridPlacement {
        start: GridLine::Line(start),
        end: GridLine::Line(end),
    }
}

fn rect(tree: &LayoutTree, id: NodeId) -> TestResult<[f32; 4]> {
    let l = tree.layout(id)?;
    Ok([l.x, l.y, l.width, l.height])
}

/// 420 × 50 parent: columns 100 | 200 | 100 with a 10 gap, one row. The
/// subgrid spans every column and holds three items.
fn columns_case(names: Vec<Vec<GridName>>) -> TestResult<(LayoutTree, NodeId, Vec<NodeId>)> {
    let mut tree = LayoutTree::new();
    let root = grid_node(
        &mut tree,
        sized(420.0, 50.0, 10.0, 0.0),
        GridTemplate {
            columns: vec![
                TrackListItem::Track(TrackSize::points(100.0)),
                TrackListItem::Track(TrackSize::points(200.0)),
                TrackListItem::Track(TrackSize::points(100.0)),
            ],
            rows: vec![TrackListItem::Track(TrackSize::points(50.0))],
            ..GridTemplate::default()
        },
    )?;
    let sub = grid_node(
        &mut tree,
        Style {
            grid_column: lines(1, 4),
            ..Style::default()
        },
        GridTemplate {
            columns: vec![TrackListItem::Subgrid(names)],
            rows: vec![TrackListItem::Track(TrackSize::points(50.0))],
            ..GridTemplate::default()
        },
    )?;
    let items: Vec<NodeId> = (0..3).map(|_| tree.new_node(Style::default())).collect();
    tree.set_children(sub, &items)?;
    tree.set_children(root, &[sub])?;
    tree.compute_layout(root, definite(420.0, 50.0))?;
    Ok((tree, sub, items))
}

#[test]
fn a_column_subgrid_lays_its_items_in_the_parents_tracks_and_gap() -> TestResult {
    let (tree, sub, items) = columns_case(Vec::new())?;
    assert_eq!(rect(&tree, sub)?, [0.0, 0.0, 420.0, 50.0]);
    assert_eq!(rect(&tree, items[0])?, [0.0, 0.0, 100.0, 50.0]);
    assert_eq!(
        rect(&tree, items[1])?,
        [110.0, 0.0, 200.0, 50.0],
        "the parent's gap"
    );
    assert_eq!(rect(&tree, items[2])?, [320.0, 0.0, 100.0, 50.0]);
    Ok(())
}

#[test]
fn a_subgrid_names_its_lines_for_its_own_items() -> TestResult {
    let (a, b) = (GridName::new("a"), GridName::new("b"));
    // Lines: [a] 100 [] 200 [b] 100 []
    let (mut tree, sub, items) = columns_case(vec![vec![a], Vec::new(), vec![b], Vec::new()])?;
    // The first item goes from line "b" to the end: the third track.
    tree.set_style(
        items[0],
        Style {
            grid_column: GridPlacement {
                start: GridLine::Name(b),
                end: GridLine::Line(-1),
            },
            grid_row: lines(1, 2),
            ..Style::default()
        },
    )?;
    // The others take the first two tracks by number (the row too: the
    // sparse cursor would otherwise start a new row after the named one).
    tree.set_style(
        items[1],
        Style {
            grid_column: lines(1, 2),
            grid_row: lines(1, 2),
            ..Style::default()
        },
    )?;
    tree.set_style(
        items[2],
        Style {
            grid_column: lines(2, 3),
            grid_row: lines(1, 2),
            ..Style::default()
        },
    )?;
    let root = tree.parent(sub)?.ok_or("root")?;
    tree.compute_layout(root, definite(420.0, 50.0))?;
    assert_eq!(rect(&tree, items[0])?, [320.0, 0.0, 100.0, 50.0]);
    assert_eq!(rect(&tree, items[1])?, [0.0, 0.0, 100.0, 50.0]);
    assert_eq!(rect(&tree, items[2])?, [110.0, 0.0, 200.0, 50.0]);
    Ok(())
}

#[test]
fn a_row_subgrid_follows_the_parents_rows_and_its_columns_are_its_own() -> TestResult {
    let mut tree = LayoutTree::new();
    let root = grid_node(
        &mut tree,
        sized(300.0, 260.0, 0.0, 20.0),
        GridTemplate {
            columns: vec![
                TrackListItem::Track(TrackSize::points(100.0)),
                TrackListItem::Track(TrackSize::points(200.0)),
            ],
            rows: vec![
                TrackListItem::Track(TrackSize::points(40.0)),
                TrackListItem::Track(TrackSize::points(80.0)),
                TrackListItem::Track(TrackSize::points(100.0)),
            ],
            ..GridTemplate::default()
        },
    )?;
    let aside = tree.new_node(Style {
        grid_column: lines(1, 2),
        grid_row: lines(1, 4),
        ..Style::default()
    });
    let sub = grid_node(
        &mut tree,
        Style {
            grid_column: lines(2, 3),
            grid_row: lines(1, 4),
            ..Style::default()
        },
        GridTemplate {
            columns: vec![TrackListItem::Track(TrackSize::points(50.0))],
            rows: vec![TrackListItem::Subgrid(Vec::new())],
            ..GridTemplate::default()
        },
    )?;
    let items: Vec<NodeId> = (0..3).map(|_| tree.new_node(Style::default())).collect();
    tree.set_children(sub, &items)?;
    tree.set_children(root, &[aside, sub])?;
    tree.compute_layout(root, definite(300.0, 260.0))?;
    assert_eq!(rect(&tree, sub)?, [100.0, 0.0, 200.0, 260.0]);
    assert_eq!(rect(&tree, items[0])?, [0.0, 0.0, 50.0, 40.0]);
    assert_eq!(
        rect(&tree, items[1])?,
        [0.0, 60.0, 50.0, 80.0],
        "the parent's row gap"
    );
    assert_eq!(rect(&tree, items[2])?, [0.0, 160.0, 50.0, 100.0]);
    Ok(())
}

#[test]
fn a_subgrid_without_a_grid_parent_lays_out_with_auto_tracks() -> TestResult {
    let mut tree = LayoutTree::new();
    let alone = grid_node(
        &mut tree,
        sized(200.0, 40.0, 0.0, 0.0),
        GridTemplate {
            columns: vec![TrackListItem::Subgrid(Vec::new())],
            rows: vec![TrackListItem::Subgrid(Vec::new())],
            ..GridTemplate::default()
        },
    )?;
    let a = tree.new_node(Style::default());
    let b = tree.new_node(Style::default());
    tree.set_children(alone, &[a, b])?;
    tree.compute_layout(alone, definite(200.0, 40.0))?;
    // One implicit auto column holds both items in two auto rows.
    assert_eq!(rect(&tree, a)?[1], 0.0);
    assert!(rect(&tree, b)?[1] >= rect(&tree, a)?[1]);
    assert_eq!(rect(&tree, alone)?, [0.0, 0.0, 200.0, 40.0]);
    Ok(())
}

#[test]
fn a_subgrid_follows_the_parent_when_the_parent_relayouts() -> TestResult {
    let (mut tree, sub, items) = columns_case(Vec::new())?;
    let root = tree.parent(sub)?.ok_or("root")?;
    // Wider middle column: the subgrid's items move with it.
    tree.set_grid_template(
        root,
        Some(GridTemplate {
            columns: vec![
                TrackListItem::Track(TrackSize::points(100.0)),
                TrackListItem::Track(TrackSize::points(250.0)),
                TrackListItem::Track(TrackSize::points(50.0)),
            ],
            rows: vec![TrackListItem::Track(TrackSize::points(50.0))],
            ..GridTemplate::default()
        }),
    )?;
    tree.compute_layout(root, definite(420.0, 50.0))?;
    assert_eq!(rect(&tree, items[1])?, [110.0, 0.0, 250.0, 50.0]);
    assert_eq!(rect(&tree, items[2])?, [370.0, 0.0, 50.0, 50.0]);
    Ok(())
}
