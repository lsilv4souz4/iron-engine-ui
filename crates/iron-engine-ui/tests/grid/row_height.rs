//! Variable row height of the data grid and of the
//! treegrid (`RowHeight`, `row_height_hint`, measurement of the mounted rows).

use crate::support;
use support::*;

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::UiDiagnostics;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{TreeNode, VecTreeProvider};
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnWidth, Md3DataGrid, RowHeight, RowProvider,
};

const W: f32 = 800.0;
const H: f32 = 600.0;
const FRAME: Duration = Duration::from_millis(16);

/// Even rows at 24 dp, odd rows at 72 dp; the cell text is smaller
/// than the hint, so the measurement of the mounted rows confirms the hint.
struct Hinted {
    rows: usize,
}

impl RowProvider for Hinted {
    fn len(&self) -> usize {
        self.rows
    }
    fn cell(&self, row: usize, column: &str) -> CellValue {
        CellValue::Text(format!("{column}:{row}"))
    }
    fn row_height_hint(&self, row: usize) -> Option<f32> {
        Some(if row.is_multiple_of(2) { 24.0 } else { 72.0 })
    }
}

fn columns(count: usize) -> Vec<Column> {
    (0..count)
        .map(|c| {
            Column::new(format!("c{c}"), format!("C{c}")).with_width(ColumnWidth::Fixed(120.0))
        })
        .collect()
}

fn grid_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3DataGrid, String> {
    root.as_any_mut()
        .downcast_mut::<Md3DataGrid>()
        .ok_or_else(|| "grid".to_string())
}

fn grid(root: &dyn Widget) -> Result<&Md3DataGrid, String> {
    root.as_any()
        .downcast_ref::<Md3DataGrid>()
        .ok_or_else(|| "grid".to_string())
}

/// Host with `WinitApp`: settles the widget tree and measures rest.
struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Result<Self, String> {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("row height", W as u32, H as u32)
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

    fn settle(&mut self) -> Result<(), String> {
        for _ in 0..600 {
            self.now += FRAME;
            if !self.app.step_frame_with_now(self.now).1 {
                return Ok(());
            }
        }
        Err("the host never rested".to_string())
    }
}

// ------------------------------------------------ (1) fixed default

#[test]
fn fixed_default_keeps_uniform_row_offsets() -> Result<(), String> {
    let mut root: Box<dyn Widget> =
        Box::new(Md3DataGrid::new(columns(3), Hinted { rows: 1_000 }).with_height(H));
    Frame::draw(&mut root, W, H);
    let g = grid(root.as_ref())?;
    let RowHeight::Fixed(h) = g.row_height_mode() else {
        return Err("the default must be Fixed".to_string());
    };
    let body = g.body().ok_or("corpo")?;
    assert!(
        (body.offset_of(10) - 10.0 * h).abs() < 0.5,
        "offset_of(10) = {}, expected {}",
        body.offset_of(10),
        10.0 * h
    );
    Ok(())
}

// ------------------------------------------------ (2) variable height

#[test]
fn variable_rows_use_the_provider_hints() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(columns(3), Hinted { rows: 1_000 })
            .with_height(H)
            .with_row_height(RowHeight::Variable { estimate: 48.0 }),
    );
    for _ in 0..5 {
        Frame::draw(&mut root, W, H);
    }
    let body = grid(root.as_ref())?.body().ok_or("corpo")?;
    let got = body.offset_of(10);
    assert!(
        (got - 480.0).abs() <= 0.5,
        "offset_of(10) = {got}, expected 5*24 + 5*72 = 480"
    );
    Ok(())
}

// ------------------------------------------------ (3) PageDown

#[test]
fn page_down_in_variable_mode_lands_about_one_viewport_down() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(columns(3), Hinted { rows: 1_000 })
            .with_height(H)
            .with_row_height(RowHeight::Variable { estimate: 48.0 }),
    );
    Frame::draw(&mut root, W, H);
    grid_mut(&mut root)?.focus_cell_at(1, 0);
    root.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    root.handle_event(&key(PAGE_DOWN), LayoutRect::default());
    Frame::draw(&mut root, W, H);

    let g = grid(root.as_ref())?;
    let (row, _) = g.focus_cell();
    let body = g.body().ok_or("corpo")?;
    // A page is the viewport from row 1; the target row is the one that covers
    // that offset. Tolerance of ±1 row: the height of the measured rows
    // may differ from the hint by fractions of a dp and the page limit
    // rounds to a whole row.
    let viewport_h = body.viewport().height;
    let target = body.index_at(body.offset_of(1) + viewport_h);
    let landed = row.saturating_sub(1);
    assert!(
        (row as i64 - target as i64).abs() <= 1,
        "focus row {row} (page offset {landed}), expected about {target}"
    );
    Ok(())
}

