//! CSV and XLSX export of `Md3TreeGrid`, through the data grid's writers.

use super::*;
use crate::data_grid::XlsxSheet;

/// Spaces per level written before a label in the tree column of an export.
pub const EXPORT_INDENT: usize = 2;

impl Md3TreeGrid {
    /// The rows the exports write: the column titles, then the rows **as
    /// displayed** — the visible (flattened) rows, depth first, in the
    /// grid's sibling order, under the filters and the current expansion, of
    /// every page; a collapsed node's children are not written. The tree
    /// column holds the label indented by [`EXPORT_INDENT`] spaces per level
    /// below the roots (the hierarchy stays readable without an extra
    /// column); the other columns hold the provider's values.
    pub fn export_sheet(&self) -> XlsxSheet {
        let s = self.shared.borrow();
        let cols = self.cols.borrow();
        let header = cols.columns.iter().map(|c| c.title.clone()).collect();
        let rows = s
            .rows
            .iter()
            .map(|row| {
                cols.columns
                    .iter()
                    .enumerate()
                    .map(|(c, column)| {
                        if c == cols.tree {
                            let indent = " "
                                .repeat(row.level.saturating_sub(1).saturating_mul(EXPORT_INDENT));
                            CellValue::Text(format!("{indent}{}", s.provider.label(row.id)))
                        } else {
                            s.provider.cell(row.id, &column.id)
                        }
                    })
                    .collect()
            })
            .collect();
        XlsxSheet {
            name: self.label.clone(),
            header,
            rows,
        }
    }

    /// CSV field separator in the locale: `;` when the comma is the
    /// decimal separator, otherwise `,` (as the data grid).
    pub fn csv_delimiter(&self) -> char {
        crate::grid_common::csv_delimiter(self.cols.borrow().locale)
    }

    /// The rows of [`export_sheet`](Self::export_sheet) as delimited text,
    /// values in the edit text (as the data grid's export).
    pub fn export_delimited(&self, delimiter: char) -> String {
        let sheet = self.export_sheet();
        let cols = self.cols.borrow();
        crate::grid_common::delimited_text(&sheet, delimiter, cols.locale, &cols.calendar)
    }

    /// CSV with UTF-8 BOM and the locale separator (see
    /// [`csv_delimiter`](Self::csv_delimiter)).
    pub fn export_csv(&self) -> String {
        let sheet = self.export_sheet();
        let cols = self.cols.borrow();
        crate::grid_common::csv_text(&sheet, cols.locale, &cols.calendar)
    }

    /// The rows of [`export_sheet`](Self::export_sheet) as the bytes of an
    /// `.xlsx` file: header in bold and frozen, numbers as numbers, dates
    /// as dates.
    pub fn export_xlsx(&self) -> Vec<u8> {
        self.export_sheet().encode()
    }

    /// Asks for the file through the native save dialog (without blocking
    /// the UI) and writes the CSV. `on_done` runs on the dialog thread with
    /// the written path, `None` if the user canceled, or the error.
    pub fn export_csv_to_file<F>(
        &self,
        dialogs: &iron_controls::widget_kit::services::FileDialogService,
        on_done: F,
    ) -> Result<(), crate::grid_common::GridExportError>
    where
        F: FnOnce(Result<Option<std::path::PathBuf>, crate::grid_common::GridExportError>)
            + Send
            + 'static,
    {
        let strings = UiStrings::of(self.cols.borrow().locale);
        crate::grid_common::save_export(
            dialogs,
            crate::grid_common::ExportFile {
                format: crate::grid_common::GridExportFormat::Csv,
                title: strings.grid_export_dialog_title,
                filter_name: strings.grid_csv_filter_name,
                extension: "csv",
                file_name: crate::grid_common::export_file_name(&self.label, "csv"),
                bytes: self.export_csv().into_bytes(),
            },
            on_done,
        )
    }

    /// Asks for the file through the native save dialog (without blocking
    /// the UI) and writes the XLSX. `on_done` as in
    /// [`export_csv_to_file`](Self::export_csv_to_file).
    pub fn export_xlsx_to_file<F>(
        &self,
        dialogs: &iron_controls::widget_kit::services::FileDialogService,
        on_done: F,
    ) -> Result<(), crate::grid_common::GridExportError>
    where
        F: FnOnce(Result<Option<std::path::PathBuf>, crate::grid_common::GridExportError>)
            + Send
            + 'static,
    {
        let strings = UiStrings::of(self.cols.borrow().locale);
        crate::grid_common::save_export(
            dialogs,
            crate::grid_common::ExportFile {
                format: crate::grid_common::GridExportFormat::Xlsx,
                title: strings.grid_export_xlsx_dialog_title,
                filter_name: strings.grid_xlsx_filter_name,
                extension: "xlsx",
                file_name: crate::grid_common::export_file_name(&self.label, "xlsx"),
                bytes: self.export_xlsx(),
            },
            on_done,
        )
    }
}
