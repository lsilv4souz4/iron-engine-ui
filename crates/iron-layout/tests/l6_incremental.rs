//! Incremental layout. A change recomputes only the changed node
//! and its ancestors; everything else comes from the cache, with the same
//! result as a layout from scratch.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AvailableSpace, Display, FlexDirection, FlexWrap, LayoutError, LayoutTree, Length, NodeId,
    Size, Style,
};
use std::cell::Cell;
use std::rc::Rc;

fn available(width: f32) -> Size<AvailableSpace> {
    Size::new(AvailableSpace::Definite(width), AvailableSpace::MaxContent)
}

/// A column of `branches` rows, each with `leaves` text-like leaves that
/// count their measure calls.
struct Fixture {
    tree: LayoutTree,
    root: NodeId,
    rows: Vec<NodeId>,
    leaves: Vec<NodeId>,
    measures: Rc<Cell<u32>>,
    /// Measure calls per row.
    row_measures: Vec<Rc<Cell<u32>>>,
}

fn fixture(branches: usize, leaves: usize) -> Result<Fixture, LayoutError> {
    let mut tree = LayoutTree::new();
    let measures = Rc::new(Cell::new(0));
    let root = tree.new_node(Style {
        flex_direction: FlexDirection::Column,
        ..Style::default()
    });
    let mut rows = Vec::new();
    let mut all_leaves = Vec::new();
    let mut row_measures = Vec::new();
    for b in 0..branches {
        let row = tree.new_node(Style {
            flex_wrap: FlexWrap::Wrap,
            ..Style::default()
        });
        let mut row_leaves = Vec::new();
        let row_count = Rc::new(Cell::new(0));
        row_measures.push(row_count.clone());
        for l in 0..leaves {
            let leaf = tree.new_node(Style {
                flex_grow: (l % 2) as f32,
                ..Style::default()
            });
            let count = measures.clone();
            let in_row = row_count.clone();
            let chars = (b * 7 + l * 3) % 11 + 1;
            tree.set_measure(
                leaf,
                Some(Box::new(move |known, avail| {
                    count.set(count.get() + 1);
                    in_row.set(in_row.get() + 1);
                    let full = chars as f32 * 8.0;
                    let width = known.width.unwrap_or(match avail.width {
                        AvailableSpace::Definite(a) => full.min(a),
                        AvailableSpace::MinContent => 8.0,
                        AvailableSpace::MaxContent => full,
                    });
                    let lines = (full / width.max(1.0)).ceil().max(1.0);
                    Size::new(width, known.height.unwrap_or(lines * 12.0))
                })),
            )?;
            row_leaves.push(leaf);
        }
        tree.set_children(row, &row_leaves)?;
        all_leaves.extend(row_leaves);
        rows.push(row);
    }
    tree.set_children(root, &rows)?;
    Ok(Fixture {
        tree,
        root,
        rows,
        leaves: all_leaves,
        measures,
        row_measures,
    })
}

fn snapshot(tree: &LayoutTree, nodes: &[NodeId]) -> Result<Vec<[f32; 4]>, LayoutError> {
    nodes
        .iter()
        .map(|n| tree.layout(*n).map(|l| [l.x, l.y, l.width, l.height]))
        .collect()
}

#[test]
fn an_unchanged_tree_is_not_laid_out_again() -> Result<(), LayoutError> {
    let mut f = fixture(4, 6)?;
    f.tree.compute_layout(f.root, available(300.0))?;
    let before = snapshot(&f.tree, &f.leaves)?;
    f.tree.reset_stats();
    f.measures.set(0);
    f.tree.compute_layout(f.root, available(300.0))?;
    assert_eq!(f.tree.stats().nodes_computed, 0, "{:?}", f.tree.stats());
    assert_eq!(f.measures.get(), 0);
    assert_eq!(snapshot(&f.tree, &f.leaves)?, before);
    Ok(())
}

#[test]
fn a_change_recomputes_only_its_branch() -> Result<(), LayoutError> {
    let mut f = fixture(4, 6)?;
    f.tree.compute_layout(f.root, available(300.0))?;
    let leaf = f.leaves[7];
    let style = Style {
        size: Size::new(Length::Points(90.0), Length::Auto),
        ..f.tree.style(leaf)?
    };
    f.tree.set_style(leaf, style)?;
    f.tree.reset_stats();
    for count in &f.row_measures {
        count.set(0);
    }
    f.tree.compute_layout(f.root, available(300.0))?;
    let stats = f.tree.stats();
    // Only the root, the changed row (leaf 7 is in row 1) and its leaves are
    // computed again, fewer than the 29 nodes of a full layout; the leaves of
    // the other three rows are not even measured.
    assert!(stats.nodes_computed < 29, "{stats:?}");
    let measured: Vec<u32> = f.row_measures.iter().map(|c| c.get()).collect();
    assert_eq!(
        (measured[0], measured[2], measured[3]),
        (0, 0, 0),
        "{measured:?}"
    );

    // Same result as a tree built from scratch with the final styles.
    let mut fresh = fixture(4, 6)?;
    fresh.tree.set_style(fresh.leaves[7], style)?;
    fresh.tree.compute_layout(fresh.root, available(300.0))?;
    let mut all = f.rows.clone();
    all.extend(&f.leaves);
    let mut all_fresh = fresh.rows.clone();
    all_fresh.extend(&fresh.leaves);
    assert_eq!(snapshot(&f.tree, &all)?, snapshot(&fresh.tree, &all_fresh)?);
    Ok(())
}

