//! Treegrid (`Md3TreeGrid`). A construction budget where the "Item" column
//! expands as a tree and the cost and owner columns are grid cells; sorting
//! applies within each group of siblings. A second example navigates by
//! rows (the APG row mode) with tri-state checkboxes.

use crate::demos::common::{page, wrap_row};
use crate::i18n::tr;
use crate::presentation::{Label, Observed};
use crate::template::{column, GAP_INLINE};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::layout::AlignItems;
use iron_engine_ui::prelude::{ButtonVariant, Md3Button, Md3TextField, Signal};
use iron_engine_ui::widgets::data_grid::{CellAlign, Column, ColumnWidth};
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{TreeNode, TreeSelection, VecTreeProvider};
use iron_engine_ui::widgets::{CellEditor, CellValue, ColumnFilter, TextMatch};
use md3_icons::Md3IconPaths;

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
    col.add_child(filter_edit_export());
    Box::new(col)
}

/// Third example: a filter on the Item column, an editable Owner column
/// and CSV export of the rows as shown.
fn filter_edit_export() -> FlexContainer {
    let mut part = column(GAP_INLINE);
    part.add_child(Label::new(tr(
        "Filter, edit and export: type to filter (matches keep their ancestors), Enter or F2 edits an owner, the button exports the rows shown",
    )));
    let status = Label::new(tr("Edit an owner or export the rows."));
    let query = Signal::new(String::new());
    let export = Signal::new(0u32);

    let mut bar = wrap_row(12.0);
    bar.style.align_items = Some(AlignItems::Center);
    bar.add_child(
        Md3TextField::new(tr("Filter items"))
            .with_leading_icon(Md3IconPaths::SEARCH)
            .with_value(query),
    );
    bar.add_child(
        Md3Button::new(tr("Export CSV"), ButtonVariant::Tonal)
            .with_on_click(move || export.set(export.get_untracked().wrapping_add(1))),
    );
    part.add_child(bar);

    let mut columns = columns();
    if let Some(owner) = columns.iter_mut().find(|c| c.id == "owner") {
        *owner = owner.clone().with_editor(CellEditor::Text);
    }
    let edited = status.signal();
    let exported = status.signal();
    let grid = Md3TreeGrid::new(columns, "name", budget())
        .with_label(tr("Budget with filter"))
        .with_expanded(vec![0])
        .with_height(320.0)
        .with_on_cell_edit(move |edits| {
            if let Some(edit) = edits.last() {
                let text = |v: &CellValue| match v {
                    CellValue::Text(t) => t.clone(),
                    other => format!("{other:?}"),
                };
                edited.set(format!(
                    "{}: {} → {}",
                    tr("Owner"),
                    text(&edit.old),
                    text(&edit.new)
                ));
            }
        });
    part.add_child(
        Observed::new(grid, |_| {})
            .with_layout_input(
                move || query.get(),
                |grid: &mut Md3TreeGrid, text: String| {
                    let filter = (!text.trim().is_empty()).then(|| ColumnFilter::Text {
                        mode: TextMatch::Contains,
                        value: text.trim().to_owned(),
                    });
                    grid.set_filter("name", filter);
                },
            )
            .with_layout_input(
                move || export.get(),
                move |grid: &mut Md3TreeGrid, clicks: u32| {
                    if clicks == 0 {
                        return;
                    }
                    let csv = grid.export_csv();
                    let rows = csv.lines().count().saturating_sub(1);
                    exported.set(format!("{}: {rows}", tr("CSV rows exported")));
                },
            ),
    );
    part.add_child(status);
    part
}
