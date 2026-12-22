//! Defects the generated trees of `r46_incremental_property`
//! found, each pinned by a small case.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AlignItems, AvailableSpace, FlexDirection, LayoutError, LayoutTree, Length, MeasureFn, Size,
    Style,
};

/// Text of `chars` characters: 10 pt each, 10 pt lines, wrapping at the
/// width it gets.
fn text(chars: usize) -> MeasureFn {
    Box::new(move |known, available| {
        let full = chars as f32 * 10.0;
        let width = known.width.unwrap_or(match available.width {
            AvailableSpace::Definite(room) => full.min(room.max(10.0)),
            AvailableSpace::MaxContent => full,
            AvailableSpace::MinContent => 10.0,
        });
        let lines = (full / width.max(10.0)).ceil().max(1.0);
        Size::new(width, known.height.unwrap_or(lines * 10.0))
    })
}

/// A minimum width wider than the measured content makes the box wider, so
/// the content is measured again at that width: the height is the one of
/// the text wrapped in the box it really gets, not in the narrower one.
#[test]
fn a_measured_leaf_widened_by_its_minimum_is_measured_at_that_width() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let leaf = tree.new_node(Style {
        min_size: Size::new(Length::Points(50.0), Length::Auto),
        ..Style::default()
    });
    tree.set_measure(leaf, Some(text(18)))?;
    // Min-content: the text alone would be 10 wide and 18 lines tall.
    tree.compute_layout(
        leaf,
        Size::new(AvailableSpace::MinContent, AvailableSpace::MaxContent),
    )?;
    let layout = tree.layout(leaf)?;
    assert_eq!((layout.width, layout.height), (50.0, 40.0));
    Ok(())
}

/// The same for a maximum width narrower than the content.
#[test]
fn a_measured_leaf_narrowed_by_its_maximum_is_measured_at_that_width() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let leaf = tree.new_node(Style {
        max_size: Size::new(Length::Points(60.0), Length::Auto),
        ..Style::default()
    });
    tree.set_measure(leaf, Some(text(18)))?;
    tree.compute_layout(
        leaf,
        Size::new(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
    )?;
    let layout = tree.layout(leaf)?;
    assert_eq!((layout.width, layout.height), (60.0, 30.0));
    Ok(())
}

/// A column with a maximum width inside another column: the text wraps at
/// that maximum, and the column is as tall as the lines it wraps to, also
/// when the room around it would have held it in fewer.
#[test]
fn a_column_narrowed_by_its_maximum_is_as_tall_as_its_wrapped_text() -> Result<(), LayoutError> {
    let column = || Style {
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        ..Style::default()
    };
    for max in [Length::Points(60.0), Length::Percent(30.0)] {
        let mut tree = LayoutTree::new();
        let root = tree.new_node(Style {
            size: Size::new(Length::Points(200.0), Length::Auto),
            ..column()
        });
        let bubble = tree.new_node(Style {
            max_size: Size::new(max, Length::Auto),
            ..column()
        });
        let leaf = tree.new_node(Style::default());
        tree.set_measure(leaf, Some(text(18)))?;
        tree.set_children(bubble, &[leaf])?;
        tree.set_children(root, &[bubble])?;
        tree.compute_layout(
            root,
            Size::new(AvailableSpace::Definite(200.0), AvailableSpace::MaxContent),
        )?;
        let (outer, inner) = (tree.layout(bubble)?, tree.layout(leaf)?);
        assert_eq!((outer.width, outer.height), (60.0, 30.0), "{max:?}");
        assert_eq!((inner.width, inner.height), (60.0, 30.0), "{max:?}");
    }
    Ok(())
}

