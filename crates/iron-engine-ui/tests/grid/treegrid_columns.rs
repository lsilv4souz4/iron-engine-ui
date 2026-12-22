//! Treegrid columns at runtime (`add_column`,
//! `remove_column`, `set_columns`, `column_count`). Per-column state
//! (sorting, tree column, focus) follows by id, the header is rebuilt
//! and the mounted rows remount with the new cells; once settled, there is no
//! animation running.

use crate::support;
use support::*;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::data_grid::{Column, SortDirection};
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{TreeNode, VecTreeProvider};

const W: f32 = 720.0;
const H: f32 = 480.0;

fn columns() -> Vec<Column> {
    vec![
        Column::new("nome", "Item").with_sortable(true),
        Column::new("custo", "Custo").with_sortable(true),
        Column::new("resp", "Responsável"),
    ]
}

fn budget() -> VecTreeProvider {
    VecTreeProvider::new(vec![
        TreeNode::new("Obra")
            .with_cell("custo", 300i64)
            .with_cell("resp", "Ana")
            .with_children(vec![TreeNode::new("Fundação")
                .with_cell("custo", 200i64)
                .with_cell("resp", "Bruno")]),
        TreeNode::new("Projeto")
            .with_cell("custo", 150i64)
            .with_cell("resp", "Eva"),
    ])
}

fn grid_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3TreeGrid, String> {
    root.downcast_mut::<Md3TreeGrid>()
        .ok_or_else(|| "root is not Md3TreeGrid".to_string())
}

#[test]
fn add_column_grows_the_grid_and_fills_its_cells() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(Md3TreeGrid::new(columns(), "nome", budget()));
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root)?;
    assert_eq!(g.column_count(), 3);
    assert!(g.remove_column("resp"));
    assert_eq!(g.column_count(), 2);
    // Re-adding "resp" at the front: +1 column, the cells come back and the
    // tree column (by id) moves to index 1.
    g.add_column(Column::new("resp", "Responsável"), Some(0));
    assert_eq!(g.column_count(), 3);
    assert_eq!(g.cell_text(0, 0), "Ana");
    assert_eq!(g.cell_text(0, 1), "Obra");
    assert_eq!(g.cell_text(0, 2), "300");
    // A duplicate id is a no-op.
    g.add_column(Column::new("nome", "Outro"), None);
    assert_eq!(g.column_count(), 3);
    // Appending (None) goes to the end.
    g.add_column(Column::new("resp2", "Resp. 2"), None);
    assert_eq!(g.column_count(), 4);
    Ok(())
}

#[test]
fn remove_column_keeps_the_sort_on_a_surviving_column() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(columns(), "nome", budget()).with_sort("custo", SortDirection::Ascending),
    );
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root)?;
    assert_eq!(
        g.sort(),
        Some(("custo".to_string(), SortDirection::Ascending))
    );
    assert!(g.remove_column("resp"));
    assert_eq!(g.column_count(), 2);
    assert_eq!(
        g.sort(),
        Some(("custo".to_string(), SortDirection::Ascending)),
        "the sort survives by id"
    );
    // Ascending by cost: Projeto (150) comes before Obra (300).
    assert_eq!(g.cell_text(0, 0), "Projeto");
    assert_eq!(g.cell_text(0, 1), "150");
    // Removing the tree column hands the tree role to the first column
    // ("custo"), which is the sorted one: a sort on the tree column orders by
    // label, so Obra now comes first.
    assert!(g.remove_column("nome"));
    assert_eq!(g.column_count(), 1);
    assert_eq!(g.cell_text(0, 0), "Obra");
    Ok(())
}

#[test]
fn set_columns_reorders_and_cell_text_follows() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(columns(), "nome", budget()).with_sort("custo", SortDirection::Ascending),
    );
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root)?;
    g.set_columns(vec![
        Column::new("resp", "Responsável"),
        Column::new("custo", "Custo").with_sortable(true),
        Column::new("nome", "Item").with_sortable(true),
    ]);
    assert_eq!(g.column_count(), 3);
    // Ascending by cost: row 0 is Projeto (150, Eva).
    assert_eq!(g.cell_text(0, 0), "Eva");
    assert_eq!(g.cell_text(0, 1), "150");
    assert_eq!(g.cell_text(0, 2), "Projeto");
    assert_eq!(
        g.sort(),
        Some(("custo".to_string(), SortDirection::Ascending))
    );
    Ok(())
}

#[test]
fn settled_grid_after_column_change_is_not_animating() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(Md3TreeGrid::new(columns(), "nome", budget()));
    Frame::draw(&mut root, W, H);
    root.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    root.handle_event(&key(RIGHT), LayoutRect::default());
    assert!(grid_mut(&mut root)?.is_animating(), "o chevron anima");
    grid_mut(&mut root)?.remove_column("resp");
    for _ in 0..600 {
        root.tick(FRAME);
    }
    assert!(!grid_mut(&mut root)?.is_animating(), "assentou");
    assert!(!root.tick(FRAME), "rest after the column swap");
    Ok(())
}

#[test]
fn remove_column_refuses_unknown_id_and_the_last_column() {
    let mut g = Md3TreeGrid::new(columns(), "nome", budget());
    assert!(!g.remove_column("inexistente"));
    assert_eq!(g.column_count(), 3);
    assert!(g.remove_column("resp"));
    assert!(g.remove_column("custo"));
    assert!(!g.remove_column("nome"), "the last column stays");
    assert_eq!(g.column_count(), 1);
}

/// On a phone the fixed columns took the whole width and the tree column had
/// none: no text, and a focus ring nowhere.
#[test]
fn no_column_is_narrower_than_its_minimum_on_a_narrow_screen() -> Result<(), String> {
    use iron_engine_ui::core::accessibility::{
        AccessibilityRole, AccessibilityTree, AccessibilityTreeBuild,
    };
    use iron_engine_ui::widgets::data_grid::{ColumnWidth, COLUMN_MIN_DP};
    let fixed = |id: &str| Column::new(id, "Custo").with_width(ColumnWidth::Fixed(160.0));
    for (width, tree_column) in [(283.0, COLUMN_MIN_DP), (600.0, 280.0)] {
        let columns = vec![Column::new("nome", "Item"), fixed("custo"), fixed("resp")];
        let mut root: Box<dyn Widget> = Box::new(Md3TreeGrid::new(columns, "nome", budget()));
        Frame::draw(&mut root, width, H);
        let frame = Frame::draw(&mut root, width, H);
        let tree = AccessibilityTree::build_from_tree(root.as_ref(), &frame.boxes);
        let headers: Vec<_> = tree
            .nodes
            .values()
            .filter(|n| n.role == AccessibilityRole::ColumnHeader)
            .map(|n| n.bounds)
            .collect();
        assert_eq!(headers.len(), 3);
        let first = headers.iter().find(|b| b.x < 1.0).ok_or("no tree column")?;
        assert!(
            (first.width - tree_column).abs() < 1.0,
            "{width}: {headers:?}"
        );
        for b in &headers {
            assert!(
                b.width >= COLUMN_MIN_DP && b.x + b.width <= width + 0.5,
                "{headers:?}"
            );
        }
    }
    Ok(())
}
