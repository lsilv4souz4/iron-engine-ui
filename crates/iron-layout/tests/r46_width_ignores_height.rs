//! "how wide at this height?" is answered with "how wide?" for a
//! node in whose subtree no height becomes a width. These are the subtrees
//! where one does: the answer must still come from the height. Each tree is
//! laid out twice, with the cache (and the shortcut) and without, and the
//! boxes compared; the expected numbers are written down too.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AlignItems, AvailableSpace, FlexDirection, FlexWrap, LayoutError, LayoutTree, Length, NodeId,
    Size, Style,
};

fn column(height: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        size: Size::new(Length::Auto, Length::Points(height)),
        ..Style::default()
    }
}

fn growing() -> Style {
    Style {
        flex_grow: 1.0,
        ..Style::default()
    }
}

/// A column 200 tall whose only child, a row, grows to fill it and is as
/// wide as its content: the column asks the row how wide it is at 200 tall.
/// `leaf` makes the row's only child.
fn row_width(
    off: bool,
    leaf: &dyn Fn(&mut LayoutTree) -> Result<NodeId, LayoutError>,
) -> Result<f32, LayoutError> {
    let mut tree = LayoutTree::new();
    tree.set_cache_off(off);
    let leaf = leaf(&mut tree)?;
    let row = tree.new_node(growing());
    let root = tree.new_node(column(200.0));
    tree.set_children(row, &[leaf])?;
    tree.set_children(root, &[row])?;
    tree.compute_layout(
        root,
        Size::new(AvailableSpace::Definite(800.0), AvailableSpace::MaxContent),
    )?;
    Ok(tree.layout(row)?.width)
}

fn both(leaf: &dyn Fn(&mut LayoutTree) -> Result<NodeId, LayoutError>) -> Result<f32, LayoutError> {
    let (with, without) = (row_width(false, leaf)?, row_width(true, leaf)?);
    assert_eq!(with, without, "with the cache and without");
    Ok(with)
}

/// A square stretched to the row's height is as wide as the row is tall.
#[test]
fn a_child_with_a_ratio_gets_its_width_from_the_height() -> Result<(), LayoutError> {
    let width = both(&|tree| {
        Ok(tree.new_node(Style {
            aspect_ratio: Some(1.0),
            ..Style::default()
        }))
    })?;
    assert_eq!(width, 200.0);
    Ok(())
}

/// A measure nobody vouched for (an image: twice as wide as tall) is asked
/// at the height it gets.
#[test]
fn a_measure_that_reads_the_height_is_asked_with_it() -> Result<(), LayoutError> {
    let image = |tree: &mut LayoutTree, vouched: bool| -> Result<NodeId, LayoutError> {
        let id = tree.new_node(Style::default());
        tree.set_measure(
            id,
            Some(Box::new(|known, _| match (known.width, known.height) {
                (Some(w), Some(h)) => Size::new(w, h),
                (Some(w), None) => Size::new(w, w / 2.0),
                (None, Some(h)) => Size::new(h * 2.0, h),
                (None, None) => Size::new(40.0, 20.0),
            })),
        )?;
        tree.set_measure_ignores_height(id, vouched)?;
        Ok(id)
    };
    assert_eq!(both(&|tree| image(tree, false))?, 400.0);
    // Vouched for wrongly, the image keeps its width of 40: the tree
    // believes the host. (And a new measure withdraws the word.)
    assert_eq!(row_width(false, &|tree| image(tree, true))?, 40.0);
    assert_eq!(
        row_width(false, &|tree| {
            let id = image(tree, true)?;
            tree.set_measure(
                id,
                Some(Box::new(|known, _| {
                    Size::new(
                        known.height.map_or(40.0, |h| h * 2.0),
                        known.height.unwrap_or(20.0),
                    )
                })),
            )?;
            Ok(id)
        })?,
        400.0
    );
    Ok(())
}

/// A column that wraps is not taken for a plain one: its answer is the one
/// of the layout without the shortcut. (As a flex item its width is the one
/// of a single column, as in browsers, whatever its height breaks it into.)
#[test]
fn a_wrapping_column_is_asked_as_before() -> Result<(), LayoutError> {
    let width = both(&|tree| {
        let boxes: Vec<NodeId> = (0..6)
            .map(|_| {
                tree.new_node(Style {
                    size: Size::new(Length::Points(30.0), Length::Points(90.0)),
                    ..Style::default()
                })
            })
            .collect();
        let wrapping = tree.new_node(Style {
            flex_direction: FlexDirection::Column,
            flex_wrap: FlexWrap::Wrap,
            ..Style::default()
        });
        tree.set_children(wrapping, &boxes)?;
        Ok(wrapping)
    })?;
    assert_eq!(width, 30.0);
    Ok(())
}

/// The dependence is found however deep it is, and found again after the
/// tree changes: a plain subtree that gains a square, and loses it.
#[test]
fn a_ratio_that_appears_deep_in_the_subtree_is_seen() -> Result<(), LayoutError> {
    let room = Size::new(AvailableSpace::Definite(800.0), AvailableSpace::MaxContent);
    let mut tree = LayoutTree::new();
    let plain = Style {
        size: Size::new(Length::Points(30.0), Length::Auto),
        ..Style::default()
    };
    let leaf = tree.new_node(plain);
    let inner = tree.new_node(Style::default());
    let middle = tree.new_node(Style::default());
    let row = tree.new_node(growing());
    let root = tree.new_node(column(200.0));
    tree.set_children(inner, &[leaf])?;
    tree.set_children(middle, &[inner])?;
    tree.set_children(row, &[middle])?;
    tree.set_children(root, &[row])?;
    tree.compute_layout(root, room)?;
    assert_eq!(tree.layout(row)?.width, 30.0);
    tree.set_style(
        leaf,
        Style {
            aspect_ratio: Some(1.0),
            ..Style::default()
        },
    )?;
    tree.compute_layout(root, room)?;
    assert_eq!(tree.layout(row)?.width, 200.0);
    tree.set_style(leaf, plain)?;
    tree.compute_layout(root, room)?;
    assert_eq!(tree.layout(row)?.width, 30.0);
    Ok(())
}
