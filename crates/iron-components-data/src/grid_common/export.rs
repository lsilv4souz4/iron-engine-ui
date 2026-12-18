//! The export both grids write: one [`XlsxSheet`] (titles and values) is
//! the source of the CSV text and of the XLSX bytes, and one save path asks
//! for the file.

use iron_engine_core::locale::{fill, CalendarLocale, Locale, UiStrings};

use crate::data_grid::XlsxSheet;
use crate::data_grid_model::{cell_edit_text, to_delimited};

/// MIME type of an `.xlsx` file.
pub(crate) const XLSX_MIME: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

/// CSV field separator in the locale: `;` when the comma is the decimal
/// separator (as spreadsheets expect), otherwise `,`.
pub(crate) fn csv_delimiter(locale: Locale) -> char {
    if locale.number_symbols().decimal == ',' {
        ';'
    } else {
        ','
    }
}

/// The sheet as delimited text: the titles in the first line, then each
/// row with its values in the edit text (which reads back losslessly).
pub(crate) fn delimited_text(
    sheet: &XlsxSheet,
    delimiter: char,
    locale: Locale,
    calendar: &CalendarLocale,
) -> String {
    let mut lines = Vec::with_capacity(sheet.rows.len() + 1);
    lines.push(sheet.header.clone());
    for row in &sheet.rows {
        lines.push(
            row.iter()
                .map(|v| cell_edit_text(v, locale, calendar))
                .collect(),
        );
    }
    to_delimited(&lines, delimiter)
}

/// CSV with UTF-8 BOM and the locale separator ([`csv_delimiter`]).
pub(crate) fn csv_text(sheet: &XlsxSheet, locale: Locale, calendar: &CalendarLocale) -> String {
    format!(
        "\u{feff}{}",
        delimited_text(sheet, csv_delimiter(locale), locale, calendar)
    )
}

/// Suggested file name: the grid label or `dados`, with `extension`.
pub(crate) fn export_file_name(label: &str, extension: &str) -> String {
    if label.is_empty() {
        format!("dados.{extension}")
    } else {
        format!("{label}.{extension}")
    }
}

/// What the save dialog shows and writes.
pub(crate) struct ExportFile<'a> {
    /// The format written.
    pub(crate) format: GridExportFormat,
    /// Dialog title.
    pub(crate) title: &'a str,
    /// Name of the file type filter.
    pub(crate) filter_name: &'a str,
    /// Extension of the filter (without the dot).
    pub(crate) extension: &'a str,
    /// Suggested file name.
    pub(crate) file_name: String,
    /// The bytes to write.
    pub(crate) bytes: Vec<u8>,
}

/// The file format of a grid export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GridExportFormat {
    /// Comma (or semicolon) separated values.
    Csv,
    /// Office Open XML spreadsheet.
    Xlsx,
}

impl std::fmt::Display for GridExportFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Csv => "CSV",
            Self::Xlsx => "XLSX",
        })
    }
}

/// Why a grid export to a file failed: the `export_csv_to_file` and
/// `export_xlsx_to_file` of [`Md3DataGrid`](crate::data_grid::Md3DataGrid)
/// and [`Md3TreeGrid`](crate::tree_grid::Md3TreeGrid), and the result
/// their `on_done` receives. The underlying error is the
/// [`source`](std::error::Error::source).
///
/// Clones share the source. Two errors are equal when the variant, format,
/// path and source text match.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum GridExportError {
    /// The save dialog could not open or failed (on the web the dialogs
    /// answer "unsupported").
    Dialog {
        /// The format being exported.
        format: GridExportFormat,
        /// The dialog service error.
        source: std::sync::Arc<iron_controls::widget_kit::services::ServiceError>,
    },
    /// Writing the chosen file failed.
    Io {
        /// The format being exported.
        format: GridExportFormat,
        /// The file the user chose.
        path: std::path::PathBuf,
        /// The write error.
        source: std::sync::Arc<std::io::Error>,
    },
}

impl GridExportError {
    /// The format being exported.
    pub fn format(&self) -> GridExportFormat {
        match self {
            Self::Dialog { format, .. } | Self::Io { format, .. } => *format,
        }
    }
}

impl GridExportError {
    /// Message in the requested language (`grid_export_*_template` keys of
    /// `UiStrings`); the dialog error is in the same language, the write
    /// error is the system's text.
    pub fn to_string_in(&self, locale: Locale) -> String {
        let strings = UiStrings::of(locale);
        match self {
            Self::Dialog { format, source } => fill(
                strings.grid_export_dialog_template,
                &[
                    format.to_string().as_str(),
                    source.to_string_in(locale).as_str(),
                ],
            ),
            Self::Io {
                format,
                path,
                source,
            } => fill(
                strings.grid_export_write_template,
                &[
                    format.to_string().as_str(),
                    path.display().to_string().as_str(),
                    source.to_string().as_str(),
                ],
            ),
        }
    }
}

