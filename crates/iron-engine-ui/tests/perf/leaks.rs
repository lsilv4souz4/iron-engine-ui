//! Leak tests. Each widget gets callbacks that own a drop guard;
//! the widget is mounted (layout + paint), then dropped. If any `Rc` cycle
//! (a callback reaching its own owner, a shared state holding its children)
//! kept the closures alive, the guards would never drop.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::data_grid::{CellValue, Column, VecRowProvider};
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{Md3TreeView, TreeNode, VecTreeProvider};
use iron_engine_ui::widgets::{
    Md3DataGrid, Md3DocumentEditor, Md3MenuButton, Md3MenuItem, Md3Popover,
};

/// Counts its own drops in a shared cell.
struct Guard(Rc<Cell<u32>>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

fn guard(drops: &Rc<Cell<u32>>) -> Guard {
    Guard(drops.clone())
}

/// Mounts `root`, drops it, and checks that every one of `expected` guards
/// dropped and that the counter is back to a single strong reference.
fn mount_and_drop(mut root: Box<dyn Widget>, drops: Rc<Cell<u32>>, expected: u32) {
    Frame::draw(&mut root, 600.0, 400.0);
    let _ = root.tick(FRAME);
    Frame::draw(&mut root, 600.0, 400.0);
    assert_eq!(drops.get(), 0, "nothing drops while the widget is alive");
    drop(root);
    assert_eq!(drops.get(), expected, "a callback outlived its widget");
    assert_eq!(Rc::strong_count(&drops), 1, "a guard is still referenced");
}

fn rows() -> VecRowProvider {
    VecRowProvider::new(
        ["nome", "idade"],
        (0..50)
            .map(|i| {
                vec![
                    CellValue::Text(format!("p{i}")),
                    CellValue::Number(i as f64),
                ]
            })
            .collect(),
    )
}

#[test]
fn data_grid_releases_callbacks() {
    let drops = Rc::new(Cell::new(0));
    let (a, b) = (guard(&drops), guard(&drops));
    let grid = Md3DataGrid::new(
        vec![Column::new("nome", "Name"), Column::new("idade", "Age")],
        rows(),
    )
    .with_on_selection_change(move |_| {
        let _ = &a;
    })
    .with_on_sort(move |_| {
        let _ = &b;
    });
    mount_and_drop(Box::new(grid), drops, 2);
}

fn tree_nodes() -> Vec<TreeNode> {
    (0..5)
        .map(|r| {
            TreeNode::new(format!("folder {r}"))
                .with_children((0..4).map(|f| TreeNode::new(format!("f{r}-{f}"))).collect())
        })
        .collect()
}

#[test]
fn tree_view_releases_callbacks() {
    let drops = Rc::new(Cell::new(0));
    let (a, b) = (guard(&drops), guard(&drops));
    let tree = Md3TreeView::new(VecTreeProvider::new(tree_nodes()))
        .with_expanded(vec![0, 1])
        .with_on_expand(move |_, _| {
            let _ = &a;
        })
        .with_on_select(move |_, _| {
            let _ = &b;
        });
    mount_and_drop(Box::new(tree), drops, 2);
}

#[test]
fn tree_grid_releases_callbacks() {
    let drops = Rc::new(Cell::new(0));
    let (a, b) = (guard(&drops), guard(&drops));
    let grid = Md3TreeGrid::new(
        vec![Column::new("nome", "Name")],
        "nome",
        VecTreeProvider::new(tree_nodes()),
    )
    .with_expanded(vec![0])
    .with_on_activate(move |_| {
        let _ = &a;
    })
    .with_on_select(move |_, _| {
        let _ = &b;
    });
    mount_and_drop(Box::new(grid), drops, 2);
}

#[test]
fn menu_button_releases_callback() {
    let drops = Rc::new(Cell::new(0));
    let a = guard(&drops);
    let button = Md3MenuButton::new(
        "File",
        vec![
            Md3MenuItem::new("abrir", "Open"),
            Md3MenuItem::new("salvar", "Save"),
        ],
    )
    .with_on_selected(move |_| {
        let _ = &a;
    });
    mount_and_drop(Box::new(button), drops, 1);
}

#[test]
fn popover_releases_callbacks() {
    let drops = Rc::new(Cell::new(0));
    let (a, b) = (guard(&drops), guard(&drops));
    let popover = Md3Popover::new(
        Md3Button::new("Details", ButtonVariant::Tonal),
        Md3Text::new("Content"),
    )
    .with_on_open(move || {
        let _ = &a;
    })
    .with_on_close(move || {
        let _ = &b;
    });
    mount_and_drop(Box::new(popover), drops, 2);
}

#[test]
fn document_editor_releases_callback() {
    let drops = Rc::new(Cell::new(0));
    let a = guard(&drops);
    let editor = Md3DocumentEditor::new().with_on_change(move |_| {
        let _ = &a;
    });
    mount_and_drop(Box::new(editor), drops, 1);
}
