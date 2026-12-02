//! `set_columns`, `add_column` and `remove_column` on the
//! data grid (`Md3DataGrid`). Column changes at runtime preserve,
//! by id, the user's width, pinning and order; they notify
//! `on_column_state` once and leave the grid idle after settling.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use crate::support::grid::grid_mut;
use crate::support::grid::grid_of;
use support::*;

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnPin, ColumnWidth, Md3DataGrid, VecRowProvider,
};

const W: f32 = 900.0;
const H: f32 = 500.0;
const FRAME: Duration = Duration::from_millis(16);
const CITIES: [&str; 3] = ["Recife", "Belém", "Curitiba"];

fn provider(rows: usize) -> VecRowProvider {
    let data = (0..rows)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64),
                CellValue::Text(format!("Cliente {i}")),
                CellValue::Text(CITIES[i % CITIES.len()].to_string()),
                CellValue::Number((i % 100) as f64 / 4.0),
            ]
        })
        .collect();
    VecRowProvider::new(["id", "nome", "cidade", "valor"], data)
}

fn columns() -> Vec<Column> {
    vec![
        Column::new("id", "Código").with_width(ColumnWidth::Fixed(110.0)),
        Column::new("nome", "Nome").with_width(ColumnWidth::Flex(1.0)),
        Column::new("cidade", "Cidade").with_width(ColumnWidth::Auto),
        Column::new("valor", "Valor").with_width(ColumnWidth::Fixed(140.0)),
    ]
}

fn grid() -> Md3DataGrid {
    Md3DataGrid::new(columns(), provider(200))
        .with_label("Clientes")
        .with_height(H)
}

/// Minimal host: settles the host, lets it change the grid and measures rest.
struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Result<Self, String> {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("runtime columns", W as u32, H as u32)
            .with_diagnostics(diagnostics.clone())
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        host.settle()?;
        Ok(host)
    }

    /// Advances frames until rest.
    fn settle(&mut self) -> Result<(), String> {
        for _ in 0..600 {
            self.now += FRAME;
            if !self.app.step_frame_with_now(self.now).1 {
                return Ok(());
            }
        }
        Err("the host never rested".to_string())
    }

    fn root_mut(&mut self) -> Result<&mut Box<dyn Widget>, String> {
        self.app.root_widget_mut().ok_or_else(|| "root".to_string())
    }

    fn grid(&self) -> Result<&Md3DataGrid, String> {
        let root = self.app.root_widget().ok_or("root")?;
        grid_of(root)
    }

    fn grid_mut(&mut self) -> Result<&mut Md3DataGrid, String> {
        grid_mut(self.root_mut()?)
    }

    fn frame(&mut self) {
        assert!(
            self.app.build_main_scene(W as u32, H as u32),
            "layout rejected"
        );
    }
}

fn draw(root: &mut Box<dyn Widget>) -> Frame {
    Frame::draw(root, W, H)
}

// ------------------------------------------------------------ (a) add

#[test]
fn add_column_shows_header_and_cells_and_notifies_once() -> Result<(), String> {
    let calls = Rc::new(Cell::new(0usize));
    let seen = calls.clone();
    let mut root: Box<dyn Widget> = Box::new(grid().with_on_column_state(move |_| {
        seen.set(seen.get() + 1);
    }));
    draw(&mut root);
    let before = grid_of(root.as_ref())?.column_count();
    let visible_before = grid_of(root.as_ref())?.visible_column_ids().len();

    grid_mut(&mut root)?.add_column(
        Column::new("extra", "Extra").with_width(ColumnWidth::Fixed(120.0)),
        Some(1),
    );
    assert_eq!(calls.get(), 1, "on_column_state fires once per change");

    let frame = draw(&mut root);
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.column_count(), before + 1);
    assert_eq!(g.visible_column_ids().len(), visible_before + 1);
    assert!(g.visible_column_ids().iter().any(|id| id == "extra"));
    assert_eq!(g.column_width("extra"), Some(120.0));
    assert!(g.column_rect("extra").is_some(), "header of the new column");
    assert!(
        frame.text.iter().any(|t| t.text == "Extra"),
        "header text of the new column"
    );
    assert!(
        frame.text.iter().any(|t| t.text == "Cliente 0"),
        "rows are still drawn"
    );
    Ok(())
}

#[test]
fn add_column_with_existing_id_does_nothing() -> Result<(), String> {
    let calls = Rc::new(Cell::new(0usize));
    let seen = calls.clone();
    let mut root: Box<dyn Widget> = Box::new(grid().with_on_column_state(move |_| {
        seen.set(seen.get() + 1);
    }));
    draw(&mut root);
    grid_mut(&mut root)?.add_column(Column::new("nome", "Outro"), None);
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.column_count(), 4);
    assert_eq!(calls.get(), 0, "a repeated id must not notify");
    Ok(())
}

