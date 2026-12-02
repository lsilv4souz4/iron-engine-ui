//! What a host reads from the tree besides the boxes, and the two
//! single-child edits: the resolved margin, border and padding of a node,
//! its content box, the list of nodes whose box changed, the extent of a
//! node's children (and whether they overflow it), `insert_child` and
//! `remove_child`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AvailableSpace, Direction, Display, Edge, EdgeSizes, FlexDirection, GridAutoFlow, GridTemplate,
    Layout, LayoutError, LayoutTree, Length, NodeId, Size, Style, TrackListItem, TrackSize,
};

fn boxed(width: f32, height: f32) -> Style {
    Style {
        size: Size::new(Length::Points(width), Length::Points(height)),
        flex_shrink: 0.0,
        ..Style::default()
    }
}

fn room(width: f32) -> Size<AvailableSpace> {
    Size::new(AvailableSpace::Definite(width), AvailableSpace::MaxContent)
}

fn sides(left: f32, top: f32, right: f32, bottom: f32) -> EdgeSizes {
    EdgeSizes {
        left,
        top,
        right,
        bottom,
    }
}

/// `start` and `end` land on the side the direction gives them, and a
/// percentage is of the parent's width, as the layout resolved them.
#[test]
fn edges_are_read_on_physical_sides_with_percentages_resolved() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let mut style = boxed(100.0, 50.0);
    style.padding.set(Edge::Start, Length::Points(8.0));
    style.padding.set(Edge::Top, Length::Percent(5.0));
    style.margin.set(Edge::End, Length::Points(6.0));
    style.margin.set(Edge::Bottom, Length::Auto);
    style.border.set(Edge::All, Some(2.0));
    let child = tree.new_node(style);
    let root = tree.new_node(Style {
        direction: Direction::Rtl,
        size: Size::new(Length::Points(400.0), Length::Auto),
        ..Style::default()
    });
    tree.set_children(root, &[child])?;

    // Before a layout the direction is already the parent's; there is
    // nothing yet for the percentage to be of.
    let before = tree.resolved_edges(child)?;
    assert_eq!(before.padding, sides(0.0, 0.0, 8.0, 0.0));

    tree.compute_layout(root, room(400.0))?;
    let edges = tree.resolved_edges(child)?;
    // RTL: `start` is the right side, `end` the left. 5% of 400 is 20.
    assert_eq!(edges.padding, sides(0.0, 20.0, 8.0, 0.0));
    assert_eq!(edges.margin, sides(6.0, 0.0, 0.0, 0.0));
    assert_eq!(edges.border, sides(2.0, 2.0, 2.0, 2.0));

    let outer = tree.layout(child)?;
    let inner = tree.content_box(child)?;
    assert_eq!(
        inner,
        Layout {
            x: outer.x + 2.0,
            y: outer.y + 22.0,
            width: outer.width - 12.0,
            height: outer.height - 24.0,
        }
    );
    Ok(())
}

/// A grid item's percentages are of its area, not of the grid: the edges
/// read back are the ones the layout used.
#[test]
fn a_grid_item_reads_percentages_of_its_area() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let mut style = Style::default();
    style.padding.set(Edge::Left, Length::Percent(10.0));
    let item = tree.new_node(style);
    let filler = tree.new_node(boxed(10.0, 10.0));
    tree.set_measure(item, Some(Box::new(|_, _| Size::new(30.0, 10.0))))?;
    let grid = tree.new_node(Style {
        display: Display::Grid,
        size: Size::new(Length::Points(400.0), Length::Auto),
        ..Style::default()
    });
    tree.set_grid_template(
        grid,
        Some(GridTemplate {
            columns: vec![
                TrackListItem::Track(TrackSize::points(100.0)),
                TrackListItem::Track(TrackSize::points(300.0)),
            ],
            rows: Vec::new(),
            auto_columns: Vec::new(),
            auto_rows: Vec::new(),
            auto_flow: GridAutoFlow::Row,
            areas: Vec::new(),
        }),
    )?;
    tree.set_children(grid, &[item, filler])?;
    tree.compute_layout(grid, room(400.0))?;
    // 10% of the 100-point column, not of the 400-point grid.
    assert_eq!(tree.resolved_edges(item)?.padding.left, 10.0);
    assert_eq!(
        tree.content_box(item)?.width,
        tree.layout(item)?.width - 10.0
    );
    Ok(())
}