/// A row that aligns its items by baseline lays an item out to read its
/// baseline, also while the row is only being measured. That layout is not
/// the final one: the row (and its ancestors) must run their layout pass
/// again instead of answering it from the cache.
#[test]
fn a_baseline_item_laid_out_for_a_measure_is_placed_again() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let root = tree.new_node(Style::default());
    let row = tree.new_node(Style {
        align_items: AlignItems::Baseline,
        ..Style::default()
    });
    let mut padded = Style::default();
    padded
        .padding
        .set(iron_layout::Edge::All, Length::Points(4.0));
    tree.set_style(
        row,
        Style {
            align_items: AlignItems::Baseline,
            ..padded
        },
    )?;
    let item = tree.new_node(Style {
        size: Size::new(Length::Points(30.0), Length::Points(20.0)),
        ..Style::default()
    });
    let sibling = tree.new_node(Style {
        size: Size::new(Length::Points(10.0), Length::Points(10.0)),
        ..Style::default()
    });
    tree.set_children(row, &[item])?;
    tree.set_children(root, &[row, sibling])?;
    let room = Size::new(AvailableSpace::Definite(200.0), AvailableSpace::MaxContent);
    tree.compute_layout(root, room)?;
    let before = tree.layout(item)?;
    assert_eq!((before.x, before.y), (4.0, 4.0));
    // The sibling changes: the root measures the row again, and the row's
    // own layout is the same as before.
    tree.set_style(
        sibling,
        Style {
            size: Size::new(Length::Points(40.0), Length::Points(10.0)),
            ..Style::default()
        },
    )?;
    tree.compute_layout(root, room)?;
    let after = tree.layout(item)?;
    assert_eq!((after.x, after.y), (4.0, 4.0));
    Ok(())
}

/// A row asked for its min-content width answers with a height too: the
/// one of its items laid out in that width, not at their base sizes. (The
/// row is 306 wide; its last text shrinks to 19 and becomes 15 lines tall.)
#[test]
fn the_height_of_a_min_content_row_is_the_one_of_its_items_at_that_width() -> Result<(), LayoutError>
{
    let mut tree = LayoutTree::new();
    let mut row_style = Style {
        align_items: AlignItems::Baseline,
        ..Style::default()
    };
    row_style
        .padding
        .set(iron_layout::Edge::All, Length::Points(8.0));
    row_style.gap = iron_layout::Gap {
        row: Length::Points(12.0),
        column: Length::Points(12.0),
    };
    let row = tree.new_node(row_style);
    let mut a = Style {
        size: Size::new(Length::Auto, Length::Points(70.0)),
        min_size: Size::new(Length::Points(20.0), Length::Auto),
        ..Style::default()
    };
    a.margin.set(iron_layout::Edge::All, Length::Points(2.0));
    let a = tree.new_node(a);
    let b = tree.new_node(Style {
        size: Size::new(Length::Points(160.0), Length::Auto),
        flex_grow: 1.0,
        flex_shrink: 0.0,
        ..Style::default()
    });
    let c = tree.new_node(Style {
        flex_grow: 2.0,
        min_size: Size::new(Length::Points(40.0), Length::Auto),
        max_size: Size::new(Length::Points(80.0), Length::Auto),
        ..Style::default()
    });
    tree.set_measure(c, Some(text(22)))?;
    let d = tree.new_node(Style {
        flex_basis: Length::Points(30.0),
        ..Style::default()
    });
    tree.set_measure(d, Some(text(27)))?;
    tree.set_children(row, &[a, b, c, d])?;
    tree.compute_layout(
        row,
        Size::new(AvailableSpace::MinContent, AvailableSpace::MaxContent),
    )?;
    let layout = tree.layout(row)?;
    let tallest = tree.layout(d)?;
    assert_eq!((tallest.width, tallest.height), (19.0, 150.0));
    assert_eq!((layout.width, layout.height), (306.0, 168.0));
    Ok(())
}

/// An empty box with an aspect ratio and a minimum width has the height
/// the ratio gives that width, also when no side is imposed on it.
#[test]
fn an_empty_box_with_a_ratio_follows_its_minimum_width() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let leaf = tree.new_node(Style {
        min_size: Size::new(Length::Points(30.0), Length::Auto),
        aspect_ratio: Some(1.0),
        ..Style::default()
    });
    tree.compute_layout(
        leaf,
        Size::new(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
    )?;
    let layout = tree.layout(leaf)?;
    assert_eq!((layout.width, layout.height), (30.0, 30.0));
    Ok(())
}
