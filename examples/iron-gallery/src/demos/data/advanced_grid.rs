//! Advanced data grid: columns pinned to the left and to the right with the
//! middle strip scrolling horizontally, resize and reorder from the header,
//! column menu, popover filters and a quick filter row. It only composes
//! public library APIs; the page opens at rest.

use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::design::motion::CalendarDate;
use iron_engine_ui::widgets::{
    Aggregate, CellEditor, CellValue, Column, ColumnPin, ColumnWidth, FilterKind, ListSelection,
    Md3DataGrid, Md3Deferred, PreparedGrouping, VecRowProvider,
};

use crate::i18n::tr;
use crate::presentation::Label;

const PRODUCTS: [&str; 6] = [
    "Notebook",
    "Pen",
    "Backpack",
    "Ruler",
    "Pencil case",
    "Planner",
];
const REGIONS: [&str; 5] = ["North", "Northeast", "Central-West", "Southeast", "South"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn units(i: usize, m: usize) -> i64 {
    (((i as u64 + 7) * (m as u64 + 3)).wrapping_mul(2_654_435_761) % 500) as i64
}

fn sales(rows: usize) -> VecRowProvider {
    let mut ids = vec![
        "order".to_string(),
        "product".into(),
        "region".into(),
        "date".into(),
    ];
    ids.extend(MONTHS.iter().map(|m| (*m).to_string()));
    ids.push("total".into());
    let data = (0..rows)
        .map(|i| {
            let mut row = vec![
                CellValue::Integer(10_000 + i as i64),
                CellValue::Text(PRODUCTS[i % PRODUCTS.len()].into()),
                CellValue::Text(REGIONS[(i / 3) % REGIONS.len()].into()),
                CellValue::Date(CalendarDate::new(
                    2024 + (i % 2) as i32,
                    1 + (i % 12) as u8,
                    1 + (i % 28) as u8,
                )),
            ];
            let months: Vec<i64> = (0..MONTHS.len()).map(|m| units(i, m)).collect();
            let total: i64 = months.iter().sum();
            row.extend(months.into_iter().map(CellValue::Integer));
            row.push(CellValue::Number(total as f64 * 12.5));
            row
        })
        .collect();
    VecRowProvider::new(ids, data)
}

fn columns() -> Vec<Column> {
    let mut cols = vec![
        Column::new("order", tr("Order"))
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(110.0))
            .with_pin(ColumnPin::Left)
            .with_aggregate(Aggregate::Count)
            .with_filter(FilterKind::Number),
        Column::new("product", tr("Product"))
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(150.0))
            .with_filter(FilterKind::Text)
            .with_editor(CellEditor::Select(
                PRODUCTS.iter().map(|p| (*p).to_string()).collect(),
            )),
        Column::new("region", tr("Region"))
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(150.0))
            .with_filter(FilterKind::Values)
            .with_editor(CellEditor::Text)
            .with_validator(|v| match v {
                CellValue::Text(t) if !t.trim().is_empty() => Ok(()),
                _ => Err(tr("The region is required").into()),
            }),
        Column::new("date", tr("Date"))
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(130.0))
            .with_filter(FilterKind::Date)
            .with_editor(CellEditor::Date),
    ];
    cols.extend(MONTHS.iter().map(|m| {
        Column::new(*m, tr(m))
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(88.0))
            .with_min_width(64.0)
            .with_editor(CellEditor::Integer)
            .with_aggregate(Aggregate::Sum)
            .with_validator(|v| match v {
                CellValue::Integer(n) if *n < 0 => Err(tr("Negative quantity").into()),
                _ => Ok(()),
            })
    }));
    cols.push(
        Column::new("total", tr("Total ($)"))
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(150.0))
            .with_pin(ColumnPin::Right)
            .with_aggregate(Aggregate::Sum)
            .with_filter(FilterKind::Number),
    );
    cols
}

/// Sales grid with pinned columns, filters and a column menu.
pub fn advanced_grid_demo() -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(12.0);
    col.style = col.style.with_padding_all(16.0);
    col.add_child(Label::new(
        tr("Order and Total stay pinned; the months scroll (Shift+wheel or the bar). Drag the header edge to resize (Shift+arrows on the keyboard) and the header to reorder (Ctrl+Shift+arrows). The ⋮ button (or Alt+Down) opens the column menu: filter, pin, hide. Product, Region, Date and the months edit with Enter or F2 (Esc cancels, Tab moves on); Shift+arrows or dragging select a range; Ctrl+C, Ctrl+X, Ctrl+V as TSV, Ctrl+D fills down, Ctrl+Z and Ctrl+Y undo and redo. Rows come grouped by Region (Enter, click or Right/Left expand and collapse), with sums per group and in the pinned footer; the column menu groups, ungroups and exports CSV through the save dialog."),
    ));
    // The 20 000 rows are generated, then grouped, in two jobs of the compute
    // executor (on the web each one is a turn of its own, under the 16 ms
    // limit); the grid mounts with them in a later frame and installs the
    // grouping without redoing it on the UI thread.
    col.add_child(
        Md3Deferred::background(
            || sales(20_000),
            |rows| {
                Box::new(
                    Md3Deferred::background(
                        move || {
                            let grouping = PreparedGrouping::compute(&columns(), &rows, GROUP_BY);
                            (rows, grouping)
                        },
                        |(rows, grouping)| Box::new(sales_grid(rows, grouping)) as Box<dyn Widget>,
                    )
                    .with_placeholder_height(GRID_HEIGHT),
                ) as Box<dyn Widget>
            },
        )
        .with_placeholder_height(GRID_HEIGHT)
        .with_staggered(true),
    );
    Box::new(col)
}

const GRID_HEIGHT: f32 = 560.0;

/// Columns the grid groups by.
const GROUP_BY: &[&str] = &["region"];

/// The sales grid over the given rows, grouped as `grouping`.
fn sales_grid(rows: VecRowProvider, grouping: PreparedGrouping) -> Md3DataGrid {
    Md3DataGrid::new(columns(), rows)
        .with_label(tr("Sales"))
        .with_selection(ListSelection::Multi)
        .with_column_menu(true)
        .with_quick_filter(true)
        .with_pagination(50, [25, 50, 100])
        .with_prepared_grouping(grouping)
        .with_height(GRID_HEIGHT)
}
