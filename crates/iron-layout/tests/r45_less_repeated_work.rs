//! The layout asks fewer repeated questions, with the same
//! answers. Each test pins one of the rules that make that true.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AvailableSpace, FlexDirection, FlexWrap, LayoutError, LayoutTree, Length, Size, SizeKeyword,
    Style,
};
use std::cell::RefCell;
use std::rc::Rc;

fn available(width: f32) -> Size<AvailableSpace> {
    Size::new(AvailableSpace::Definite(width), AvailableSpace::MaxContent)
}

fn sized(width: f32, height: f32) -> Style {
    Style {
        size: Size::new(Length::Points(width), Length::Points(height)),
        ..Style::default()
    }
}

/// A leaf with nothing inside (no children, not a grid, no size keyword) is
/// not laid out again at the size its container gives it: the container
/// sets its box. Only the container is computed.
#[test]
fn a_container_sets_the_box_of_a_plain_leaf_without_laying_it_out() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let row = tree.new_node(Style::default());
    let boxes: Vec<_> = (0..3).map(|_| tree.new_node(sized(40.0, 20.0))).collect();
    tree.set_children(row, &boxes)?;
    tree.compute_layout(row, available(300.0))?;
    assert_eq!(tree.stats().nodes_computed, 1, "{:?}", tree.stats());
    for (i, leaf) in boxes.iter().enumerate() {
        let layout = tree.layout(*leaf)?;
        assert_eq!(
            (layout.x, layout.y, layout.width, layout.height),
            (i as f32 * 40.0, 0.0, 40.0, 20.0)
        );
    }
    Ok(())
}

/// Text that wraps at the width it gets: 10 pt per character, 10 pt lines.
fn text(
    tree: &mut LayoutTree,
    chars: usize,
    seen: &Rc<RefCell<Vec<AvailableSpace>>>,
) -> iron_layout::NodeId {
    let leaf = tree.new_node(Style::default());
    let seen = seen.clone();
    let _ = tree.set_measure(
        leaf,
        Some(Box::new(move |known, avail| {
            seen.borrow_mut().push(avail.height);
            let full = chars as f32 * 10.0;
            let width = known.width.unwrap_or(match avail.width {
                AvailableSpace::Definite(a) => full.min(a.max(10.0)),
                AvailableSpace::MaxContent => full,
                AvailableSpace::MinContent => 10.0,
            });
            let lines = (full / width.max(10.0)).ceil().max(1.0);
            Size::new(width, lines * 10.0)
        })),
    );
    leaf
}

/// In the block axis the min-content size is the content size, the same as
/// the max-content one (CSS Sizing 3 §5.1): a measure is never asked for a
/// min-content height, and the two questions share one answer.
#[test]
fn a_min_content_height_is_asked_as_a_max_content_height() -> Result<(), LayoutError> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut tree = LayoutTree::new();
    // A column whose height is `min-content`, holding a row with two texts
    // that must shrink: every kind of height question reaches the texts.
    let column = tree.new_node(Style {
        flex_direction: FlexDirection::Column,
        size_keywords: iron_layout::SizeKeywords {
            height: Some(SizeKeyword::MinContent),
            ..Default::default()
        },
        ..Style::default()
    });
    let row = tree.new_node(Style::default());
    let a = text(&mut tree, 30, &seen);
    let b = text(&mut tree, 20, &seen);
    tree.set_children(row, &[a, b])?;
    tree.set_children(column, &[row])?;
    tree.compute_layout(column, available(200.0))?;
    assert!(!seen.borrow().is_empty());
    assert!(
        seen.borrow()
            .iter()
            .all(|height| *height != AvailableSpace::MinContent),
        "{:?}",
        seen.borrow()
    );
    // The texts share the 200 pt: 120 and 80 wide, three lines each.
    let (la, lb) = (tree.layout(a)?, tree.layout(b)?);
    assert_eq!((la.width, la.height), (120.0, 30.0));
    assert_eq!((lb.width, lb.height), (80.0, 30.0));
    assert_eq!(tree.layout(column)?.height, 30.0);
    Ok(())
}

/// A wrapping column and a grid react to the height they are given, so the
/// rule above leaves their own question alone. Their answers are the ones
/// the engine gave before the rule existed.
#[test]
fn a_wrapping_column_answers_as_before() -> Result<(), LayoutError> {
    let build = |keyword: SizeKeyword| -> Result<(f32, f32), LayoutError> {
        let mut tree = LayoutTree::new();
        let column = tree.new_node(Style {
            flex_direction: FlexDirection::Column,
            flex_wrap: FlexWrap::Wrap,
            size_keywords: iron_layout::SizeKeywords {
                height: Some(keyword),
                ..Default::default()
            },
            ..Style::default()
        });
        let items: Vec<_> = [30.0, 50.0, 20.0]
            .into_iter()
            .map(|h| tree.new_node(sized(40.0, h)))
            .collect();
        tree.set_children(column, &items)?;
        tree.compute_layout(column, available(400.0))?;
        let layout = tree.layout(column)?;
        Ok((layout.width, layout.height))
    };
    assert_eq!(build(SizeKeyword::MaxContent)?, (40.0, 100.0));
    assert_eq!(build(SizeKeyword::MinContent)?, (40.0, 100.0));
    Ok(())
}

/// What the layout keeps beside a style (whether it uses a percentage,
/// whether its min-content height can differ) follows the style when it
/// changes.
#[test]
fn the_answers_kept_beside_a_style_follow_a_style_change() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let row = tree.new_node(sized(200.0, 50.0));
    let child = tree.new_node(sized(40.0, 20.0));
    tree.set_children(row, &[child])?;
    tree.compute_layout(row, available(200.0))?;
    assert_eq!(tree.layout(child)?.width, 40.0);
    // Points become a percentage of the row: the percentage base now counts.
    let mut style = tree.style(child)?;
    style.size.width = Length::Percent(50.0);
    tree.set_style(child, style)?;
    tree.compute_layout(row, available(200.0))?;
    assert_eq!(tree.layout(child)?.width, 100.0);
    // The row becomes narrower: the percentage follows it.
    let mut style = tree.style(row)?;
    style.size.width = Length::Points(120.0);
    tree.set_style(row, style)?;
    tree.compute_layout(row, available(200.0))?;
    assert_eq!(tree.layout(child)?.width, 60.0);
    Ok(())
}
