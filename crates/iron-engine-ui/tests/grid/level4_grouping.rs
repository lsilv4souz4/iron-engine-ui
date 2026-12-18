//! Data grid level 4 — group by column (expandable group rows,
//! flattened like the tree), aggregations per group and in the fixed
//! footer, and CSV/TSV export (through the save dialog) that round-trips unchanged.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use crate::support::grid::grid_mut;
use crate::support::grid::grid_of;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::services::{FileDialogService, MockDialogResponse};
use iron_engine_ui::widgets::{
    parse_delimited, Aggregate, CellEditor, CellValue, Column, ColumnFilter, ColumnState,
    ColumnWidth, Md3DataGrid, PreparedGrouping, SortDirection, SortKey, VecRowProvider,
};
use md3_design::motion::CalendarDate;

const W: f32 = 900.0;
const H: f32 = 520.0;
const CITIES: [&str; 5] = ["Recife", "Belém", "Natal", "Manaus", "Curitiba"];
const KINDS: [&str; 3] = ["A", "B", "C"];

fn provider(rows: usize) -> VecRowProvider {
    let data = (0..rows)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64),
                CellValue::Text(CITIES[i % CITIES.len()].into()),
                CellValue::Text(KINDS[(i / 5) % 3].into()),
                CellValue::Number((i % 100) as f64 + 0.25),
                CellValue::Integer((i % 7) as i64),
                CellValue::Date(CalendarDate::new(
                    2024,
                    1 + (i % 12) as u8,
                    1 + (i % 28) as u8,
                )),
                CellValue::Bool(i % 2 == 0),
                CellValue::Text(format!("Nota \"{i}\"; com, separadores")),
            ]
        })
        .collect();
    VecRowProvider::new(
        [
            "id", "cidade", "tipo", "valor", "qtd", "data", "ativo", "nota",
        ],
        data,
    )
}

fn columns() -> Vec<Column> {
    vec![
        Column::new("id", "Código")
            .with_width(ColumnWidth::Fixed(90.0))
            .with_aggregate(Aggregate::Count),
        Column::new("cidade", "Cidade").with_width(ColumnWidth::Fixed(120.0)),
        Column::new("tipo", "Tipo").with_width(ColumnWidth::Fixed(80.0)),
        Column::new("valor", "Valor")
            .with_width(ColumnWidth::Fixed(110.0))
            .with_aggregate(Aggregate::Sum)
            .with_editor(CellEditor::Number),
        Column::new("qtd", "Qtd.")
            .with_width(ColumnWidth::Fixed(80.0))
            .with_aggregate(Aggregate::Max),
        Column::new("data", "Data")
            .with_width(ColumnWidth::Fixed(110.0))
            .with_aggregate(Aggregate::Min),
        Column::new("ativo", "Ativo").with_width(ColumnWidth::Fixed(80.0)),
        Column::new("nota", "Nota").with_width(ColumnWidth::Fixed(200.0)),
    ]
}

fn grid(rows: usize) -> Md3DataGrid {
    Md3DataGrid::new(columns(), provider(rows))
        .with_label("Vendas")
        .with_height(H)
}