// ------------------------------------------------ (4) treegrid

fn tree_rows() -> VecTreeProvider {
    VecTreeProvider::new(vec![
        TreeNode::new("A").with_cell("c1", "x"),
        TreeNode::new("B").with_cell("c1", "y"),
        TreeNode::new("C").with_cell("c1", "z"),
    ])
}

#[test]
fn treegrid_variable_rows_build_and_settle_idle() -> Result<(), String> {
    let tree = Md3TreeGrid::new(columns(3), "c0", tree_rows())
        .with_height(H)
        .with_row_height(RowHeight::Variable { estimate: 40.0 });
    assert_eq!(
        tree.row_height_mode(),
        RowHeight::Variable { estimate: 40.0 }
    );
    let mut host = Host::new(tree)?;
    let before = host.diagnostics.frame_counters();
    for _ in 0..120 {
        host.now += FRAME;
        assert!(
            !host.app.step_frame_with_now(host.now).1,
            "settled treegrid keeps animating"
        );
    }
    let work = host.diagnostics.frame_counters().since(before).work;
    assert_eq!(work.active_ticks, 0, "active ticks on a settled treegrid");
    Ok(())
}

#[test]
fn treegrid_fixed_row_height_is_reported() {
    let tree = Md3TreeGrid::new(columns(3), "c0", tree_rows())
        .with_height(H)
        .with_row_height(RowHeight::Fixed(30.0));
    assert_eq!(tree.row_height(), 30.0);
    assert_eq!(tree.row_height_mode(), RowHeight::Fixed(30.0));
}

// ------------------------------------------------ (5) tall cell

#[test]
fn tall_cell_widget_is_measured_into_its_row() -> Result<(), String> {
    let tall = Column::new("c0", "C0")
        .with_width(ColumnWidth::Fixed(200.0))
        .with_cell(|_row| {
            let mut cell = FlexContainer::row();
            cell.style.height = CssValue::Dp(90.0);
            Box::new(cell)
        });
    let cols = vec![
        tall,
        Column::new("c1", "C1").with_width(ColumnWidth::Fixed(120.0)),
    ];
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(cols, Hinted { rows: 200 })
            .with_height(H)
            .with_row_height(RowHeight::Variable { estimate: 30.0 }),
    );
    for _ in 0..5 {
        Frame::draw(&mut root, W, H);
    }
    let body = grid(root.as_ref())?.body().ok_or("corpo")?;
    let height = body.item_rect(0).height;
    assert!(
        (height - 90.0).abs() <= 0.5,
        "row 0 measured {height} dp, expected about 90"
    );
    Ok(())
}

// ------------------------------------------------ touch

/// In a touch window (size class Compact), rows are at least a touch
/// target tall even when the app asks for compact 36 dp rows; with a
/// pointer (wider window) the requested height stays.
#[test]
fn rows_are_48_dp_in_a_touch_window() -> Result<(), String> {
    let pitch = |width: f32| -> Result<f32, String> {
        let mut root: Box<dyn Widget> = Box::new(
            Md3DataGrid::new(columns(3), Hinted { rows: 100 })
                .with_height(H)
                .with_row_height(RowHeight::Fixed(36.0)),
        );
        Frame::draw(&mut root, width, H);
        let g = grid(root.as_ref())?;
        let body = g.body().ok_or("corpo")?;
        Ok(body.offset_of(1) - body.offset_of(0))
    };
    let touch = pitch(400.0)?;
    assert!(touch >= 48.0, "touch rows {touch}");
    let pointer = pitch(W)?;
    assert!((pointer - 36.0).abs() < 0.5, "pointer rows {pointer}");
    Ok(())
}

/// The treegrid follows the same touch rule.
#[test]
fn treegrid_rows_are_48_dp_in_a_touch_window() -> Result<(), String> {
    let height = |width: f32| -> Result<f32, String> {
        let mut root: Box<dyn Widget> = Box::new(
            Md3TreeGrid::new(columns(3), "c0", tree_rows())
                .with_height(H)
                .with_row_height(RowHeight::Fixed(30.0)),
        );
        Frame::draw(&mut root, width, H);
        let t = root
            .as_any()
            .downcast_ref::<Md3TreeGrid>()
            .ok_or("treegrid")?;
        Ok(t.row_height())
    };
    assert!(height(400.0)? >= 48.0, "touch");
    assert_eq!(height(W)?, 30.0, "pointer");
    Ok(())
}