#[test]
fn measures_are_reused_across_passes() -> Result<(), LayoutError> {
    let mut f = fixture(1, 1)?;
    f.tree.compute_layout(f.root, available(300.0))?;
    let first = f.measures.get();
    // Each distinct constraint is measured once, not once per pass of the
    // algorithm (basis, cross size, final layout).
    assert!(first <= 3, "measured {first} times");
    f.tree.compute_layout(f.root, available(300.0))?;
    assert_eq!(f.measures.get(), first);
    Ok(())
}

/// A different available width is a different input: everything is laid
/// out again, and the result matches a fresh layout.
#[test]
fn a_new_width_is_a_new_layout() -> Result<(), LayoutError> {
    let mut f = fixture(3, 5)?;
    f.tree.compute_layout(f.root, available(300.0))?;
    f.tree.compute_layout(f.root, available(120.0))?;
    let mut fresh = fixture(3, 5)?;
    fresh.tree.compute_layout(fresh.root, available(120.0))?;
    assert_eq!(
        snapshot(&f.tree, &f.leaves)?,
        snapshot(&fresh.tree, &fresh.leaves)?
    );
    Ok(())
}

/// Many random changes in a row: after each one, the incremental layout
/// equals a layout from scratch of a tree with the same styles.
#[test]
fn incremental_layout_always_matches_a_fresh_one() -> Result<(), LayoutError> {
    let mut seed: u32 = 12345;
    let mut next = move |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) % n
    };
    let mut f = fixture(4, 5)?;
    let mut styles: Vec<Style> = f
        .leaves
        .iter()
        .map(|l| f.tree.style(*l))
        .collect::<Result<_, _>>()?;
    let mut width = 300.0;
    for round in 0..40 {
        let index = next(styles.len() as u32) as usize;
        let mut style = styles[index];
        match next(4) {
            0 => style.size.width = Length::Points(10.0 + next(120) as f32),
            1 => style.flex_grow = next(3) as f32,
            2 => {
                style
                    .padding
                    .set(iron_layout::Edge::All, Length::Points(next(12) as f32));
            }
            _ => width = 80.0 + next(400) as f32,
        }
        styles[index] = style;
        f.tree.set_style(f.leaves[index], style)?;
        f.tree.compute_layout(f.root, available(width))?;

        let mut fresh = fixture(4, 5)?;
        for (leaf, style) in fresh.leaves.clone().iter().zip(&styles) {
            fresh.tree.set_style(*leaf, *style)?;
        }
        fresh.tree.compute_layout(fresh.root, available(width))?;
        let mut all = vec![f.root];
        all.extend(&f.rows);
        all.extend(&f.leaves);
        let mut all_fresh = vec![fresh.root];
        all_fresh.extend(&fresh.rows);
        all_fresh.extend(&fresh.leaves);
        assert_eq!(
            snapshot(&f.tree, &all)?,
            snapshot(&fresh.tree, &all_fresh)?,
            "round {round}"
        );
    }
    Ok(())
}

