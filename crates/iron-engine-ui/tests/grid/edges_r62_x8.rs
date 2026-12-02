//! Edge cases of the tree grid paging and the paginator.
//! Each test uses its own provider and widgets: no shared state, no timers.
//! - a tree whose `key()` is the same for every node (the row reuse must
//!   still follow the row the user clicked);
//! - `activate(Last)` on a paginator with no rows;
//! - the focused paginator part on the first focus (it must be actionable);
//! - the total shrinking with the focus on a row outside the new page.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::data_grid::Column;
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{
    ChildReply, ChildState, DropPosition, NodeId, TreeNode, TreeProvider, VecTreeProvider,
};
use iron_engine_ui::widgets::{CellValue, Md3Paginator, Pagination, PaginatorPart};

const W: f32 = 720.0;
const H: f32 = 480.0;

fn columns() -> Vec<Column> {
    vec![Column::new("nome", "Item"), Column::new("v", "Valor")]
}

fn flat(n: usize) -> VecTreeProvider {
    VecTreeProvider::new(
        (0..n)
            .map(|i| TreeNode::new(format!("Item {i:02}")).with_cell("v", i as i64))
            .collect(),
    )
}

fn grid_of(root: &dyn Widget) -> &Md3TreeGrid {
    root.as_any()
        .downcast_ref::<Md3TreeGrid>()
        .expect("root is the treegrid")
}

fn grid_mut(root: &mut Box<dyn Widget>) -> &mut Md3TreeGrid {
    root.downcast_mut::<Md3TreeGrid>()
        .expect("root is the treegrid")
}

fn click_at(x: f32, y: f32) -> DomEvent {
    let mut e = DomEvent::new(DomEventKind::Click);
    e.client_x = x;
    e.client_y = y;
    e
}

/// Center of visible row `row`'s first cell, after `frame`.
fn row_center(g: &Md3TreeGrid, row: usize) -> (f32, f32) {
    let r = g.row_rect(row).expect("row on screen");
    (r.x + 40.0, r.y + r.height * 0.5)
}

/// Same rows as `flat`, but every node has the same key.
struct SameKey(VecTreeProvider);

impl TreeProvider for SameKey {
    fn root_count(&self) -> usize {
        self.0.root_count()
    }
    fn root(&self, index: usize) -> NodeId {
        self.0.root(index)
    }
    fn children(&self, node: NodeId) -> ChildState {
        self.0.children(node)
    }
    fn has_children(&self, node: NodeId) -> bool {
        self.0.has_children(node)
    }
    fn request_children(&mut self, node: NodeId, reply: ChildReply) {
        self.0.request_children(node, reply);
    }
    fn children_loaded(&mut self, node: NodeId, children: &[NodeId]) {
        self.0.children_loaded(node, children);
    }
    fn label(&self, node: NodeId) -> String {
        self.0.label(node)
    }
    fn icon(&self, node: NodeId) -> Option<&'static str> {
        self.0.icon(node)
    }
    fn key(&self, _node: NodeId) -> u64 {
        0
    }
    fn is_disabled(&self, node: NodeId) -> bool {
        self.0.is_disabled(node)
    }
    fn cell(&self, node: NodeId, column: &str) -> CellValue {
        self.0.cell(node, column)
    }
    fn move_node(&mut self, node: NodeId, target: NodeId, position: DropPosition) -> bool {
        self.0.move_node(node, target, position)
    }
}

#[test]
fn a_click_focuses_the_clicked_row_even_when_all_keys_are_equal() {
    let mut root: Box<dyn Widget> = Box::new(Md3TreeGrid::new(columns(), "nome", SameKey(flat(5))));
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let g = grid_of(root.as_ref());
    let (x, y) = row_center(g, 2);
    root.handle_event(&click_at(x, y), rect);
    let g = grid_of(root.as_ref());
    assert_eq!(
        g.focused_node(),
        g.visible_node(2),
        "the clicked row (index 2) has the focus, not the first row with the same key"
    );
}

#[test]
fn activating_last_with_no_rows_keeps_the_first_page_without_panicking() {
    let mut p = Md3Paginator::new(Pagination::new(10, 0));
    assert!(!p.activate(PaginatorPart::Last), "no page to move to");
    assert_eq!(p.pagination().page(), 0);
    assert!(!p.activate(PaginatorPart::Next), "no next page either");
    assert_eq!(p.pagination().page(), 0);
}

#[test]
fn the_first_focus_on_a_single_page_lands_on_an_enabled_part() {
    let mut p = Md3Paginator::new(Pagination::new(10, 5));
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 48.0);
    p.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    assert_eq!(
        p.focused_part(),
        PaginatorPart::PageSize,
        "Next and Last are disabled on a single page: the focus must start on an enabled part"
    );
}

/// Thirty-three roots whose count the owner can shrink (a data change).
struct Shrinking {
    inner: VecTreeProvider,
    count: Rc<Cell<usize>>,
}

impl TreeProvider for Shrinking {
    fn root_count(&self) -> usize {
        self.count.get().min(self.inner.root_count())
    }
    fn root(&self, index: usize) -> NodeId {
        self.inner.root(index)
    }
    fn children(&self, node: NodeId) -> ChildState {
        self.inner.children(node)
    }
    fn has_children(&self, node: NodeId) -> bool {
        self.inner.has_children(node)
    }
    fn label(&self, node: NodeId) -> String {
        self.inner.label(node)
    }
    fn is_disabled(&self, node: NodeId) -> bool {
        self.inner.is_disabled(node)
    }
    fn cell(&self, node: NodeId, column: &str) -> CellValue {
        self.inner.cell(node, column)
    }
}

#[test]
fn a_shrinking_total_keeps_the_focused_row_on_the_page() {
    // 33 rows, pages of 5. The focus is on page 6 (rows 30..33).
    let count = Rc::new(Cell::new(33));
    let provider = Shrinking {
        inner: flat(33),
        count: count.clone(),
    };
    let mut root: Box<dyn Widget> =
        Box::new(Md3TreeGrid::new(columns(), "nome", provider).with_pagination(5, [5]));
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root);
    g.set_page(6);
    assert_eq!(g.page_range(), 30..33);
    // The data loses 12 rows: 21 remain, so the page turns to the last one (20..21).
    count.set(21);
    g.refresh();
    assert_eq!(g.visible_len(), 21);
    assert_eq!(g.page_range(), 20..21);
    Frame::draw(&mut root, W, H);
    let g = grid_of(root.as_ref());
    let focused = g.focus_cell().0;
    assert!(
        g.page_range().contains(&(focused - 1)),
        "the focused row (aria row {focused}) is outside the page {:?}",
        g.page_range()
    );
}
