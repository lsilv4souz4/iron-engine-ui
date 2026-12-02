//! "Data" page: virtual list and grid, data grid and pager, tree and
//! treegrid, composed from the data demos. The wide grid and the
//! variable-height grid only compose public APIs and generate the cell text
//! on demand.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::demos::data::advanced_grid::advanced_grid_demo;
use crate::demos::data::data_grid::data_grid_demo;
use crate::demos::data::tree::tree_demo;
use crate::demos::data::treegrid::treegrid_demo;
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{column, section, Playground};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnWidth, Md3DataGrid, RowHeight, RowProvider,
};

pub const PAGE: Page = Page::new("data_r9",build_data_r9_demo,GallerySection::Components,"Data","Grid, tree and virtual table","Virtual lists and grids, sorted data with a pager, a tree with lazy children and a treegrid.","let grid = Md3DataGrid::new(columns, VecRowProvider::new(ids, rows)).with_pagination(25, [10, 25, 50]);\nlet tree = Md3TreeView::new(VecTreeProvider::new(nodes)).with_checkboxes(true);\nlet treegrid = Md3TreeGrid::new(columns, \"name\", VecTreeProvider::new(nodes));").with_a11y(keys::DATA).with_playground(build_data_playground);

/// Data components chosen by the playground.
const DATA_COMPONENTS: [&str; 6] = [
    "Data grid",
    "Advanced grid",
    "Wide grid",
    "Variable height",
    "Tree",
    "Treegrid",
];

/// Playground: one data component at a time.
pub fn build_data_playground() -> Box<dyn Widget> {
    let which = Signal::new(0usize);
    let key = move || which.try_get().unwrap_or(0);
    Playground::new(key, |&which| match which {
        1 => advanced_grid_demo(),
        2 => wide_grid_demo(),
        3 => variable_grid_demo(),
        4 => tree_demo(),
        5 => treegrid_demo(),
        _ => data_grid_demo(),
    })
    .select(tr("Component"), &DATA_COMPONENTS.map(tr), which)
    .code(move || {
        let text = match key() {
            1 => "let grid = Md3DataGrid::new(columns, rows)\n    .with_label(\"Advanced grid\");",
            2 => "let columns: Vec<Column> = (0..50)\n    .map(|i| Column::new(format!(\"c{i}\"), format!(\"Column {}\", i + 1))\n        .with_width(ColumnWidth::Fixed(120.0)))\n    .collect();\nlet grid = Md3DataGrid::new(columns, WideRows)\n    .with_label(\"Wide grid (50 × 100,000)\")\n    .with_height(360.0);",
            3 => "let grid = Md3DataGrid::new(columns, VariableRows)\n    .with_label(\"Variable-height grid\")\n    .with_row_height(RowHeight::Variable { estimate: 48.0 })\n    .with_height(360.0);",
            4 => "let tree = Md3TreeView::new(VecTreeProvider::new(nodes)).with_checkboxes(true);",
            5 => "let treegrid = Md3TreeGrid::new(columns, \"name\", VecTreeProvider::new(nodes))\n    .with_selection(TreeSelection::Single)\n    .with_expanded(vec![0]);",
            _ => "let grid = Md3DataGrid::new(columns, VecRowProvider::new(ids, rows))\n    .with_pagination(25, [10, 25, 50]);",
        };
        text.to_string()
    })
    .build()
}

const CITIES: [&str; 4] = ["Lima", "Oslo", "Rome", "Cairo"];

/// 100,000 rows × 50 columns; the text of each cell is computed on the spot.
struct WideRows;

impl RowProvider for WideRows {
    fn len(&self) -> usize {
        100_000
    }

    fn cell(&self, row: usize, column: &str) -> CellValue {
        let col = column.trim_start_matches('c').parse::<usize>().unwrap_or(0);
        CellValue::Text(format!("{}.{}", row + 1, col + 1))
    }
}

