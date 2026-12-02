//! Marking a node dirty stops at the first node that is already
//! dirty. That holds only while a dirty node has an empty cache and dirty
//! ancestors; these tests change dirty nodes again before a layout, in the
//! ways that could leave an old answer behind.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AvailableSpace, FlexDirection, LayoutError, LayoutTree, Length, NodeId, Size, Style,
};

fn boxed(width: f32, height: f32) -> Style {
    Style {
        size: Size::new(Length::Points(width), Length::Points(height)),
        ..Style::default()
    }
}

fn column() -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        ..Style::default()
    }
}

fn room() -> Size<AvailableSpace> {
    Size::new(AvailableSpace::Definite(300.0), AvailableSpace::MaxContent)
}

fn height(tree: &LayoutTree, id: NodeId) -> Result<f32, LayoutError> {
    Ok(tree.layout(id)?.height)
}

/// A node changed twice before a layout is laid out as last changed, and
/// so are its ancestors.
#[test]
fn a_dirty_node_changed_again_is_laid_out_as_last_changed() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let leaf = tree.new_node(boxed(10.0, 10.0));
    let middle = tree.new_node(column());
    let root = tree.new_node(column());
    tree.set_children(middle, &[leaf])?;
    tree.set_children(root, &[middle])?;
    tree.compute_layout(root, room())?;
    assert_eq!(height(&tree, root)?, 10.0);

    tree.set_style(leaf, boxed(10.0, 20.0))?;
    tree.set_style(leaf, boxed(10.0, 30.0))?;
    assert_eq!(tree.dirty_count(), 3);
    tree.compute_layout(root, room())?;
    assert_eq!(height(&tree, leaf)?, 30.0);
    assert_eq!(height(&tree, middle)?, 30.0);
    assert_eq!(height(&tree, root)?, 30.0);
    assert_eq!(tree.dirty_count(), 0);
    Ok(())
}

/// A clean node that becomes a root when its parent is removed is dirty
/// from then on. Changed and put under a new parent that asks it what the
/// old one asked, it must not answer from before the change.
#[test]
fn a_child_orphaned_by_a_removal_forgets_its_answers() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let leaf = tree.new_node(boxed(10.0, 10.0));
    let child = tree.new_node(column());
    let old_root = tree.new_node(column());
    tree.set_children(child, &[leaf])?;
    tree.set_children(old_root, &[child])?;
    tree.compute_layout(old_root, room())?;
    assert_eq!(height(&tree, old_root)?, 10.0);

    tree.remove(old_root)?;
    assert!(tree.is_dirty(child)?);
    // The style of the already dirty `child` changes: padding on top.
    let mut padded = column();
    padded
        .padding
        .set(iron_layout::Edge::Top, Length::Points(7.0));
    tree.set_style(child, padded)?;
    let new_root = tree.new_node(column());
    tree.set_children(new_root, &[child])?;
    tree.compute_layout(new_root, room())?;
    assert_eq!(height(&tree, child)?, 17.0);
    assert_eq!(height(&tree, new_root)?, 17.0);
    Ok(())
}

/// A dirty node attached under a clean parent makes the parent dirty, and
/// a later change to the node still reaches the layout.
#[test]
fn a_dirty_node_under_a_clean_parent_reaches_the_layout() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let first = tree.new_node(boxed(10.0, 10.0));
    let root = tree.new_node(column());
    tree.set_children(root, &[first])?;
    tree.compute_layout(root, room())?;
    assert_eq!(tree.dirty_count(), 0);

    let second = tree.new_node(boxed(10.0, 5.0));
    assert_eq!(tree.dirty_count(), 1);
    tree.set_children(root, &[first, second])?;
    assert!(tree.is_dirty(root)?);
    assert!(!tree.is_dirty(first)?);
    tree.set_style(second, boxed(10.0, 8.0))?;
    tree.compute_layout(root, room())?;
    assert_eq!(height(&tree, root)?, 18.0);
    Ok(())
}

/// The count is of the nodes that are dirty now: a removed node leaves it.
#[test]
fn the_dirty_count_follows_the_live_dirty_nodes() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let a = tree.new_node(boxed(1.0, 1.0));
    let b = tree.new_node(boxed(2.0, 2.0));
    assert_eq!(tree.dirty_count(), 2);
    tree.remove(a)?;
    assert_eq!(tree.dirty_count(), 1);
    tree.compute_layout(b, room())?;
    assert_eq!(tree.dirty_count(), 0);
    tree.mark_dirty(b)?;
    tree.mark_dirty(b)?;
    assert_eq!(tree.dirty_count(), 1);
    Ok(())
}
