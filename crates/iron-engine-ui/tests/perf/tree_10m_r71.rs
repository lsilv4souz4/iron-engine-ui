//! A tree of 10 million nodes, all open (1,000 folders of 9,999
//! children). Measures the first frame, opening or closing one folder and a
//! scroll to the end, and checks that the last node is the one drawn there;
//! and the same 10 million nodes with ten folders open (100,000 rows).
//! The provider computes every node from its id (nothing per node is
//! stored), so the numbers are the tree widget's own. Release only.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use crate::support;
use support::*;

use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::tree_view::{ChildState, Md3TreeView, NodeId, TreeProvider};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const W: f32 = 400.0;
const H: f32 = 400.0;
const FOLDERS: u64 = 1_000;
/// Children per folder: with the folders, 10 million nodes.
const PER_FOLDER: u64 = 9_999;
const STRIDE: u64 = PER_FOLDER + 1;

/// Folder `f` is node `f * STRIDE`; its child `c` is `f * STRIDE + 1 + c`.
struct Folders;

impl TreeProvider for Folders {
    fn root_count(&self) -> usize {
        FOLDERS as usize
    }
    fn root(&self, index: usize) -> NodeId {
        index as NodeId * STRIDE
    }
    fn children(&self, node: NodeId) -> ChildState {
        if node.is_multiple_of(STRIDE) {
            ChildState::Loaded((node + 1..node + STRIDE).collect())
        } else {
            ChildState::Loaded(Vec::new())
        }
    }
    fn has_children(&self, node: NodeId) -> bool {
        node.is_multiple_of(STRIDE)
    }
    fn label(&self, node: NodeId) -> String {
        format!("node {node}")
    }
}

fn tree(root: &dyn Widget) -> &Md3TreeView {
    root.as_any().downcast_ref::<Md3TreeView>().expect("a tree")
}

fn tree_mut(root: &mut Box<dyn Widget>) -> &mut Md3TreeView {
    root.as_any_mut()
        .downcast_mut::<Md3TreeView>()
        .expect("a tree")
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn open_tree() -> Box<dyn Widget> {
    let expanded: Vec<NodeId> = (0..FOLDERS).map(|f| f * STRIDE).collect();
    Box::new(
        Md3TreeView::new(Folders)
            .with_expanded(expanded)
            .with_height(H),
    )
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_tree_of_ten_million_open_nodes_is_measured() {
    let t = Instant::now();
    let mut root = open_tree();
    Frame::draw(&mut root, W, H);
    let first = ms(t);
    assert_eq!(
        tree(root.as_ref()).visible_len(),
        (FOLDERS * STRIDE) as usize
    );
    // Closing and opening the first folder.
    let t = Instant::now();
    assert!(tree_mut(&mut root).expand(0, false));
    Frame::draw(&mut root, W, H);
    let close = ms(t);
    let t = Instant::now();
    assert!(tree_mut(&mut root).expand(0, true));
    Frame::draw(&mut root, W, H);
    let open = ms(t);
    // Failed before (each change listed the 10 million open rows
    // again, about 2.6 s); now only the folder's 9,999 rows are, about 4 ms.
    // The first frame still lists them all once. Failed before
    // (about 1.9 s: two maps hashed every row with the default hasher, and
    // one of them kept a copy of every listed node); about 0.75 s then.
    // Failed before (about 0.75 s, 0.59 of it one hash map entry
    // per row); about 0.17 s then: a block of consecutive node ids is one
    // entry. About 75 ms, the leaves of an open folder kept as a run.
    eprintln!("10M tree: first frame {first:.0} ms, close {close:.0} ms, open {open:.0} ms");
    // One measurement, so the bounds run only with IRON_TIME_BUDGETS (the
    // serial step of the battery): next to every other test the
    // first frame took up to 2.1 s, and closing and opening (1 and 5 ms
    // alone) up to 93 and 125 ms (in the battery).
    if time_budgets() {
        // About 75 ms (171 before: every open row was written out, 400 MB);
        // a run of leaves is now two rows of its block.
        assert!(first < 150.0, "first frame {first:.0} ms");
        assert!(
            close < 50.0 && open < 50.0,
            "close {close:.0} ms, open {open:.0} ms"
        );
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn the_last_of_ten_million_nodes_is_reached_by_end() {
    let mut root = open_tree();
    Frame::draw(&mut root, W, H);
    let last = (FOLDERS * STRIDE) as usize - 1;
    tree_mut(&mut root).focus_row(last);
    let frame = Frame::draw(&mut root, W, H);
    let view = tree(root.as_ref());
    assert_eq!(view.focus_index(), last);
    assert_eq!(view.focused_node(), Some(last as NodeId));
    let rect = view.row_rect(last);
    let list_box = frame.boxes[&root.id()];
    assert!(
        rect.y >= list_box.y - 0.5 && rect.y + rect.height <= list_box.y + list_box.height + 0.5,
        "the last row is on screen: {rect:?} in {list_box:?}"
    );
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_tree_of_ten_million_nodes_with_ten_open_folders() {
    let expanded: Vec<NodeId> = (0..10).map(|f| f * 100 * STRIDE).collect();
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(Folders)
            .with_expanded(expanded)
            .with_height(H),
    );
    let t = Instant::now();
    Frame::draw(&mut root, W, H);
    let first = ms(t);
    let t = Instant::now();
    assert!(tree_mut(&mut root).expand(0, false));
    Frame::draw(&mut root, W, H);
    let close = ms(t);
    eprintln!("10M tree, 10 open: first frame {first:.1} ms, close {close:.1} ms");
    assert!(
        first < 50.0 && close < 20.0,
        "first {first:.1} ms, close {close:.1} ms"
    );
}
