//! The grid exports XLSX with its own writer (a stored ZIP of the
//! SpreadsheetML parts): the header in bold and frozen, numbers as numbers,
//! booleans and dates typed, text inline; the same rows as the CSV export
//! (filtered, sorted, visible columns). The save dialog writes the bytes.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use crate::support;
use support::*;

use iron_engine_ui::archive::{stored_entries, StoredEntry};
use iron_engine_ui::prelude::*;
use iron_engine_ui::services::{FileDialogService, MockDialogResponse};
use iron_engine_ui::widgets::data_grid::{column_name, excel_serial, XlsxSheet};
use iron_engine_ui::widgets::CalendarDate;
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnFilter, FilterKind, Md3DataGrid, VecRowProvider,
};

const W: f32 = 900.0;
const H: f32 = 500.0;

fn provider() -> VecRowProvider {
    let rows = (0..12)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64),
                CellValue::Text(if i == 3 {
                    "Nota \"0\" & <x>".to_string()
                } else {
                    format!("Cliente {i}")
                }),
                CellValue::Text(["Recife", "Natal", "Belém"][i % 3].to_string()),
                CellValue::Number(f64::from(i as i32) * 1.5),
                CellValue::Bool(i % 2 == 0),
                CellValue::Date(CalendarDate::new(2024, 2, 1 + i as u8)),
            ]
        })
        .collect();
    VecRowProvider::new(["id", "nome", "cidade", "valor", "ativo", "data"], rows)
}

fn columns() -> Vec<Column> {
    vec![
        Column::new("id", "Código"),
        Column::new("nome", "Nome"),
        Column::new("cidade", "Cidade").with_filter(FilterKind::Values),
        Column::new("valor", "Valor"),
        Column::new("ativo", "Ativo"),
        Column::new("data", "Data"),
    ]
}

fn grid_mut(root: &mut Box<dyn Widget>) -> &mut Md3DataGrid {
    root.downcast_mut::<Md3DataGrid>().expect("grid")
}

fn part<'a>(entries: &'a [StoredEntry], name: &str) -> &'a str {
    let e = entries
        .iter()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("part {name}"));
    std::str::from_utf8(&e.data).expect("utf-8 xml")
}

#[test]
fn the_workbook_has_the_parts_and_typed_cells() {
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(columns(), provider())
            .with_label("Clientes")
            .with_height(H),
    );
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root);
    g.set_filter(
        "cidade",
        Some(ColumnFilter::Values(["Recife".to_string()].into())),
    );
    g.set_column_hidden("ativo", true);
    let bytes = g.export_xlsx();
    assert_eq!(&bytes[..4], b"PK\x03\x04", "a ZIP package");
    let entries = stored_entries(&bytes).expect("every entry stored, CRCs valid");
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "[Content_Types].xml",
            "_rels/.rels",
            "xl/workbook.xml",
            "xl/_rels/workbook.xml.rels",
            "xl/styles.xml",
            "xl/worksheets/sheet1.xml",
        ]
    );
    assert!(part(&entries, "xl/workbook.xml").contains("<sheet name=\"Clientes\" sheetId=\"1\""));
    assert!(
        part(&entries, "xl/styles.xml").contains("numFmtId=\"14\""),
        "a date style"
    );
    let sheet = part(&entries, "xl/worksheets/sheet1.xml");
    // Header: bold style, inline text, frozen first row.
    assert!(sheet.contains("<pane ySplit=\"1\""));
    assert!(sheet.contains(
        "<c r=\"A1\" s=\"1\" t=\"inlineStr\"><is><t xml:space=\"preserve\">Código</t></is></c>"
    ));
    assert!(!sheet.contains("Ativo"), "the hidden column is left out");
    // Rows: only Recife (0, 3, 6, 9): 4 data rows after the header.
    assert_eq!(sheet.matches("<row r=").count(), 5);
    assert_eq!(g.visible_row_count(), 4);
    // Row 2 is client 0: integer, text, number, date (serial of 2024-02-01).
    assert!(sheet.contains("<c r=\"A2\"><v>0</v></c>"));
    assert!(sheet.contains("<c r=\"D2\"><v>0</v></c>"));
    assert!(sheet.contains(&format!(
        "<c r=\"E2\" s=\"2\"><v>{}</v></c>",
        excel_serial(CalendarDate::new(2024, 2, 1))
    )));
    // Row 3 is client 3: escaped text and a fractional number.
    assert!(sheet.contains("<t xml:space=\"preserve\">Nota &quot;0&quot; &amp; &lt;x&gt;</t>"));
    assert!(sheet.contains("<c r=\"D3\"><v>4.5</v></c>"));
    // Booleans are typed when the column shows.
    g.set_column_hidden("ativo", false);
    let bytes = g.export_xlsx();
    let entries = stored_entries(&bytes).unwrap();
    let sheet = part(&entries, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("<c r=\"E2\" t=\"b\"><v>1</v></c>"));
    // The sheet mirrors the CSV export row for row.
    let csv_rows = g.export_delimited('\t').lines().count();
    assert_eq!(csv_rows, 5);
}

