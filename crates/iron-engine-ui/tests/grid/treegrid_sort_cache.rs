//! The sorting of the tree's siblings (`Md3TreeGrid`)
//! is cached per parent. The cache must be invalidated when the content
//! changes, even with the same number of children.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::data_grid::{Column, SortDirection};
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{ChildState, NodeId, TreeProvider};

const W: f32 = 720.0;
const H: f32 = 480.0;

#[derive(Default)]
struct State {
    children: Vec<NodeId>,
    labels: HashMap<NodeId, String>,
}

/// Provider with mutable data shared with the test (root 0 "Pasta").
#[derive(Clone)]
struct Live(Rc<RefCell<State>>);

impl Live {
    fn set(&self, node: NodeId, label: &str) {
        self.0.borrow_mut().labels.insert(node, label.to_owned());
    }
}

impl TreeProvider for Live {
    fn root_count(&self) -> usize {
        1
    }

    fn root(&self, _index: usize) -> NodeId {
        0
    }

    fn children(&self, node: NodeId) -> ChildState {
        if node == 0 {
            ChildState::Loaded(self.0.borrow().children.clone())
        } else {
            ChildState::Loaded(Vec::new())
        }
    }

    fn has_children(&self, node: NodeId) -> bool {
        node == 0
    }

    fn label(&self, node: NodeId) -> String {
        self.0
            .borrow()
            .labels
            .get(&node)
            .cloned()
            .unwrap_or_default()
    }
}

fn columns() -> Vec<Column> {
    vec![
        Column::new("nome", "Item").with_sortable(true),
        Column::new("custo", "Custo").with_sortable(true),
    ]
}

fn grid_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3TreeGrid, String> {
    root.downcast_mut::<Md3TreeGrid>()
        .ok_or_else(|| "root is not Md3TreeGrid".to_string())
}

/// Labels of the visible rows, in display order.
fn shown(root: &dyn Widget, live: &Live) -> Result<Vec<String>, String> {
    let grid = root
        .downcast_ref::<Md3TreeGrid>()
        .ok_or_else(|| "root is not Md3TreeGrid".to_string())?;
    Ok((0..grid.visible_len())
        .filter_map(|i| grid.visible_node(i))
        .map(|id| live.label(id))
        .collect())
}

fn names(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn sorted_siblings_follow_changed_content_with_same_count() -> Result<(), String> {
    let live = Live(Rc::new(RefCell::new(State {
        children: vec![1, 2, 3],
        labels: HashMap::new(),
    })));
    live.set(0, "Pasta");
    live.set(1, "b");
    live.set(2, "a");
    live.set(3, "c");

    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(columns(), "nome", live.clone())
            .with_sort("nome", SortDirection::Ascending)
            .with_expanded(vec![0]),
    );
    Frame::draw(&mut root, W, H);
    assert_eq!(
        shown(root.as_ref(), &live)?,
        names(&["Pasta", "a", "b", "c"])
    );

    // Same number of children, new ids and labels. Without `refresh`: the
    // tree only recomputes when the parent is collapsed and expanded.
    live.0.borrow_mut().children = vec![4, 5, 6];
    live.set(4, "z");
    live.set(5, "x");
    live.set(6, "y");
    grid_mut(&mut root)?.expand(0, false);
    grid_mut(&mut root)?.expand(0, true);
    Frame::draw(&mut root, W, H);
    assert_eq!(
        shown(root.as_ref(), &live)?,
        names(&["Pasta", "x", "y", "z"])
    );

    // Same ids, labels swapped in position.
    live.set(4, "m");
    live.set(5, "k");
    live.set(6, "n");
    grid_mut(&mut root)?.refresh();
    Frame::draw(&mut root, W, H);
    assert_eq!(
        shown(root.as_ref(), &live)?,
        names(&["Pasta", "k", "m", "n"])
    );
    Ok(())
}
