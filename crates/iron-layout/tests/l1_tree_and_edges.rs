//! The node tree, styles and edge resolution of `iron-layout`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AlignContent, AlignItems, Direction, Display, Edge, Edges, FlexDirection, FlexWrap,
    JustifyContent, LayoutError, LayoutTree, Length, PhysicalEdge, PositionType, Style,
};

#[test]
fn defaults_follow_the_web() {
    let style = Style::default();
    assert_eq!(style.display, Display::Flex);
    assert_eq!(style.flex_direction, FlexDirection::Row);
    assert_eq!(style.flex_wrap, FlexWrap::NoWrap);
    // The web's `normal`: flex-start in flex, stretch in grid.
    assert_eq!(style.justify_content, JustifyContent::Stretch);
    assert_eq!(style.align_items, AlignItems::Stretch);
    assert_eq!(style.align_content, AlignContent::Stretch);
    assert_eq!(style.position_type, PositionType::Relative);
    assert_eq!(style.direction, Direction::Inherit);
    assert_eq!(style.flex_grow, 0.0);
    assert_eq!(style.flex_shrink, 1.0);
    assert_eq!(style.flex_basis, Length::Auto);
    assert_eq!(style.aspect_ratio, None);
}

#[test]
fn lengths_resolve_against_the_parent() {
    assert_eq!(Length::Points(12.0).resolve(200.0), Some(12.0));
    assert_eq!(Length::Percent(25.0).resolve(200.0), Some(50.0));
    assert_eq!(Length::Percent(25.0).resolve(f32::NAN), None);
    assert_eq!(Length::Auto.resolve(200.0), None);
    assert_eq!(Length::Undefined.resolve(200.0), None);
}

/// Yoga's order when several edges apply: start/end, then the physical
/// side, then horizontal/vertical, then all.
#[test]
fn edge_precedence_matches_yoga() {
    let mut edges = Edges::<Length>::default();
    edges.set(Edge::All, Length::Points(1.0));
    assert_eq!(
        edges.resolve(PhysicalEdge::Left, Direction::Ltr),
        Length::Points(1.0)
    );

    edges.set(Edge::Horizontal, Length::Points(2.0));
    assert_eq!(
        edges.resolve(PhysicalEdge::Left, Direction::Ltr),
        Length::Points(2.0)
    );
    assert_eq!(
        edges.resolve(PhysicalEdge::Top, Direction::Ltr),
        Length::Points(1.0)
    );

    edges.set(Edge::Left, Length::Points(3.0));
    assert_eq!(
        edges.resolve(PhysicalEdge::Left, Direction::Ltr),
        Length::Points(3.0)
    );

    edges.set(Edge::Start, Length::Points(4.0));
    assert_eq!(
        edges.resolve(PhysicalEdge::Left, Direction::Ltr),
        Length::Points(4.0)
    );
    assert_eq!(
        edges.resolve(PhysicalEdge::Right, Direction::Ltr),
        Length::Points(2.0)
    );

    edges.set(Edge::Vertical, Length::Points(5.0));
    edges.set(Edge::Bottom, Length::Points(6.0));
    assert_eq!(
        edges.resolve(PhysicalEdge::Top, Direction::Ltr),
        Length::Points(5.0)
    );
    assert_eq!(
        edges.resolve(PhysicalEdge::Bottom, Direction::Ltr),
        Length::Points(6.0)
    );
}

#[test]
fn start_and_end_swap_sides_in_rtl() {
    let mut edges = Edges::<Length>::default();
    edges.set(Edge::Start, Length::Points(10.0));
    edges.set(Edge::End, Length::Points(20.0));
    assert_eq!(
        edges.resolve(PhysicalEdge::Left, Direction::Ltr),
        Length::Points(10.0)
    );
    assert_eq!(
        edges.resolve(PhysicalEdge::Right, Direction::Ltr),
        Length::Points(20.0)
    );
    assert_eq!(
        edges.resolve(PhysicalEdge::Left, Direction::Rtl),
        Length::Points(20.0)
    );
    assert_eq!(
        edges.resolve(PhysicalEdge::Right, Direction::Rtl),
        Length::Points(10.0)
    );
    // Unset edges stay undefined, not zero: the algorithm decides the default.
    assert_eq!(
        edges.resolve(PhysicalEdge::Top, Direction::Rtl),
        Length::Undefined
    );
}

#[test]
fn nodes_children_and_parents() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let root = tree.new_node(Style::default());
    let a = tree.new_node(Style::default());
    let b = tree.new_node(Style::default());
    tree.set_children(root, &[a, b])?;
    assert_eq!(tree.children(root)?, &[a, b]);
    assert_eq!(tree.parent(a)?, Some(root));
    assert_eq!(tree.parent(root)?, None);

    // A child moved to another parent leaves the first one.
    let other = tree.new_node(Style::default());
    tree.set_children(other, &[b])?;
    assert_eq!(tree.children(root)?, &[a]);
    assert_eq!(tree.parent(b)?, Some(other));
    Ok(())
}

#[test]
fn a_removed_node_id_never_comes_back() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let old = tree.new_node(Style::default());
    tree.remove(old)?;
    // The slot is reused, with a new generation: the old id stays invalid.
    let new = tree.new_node(Style::default());
    assert_ne!(old, new);
    assert_eq!(tree.style(old).err(), Some(LayoutError::InvalidNode));
    assert!(tree.style(new).is_ok());
    assert_eq!(tree.len(), 1);
    Ok(())
}

#[test]
fn a_node_cannot_become_its_own_ancestor() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let root = tree.new_node(Style::default());
    let child = tree.new_node(Style::default());
    tree.set_children(root, &[child])?;
    assert_eq!(tree.set_children(child, &[root]), Err(LayoutError::Cycle));
    assert_eq!(tree.set_children(root, &[root]), Err(LayoutError::Cycle));
    Ok(())
}

/// Changing a style or the children marks the node and every ancestor
/// dirty, and nothing else (siblings keep their results).
#[test]
fn dirty_marks_go_up_to_the_root_only() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let root = tree.new_node(Style::default());
    let left = tree.new_node(Style::default());
    let right = tree.new_node(Style::default());
    let leaf = tree.new_node(Style::default());
    tree.set_children(root, &[left, right])?;
    tree.set_children(left, &[leaf])?;
    tree.mark_all_clean();
    assert!(!tree.is_dirty(root)?);

    let style = Style {
        flex_grow: 1.0,
        ..Style::default()
    };
    tree.set_style(leaf, style)?;
    assert!(tree.is_dirty(leaf)?);
    assert!(tree.is_dirty(left)?);
    assert!(tree.is_dirty(root)?);
    assert!(!tree.is_dirty(right)?);

    // Setting the same style again is not a change.
    tree.mark_all_clean();
    tree.set_style(leaf, style)?;
    assert!(!tree.is_dirty(root)?);
    Ok(())
}
