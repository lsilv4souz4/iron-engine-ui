//! `tick` of a settled `Md3TreeView`
//! does not walk the flattened rows to find out whether anything is loading
//! (`loading_any`); a counter of loading rows is kept on
//! rebuild, and the cost of the idle tick is independent of the number of nodes.

use crate::support;
use support::*;

use std::time::{Duration, Instant};

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::tree_view::{
    ChildState, Md3TreeView, NodeId, TreeNode, TreeProvider, VecTreeProvider,
};

const W: f32 = 400.0;
const H: f32 = 400.0;

fn big_tree(roots: usize, per_root: usize) -> Box<dyn Widget> {
    let nodes: Vec<TreeNode> = (0..roots)
        .map(|r| {
            TreeNode::new(format!("Folder {r}")).with_children(
                (0..per_root)
                    .map(|f| TreeNode::new(format!("arquivo-{r}-{f}")))
                    .collect(),
            )
        })
        .collect();
    let expanded: Vec<NodeId> = (0..roots as NodeId).collect();
    Box::new(
        Md3TreeView::new(VecTreeProvider::new(nodes))
            .with_expanded(expanded)
            .with_height(H),
    )
}

/// Lowest mean time per tick across a few batches (robust to noise).
fn idle_tick_cost(root: &mut Box<dyn Widget>) -> Duration {
    (0..5)
        .map(|_| {
            let t = Instant::now();
            for _ in 0..50 {
                assert!(!root.tick(FRAME), "a settled tree must sleep");
            }
            t.elapsed() / 50
        })
        .min()
        .unwrap_or_default()
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn settled_tree_tick_cost_does_not_grow_with_node_count() -> Result<(), String> {
    let mut small = big_tree(2, 3);
    let mut large = big_tree(200, 999);
    Frame::draw(&mut small, W, H);
    Frame::draw(&mut large, W, H);
    let rows = large
        .downcast_ref::<Md3TreeView>()
        .ok_or("root is not Md3TreeView")?
        .visible_len();
    assert_eq!(rows, 200_000);
    settle(small.as_mut()).ok_or("small tree does not settle")?;
    settle(large.as_mut()).ok_or("large tree does not settle")?;
    let s = idle_tick_cost(&mut small);
    let l = idle_tick_cost(&mut large);
    eprintln!("tick at rest, small {s:?}, 200k rows {l:?}");
    // Walking 200,000 rows costs hundreds of µs per tick; without the scan
    // the cost is the same as the small tree (wide margin for noise).
    assert!(
        l <= s * 10 + Duration::from_micros(60),
        "tick at rest grows with the nodes: small {s:?}, large {l:?}"
    );
    Ok(())
}

/// Provider whose node 0 stays loading forever (`ChildState::Loading`).
struct Stuck;

impl TreeProvider for Stuck {
    fn root_count(&self) -> usize {
        2
    }
    fn root(&self, index: usize) -> NodeId {
        index as NodeId
    }
    fn children(&self, node: NodeId) -> ChildState {
        if node == 0 {
            ChildState::Loading
        } else {
            ChildState::Loaded(Vec::new())
        }
    }
    fn has_children(&self, node: NodeId) -> bool {
        node == 0
    }
    fn label(&self, node: NodeId) -> String {
        format!("n{node}")
    }
}

#[test]
fn loading_row_counter_tracks_rebuilds() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(Md3TreeView::new(Stuck).with_height(H));
    Frame::draw(&mut root, W, H);
    let t = root
        .downcast_ref::<Md3TreeView>()
        .ok_or("root is not Md3TreeView")?;
    assert_eq!(t.loading_row_count(), 0);
    assert!(!root.tick(FRAME), "nothing loading => sleeps");
    let t = root
        .downcast_mut::<Md3TreeView>()
        .ok_or("root is not Md3TreeView")?;
    t.expand(0, true);
    assert_eq!(t.loading_row_count(), 1);
    assert!(t.is_loading(0));
    // The spinner animates while the row loads.
    assert!(root.tick(FRAME));
    let t = root
        .downcast_mut::<Md3TreeView>()
        .ok_or("root is not Md3TreeView")?;
    t.expand(0, false);
    assert_eq!(t.loading_row_count(), 0);
    settle(root.as_mut()).ok_or("does not settle after collapsing")?;
    Ok(())
}