/// 1,000 rows with alternating height: 36 dp on even rows and 72 dp on odd rows.
struct VariableRows;

impl RowProvider for VariableRows {
    fn len(&self) -> usize {
        1_000
    }

    fn row_height_hint(&self, row: usize) -> Option<f32> {
        Some(if row.is_multiple_of(2) { 36.0 } else { 72.0 })
    }

    fn cell(&self, row: usize, column: &str) -> CellValue {
        match column {
            "id" => CellValue::Integer(row as i64 + 1),
            "name" => CellValue::Text(format!("Customer {}", row + 1)),
            "city" => CellValue::Text(CITIES[row % CITIES.len()].to_string()),
            _ => CellValue::Number(row as f64 * 1.5),
        }
    }
}

/// Wide grid: 50 columns of 120 dp; the column window mounts only the visible ones.
fn wide_grid_demo() -> Box<dyn Widget> {
    let columns: Vec<Column> = (0..50)
        .map(|i| {
            let title = if is_pt() {
                format!("Coluna {}", i + 1)
            } else {
                format!("Column {}", i + 1)
            };
            Column::new(format!("c{i}"), title).with_width(ColumnWidth::Fixed(120.0))
        })
        .collect();
    Box::new(
        Md3DataGrid::new(columns, WideRows)
            .with_label(if is_pt() {
                "Grade larga (50 × 100.000)"
            } else {
                "Wide grid (50 × 100,000)"
            })
            .with_height(360.0),
    )
}

/// Grid with variable row height (`RowHeight::Variable`).
fn variable_grid_demo() -> Box<dyn Widget> {
    let columns = vec![
        Column::new("id", tr("Code")).with_width(ColumnWidth::Fixed(110.0)),
        Column::new("name", tr("Name")),
        Column::new("city", tr("City")),
        Column::new("amount", tr("Amount ($)")).with_width(ColumnWidth::Fixed(150.0)),
    ];
    Box::new(
        Md3DataGrid::new(columns, VariableRows)
            .with_label(tr("Variable-height grid"))
            .with_row_height(RowHeight::Variable { estimate: 48.0 })
            .with_height(360.0),
    )
}

/// Content box of a section: an already built widget inside a column.
fn boxed(child: Box<dyn Widget>) -> FlexContainer {
    let mut body = column(0.0);
    body.add_child_box(child);
    body
}

/// One column with the data grid, the tree and the treegrid.
pub fn build_data_r9_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(tr(
        "Data: virtual list and grid, data grid with sorting and a pager, lazy tree and treegrid.",
    )));

    col.add_child(section(
        tr("List, virtual grid and data grid"),
        "",
        boxed(data_grid_demo()),
    ));

    col.add_child(section(
        tr("Advanced grid: pinned columns, resize, reorder and filters"),
        "",
        boxed(advanced_grid_demo()),
    ));

    col.add_child(section(
        tr("Wide grid: 50 columns and 100,000 rows; only the visible columns are mounted"),
        "",
        boxed(wide_grid_demo()),
    ));

    col.add_child(section(
        tr("Variable height: rows of 36 and 72 dp, measured when they enter the screen"),
        "",
        boxed(variable_grid_demo()),
    ));

    col.add_child(section(tr("Tree"), "", boxed(tree_demo())));

    col.add_child(section("Treegrid", "", boxed(treegrid_demo())));

    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_data_builds_every_component() -> Result<(), String> {
        for which in 0..DATA_COMPONENTS.len() {
            let mut root = match which {
                1 => advanced_grid_demo(),
                2 => wide_grid_demo(),
                3 => variable_grid_demo(),
                4 => tree_demo(),
                5 => treegrid_demo(),
                _ => data_grid_demo(),
            };
            let mut f = Frame::default();
            f.draw(&mut root);
            assert!(!f.boxes.is_empty(), "component {which} did not mount");
        }
        let mut root = build_data_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(!f.boxes.is_empty());
        Ok(())
    }
}
