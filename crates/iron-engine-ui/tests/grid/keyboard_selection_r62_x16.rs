//! Row selection with the modifiers of a multiple-selection
//! grid. Ctrl+click toggles one row, Shift+click marks the rows from the
//! anchor to the clicked row, Shift+Up/Down/PageUp/PageDown extend the row
//! interval (the Windows and web convention). Each test builds its own grid.
//! The accessibility guard checks where the total row count is announced.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
use crate::support;
use crate::support::grid::{grid_mut, grid_of};
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{CellValue, Column, ListSelection, Md3DataGrid, VecRowProvider};

const W: f32 = 700.0;
const H: f32 = 640.0;

/// Rows `[id, city]`; the key of a row without a key function is its position,
/// so the selected keys are the ids.
fn provider(n: i64) -> VecRowProvider {
    let rows = (0..n)
        .map(|i| {
            vec![
                CellValue::Integer(i),
                CellValue::Text(format!("C{}", i % 3)),
            ]
        })
        .collect();
    VecRowProvider::new(["id", "city"], rows)
}

struct Fixture {
    root: Box<dyn Widget>,
}

fn fixture(n: i64) -> Fixture {
    let g = Md3DataGrid::new(
        vec![Column::new("id", "Id"), Column::new("city", "City")],
        provider(n),
    )
    .with_selection(ListSelection::Multi)
    .with_height(H);
    let mut root: Box<dyn Widget> = Box::new(g);
    Frame::draw(&mut root, W, H);
    Fixture { root }
}

impl Fixture {
    fn grid(&self) -> &Md3DataGrid {
        grid_of(self.root.as_ref()).unwrap()
    }
    fn grid_mut(&mut self) -> &mut Md3DataGrid {
        grid_mut(&mut self.root).unwrap()
    }
    /// Selected ids, sorted (the key of each row is its position).
    fn marked(&self) -> Vec<u64> {
        let mut keys = self.grid().selected_keys();
        keys.sort_unstable();
        keys
    }
    fn send(&mut self, e: &DomEvent) {
        let frame = Frame::draw(&mut self.root, W, H);
        let rect = frame.boxes.get(&self.root.id()).copied().unwrap();
        let id = self.root.id();
        self.root.dispatch_event_to_target(id, e, rect);
    }
    fn key(&mut self, code: KeyCode, shift: bool, ctrl: bool) {
        self.send(&DomEvent::new(DomEventKind::KeyDown {
            key_code: code.vk(),
            shift,
            ctrl,
            alt: false,
        }));
    }
    /// Centre of the grid cell at `row` (0-based body row) and `col`, read from
    /// the accessibility tree of the current frame, so the test does not depend
    /// on the geometry constants.
    fn cell_center(&mut self, row: usize, col: usize) -> (f32, f32) {
        let frame = Frame::draw(&mut self.root, W, H);
        let tree = A11yQuery::of_frame(self.root.as_ref(), &frame);
        let cell = tree
            .by_role(AccessibilityRole::GridCell)
            .into_iter()
            .find(|n| n.row_index == Some(row + 1) && n.column_index == Some(col))
            .expect("no grid cell at the requested row and column");
        let b = cell.bounds;
        (b.x + b.width * 0.5, b.y + b.height * 0.5)
    }
    /// A pointer press, release and click on the cell, with the given modifiers.
    fn click_cell(&mut self, row: usize, col: usize, ctrl: bool, shift: bool) {
        let (x, y) = self.cell_center(row, col);
        let mods = |kind: DomEventKind| {
            DomEvent::with_coords(kind, x, y).with_modifiers(ctrl, shift, false)
        };
        self.send(&mods(DomEventKind::PointerDown { x, y, button: 0 }));
        self.send(&mods(DomEventKind::PointerUp { x, y, button: 0 }));
        self.send(&mods(DomEventKind::Click));
    }
}

/// Column index of the `city` data column (column 0 is the checkbox).
const CITY: usize = 2;

#[test]
fn ctrl_click_toggles_the_row_and_keeps_the_other_marks() {
    let mut f = fixture(10);
    // Keys are the body positions: body row 7 is key 7.
    f.click_cell(7, CITY, true, false);
    assert_eq!(
        f.marked(),
        vec![7],
        "Ctrl+click marks the row under the pointer"
    );
    f.click_cell(2, CITY, true, false);
    assert_eq!(
        f.marked(),
        vec![2, 7],
        "a second Ctrl+click adds, keeps the first"
    );
    f.click_cell(7, CITY, true, false);
    assert_eq!(
        f.marked(),
        vec![2],
        "Ctrl+click on a marked row unmarks only it"
    );
}

#[test]
fn shift_click_marks_the_rows_from_the_anchor_to_the_clicked_row() {
    let mut f = fixture(10);
    // A plain press on row 2 sets the anchor; Shift+click on row 6 marks 2..=6.
    f.click_cell(2, CITY, false, false);
    f.click_cell(6, CITY, false, true);
    assert_eq!(
        f.marked(),
        vec![2, 3, 4, 5, 6],
        "the interval from the anchor"
    );
}

#[test]
fn shift_arrows_mark_the_rows_between_the_anchor_and_the_focus() {
    let mut f = fixture(10);
    // Focus on row 3 (body row 2), then Shift+Down twice, then Shift+Up once.
    f.grid_mut().focus_cell_at(3, 1);
    f.key(KeyCode::ArrowDown, true, false);
    assert_eq!(
        f.marked(),
        vec![2, 3],
        "Shift+Down marks the row it reaches"
    );
    f.key(KeyCode::ArrowDown, true, false);
    assert_eq!(f.marked(), vec![2, 3, 4]);
    f.key(KeyCode::ArrowUp, true, false);
    assert_eq!(
        f.marked(),
        vec![2, 3],
        "Shift+Up gives back the row it leaves"
    );
}

#[test]
fn ctrl_shift_click_adds_the_interval_to_the_marks() {
    let mut f = fixture(10);
    f.click_cell(8, CITY, true, false);
    assert_eq!(f.marked(), vec![8]);
    f.click_cell(1, CITY, false, false);
    f.click_cell(3, CITY, true, true);
    assert_eq!(
        f.marked(),
        vec![1, 2, 3, 8],
        "Ctrl+Shift+click keeps the marks outside the interval"
    );
}

#[test]
fn grid_node_announces_the_total_rows_in_its_description() {
    // Guard: the total of a virtualized grid (10 000 rows, a few
    // mounted) must reach the screen reader: here it is in the description.
    let mut f = fixture(10_000);
    let frame = Frame::draw(&mut f.root, W, H);
    let tree = A11yQuery::of_frame(f.root.as_ref(), &frame);
    let grid = tree
        .by_role(AccessibilityRole::Grid)
        .into_iter()
        .next()
        .expect("grid node");
    let digits: String = grid
        .description
        .clone()
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    assert!(
        digits.contains("10000"),
        "the grid node does not announce the total: {:?}",
        grid.description
    );
}
