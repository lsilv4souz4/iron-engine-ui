//! The grids of a data page (50 × 100,000 with column window
//! and `RowHeight::Variable`) settle and go idle — no tick, layout or
//! semantics in the following frames, also with the cursor resting over them.
use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnWidth, Md3DataGrid, RowHeight, RowProvider,
};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const W: u32 = 800;
const H: u32 = 600;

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
            "nome" => CellValue::Text(format!("Cliente {}", row + 1)),
            _ => CellValue::Number(row as f64 * 1.5),
        }
    }
}

fn wide_grid() -> Md3DataGrid {
    let columns: Vec<Column> = (0..50)
        .map(|i| {
            Column::new(format!("c{i}"), format!("Coluna {}", i + 1))
                .with_width(ColumnWidth::Fixed(120.0))
        })
        .collect();
    Md3DataGrid::new(columns, WideRows)
        .with_label("Grade larga")
        .with_height(360.0)
}

fn variable_grid() -> Md3DataGrid {
    let columns = vec![
        Column::new("id", "Código").with_width(ColumnWidth::Fixed(110.0)),
        Column::new("nome", "Nome"),
        Column::new("cidade", "Cidade"),
        Column::new("valor", "Valor (R$)").with_width(ColumnWidth::Fixed(150.0)),
    ];
    Md3DataGrid::new(columns, VariableRows)
        .with_label("Grid with variable height")
        .with_row_height(RowHeight::Variable { estimate: 48.0 })
        .with_height(360.0)
}

/// Frames until nothing animates anymore (cap of 600).
fn settle(app: &mut WinitApp, now: &mut Instant) {
    for _ in 0..600 {
        assert!(app.build_main_scene(W, H), "layout rejected");
        *now += Duration::from_millis(16);
        if !app.step_frame_with_now(*now).1 {
            break;
        }
    }
    assert!(app.build_main_scene(W, H), "layout rejected");
}

fn assert_settles_idle(root: impl Widget + 'static, what: &str, hover: &[(f32, f32)]) {
    let diagnostics = UiDiagnostics::new(64);
    let mut app = WinitApp::new("Repouso", W, H)
        .with_diagnostics(diagnostics.clone())
        .with_root(root);
    let mut now = Instant::now();
    settle(&mut app, &mut now);
    // Cursor resting over the grid, like a real mouse.
    for &(x, y) in hover {
        app.pointer_moved(LogicalPoint::new(x, y));
        settle(&mut app, &mut now);
    }
    let settled = diagnostics.frame_counters();
    for _ in 0..120 {
        now += Duration::from_millis(16);
        assert!(!app.step_frame_with_now(now).1, "{what}: kept animating");
    }
    assert_eq!(
        diagnostics.frame_counters().since(settled).work.performed(),
        WorkCounters::default(),
        "{what}: a settled grid must not tick, lay out or rebuild semantics"
    );
}

const HOVER: [(f32, f32); 4] = [(60.0, 120.0), (300.0, 200.0), (500.0, 300.0), (700.0, 20.0)];

#[test]
fn wide_grid_with_column_window_settles_idle() {
    assert_settles_idle(wide_grid(), "grade larga", &[]);
}

#[test]
fn variable_height_grid_settles_idle() {
    assert_settles_idle(variable_grid(), "variable height", &[]);
}

#[test]
fn wide_grid_settles_idle_under_a_resting_cursor() {
    assert_settles_idle(wide_grid(), "grade larga + cursor", &HOVER);
}

#[test]
fn variable_height_grid_settles_idle_under_a_resting_cursor() {
    assert_settles_idle(variable_grid(), "variable height + cursor", &HOVER);
}
