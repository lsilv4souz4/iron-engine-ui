//! Named grid areas (`grid-template-areas`) and their lines. The
//! named-line cases laid out by Chrome are in `chrome_grid_*.rs`; no fixture
//! there uses areas, so these check them against hand-worked layouts.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AvailableSpace, Direction, Display, GridAreasError, GridLine, GridName, GridPlacement,
    GridTemplate, LayoutError, LayoutTree, NodeId, Size, Style, TrackListItem, TrackSize,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn definite(width: f32, height: f32) -> Size<AvailableSpace> {
    Size::new(
        AvailableSpace::Definite(width),
        AvailableSpace::Definite(height),
    )
}

/// A 300 × 200 grid: columns 100 and 200, rows 50 and 150, with
/// `"header header" "nav main"`, and one child placed in each named area.
fn page(direction: Direction) -> Result<(LayoutTree, Vec<NodeId>), Box<dyn std::error::Error>> {
    let mut tree = LayoutTree::new();
    let mut root_style = Style {
        display: Display::Grid,
        direction,
        ..Style::default()
    };
    root_style.size = Size::new(
        iron_layout::Length::Points(300.0),
        iron_layout::Length::Points(200.0),
    );
    let root = tree.new_node(root_style);
    tree.set_grid_template(
        root,
        Some(GridTemplate {
            columns: vec![
                TrackListItem::Track(TrackSize::points(100.0)),
                TrackListItem::Track(TrackSize::points(200.0)),
            ],
            rows: vec![
                TrackListItem::Track(TrackSize::points(50.0)),
                TrackListItem::Track(TrackSize::points(150.0)),
            ],
            areas: GridTemplate::parse_areas(&["header header", "nav main"])?,
            ..GridTemplate::default()
        }),
    )?;
    let mut children = vec![root];
    for name in ["main", "nav", "header"] {
        let area = GridPlacement::area(GridName::new(name));
        let child = tree.new_node(Style {
            grid_row: area,
            grid_column: area,
            ..Style::default()
        });
        children.push(child);
    }
    tree.set_children(root, children.get(1..).unwrap_or_default())?;
    tree.compute_layout(root, definite(300.0, 200.0))?;
    Ok((tree, children))
}

fn boxed(tree: &LayoutTree, node: Option<&NodeId>) -> Result<[f32; 4], LayoutError> {
    let node = node.copied().ok_or(LayoutError::InvalidNode)?;
    let l = tree.layout(node)?;
    Ok([l.x, l.y, l.width, l.height])
}

#[test]
fn items_fill_their_named_areas() -> TestResult {
    let (tree, nodes) = page(Direction::Ltr)?;
    assert_eq!(
        boxed(&tree, nodes.get(1))?,
        [100.0, 50.0, 200.0, 150.0],
        "main"
    );
    assert_eq!(
        boxed(&tree, nodes.get(2))?,
        [0.0, 50.0, 100.0, 150.0],
        "nav"
    );
    assert_eq!(
        boxed(&tree, nodes.get(3))?,
        [0.0, 0.0, 300.0, 50.0],
        "header"
    );
    Ok(())
}

/// In RTL the columns run from the right: `nav` (the first column) is at
/// the right edge, with no change to the template.
#[test]
fn named_areas_mirror_in_rtl() -> TestResult {
    let (tree, nodes) = page(Direction::Rtl)?;
    assert_eq!(
        boxed(&tree, nodes.get(1))?,
        [0.0, 50.0, 200.0, 150.0],
        "main"
    );
    assert_eq!(
        boxed(&tree, nodes.get(2))?,
        [200.0, 50.0, 100.0, 150.0],
        "nav"
    );
    assert_eq!(
        boxed(&tree, nodes.get(3))?,
        [0.0, 0.0, 300.0, 50.0],
        "header"
    );
    Ok(())
}