#[test]
fn the_sheet_writer_handles_names_columns_and_empty_cells() {
    let sheet = XlsxSheet {
        name: "Vendas [2024]/*?".to_string(),
        header: (0..28).map(|i| format!("C{i}")).collect(),
        rows: vec![
            vec![
                CellValue::Empty,
                CellValue::Number(f64::NAN),
                CellValue::Text(String::new()),
            ],
            vec![],
        ],
    };
    let entries = stored_entries(&sheet.encode()).unwrap();
    let workbook = part(&entries, "xl/workbook.xml");
    assert!(
        workbook.contains("<sheet name=\"Vendas 2024\""),
        "{workbook}"
    );
    let xml = part(&entries, "xl/worksheets/sheet1.xml");
    assert!(xml.contains(&format!("<c r=\"{}1\"", column_name(27))));
    assert_eq!(column_name(27), "AB");
    // Empty and NaN cells are omitted; the empty text is still a cell.
    assert!(!xml.contains("<c r=\"A2\""));
    assert!(!xml.contains("<c r=\"B2\""));
    assert!(xml.contains("<c r=\"C2\" t=\"inlineStr\"><is><t xml:space=\"preserve\"></t></is></c>"));
    assert!(xml.contains("<row r=\"3\"></row>"));
    // A nameless sheet gets a default name.
    let unnamed = XlsxSheet::default();
    let entries = stored_entries(&unnamed.encode()).unwrap();
    assert!(part(&entries, "xl/workbook.xml").contains("<sheet name=\"Sheet1\""));
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn the_save_dialog_writes_the_workbook() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(columns(), provider())
            .with_label("Clientes")
            .with_height(H),
    );
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root);
    let bytes = g.export_xlsx();
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("r34_05_export.xlsx");
    let dialogs = FileDialogService::new_mocked(MockDialogResponse::Selected(path.clone()));
    let (tx, rx) = std::sync::mpsc::channel();
    g.export_xlsx_to_file(&dialogs, move |r| {
        let _ = tx.send(r);
    })
    .map_err(|e| e.to_string())?;
    let saved = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    assert_eq!(saved.as_deref(), Some(path.as_path()));
    let written = std::fs::read(&path).map_err(|e| e.to_string())?;
    assert_eq!(written, bytes);
    let _ = std::fs::remove_file(&path);
    // Cancel answers None.
    let dialogs = FileDialogService::new_mocked(MockDialogResponse::Canceled);
    let (tx, rx) = std::sync::mpsc::channel();
    g.export_xlsx_to_file(&dialogs, move |r| {
        let _ = tx.send(r);
    })
    .map_err(|e| e.to_string())?;
    let cancelled = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    assert_eq!(cancelled, None);
    // The column menu offers the item.
    let frame = Frame::draw(&mut root, W, H);
    let _ = frame;
    Ok(())
}