#[test]
fn grouping_expands_and_aggregates() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(100).with_group_by(&["cidade"]));
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.group_count(), 5);
    assert_eq!(g.page_range(), 0..5, "groups start collapsed");
    // Groups in natural order (case-insensitive, accents by code point).
    let (label, level, expanded) = g.group_row(0).ok_or("group")?;
    assert_eq!(label, "Cidade: Belém (20)");
    assert_eq!((level, expanded), (0, false));
    assert_eq!(g.row_at(0), None, "a group row has no provider row");
    // Per-group aggregations.
    let sum: f64 = (0..100)
        .filter(|i| i % 5 == 1)
        .map(|i| (i % 100) as f64 + 0.25)
        .sum();
    assert_eq!(g.group_value(0, "valor"), Some(CellValue::Number(sum)));
    assert_eq!(g.group_value(0, "id"), Some(CellValue::Integer(20)));
    // Footer over all filtered rows.
    assert_eq!(g.footer_value("id"), Some(CellValue::Integer(100)));
    assert_eq!(g.footer_value("qtd"), Some(CellValue::Integer(6)));
    assert_eq!(
        g.footer_value("data"),
        Some(CellValue::Date(CalendarDate::new(2024, 1, 1)))
    );
    // Keyboard: Enter expands the focused group, Left collapses it.
    let id = root.id();
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::Enter.vk()), rect);
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.page_range(), 0..25);
    assert_eq!(g.row_at(1), Some(1), "Belém rows follow their group");
    let frame = Frame::draw(&mut root, W, H);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    let group = a11y
        .by_role(AccessibilityRole::Row)
        .into_iter()
        .find(|r| r.level == Some(1))
        .ok_or("group row node")?;
    assert_eq!(group.expanded, Some(true));
    let footer = a11y
        .by_role(AccessibilityRole::Row)
        .into_iter()
        .find(|r| r.label.as_deref().is_some_and(|l| l.starts_with("Totals:")))
        .ok_or("footer node")?;
    assert!(footer
        .label
        .as_deref()
        .is_some_and(|l| l.contains("Count of Código: 100")));
    // The footer is painted under the body.
    assert!(frame.text.iter().any(|t| t.text == "100"));
    root.dispatch_event_to_target(id, &key(KeyCode::ArrowLeft.vk()), rect);
    assert_eq!(grid_of(root.as_ref())?.page_range(), 0..5);
    // Two levels; editing a value updates the group and the footer.
    let g = grid_mut(&mut root)?;
    g.set_group_by(&["cidade", "tipo"]);
    assert_eq!(g.group_count(), 5 + 15);
    g.set_all_groups_expanded(true);
    assert_eq!(g.page_range().len(), 20 + 100);
    let (label, level, _) = g.group_row(1).ok_or("subgroup")?;
    assert_eq!((label.as_str(), level), ("Tipo: A (7)", 1));
    let before = g.footer_value("valor");
    g.focus_cell_at(3, 3);
    let report = g.paste_text("1000");
    assert_eq!(report.cells, 1);
    assert_ne!(g.footer_value("valor"), before);
    // The column state carries the grouping.
    let state = g.column_state();
    assert_eq!(state.group_by, vec!["cidade", "tipo"]);
    let back = ColumnState::decode(&state.encode()).map_err(|e| e.to_string())?;
    assert_eq!(back, state);
    assert_idle(root.as_mut(), rect)?;
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn csv_export_round_trips_through_the_save_dialog() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(500));
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root)?;
    g.set_filter(
        "cidade",
        Some(ColumnFilter::Values(
            ["Recife".to_string(), "Natal".to_string()].into(),
        )),
    );
    g.set_column_hidden("ativo", true);
    let csv = g.export_csv();
    assert!(csv.starts_with('\u{feff}'), "BOM for spreadsheets");
    assert_eq!(g.csv_delimiter(), ',', "en-US uses the decimal point");
    // Escape rules: quotes doubled, fields with separators quoted.
    assert!(csv.contains("\"Nota \"\"0\"\"; com, separadores\""));
    let rows = parse_delimited(&csv, ',');
    let header = rows.first().ok_or("header")?;
    assert_eq!(header.len(), 7);
    assert_eq!(header.first().map(String::as_str), Some("Código"));
    assert_eq!(rows.len() - 1, g.visible_row_count());
    let ids = g.visible_column_ids();
    for (v, line) in rows.iter().skip(1).enumerate() {
        let row = g.row_at(v).ok_or("row")?;
        for (c, field) in line.iter().enumerate() {
            let back = g.parse_value(&ids[c], field).map_err(|e| e.to_string())?;
            assert_eq!(back, g.cell_value(row, &ids[c]), "row {row}, {}", ids[c]);
        }
    }
    // TSV too.
    let tsv = g.export_delimited('\t');
    assert_eq!(parse_delimited(&tsv, '\t').len(), rows.len());

    // Through the (mocked) native save dialog: the file holds the same text.
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("r9_32_export.csv");
    let dialogs = FileDialogService::new_mocked(MockDialogResponse::Selected(path.clone()));
    let (tx, rx) = std::sync::mpsc::channel();
    g.export_csv_to_file(&dialogs, move |r| {
        let _ = tx.send(r);
    })
    .map_err(|e| e.to_string())?;
    let saved = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    assert_eq!(saved.as_deref(), Some(path.as_path()));
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    assert_eq!(text, csv);
    let _ = std::fs::remove_file(&path);
    // Cancel answers None.
    let dialogs = FileDialogService::new_mocked(MockDialogResponse::Canceled);
    let (tx, rx) = std::sync::mpsc::channel();
    g.export_csv_to_file(&dialogs, move |r| {
        let _ = tx.send(r);
    })
    .map_err(|e| e.to_string())?;
    assert_eq!(
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?,
        None
    );
    Ok(())
}

