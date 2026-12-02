//! How much work a first layout and a small change cost, counted in
//! nodes computed. The results of a layout do not show a cache that stopped
//! answering: they stay right and only get slower. Mutation testing showed
//! that no test noticed a container that never reused a measurement; these
//! counts do.
//!
//! The limits are the counts measured when the test was written. A change
//! that lowers a count is an improvement: lower the limit with it.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AvailableSpace, FlexDirection, Gap, LayoutError, LayoutTree, Length, NodeId, Size, Style,
};

/// Containers of three children nested `depth` levels, rows and columns
/// alternating, boxes and measured texts at the leaves (the nested scenario
/// of the benchmark).
fn nested(
    tree: &mut LayoutTree,
    depth: usize,
    n: &mut usize,
    leaves: &mut Vec<NodeId>,
) -> Result<NodeId, LayoutError> {
    if depth == 0 {
        *n += 1;
        let id = if (*n).is_multiple_of(2) {
            tree.new_node(Style {
                size: Size::new(
                    Length::Points(20.0 + (*n % 7) as f32 * 5.0),
                    Length::Points(10.0 + (*n % 5) as f32 * 4.0),
                ),
                flex_grow: (*n % 3) as f32,
                ..Style::default()
            })
        } else {
            let id = tree.new_node(Style::default());
            let full = (30 + *n % 9 * 20) as f32;
            tree.set_measure(
                id,
                Some(Box::new(move |known, available| {
                    let width = known.width.unwrap_or(match available.width {
                        AvailableSpace::Definite(room) => full.min(room.max(10.0)),
                        AvailableSpace::MaxContent => full,
                        AvailableSpace::MinContent => 10.0,
                    });
                    let lines = (full / width.max(10.0)).ceil().max(1.0);
                    Size::new(width, known.height.unwrap_or(lines * 10.0))
                })),
            )?;
            // A text is as wide whatever height it is given.
            tree.set_measure_ignores_height(id, true)?;
            id
        };
        leaves.push(id);
        return Ok(id);
    }
    let mut style = Style {
        gap: Gap {
            row: Length::Points(4.0),
            column: Length::Points(4.0),
        },
        ..Style::default()
    };
    if depth.is_multiple_of(2) {
        style.flex_direction = FlexDirection::Column;
    }
    let children = (0..3)
        .map(|_| nested(tree, depth - 1, n, leaves))
        .collect::<Result<Vec<_>, _>>()?;
    let id = tree.new_node(style);
    tree.set_children(id, &children)?;
    Ok(id)
}

fn room() -> Size<AvailableSpace> {
    Size::new(AvailableSpace::Definite(600.0), AvailableSpace::MaxContent)
}

/// 364 nodes: 121 containers and 243 leaves.
fn tree() -> Result<(LayoutTree, NodeId, Vec<NodeId>), LayoutError> {
    let mut tree = LayoutTree::new();
    let mut leaves = Vec::new();
    let root = nested(&mut tree, 5, &mut 0, &mut leaves)?;
    let mut style = tree.style(root)?;
    style.size.width = Length::Points(600.0);
    tree.set_style(root, style)?;
    Ok((tree, root, leaves))
}

#[test]
fn a_first_layout_of_nested_containers_asks_each_node_a_few_times() -> Result<(), LayoutError> {
    let (mut tree, root, _) = tree()?;
    tree.compute_layout(root, room())?;
    let computed = tree.stats().nodes_computed;
    assert!(
        computed <= FIRST_LAYOUT,
        "{computed} nodes computed for 364 nodes (limit {FIRST_LAYOUT})"
    );
    Ok(())
}

#[test]
fn a_changed_leaf_recomputes_its_branch_only() -> Result<(), LayoutError> {
    let (mut tree, root, leaves) = tree()?;
    tree.compute_layout(root, room())?;
    tree.reset_stats();
    let leaf = *leaves
        .get(leaves.len() / 2)
        .ok_or(LayoutError::InvalidNode)?;
    let mut style = tree.style(leaf)?;
    style.size.width = Length::Points(29.0);
    tree.set_style(leaf, style)?;
    tree.compute_layout(root, room())?;
    let computed = tree.stats().nodes_computed;
    assert!(
        computed <= ONE_CHANGE,
        "{computed} nodes computed after one leaf changed (limit {ONE_CHANGE})"
    );
    Ok(())
}

#[test]
fn a_layout_with_nothing_changed_computes_nothing() -> Result<(), LayoutError> {
    let (mut tree, root, _) = tree()?;
    tree.compute_layout(root, room())?;
    tree.reset_stats();
    tree.compute_layout(root, room())?;
    assert_eq!(tree.stats().nodes_computed, 0);
    Ok(())
}

const FIRST_LAYOUT: u64 = 1506;
const ONE_CHANGE: u64 = 73;