/// An area's edges are lines named `<name>-start` and `<name>-end`, which
/// numbered placements can use too.
#[test]
fn area_edges_are_named_lines() -> TestResult {
    let mut tree = LayoutTree::new();
    let root = tree.new_node(Style {
        display: Display::Grid,
        ..Style::default()
    });
    tree.set_grid_template(
        root,
        Some(GridTemplate {
            columns: vec![TrackListItem::Repeat(
                iron_layout::Repetition::Count(3),
                vec![TrackListItem::Track(TrackSize::points(10.0))],
            )],
            areas: GridTemplate::parse_areas(&[". side side"])?,
            ..GridTemplate::default()
        }),
    )?;
    let child = tree.new_node(Style {
        grid_column: GridPlacement {
            start: GridLine::NamedLine(GridName::new("side-start"), 1),
            end: GridLine::Name(GridName::new("side")),
        },
        ..Style::default()
    });
    tree.set_children(root, &[child])?;
    tree.compute_layout(root, definite(100.0, 100.0))?;
    let l = tree.layout(child)?;
    assert_eq!((l.x, l.width), (10.0, 20.0));
    Ok(())
}

/// Areas larger than the track lists add explicit tracks, sized like the
/// implicit ones (`grid-auto-*`).
#[test]
fn areas_grow_the_explicit_grid() -> TestResult {
    let mut tree = LayoutTree::new();
    let root = tree.new_node(Style {
        display: Display::Grid,
        ..Style::default()
    });
    tree.set_grid_template(
        root,
        Some(GridTemplate {
            auto_columns: vec![TrackSize::points(30.0)],
            auto_rows: vec![TrackSize::points(15.0)],
            areas: GridTemplate::parse_areas(&["a a", "a a", "b ."])?,
            ..GridTemplate::default()
        }),
    )?;
    let area = GridPlacement::area(GridName::new("b"));
    let b = tree.new_node(Style {
        grid_row: area,
        grid_column: area,
        ..Style::default()
    });
    // `-1` is the last explicit line, which the areas moved.
    let last = tree.new_node(Style {
        grid_column: GridPlacement {
            start: GridLine::Line(-2),
            end: GridLine::Line(-1),
        },
        grid_row: GridPlacement {
            start: GridLine::Line(-2),
            end: GridLine::Line(-1),
        },
        ..Style::default()
    });
    tree.set_children(root, &[b, last])?;
    tree.compute_layout(root, definite(200.0, 200.0))?;
    let l = tree.layout(b)?;
    assert_eq!([l.x, l.y, l.width, l.height], [0.0, 30.0, 30.0, 15.0]);
    let l = tree.layout(last)?;
    assert_eq!([l.x, l.y, l.width, l.height], [30.0, 30.0, 30.0, 15.0]);
    Ok(())
}

#[test]
fn invalid_areas_are_reported() {
    assert_eq!(
        GridTemplate::parse_areas(&["a b", "c"]),
        Err(GridAreasError::UnevenRow {
            row: 1,
            cells: 1,
            expected: 2
        })
    );
    assert_eq!(
        GridTemplate::parse_areas(&["a b a"]),
        Err(GridAreasError::NotRectangle {
            name: "a".to_string()
        })
    );
    assert_eq!(
        GridTemplate::parse_areas(&["a a", "a ."]),
        Err(GridAreasError::NotRectangle {
            name: "a".to_string()
        })
    );
    let message = GridTemplate::parse_areas(&["a b a"])
        .err()
        .map(|e| e.to_string());
    assert_eq!(
        message.as_deref(),
        Some("grid areas: the cells of `a` are not one rectangle")
    );
}

#[test]
fn unnamed_cells_and_suffixes() -> Result<(), GridAreasError> {
    // Runs of dots are one unnamed cell.
    let areas = GridTemplate::parse_areas(&["... a", ". a"])?;
    assert_eq!(areas.len(), 1);
    assert_eq!(
        areas.first().map(|a| (a.rows, a.columns)),
        Some(((0, 2), (1, 2)))
    );
    // A suffix continues the name.
    assert_eq!(
        GridName::new("a").with_suffix("-start"),
        GridName::new("a-start")
    );
    assert_ne!(GridName::new("a"), GridName::new("b"));
    Ok(())
}
