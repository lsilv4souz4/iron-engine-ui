//! Column window of the data grid and of the treegrid.

use crate::support;
use support::*;

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::UiDiagnostics;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{TreeNode, VecTreeProvider};
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnPin, ColumnWidth, Md3DataGrid, RowProvider, COLUMN_OVERSCAN,
};

const W: f32 = 800.0;
const H: f32 = 600.0;
const COLS: usize = 50;
const COL_W: f32 = 120.0;
const FRAME: Duration = Duration::from_millis(16);

/// Provider of 100,000 rows. The counter counts the calls to `cell`, which
/// only happen when a cell is mounted.
struct Wide {
    cells: Rc<Cell<u64>>,
}

impl RowProvider for Wide {
    fn len(&self) -> usize {
        100_000
    }
    fn cell(&self, row: usize, column: &str) -> CellValue {
        self.cells.set(self.cells.get() + 1);
        CellValue::Text(format!("{column}:{row}"))
    }
}

fn wide_columns(count: usize) -> Vec<Column> {
    (0..count)
        .map(|c| {
            Column::new(format!("c{c}"), format!("C{c}")).with_width(ColumnWidth::Fixed(COL_W))
        })
        .collect()
}

fn wide() -> Md3DataGrid {
    let provider = Wide {
        cells: Rc::new(Cell::new(0)),
    };
    Md3DataGrid::new(wide_columns(COLS), provider).with_height(H)
}

fn grid(root: &dyn Widget) -> Result<&Md3DataGrid, String> {
    root.as_any()
        .downcast_ref::<Md3DataGrid>()
        .ok_or_else(|| "grid".to_string())
}

fn grid_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3DataGrid, String> {
    root.as_any_mut()
        .downcast_mut::<Md3DataGrid>()
        .ok_or_else(|| "grid".to_string())
}

#[allow(clippy::borrowed_box)]
fn mounted(root: &Box<dyn Widget>) -> Result<Vec<String>, String> {
    Ok(grid(root.as_ref())?.mounted_column_ids())
}

fn first_id(ids: &[String]) -> Option<&str> {
    ids.first().map(String::as_str)
}

/// Host with `WinitApp`: settles the grid and measures rest.
struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Result<Self, String> {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("virtual columns", W as u32, H as u32)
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
}

// ------------------------------------------------ (1) mounted window

#[test]
fn middle_band_mounts_visible_columns_plus_overscan() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(wide());
    Frame::draw(&mut root, W, H);
    Frame::draw(&mut root, W, H);
    let ids = mounted(&root)?;
    let visible = (W / COL_W).ceil() as usize;
    assert!(
        ids.len() <= visible + 2 * COLUMN_OVERSCAN,
        "mounted {} columns, bound {}",
        ids.len(),
        visible + 2 * COLUMN_OVERSCAN
    );
    assert_eq!(first_id(&ids), Some("c0"));
    Ok(())
}

// ------------------------------------------------ (2) one column step

#[test]
fn scroll_by_one_column_shifts_the_window_by_one() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(wide());
    Frame::draw(&mut root, W, H);
    Frame::draw(&mut root, W, H);
    grid_mut(&mut root)?.set_scroll_x(20.0 * COL_W);
    Frame::draw(&mut root, W, H);
    let a = mounted(&root)?;
    assert_eq!(first_id(&a), Some("c18"));
    grid_mut(&mut root)?.set_scroll_x(21.0 * COL_W);
    let frame = Frame::draw(&mut root, W, H);
    let b = mounted(&root)?;
    assert_eq!(first_id(&b), Some("c19"));
    assert!(
        frame.text.iter().any(|t| t.text == "c21:0"),
        "cell text drawn"
    );
    Ok(())
}

// ------------------------------------------------ (3) scrolling inside the window

#[test]
fn scrolls_inside_the_same_window_do_not_rebuild_rows() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(wide());
    Frame::draw(&mut root, W, H);
    Frame::draw(&mut root, W, H);
    let ids_before = mounted(&root)?;
    let builds_before = grid(root.as_ref())?.body().ok_or("corpo")?.build_count();

    grid_mut(&mut root)?.set_scroll_x(10.0);
    Frame::draw(&mut root, W, H);
    grid_mut(&mut root)?.set_scroll_x(30.0);
    Frame::draw(&mut root, W, H);

    let g = grid(root.as_ref())?;
    assert_eq!(
        g.body().ok_or("corpo")?.build_count(),
        builds_before,
        "rows rebuilt inside the window"
    );
    assert_eq!(mounted(&root)?, ids_before, "window moved inside a column");
    Ok(())
}

// ------------------------------------------------ (4) rest