fn group_fifty_thousand() -> Result<u64, String> {
    let mut g = grid(50_000);
    g.set_group_by(&["cidade", "tipo"]);
    assert_eq!(g.group_count(), 20);
    assert_eq!(g.footer_value("id"), Some(CellValue::Integer(50_000)));
    Ok(g.last_group_micros())
}

/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
fn grouping_fifty_thousand_rows() -> Result<(), String> {
    let micros = group_fifty_thousand()?;
    eprintln!(
        "group 50 000 rows in {:.1} ms (debug)",
        micros as f64 / 1000.0
    );
    // Wall-clock bound only with IRON_TIME_BUDGETS; the group count
    // was already checked by `group_fifty_thousand`.
    if support::time_budgets() {
        assert!(micros < 3_000_000, "{micros} us");
    }
    Ok(())
}

/// `cargo test --release -p iron-engine-ui --test revision_9_grid_l4 -- --ignored`
#[test]
#[ignore = "measurement: run in release"]
fn grouping_fifty_thousand_rows_release() -> Result<(), String> {
    let best = (0..5)
        .map(|_| group_fifty_thousand())
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .min()
        .unwrap_or(u64::MAX);
    eprintln!(
        "group 50 000 rows in {:.2} ms (release)",
        best as f64 / 1000.0
    );
    assert!(best < 100_000, "{best} us >= 100 ms");
    Ok(())
}

#[test]
fn matrix_with_groups_and_footer() -> Result<(), String> {
    for case in matrix() {
        let mut theme = ThemeManager::default();
        theme.set_ui_metrics(case.metrics);
        let mut root: Box<dyn Widget> = Box::new(
            grid(2000)
                .with_group_by(&["tipo"])
                .with_pagination(50, [50]),
        );
        grid_mut(&mut root)?.set_all_groups_expanded(true);
        Frame::draw_with(&mut root, W, H, &theme);
        let frame = Frame::draw_with(&mut root, W, H, &theme);
        let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
        a11y.assert_tree_valid()?;
        assert!(
            frame.text.iter().any(|t| t.text.starts_with("Tipo: A")),
            "{case:?}"
        );
        let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
        assert_idle(root.as_mut(), rect)?;
    }
    Ok(())
}

/// Everything a grouping shows: group rows with their totals, the footer
/// and the rows in view order.
fn grouped_view(g: &Md3DataGrid) -> Vec<String> {
    let mut out = vec![format!("groups {}", g.group_count())];
    let ids = ["id", "valor", "qtd", "data"];
    let mut view = 0;
    while let Some((label, level, expanded)) = g.group_row(view) {
        let values: Vec<_> = ids.iter().map(|id| g.group_value(view, id)).collect();
        out.push(format!("{view} {label} {level} {expanded} {values:?}"));
        view += 1;
    }
    for id in ids {
        out.push(format!("{id} {:?}", g.footer_value(id)));
    }
    out.push(g.export_csv());
    out
}

#[test]
fn a_grouping_prepared_off_the_grid_is_installed_as_the_grid_would_group() {
    fn assert_send<T: Send>(_: &T) {}
    let by = ["cidade", "tipo"];
    let prepared = PreparedGrouping::compute(&columns(), &provider(2_000), &by);
    assert_send(&prepared);
    assert_eq!(prepared.group_count(), 20);
    let expected = grouped_view(&grid(2_000).with_group_by(&by));
    let g = grid(2_000).with_prepared_grouping(prepared);
    assert_eq!(g.prepared_grouping_installs(), 1, "the grid grouped again");
    assert_eq!(g.group_by(), vec!["cidade".to_string(), "tipo".to_string()]);
    assert_eq!(grouped_view(&g), expected);
}