fn row_of_three() -> Result<(LayoutTree, NodeId, [NodeId; 3]), LayoutError> {
    let mut tree = LayoutTree::new();
    let leaves = [
        tree.new_node(boxed(10.0, 10.0)),
        tree.new_node(boxed(20.0, 10.0)),
        tree.new_node(boxed(30.0, 10.0)),
    ];
    let root = tree.new_node(Style {
        size: Size::new(Length::Points(300.0), Length::Auto),
        ..Style::default()
    });
    tree.set_children(root, &leaves)?;
    Ok((tree, root, leaves))
}

/// The list is empty until asked for; then it holds the nodes whose box
/// changed since it was cleared, and only those.
#[test]
fn the_changed_list_holds_what_changed_since_it_was_cleared() -> Result<(), LayoutError> {
    let (mut tree, root, [a, b, c]) = row_of_three()?;
    tree.compute_layout(root, room(300.0))?;
    assert!(tree.layout_changes().is_empty());
    assert!(!tree.has_new_layout(b)?);

    // Turned on after a layout: nothing changed since.
    tree.track_layout_changes(true);
    tree.compute_layout(root, room(300.0))?;
    assert!(tree.layout_changes().is_empty());

    // `b` grows: `b` changes size and `c` moves; `a` and the root do not.
    tree.set_style(b, boxed(25.0, 10.0))?;
    tree.compute_layout(root, room(300.0))?;
    let mut changed = tree.layout_changes().to_vec();
    changed.sort_by_key(|id| id.index());
    assert_eq!(changed, vec![b, c]);
    assert!(tree.has_new_layout(c)? && !tree.has_new_layout(a)?);

    // Not cleared: a second change adds to the list, once per node.
    tree.set_style(b, boxed(26.0, 10.0))?;
    tree.compute_layout(root, room(300.0))?;
    assert_eq!(tree.layout_changes().len(), 2);

    tree.clear_layout_changes();
    assert!(tree.layout_changes().is_empty());
    assert!(!tree.has_new_layout(b)?);

    // A removed node may stay in the list; clearing it does not trip on it.
    tree.set_style(c, boxed(31.0, 10.0))?;
    tree.compute_layout(root, room(300.0))?;
    tree.remove(c)?;
    tree.clear_layout_changes();

    // A first layout lists every node that got a box.
    let (mut fresh, root, leaves) = row_of_three()?;
    fresh.track_layout_changes(true);
    fresh.compute_layout(root, room(300.0))?;
    assert_eq!(fresh.layout_changes().len(), 1 + leaves.len());
    fresh.track_layout_changes(false);
    assert!(fresh.layout_changes().is_empty());
    assert!(!fresh.has_new_layout(root)?);
    Ok(())
}