// ------------------------------------------------------- (b) remove pinned

#[test]
fn removing_a_left_pinned_column_keeps_survivor_widths_and_pins() -> Result<(), String> {
    let mut host = Host::new(grid())?;
    {
        let g = host.grid_mut()?;
        g.set_column_pin("id", ColumnPin::Left);
        g.set_column_pin("cidade", ColumnPin::Left);
        g.set_column_width("nome", 210.0);
        g.set_column_width("valor", 170.0);
    }
    host.frame();
    host.settle()?;

    assert!(host.grid_mut()?.remove_column("id"));
    host.frame();
    host.settle()?;

    let g = host.grid()?;
    assert_eq!(g.column_count(), 3);
    assert_eq!(g.column_width("nome"), Some(210.0), "user width lost");
    assert_eq!(g.column_width("valor"), Some(170.0), "user width lost");
    assert_eq!(g.column_pin("cidade"), Some(ColumnPin::Left), "pin lost");
    assert_eq!(g.column_pin("nome"), Some(ColumnPin::None));
    // The left band now starts with the survivor pinned left.
    let ids = g.visible_column_ids();
    assert_eq!(ids.first().map(String::as_str), Some("cidade"));
    assert_eq!(ids.len(), 3);
    // Left band consistency: the survivor sits at the band's left edge and
    // the middle band starts right after it.
    let g = host.grid()?;
    let cidade = g.column_rect("cidade").ok_or("cidade rect")?;
    let cidade_w = g.column_width("cidade").ok_or("cidade width")?;
    let (mid_x, _) = g.middle_band();
    assert!(
        (mid_x - (cidade.x + cidade_w)).abs() < 0.5,
        "middle band at {mid_x}, left band ends at {}",
        cidade.x + cidade_w
    );
    Ok(())
}

// ------------------------------------------------------ (c) set_columns

#[test]
fn set_columns_reordered_keeps_per_id_widths() -> Result<(), String> {
    let mut host = Host::new(grid())?;
    host.grid_mut()?.set_column_width("nome", 230.0);
    host.grid_mut()?.set_column_width("valor", 160.0);
    host.frame();
    host.settle()?;
    let order_before = host.grid()?.visible_column_ids();

    let mut reversed = columns();
    reversed.reverse();
    host.grid_mut()?.set_columns(reversed);
    host.frame();
    host.settle()?;

    let g = host.grid()?;
    assert_eq!(g.column_count(), 4);
    assert_eq!(g.column_width("nome"), Some(230.0));
    assert_eq!(g.column_width("valor"), Some(160.0));
    assert_eq!(
        g.visible_column_ids(),
        order_before,
        "the user's display order is kept"
    );
    Ok(())
}

// ------------------------------------------------------ (d) idle

#[test]
fn a_grid_settles_idle_after_column_changes() -> Result<(), String> {
    let mut host = Host::new(grid())?;
    host.grid_mut()?.add_column(
        Column::new("extra", "Extra").with_width(ColumnWidth::Fixed(90.0)),
        None,
    );
    assert!(host.grid_mut()?.remove_column("cidade"));
    host.frame();
    host.settle()?;

    let before = host.diagnostics.frame_counters();
    for _ in 0..120 {
        host.now += FRAME;
        assert!(
            !host.app.step_frame_with_now(host.now).1,
            "settled grid keeps animating after column changes"
        );
    }
    let work: WorkCounters = host.diagnostics.frame_counters().since(before).work;
    assert_eq!(work.active_ticks, 0, "active ticks on a settled grid");
    assert_eq!(work.widget_ticks, 0, "widgets visited on a settled grid");
    Ok(())
}

// ------------------------------------------------------ (e) guards

#[test]
fn remove_column_refuses_unknown_id_and_the_last_column() -> Result<(), String> {
    let calls = Rc::new(Cell::new(0usize));
    let seen = calls.clone();
    let mut root: Box<dyn Widget> = Box::new(grid().with_on_column_state(move |_| {
        seen.set(seen.get() + 1);
    }));
    draw(&mut root);
    assert!(!grid_mut(&mut root)?.remove_column("nao-existe"));
    assert_eq!(grid_of(root.as_ref())?.column_count(), 4);
    assert_eq!(calls.get(), 0, "a refused removal must not notify");

    let single = Md3DataGrid::new(
        vec![Column::new("id", "Código")],
        VecRowProvider::new(["id"], vec![vec![CellValue::Integer(1)]]),
    )
    .with_height(H);
    let mut root: Box<dyn Widget> = Box::new(single);
    draw(&mut root);
    assert!(
        !grid_mut(&mut root)?.remove_column("id"),
        "last column removed"
    );
    assert_eq!(grid_of(root.as_ref())?.column_count(), 1);
    Ok(())
}
