//! Treegrid (`Md3TreeGrid`). A construction budget where the "Item" column
//! expands as a tree and the cost and owner columns are grid cells; sorting
//! applies within each group of siblings. A second example navigates by
//! rows (the APG row mode) with tri-state checkboxes.

use crate::demos::common::page;
use crate::i18n::tr;
use crate::presentation::Label;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::widgets::data_grid::{CellAlign, Column, ColumnWidth};
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{TreeNode, TreeSelection, VecTreeProvider};

fn item(name: &str, cost: f64, who: &str) -> TreeNode {
    TreeNode::new(name)
        .with_cell("cost", cost)
        .with_cell("owner", who)
}

fn budget() -> VecTreeProvider {
    VecTreeProvider::new(vec![
        item("Home construction", 412_500.0, "Ana").with_children(vec![
            item("Foundation", 86_000.0, "Bruno").with_children(vec![
                item("Footings", 52_000.0, "Caio"),
                item("Grade beams", 34_000.0, "Caio"),
            ]),
            item("Structure", 158_000.0, "Bruno").with_children(vec![
                item("Columns", 61_000.0, "Davi"),
                item("Slabs", 97_000.0, "Davi"),
            ]),
            item("Finishing", 168_500.0, "Duda").with_children(vec![
                item("Flooring", 72_000.0, "Duda"),
                item("Painting", 38_500.0, "Eva"),
                item("Window frames", 58_000.0, "Fabio"),
            ]),
        ]),
        item("Designs", 48_000.0, "Gil").with_children(vec![
            item("Architecture", 30_000.0, "Gil"),
            item("Electrical", 9_000.0, "Hugo"),
            item("Plumbing", 9_000.0, "Hugo"),
        ]),
    ])
}

fn columns() -> Vec<Column> {
    vec![
        Column::new("name", tr("Item")).with_sortable(true),
        Column::new("cost", tr("Cost ($)"))
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(160.0))
            .with_align(CellAlign::End),
        Column::new("owner", tr("Owner"))
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(160.0)),
    ]
}

/// Demo page of `Md3TreeGrid`.
pub fn treegrid_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Label::new(tr(
        "Budget (cell mode: arrows move cell by cell; Right and Left expand in the Item column)",
    )));
    col.add_child(
        Md3TreeGrid::new(columns(), "name", budget())
            .with_label(tr("Construction budget"))
            .with_selection(TreeSelection::Single)
            .with_expanded(vec![0])
            .with_height(360.0),
    );
    col.add_child(Label::new(tr(
        "Same budget in row mode, with a tri-state checkbox",
    )));
    col.add_child(
        Md3TreeGrid::new(columns(), "name", budget())
            .with_label(tr("Budget by rows"))
            .with_row_navigation(true)
            .with_checkboxes(true)
            .with_guide_lines(true)
            .with_expanded(vec![0, 1])
            .with_height(360.0),
    );
    Box::new(col)
}