#[test]
fn settled_grid_with_column_window_is_idle() -> Result<(), String> {
    let mut host = Host::new(wide())?;
    let before = host.diagnostics.frame_counters();
    for _ in 0..120 {
        host.now += FRAME;
        assert!(
            !host.app.step_frame_with_now(host.now).1,
            "settled grid keeps animating"
        );
    }
    let work = host.diagnostics.frame_counters().since(before).work;
    assert_eq!(work.active_ticks, 0, "active ticks on a settled grid");
    Ok(())
}

// ------------------------------------------------ (5) pinned column

#[test]
fn pinning_a_cut_off_column_mounts_it_first() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(wide());
    Frame::draw(&mut root, W, H);
    assert!(!mounted(&root)?.iter().any(|id| id == "c40"));
    grid_mut(&mut root)?.set_column_pin("c40", ColumnPin::Left);
    Frame::draw(&mut root, W, H);
    let ids = mounted(&root)?;
    assert_eq!(first_id(&ids), Some("c40"), "pinned band comes first");
    Ok(())
}

// ------------------------------------------------ (6) focus brings the column

#[test]
fn focus_on_a_far_column_scrolls_it_into_the_window() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(wide());
    Frame::draw(&mut root, W, H);
    grid_mut(&mut root)?.focus_cell_at(0, 40);
    Frame::draw(&mut root, W, H);
    let g = grid(root.as_ref())?;
    assert!(g.scroll_x() > 0.0, "focus did not scroll");
    assert!(
        mounted(&root)?.iter().any(|id| id == "c40"),
        "column 40 not mounted"
    );
    Ok(())
}

// ------------------------------------------------ (7) everything fits

#[test]
fn window_is_invisible_when_all_columns_fit() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(
            wide_columns(4),
            Wide {
                cells: Rc::new(Cell::new(0)),
            },
        )
        .with_height(H),
    );
    Frame::draw(&mut root, W, H);
    Frame::draw(&mut root, W, H);
    let g = grid(root.as_ref())?;
    assert_eq!(mounted(&root)?, g.visible_column_ids());
    assert_eq!(g.max_scroll_x(), 0.0);
    Ok(())
}

// ------------------------------------------------ (8) treegrid

fn tree_columns(count: usize) -> Vec<Column> {
    (0..count)
        .map(|c| {
            Column::new(format!("c{c}"), format!("C{c}")).with_width(ColumnWidth::Fixed(COL_W))
        })
        .collect()
}

fn tree(horizontal: bool) -> Md3TreeGrid {
    let rows = VecTreeProvider::new(vec![
        TreeNode::new("A").with_cell("c1", "x"),
        TreeNode::new("B").with_cell("c1", "y"),
        TreeNode::new("C").with_cell("c1", "z"),
    ]);
    Md3TreeGrid::new(tree_columns(30), "c0", rows)
        .with_height(H)
        .with_horizontal_scroll(horizontal)
}

fn tree_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3TreeGrid, String> {
    root.as_any_mut()
        .downcast_mut::<Md3TreeGrid>()
        .ok_or_else(|| "treegrid".to_string())
}

#[test]
fn treegrid_with_horizontal_scroll_windows_its_columns() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(tree(true));
    Frame::draw(&mut root, W, H);
    Frame::draw(&mut root, W, H);
    {
        let g = tree_mut(&mut root)?;
        assert!(g.has_horizontal_scroll());
        assert!(g.max_scroll_x() > 0.0);
        assert!(
            g.mounted_column_ids().len() <= (W / COL_W).ceil() as usize + 4,
            "mounted {}",
            g.mounted_column_ids().len()
        );
    }
    tree_mut(&mut root)?.set_scroll_x(10.0 * COL_W);
    Frame::draw(&mut root, W, H);
    let ids = tree_mut(&mut root)?.mounted_column_ids();
    assert!(
        ids.iter().any(|id| id == "c10"),
        "window did not move: {ids:?}"
    );
    assert!(!ids.iter().any(|id| id == "c0"), "old window still mounted");
    Ok(())
}

#[test]
fn treegrid_without_horizontal_scroll_mounts_every_column() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(tree(false));
    Frame::draw(&mut root, W, H);
    let g = tree_mut(&mut root)?;
    assert!(!g.has_horizontal_scroll());
    assert_eq!(g.mounted_column_ids().len(), 30);
    assert_eq!(g.max_scroll_x(), 0.0);
    Ok(())
}

// ------------------------------------------------ (9) smoke

#[test]
fn three_scroll_frames_keep_mounted_cells_bounded() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(wide());
    Frame::draw(&mut root, W, H);
    for step in 1..=3 {
        grid_mut(&mut root)?.set_scroll_x(step as f32 * 7.0 * COL_W);
        Frame::draw(&mut root, W, H);
    }
    let g = grid(root.as_ref())?;
    let rows = g.body().map_or(0, |b| b.mounted_count());
    let cols = g.mounted_column_ids().len();
    assert!(rows * cols < 600, "{rows} rows x {cols} columns mounted");
    Ok(())
}