impl std::fmt::Display for GridExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for GridExportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Dialog { source, .. } => Some(source.as_ref()),
            Self::Io { source, .. } => Some(source.as_ref()),
        }
    }
}

impl PartialEq for GridExportError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Dialog { format, source },
                Self::Dialog {
                    format: other_format,
                    source: other_source,
                },
            ) => format == other_format && source.to_string() == other_source.to_string(),
            (
                Self::Io {
                    format,
                    path,
                    source,
                },
                Self::Io {
                    format: other_format,
                    path: other_path,
                    source: other_source,
                },
            ) => {
                format == other_format
                    && path == other_path
                    && source.kind() == other_source.kind()
                    && source.to_string() == other_source.to_string()
            }
            _ => false,
        }
    }
}

impl Eq for GridExportError {}

/// Asks for the file through the native save dialog (without blocking the
/// UI) and writes the bytes. `on_done` runs on the dialog thread with the
/// written path, `None` if the user canceled, or the error.
pub(crate) fn save_export<F>(
    dialogs: &iron_controls::widget_kit::services::FileDialogService,
    file: ExportFile<'_>,
    on_done: F,
) -> Result<(), GridExportError>
where
    F: FnOnce(Result<Option<std::path::PathBuf>, GridExportError>) + Send + 'static,
{
    let options = iron_controls::widget_kit::services::FileDialogOptions::new(file.title)
        .with_file_name(file.file_name)
        .with_filter(iron_controls::widget_kit::services::FileFilter::new(
            file.filter_name,
            [file.extension],
        ));
    let format = file.format;
    let dialog_error = move |e| GridExportError::Dialog {
        format,
        source: std::sync::Arc::new(e),
    };
    let bytes = file.bytes;
    dialogs
        .save_file_async(options, move |result| {
            on_done(match result {
                Ok(Some(path)) => match std::fs::write(&path, &bytes) {
                    Ok(()) => Ok(Some(path)),
                    Err(e) => Err(GridExportError::Io {
                        format,
                        path,
                        source: std::sync::Arc::new(e),
                    }),
                },
                Ok(None) => Ok(None),
                Err(e) => Err(dialog_error(e)),
            });
        })
        .map_err(dialog_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_grid::CellValue;

    #[test]
    fn csv_comes_from_the_sheet_values_in_edit_text() {
        let sheet = XlsxSheet {
            name: "x".to_owned(),
            header: vec!["Item".to_owned(), "Cost".to_owned()],
            rows: vec![
                vec![CellValue::Text("a, b".to_owned()), CellValue::Number(1.5)],
                vec![CellValue::Empty, CellValue::Integer(2)],
            ],
        };
        let calendar = CalendarLocale::for_locale(Locale::EnUs);
        assert_eq!(
            csv_text(&sheet, Locale::EnUs, &calendar),
            "\u{feff}Item,Cost\r\n\"a, b\",1.5\r\n,2\r\n"
        );
        assert_eq!(csv_delimiter(Locale::PtBr), ';');
        assert_eq!(export_file_name("", "csv"), "dados.csv");
        assert_eq!(export_file_name("Plan", "xlsx"), "Plan.xlsx");
    }

    #[test]
    fn grid_export_error_names_the_format_and_keeps_the_source() {
        use iron_controls::widget_kit::services::ServiceError;
        use std::error::Error as _;
        let io = GridExportError::Io {
            format: GridExportFormat::Csv,
            path: std::path::PathBuf::from("out.csv"),
            source: std::sync::Arc::new(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "denied",
            )),
        };
        assert!(matches!(io, GridExportError::Io { .. }));
        assert_eq!(io.format(), GridExportFormat::Csv);
        assert_eq!(
            io.to_string(),
            "CSV export: could not write out.csv: denied"
        );
        assert_eq!(
            io.source().map(ToString::to_string).as_deref(),
            Some("denied")
        );
        assert_eq!(io.clone(), io);

        let dialog = GridExportError::Dialog {
            format: GridExportFormat::Xlsx,
            source: std::sync::Arc::new(ServiceError::FileDialog("gone".into())),
        };
        assert!(matches!(dialog, GridExportError::Dialog { .. }));
        assert_eq!(dialog.format(), GridExportFormat::Xlsx);
        let source = ServiceError::FileDialog("gone".into()).to_string();
        assert_eq!(
            dialog.to_string(),
            format!("XLSX export: save dialog failed: {source}")
        );
        assert!(dialog.source().is_some());
        assert_ne!(dialog, io);
    }
}