/// Rounding only revisits what changed: a node whose layout did
/// not change but whose parent moved by a fraction of a pixel still gets
/// its rounded box redone, and the whole tree matches a fresh layout.
#[test]
fn rounding_follows_a_subtree_that_moved() -> Result<(), LayoutError> {
    let build = |first: f32| -> Result<(LayoutTree, NodeId, Vec<NodeId>), LayoutError> {
        let mut tree = LayoutTree::new();
        let column = Style {
            flex_direction: FlexDirection::Column,
            ..Style::default()
        };
        let root = tree.new_node(column);
        let top = tree.new_node(Style {
            size: Size::new(Length::Points(50.0), Length::Points(first)),
            ..Style::default()
        });
        let branch = tree.new_node(column);
        let inner = tree.new_node(column);
        let leaf = tree.new_node(Style {
            size: Size::new(Length::Points(20.0), Length::Points(10.3)),
            ..Style::default()
        });
        tree.set_children(inner, &[leaf])?;
        tree.set_children(branch, &[inner])?;
        tree.set_children(root, &[top, branch])?;
        Ok((tree, root, vec![root, top, branch, inner, leaf]))
    };
    let (mut tree, root, nodes) = build(10.4)?;
    tree.compute_layout(root, available(200.0))?;
    // The top box grows by 0.3: the branch moves from 10.4 to 10.7, which
    // rounds differently; nothing inside the branch changes size.
    if let Some(&top) = nodes.get(1) {
        let mut style = tree.style(top)?;
        style.size.height = Length::Points(10.7);
        tree.set_style(top, style)?;
    }
    tree.compute_layout(root, available(200.0))?;
    let (mut fresh, fresh_root, fresh_nodes) = build(10.7)?;
    fresh.compute_layout(fresh_root, available(200.0))?;
    assert_eq!(snapshot(&tree, &nodes)?, snapshot(&fresh, &fresh_nodes)?);
    // And a new scale rounds everything again.
    tree.set_point_scale_factor(3.0);
    fresh.set_point_scale_factor(3.0);
    tree.compute_layout(root, available(200.0))?;
    fresh.compute_layout(fresh_root, available(200.0))?;
    assert_eq!(snapshot(&tree, &nodes)?, snapshot(&fresh, &fresh_nodes)?);
    Ok(())
}

/// Hiding a container empties every box inside it. Shown again, all of them
/// have to come back, not only the ones the container places itself.
#[test]
fn what_was_hidden_comes_back_whole() -> Result<(), LayoutError> {
    for shown in [Display::Flex, Display::Grid, Display::Contents] {
        let mut tree = LayoutTree::new();
        let text = tree.new_node(Style {
            size: Size::new(Length::Points(30.0), Length::Points(10.0)),
            ..Style::default()
        });
        let inner = tree.new_node(Style::default());
        let middle = tree.new_node(Style {
            display: Display::Grid,
            ..Style::default()
        });
        let style = Style {
            display: shown,
            ..Style::default()
        };
        let container = tree.new_node(style);
        let root = tree.new_node(Style::default());
        tree.set_children(inner, &[text])?;
        tree.set_children(middle, &[inner])?;
        tree.set_children(container, &[middle])?;
        tree.set_children(root, &[container])?;
        let nodes = [root, container, middle, inner, text];
        let boxes = |tree: &LayoutTree| -> Result<Vec<_>, LayoutError> {
            nodes.iter().map(|id| tree.layout(*id)).collect()
        };

        tree.compute_layout(root, available(200.0))?;
        let first = boxes(&tree)?;
        assert_eq!(tree.layout(text)?.width, 30.0);

        let hidden = Style {
            display: Display::None,
            ..style
        };
        tree.set_style(container, hidden)?;
        tree.compute_layout(root, available(200.0))?;
        assert_eq!(tree.layout(text)?.width, 0.0);

        tree.set_style(container, style)?;
        tree.compute_layout(root, available(200.0))?;
        assert_eq!(boxes(&tree)?, first, "{shown:?}");
    }
    Ok(())
}

/// A container that arrives in a tree already laid out: what it holds gets its
/// boxes, whether it comes hidden and is shown later or comes shown, and even
/// when nothing else in the tree changes.
#[test]
fn what_joins_a_laid_out_tree_gets_its_boxes() -> Result<(), LayoutError> {
    let boxed = |width: f32, height: f32| Style {
        size: Size::new(Length::Points(width), Length::Points(height)),
        flex_shrink: 0.0,
        ..Style::default()
    };
    for hidden_first in [true, false] {
        for insert in [true, false] {
            for shown in [Display::Contents, Display::Flex] {
                let mut tree = LayoutTree::new();
                let root = tree.new_node(boxed(200.0, 200.0));
                tree.compute_layout(root, available(200.0))?;

                let child = tree.new_node(boxed(30.0, 10.0));
                // Of no size itself: only the child has a box to show.
                let style = Style {
                    display: shown,
                    ..boxed(0.0, 0.0)
                };
                let container = tree.new_node(style);
                tree.set_children(container, &[child])?;
                if insert {
                    tree.insert_child(root, 0, container)?;
                } else {
                    tree.set_children(root, &[container])?;
                }
                if hidden_first {
                    let hidden = Style {
                        display: Display::None,
                        ..style
                    };
                    tree.set_style(container, hidden)?;
                    tree.compute_layout(root, available(200.0))?;
                    assert_eq!(tree.layout(child)?.width, 0.0);
                    tree.set_style(container, style)?;
                }
                tree.compute_layout(root, available(200.0))?;
                assert_eq!(
                    tree.layout(child)?.width,
                    30.0,
                    "{shown:?}, hidden first: {hidden_first}, inserted: {insert}"
                );
            }
        }
    }
    Ok(())
}
