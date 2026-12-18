//! A row dragged inside a grid is a drag session of the core: while the
//! pointer is over the grid's rows the grid is the session's target, whatever
//! widget of the grid lies under the pointer (the list of rows, a cell
//! widget).

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::HashMap;

use iron_components_data::data_grid::{CellValue, Column, Md3DataGrid, VecRowProvider};
use iron_components_data::tree_grid::Md3TreeGrid;
use iron_components_data::tree_view::{TreeNode, VecTreeProvider};
use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::drag_drop::{drag_active, drag_effect, drag_target, DragEffect};
use iron_engine_core::core::interaction::{InteractionManager, WidgetHitBox};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{Widget, WidgetId};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::testing::render;

/// A grid in a window, driven through an interaction manager.
struct Page {
    root: Box<dyn Widget>,
    manager: InteractionManager,
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}

impl Page {
    fn new(root: impl Widget + 'static) -> Self {
        let mut root: Box<dyn Widget> = Box::new(root);
        let frame = render(&mut root, &ThemeManager::default());
        Self {
            root,
            manager: InteractionManager::new(),
            hits: frame.hits,
            boxes: frame.boxes,
        }
    }
    fn under(&self, at: LogicalPoint) -> Option<WidgetId> {
        InteractionManager::hit_test(&self.hits, at).map(|hit| hit.id)
    }
    fn down(&mut self, at: LogicalPoint) {
        self.manager
            .on_pointer_down(at, 0, &self.hits, &mut self.root, &self.boxes);
    }
    fn mv(&mut self, at: LogicalPoint) {
        self.manager
            .on_cursor_moved(at, &self.hits, &mut self.root, &self.boxes);
    }
    fn up(&mut self, at: LogicalPoint) {
        self.manager
            .on_pointer_up(at, 0, &self.hits, &mut self.root, &self.boxes);
    }
}

fn rows(n: usize) -> VecRowProvider {
    VecRowProvider::new(
        ["id", "name"],
        (0..n)
            .map(|i| {
                vec![
                    CellValue::Integer(i as i64),
                    CellValue::Text(format!("Client {i}")),
                ]
            })
            .collect(),
    )
}

/// Drags data grid row 3 over row 1 with the pointer at `x` of the row and
/// returns the session's target while it is there.
fn data_grid_target(grid: Md3DataGrid, x: f32) -> Option<WidgetId> {
    let mut page = Page::new(grid);
    let id = page.root.id();
    let (r3, r1) = {
        let grid = page.root.as_any().downcast_ref::<Md3DataGrid>().unwrap();
        let body = grid.body().expect("the grid has rows");
        (body.item_rect(3), body.item_rect(1))
    };
    let from = LogicalPoint::new(r3.x + x, r3.y + r3.height * 0.5);
    // The top of row 1: the row lands before it.
    let over = LogicalPoint::new(r1.x + x, r1.y + 4.0);
    page.down(from);
    page.mv(LogicalPoint::new(from.x, from.y - 12.0));
    assert!(drag_active(), "the row drag is a session");
    page.mv(over);
    page.mv(LogicalPoint::new(over.x, over.y + 1.0));
    let target = drag_target();
    let effect = drag_effect();
    assert_ne!(page.under(over), Some(id), "a part of the grid is under it");
    page.up(over);
    assert!(!drag_active());
    let grid = page.root.as_any().downcast_ref::<Md3DataGrid>().unwrap();
    assert_eq!(grid.cell_text(1, 1), "Client 3", "the row landed");
    assert_eq!(target.is_some(), effect == Some(DragEffect::Move));
    assert_eq!(target.map(|_| id), target, "no other target");
    target
}

#[test]
fn a_data_grid_row_dragged_over_its_rows_targets_the_grid() {
    let plain = Md3DataGrid::new(
        vec![Column::new("id", "Code"), Column::new("name", "Name")],
        rows(8),
    )
    .with_height(480.0)
    .with_row_drag(|_, _| {});
    let id = plain.id();
    assert_eq!(data_grid_target(plain, 200.0), Some(id));
}

#[test]
fn a_data_grid_row_dragged_over_a_cell_widget_targets_the_grid() {
    let with_buttons = Md3DataGrid::new(
        vec![
            Column::new("id", "Code").with_cell(|row| {
                Box::new(Md3Button::new(format!("Open {row}"), ButtonVariant::Text))
            }),
            Column::new("name", "Name"),
        ],
        rows(8),
    )
    .with_height(480.0)
    .with_row_drag(|_, _| {});
    let id = with_buttons.id();
    // The press starts on the text column; the pointer then rests on the
    // button of another row.
    let mut page = Page::new(with_buttons);
    let (r3, r1) = {
        let grid = page.root.as_any().downcast_ref::<Md3DataGrid>().unwrap();
        let body = grid.body().expect("the grid has rows");
        (body.item_rect(3), body.item_rect(1))
    };
    let button = page
        .hits
        .iter()
        .find(|hit| {
            hit.id != id
                && hit.is_focusable
                && hit.rect.y >= r1.y - 0.5
                && hit.rect.y + hit.rect.height <= r1.y + r1.height + 0.5
        })
        .map(|hit| (hit.id, hit.rect))
        .expect("the cell button of row 1 has a hit box");
    let over = LogicalPoint::new(
        button.1.x + button.1.width * 0.5,
        button.1.y + button.1.height * 0.5,
    );
    assert_eq!(page.under(over), Some(button.0));
    let from = LogicalPoint::new(r3.x + r3.width - 40.0, r3.y + r3.height * 0.5);
    page.down(from);
    page.mv(LogicalPoint::new(from.x, from.y - 12.0));
    assert!(drag_active(), "the row drag is a session");
    page.mv(over);
    page.mv(LogicalPoint::new(over.x, over.y + 1.0));
    assert_eq!(drag_target(), Some(id), "the grid takes its own row");
    assert_eq!(drag_effect(), Some(DragEffect::Move));
    page.up(over);
    assert!(!drag_active());
}

#[test]
fn a_tree_grid_row_dragged_over_its_rows_targets_the_grid() {
    let nodes = VecTreeProvider::new(vec![
        TreeNode::new("src").with_children(vec![TreeNode::new("main.rs")]),
        TreeNode::new("docs"),
        TreeNode::new("Cargo.toml"),
    ]);
    let grid = Md3TreeGrid::new(
        vec![Column::new("name", "Item"), Column::new("v", "Value")],
        "name",
        nodes,
    )
    .with_drag_drop(|_| {});
    let mut page = Page::new(grid);
    let id = page.root.id();
    let (last, first) = {
        let grid = page.root.as_any().downcast_ref::<Md3TreeGrid>().unwrap();
        (grid.row_rect(2).unwrap(), grid.row_rect(0).unwrap())
    };
    let from = LogicalPoint::new(last.x + 60.0, last.y + last.height * 0.5);
    let over = LogicalPoint::new(first.x + 60.0, first.y + first.height * 0.1);
    let hit = page.under(over).expect("something is under the pointer");
    page.down(from);
    page.mv(LogicalPoint::new(from.x, from.y - 12.0));
    assert!(drag_active(), "the row drag is a session");
    page.mv(over);
    page.mv(LogicalPoint::new(over.x, over.y + 1.0));
    assert_eq!(
        drag_target(),
        Some(id),
        "the grid takes its own row (under the pointer: {hit:?}, grid {id:?})"
    );
    page.up(over);
    assert!(!drag_active());
    let grid = page.root.as_any().downcast_ref::<Md3TreeGrid>().unwrap();
    assert_eq!(grid.cell_text(0, 0), "Cargo.toml", "dropped before src");
}