/// The extent is the rectangle of the children's boxes; a child past the
/// node's edge is an overflow. Hidden children do not count; the children
/// of a `display: contents` child do.
#[test]
fn the_extent_of_the_children_tells_an_overflow() -> Result<(), LayoutError> {
    let (mut tree, root, [_, _, c]) = row_of_three()?;
    tree.set_style(
        root,
        Style {
            size: Size::new(Length::Points(100.0), Length::Points(40.0)),
            ..Style::default()
        },
    )?;
    tree.compute_layout(root, room(300.0))?;
    assert_eq!(tree.children_extent(root)?, (0.0, 0.0, 60.0, 10.0));
    assert!(!tree.has_overflow(root)?);

    // 10 + 20 + 90 points of children that do not shrink, in 100.
    tree.set_style(c, boxed(90.0, 10.0))?;
    tree.compute_layout(root, room(300.0))?;
    assert_eq!(tree.children_extent(root)?.2, 120.0);
    assert!(tree.has_overflow(root)?);

    // Hidden, the wide child takes no room.
    tree.set_style(
        c,
        Style {
            display: Display::None,
            ..boxed(90.0, 10.0)
        },
    )?;
    tree.compute_layout(root, room(300.0))?;
    assert_eq!(tree.children_extent(root)?.2, 30.0);
    assert!(!tree.has_overflow(root)?);

    // Under a `display: contents` child, it counts as the root's again.
    let wide = tree.new_node(boxed(90.0, 10.0));
    tree.set_children(c, &[wide])?;
    tree.set_style(
        c,
        Style {
            display: Display::Contents,
            ..Style::default()
        },
    )?;
    tree.compute_layout(root, room(300.0))?;
    assert_eq!(tree.children_extent(root)?.2, 120.0);
    assert!(tree.has_overflow(root)?);

    // A leaf has no children: no extent, no overflow.
    assert_eq!(tree.children_extent(wide)?, (0.0, 0.0, 0.0, 0.0));
    assert!(!tree.has_overflow(wide)?);
    Ok(())
}

fn xs(tree: &LayoutTree, ids: &[NodeId]) -> Result<Vec<f32>, LayoutError> {
    ids.iter().map(|id| Ok(tree.layout(*id)?.x)).collect()
}

/// One child put in, moved or taken out gives the tree `set_children` gives
/// with the same list, and the same layout.
#[test]
fn single_child_edits_match_a_whole_list() -> Result<(), LayoutError> {
    let (mut tree, root, [a, b, c]) = row_of_three()?;
    tree.compute_layout(root, room(300.0))?;

    // A new child in the middle.
    let d = tree.new_node(boxed(40.0, 10.0));
    tree.insert_child(root, 1, d)?;
    assert_eq!(tree.children(root)?, &[a, d, b, c]);
    assert_eq!(tree.parent(d)?, Some(root));
    tree.compute_layout(root, room(300.0))?;
    assert_eq!(xs(&tree, &[a, d, b, c])?, vec![0.0, 10.0, 50.0, 70.0]);

    // A child already there moves; an index past the end is the end.
    tree.insert_child(root, 99, a)?;
    assert_eq!(tree.children(root)?, &[d, b, c, a]);
    tree.insert_child(root, 0, c)?;
    assert_eq!(tree.children(root)?, &[c, d, b, a]);
    tree.compute_layout(root, room(300.0))?;
    assert_eq!(xs(&tree, &[c, d, b, a])?, vec![0.0, 30.0, 70.0, 90.0]);

    // Taken out: a root, and the row closes up. Not a child: nothing.
    assert!(tree.remove_child(root, d)?);
    assert!(!tree.remove_child(root, d)?);
    assert_eq!(tree.parent(d)?, None);
    assert_eq!(tree.children(root)?, &[c, b, a]);
    tree.compute_layout(root, room(300.0))?;
    assert_eq!(xs(&tree, &[c, b, a])?, vec![0.0, 30.0, 50.0]);

    // From another parent: it leaves that one, which is laid out again.
    let other = tree.new_node(Style {
        flex_direction: FlexDirection::Column,
        ..Style::default()
    });
    tree.set_children(other, &[d])?;
    tree.compute_layout(other, room(300.0))?;
    assert_eq!(tree.layout(other)?.height, 10.0);
    tree.insert_child(root, 0, d)?;
    assert!(tree.children(other)?.is_empty());
    tree.compute_layout(other, room(300.0))?;
    assert_eq!(tree.layout(other)?.height, 0.0);

    // A node is not put under itself or under one below it.
    tree.insert_child(root, 0, other)?;
    assert_eq!(tree.insert_child(other, 0, root), Err(LayoutError::Cycle));
    assert_eq!(tree.insert_child(root, 0, root), Err(LayoutError::Cycle));
    assert_eq!(tree.children(root)?, &[other, d, c, b, a]);
    Ok(())
}