#[test]
fn a_prepared_grouping_that_no_longer_matches_is_grouped_again() {
    let by = ["cidade"];
    let sort = vec![SortKey {
        column: "valor".into(),
        direction: SortDirection::Descending,
    }];
    let prepared = PreparedGrouping::compute(&columns(), &provider(300), &by);
    let expected = grouped_view(&grid(300).with_sort(sort.clone()).with_group_by(&by));
    let g = grid(300).with_sort(sort).with_prepared_grouping(prepared);
    assert_eq!(g.prepared_grouping_installs(), 0);
    assert_eq!(grouped_view(&g), expected);
    // Other rows than the prepared ones.
    let prepared = PreparedGrouping::compute(&columns(), &provider(299), &by);
    let g = grid(300).with_prepared_grouping(prepared);
    assert_eq!(g.prepared_grouping_installs(), 0);
    assert_eq!(
        grouped_view(&g),
        grouped_view(&grid(300).with_group_by(&by))
    );
}

#[test]
fn a_prepared_grouping_reads_columns_the_provider_names_otherwise() {
    // Provider ids match no column id: the grid reads them by position, and
    // so must the prepared grouping.
    let positional = || {
        let p = provider(500);
        let rows = (0..500)
            .map(|r| {
                [
                    "id", "cidade", "tipo", "valor", "qtd", "data", "ativo", "nota",
                ]
                .iter()
                .map(|c| iron_engine_ui::widgets::RowProvider::cell(&p, r, c))
                .collect()
            })
            .collect();
        VecRowProvider::new(["a", "b", "c", "d", "e", "f", "g", "h"], rows)
    };
    let by = ["cidade"];
    let prepared = PreparedGrouping::compute(&columns(), &positional(), &by);
    let g = Md3DataGrid::new(columns(), positional())
        .with_height(H)
        .with_prepared_grouping(prepared);
    assert_eq!(g.prepared_grouping_installs(), 1);
    let expected = Md3DataGrid::new(columns(), positional())
        .with_height(H)
        .with_group_by(&by);
    assert_eq!(grouped_view(&g), grouped_view(&expected));
    assert_eq!(g.group_count(), CITIES.len());
}

/// Group labels follow the interface strings of the layout: a grid grouped
/// before mounting (or with a prepared grouping) in an English app reads
/// "(empty)", not the "(vazio)" of a Portuguese layout, and nothing is grouped again.
#[test]
fn group_labels_follow_the_interface_locale() {
    use iron_engine_ui::css::values::CssContext;
    use iron_engine_ui::layout::LayoutEngine;
    use iron_engine_ui::locale::Locale;
    let rows = || {
        let data = (0..6)
            .map(|i| {
                let city = if i % 2 == 0 {
                    CellValue::Empty
                } else {
                    CellValue::Text("Natal".into())
                };
                vec![CellValue::Integer(i), city]
            })
            .collect();
        VecRowProvider::new(["id", "cidade"], data)
    };
    let cols = || {
        vec![
            Column::new("id", "Code").with_aggregate(Aggregate::Count),
            Column::new("cidade", "City"),
        ]
    };
    let english = CssContext::new(W, H).with_locale(Locale::EnUs);
    let labels = |g: &Md3DataGrid| {
        (0..2)
            .filter_map(|v| g.group_row(v).map(|(label, _, _)| label))
            .collect::<Vec<_>>()
    };
    let portuguese = CssContext::new(W, H).with_locale(Locale::PtBr);
    let mut grouped = Md3DataGrid::new(cols(), rows()).with_group_by(&["cidade"]);
    grouped.layout(&mut LayoutEngine::new(), &portuguese);
    let before = labels(&grouped);
    grouped.layout(&mut LayoutEngine::new(), &english);
    let after = labels(&grouped);
    assert!(before.iter().any(|l| l.contains("(vazio)")), "{before:?}");
    assert!(after.iter().any(|l| l.contains("(empty)")), "{after:?}");
    let prepared = PreparedGrouping::compute(&cols(), &rows(), &["cidade"]);
    let mut installed = Md3DataGrid::new(cols(), rows());
    installed.layout(&mut LayoutEngine::new(), &english);
    installed.set_prepared_grouping(prepared);
    assert_eq!(installed.prepared_grouping_installs(), 1);
    assert_eq!(labels(&installed), after);
}
