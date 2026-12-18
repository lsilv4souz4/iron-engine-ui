//! XLSX export of the grid (the sheet mirrors the CSV export: the
//! filtered and sorted rows, all pages, the visible columns in the grid's
//! order, titles in the first row) and the browser download of bytes.

use super::*;

impl Md3DataGrid {
    /// The rows the exports write: titles and the values of the filtered and
    /// sorted rows (all pages, no group rows), visible columns in order.
    pub fn export_sheet(&self) -> XlsxSheet {
        let data = self.data.borrow();
        let cols: Vec<&Column> = data
            .grid_cols
            .iter()
            .filter_map(|gc| data.columns.get((*gc)?))
            .collect();
        let header = cols.iter().map(|c| c.title.clone()).collect();
        let rows = data
            .order
            .iter()
            .map(|r| cols.iter().map(|c| data.provider.cell(*r, &c.id)).collect())
            .collect();
        let name = if self.label.is_empty() {
            self.strings.grid_xlsx_filter_name.to_owned()
        } else {
            self.label.clone()
        };
        XlsxSheet { name, header, rows }
    }

    /// The export as the bytes of an `.xlsx` file: header in bold and
    /// frozen, numbers as numbers, dates as dates.
    pub fn export_xlsx(&self) -> Vec<u8> {
        self.export_sheet().encode()
    }

    /// Suggested XLSX file name: the grid label or `dados.xlsx`.
    pub(super) fn xlsx_file_name(&self) -> String {
        crate::grid_common::export_file_name(&self.label, "xlsx")
    }

    /// Asks for the file through the native save dialog (without blocking
    /// the UI) and writes the XLSX. `on_done` runs on the dialog thread with
    /// the written path, `None` if the user canceled, or the error.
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
        crate::grid_common::save_export(
            dialogs,
            crate::grid_common::ExportFile {
                format: crate::grid_common::GridExportFormat::Xlsx,
                title: self.strings.grid_export_xlsx_dialog_title,
                filter_name: self.strings.grid_xlsx_filter_name,
                extension: "xlsx",
                file_name: self.xlsx_file_name(),
                bytes: self.export_xlsx(),
            },
            on_done,
        )
    }

    /// The "Export XLSX…" menu item: a browser download on the web, the
    /// save dialog elsewhere.
    pub(super) fn export_xlsx_command(&mut self) {
        let dialogs = iron_controls::widget_kit::services::FileDialogService::new();
        if cfg!(target_arch = "wasm32")
            && dialogs
                .download_bytes(
                    &self.xlsx_file_name(),
                    crate::grid_common::XLSX_MIME,
                    &self.export_xlsx(),
                )
                .is_ok()
        {
            return;
        }
        if let Err(e) = self.export_xlsx_to_file(&dialogs, self.export_reporter()) {
            self.report_error(GridError::Export(e));
        }
    }
}
