//! Measure functions, baseline functions and the reference baseline.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AlignItems, AvailableSpace, Edge, FlexDirection, LayoutError, LayoutTree, Length, Size, Style,
};

fn max_content() -> Size<AvailableSpace> {
    Size::new(AvailableSpace::MaxContent, AvailableSpace::MaxContent)
}

fn sized(width: f32, height: f32) -> Style {
    Style {
        size: Size::new(Length::Points(width), Length::Points(height)),
        ..Style::default()
    }
}

/// The measure sees the content box: padding and border are taken out of
/// the room it gets, and added back around what it returns.
#[test]
fn measure_works_in_content_box_terms() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let mut style = Style::default();
    style.padding.set(Edge::All, Length::Points(10.0));
    style.size.width = Length::Points(120.0);
    let leaf = tree.new_node(style);
    let seen = std::rc::Rc::new(std::cell::Cell::new(None));
    let record = seen.clone();
    tree.set_measure(
        leaf,
        Some(Box::new(move |known, _available| {
            record.set(known.width);
            Size::new(40.0, 25.0)
        })),
    )?;
    tree.compute_layout(leaf, max_content())?;
    assert_eq!(seen.get(), Some(100.0));
    let layout = tree.layout(leaf)?;
    assert_eq!((layout.width, layout.height), (120.0, 45.0));
    Ok(())
}

/// A baseline function moves its node so that the baselines line up.
#[test]
fn baseline_functions_align_a_row() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let row = tree.new_node(Style {
        align_items: AlignItems::Baseline,
        ..Style::default()
    });
    let text = tree.new_node(sized(50.0, 20.0));
    tree.set_baseline(text, Some(Box::new(|_, _| 15.0)))?;
    let block = tree.new_node(sized(50.0, 30.0));
    tree.set_children(row, &[text, block])?;
    tree.compute_layout(row, max_content())?;
    // The block has no baseline of its own: its bottom (30). The text's
    // baseline (15) lines up with it.
    assert_eq!(tree.layout(text)?.y, 15.0);
    assert_eq!(tree.layout(block)?.y, 0.0);
    assert_eq!(tree.layout(row)?.height, 35.0);
    Ok(())
}

/// A container's baseline is its first child's, unless another child is
/// the reference baseline.
#[test]
fn the_reference_baseline_child_wins() -> Result<(), LayoutError> {
    let build = |reference: bool| -> Result<f32, LayoutError> {
        let mut tree = LayoutTree::new();
        let row = tree.new_node(Style {
            align_items: AlignItems::Baseline,
            ..Style::default()
        });
        let column = tree.new_node(Style {
            flex_direction: FlexDirection::Column,
            ..Style::default()
        });
        let first = tree.new_node(sized(20.0, 10.0));
        let second = tree.new_node(Style {
            reference_baseline: reference,
            ..sized(20.0, 30.0)
        });
        tree.set_children(column, &[first, second])?;
        let neighbour = tree.new_node(sized(20.0, 50.0));
        tree.set_children(row, &[column, neighbour])?;
        tree.compute_layout(row, max_content())?;
        Ok(tree.layout(column)?.y)
    };
    // First child: baseline 10, so the column moves down 40 to meet 50.
    assert_eq!(build(false)?, 40.0);
    // Reference child: baseline 10 + 30 = 40, so it moves down 10.
    assert_eq!(build(true)?, 10.0);
    Ok(())
}

/// A definite side gives the other through the aspect ratio.
#[test]
fn aspect_ratio_derives_the_missing_side() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let node = tree.new_node(Style {
        size: Size::new(Length::Points(160.0), Length::Auto),
        aspect_ratio: Some(16.0 / 9.0),
        ..Style::default()
    });
    tree.compute_layout(node, max_content())?;
    assert_eq!(tree.layout(node)?.height, 90.0);
    Ok(())
}
