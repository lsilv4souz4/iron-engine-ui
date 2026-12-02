//! The identity of the rows. Selection, focus and the range
//! anchor follow a row by its key through inserts and removals; a removed
//! row leaves the selection; a data change never scrolls the list by itself.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use crate::support;
use crate::support::grid::{grid_mut, grid_of};
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CellValue, Column, ListSelection, Md3DataGrid, RowProvider, VecRowProvider,
};

const W: f32 = 700.0;
const H: f32 = 400.0;

/// The owner keeps the rows; the grid reads them through this handle.
#[derive(Clone)]
struct Shared(Rc<RefCell<VecRowProvider>>);

impl RowProvider for Shared {
    fn len(&self) -> usize {
        self.0.borrow().len()
    }
    fn key(&self, row: usize) -> u64 {
        self.0.borrow().key(row)
    }
    fn row_of_key(&self, key: u64) -> Option<usize> {
        self.0.borrow().row_of_key(key)
    }
    fn cell(&self, row: usize, column: &str) -> CellValue {
        self.0.borrow().cell(row, column)
    }
    fn columns(&self) -> Option<Vec<String>> {
        self.0.borrow().columns()
    }
}

/// Rows `[id, city]`; with `keyed` the key is `id + 1000` (never a position).
fn provider(n: i64, keyed: bool) -> VecRowProvider {
    let rows = (0..n)
        .map(|i| {
            vec![
                CellValue::Integer(i),
                CellValue::Text(format!("C{}", i % 3)),
            ]
        })
        .collect();
    let p = VecRowProvider::new(["id", "city"], rows);
    if keyed {
        p.with_row_key(|row| match row.first() {
            Some(CellValue::Integer(i)) => *i as u64 + 1000,
            _ => 0,
        })
    } else {
        p
    }
}

struct Fixture {
    root: Box<dyn Widget>,
    rows: Rc<RefCell<VecRowProvider>>,
}

fn fixture(n: i64, keyed: bool, group: bool, notify: Option<Rc<RefCell<Vec<usize>>>>) -> Fixture {
    let rows = Rc::new(RefCell::new(provider(n, keyed)));
    let mut g = Md3DataGrid::new(
        vec![Column::new("id", "Id"), Column::new("city", "City")],
        Shared(rows.clone()),
    )
    .with_selection(ListSelection::Multi)
    .with_height(H);
    if group {
        g = g.with_group_by(&["city"]);
    }
    if let Some(sink) = notify {
        g = g.with_on_selection_change(move |k| sink.borrow_mut().push(k.len()));
    }
    let mut root: Box<dyn Widget> = Box::new(g);
    Frame::draw(&mut root, W, H);
    Fixture { root, rows }
}

impl Fixture {
    fn grid(&self) -> &Md3DataGrid {
        grid_of(self.root.as_ref()).unwrap()
    }
    fn grid_mut(&mut self) -> &mut Md3DataGrid {
        grid_mut(&mut self.root).unwrap()
    }
    /// Removes the row at `index` and tells the grid, as an owner does.
    fn remove(&mut self, index: usize) {
        self.rows.borrow_mut().rows_mut().remove(index);
        self.grid_mut().refresh();
    }
    /// Ids of the rows whose key is in the selection.
    fn selected_ids(&self) -> Vec<i64> {
        let keys = self.grid().selected_keys();
        let p = self.rows.borrow();
        let mut out: Vec<i64> = (0..p.len())
            .filter(|r| keys.contains(&p.key(*r)))
            .filter_map(|r| match p.cell(r, "id") {
                CellValue::Integer(i) => Some(i),
                _ => None,
            })
            .collect();
        out.sort_unstable();
        out
    }
    fn focus_id(&self) -> Option<i64> {
        let (row, _) = self.grid().focus_cell();
        if row == 0 {
            return None;
        }
        match self.rows.borrow().cell(row - 1, "id") {
            CellValue::Integer(i) => Some(i),
            _ => None,
        }
    }
    fn send(&mut self, e: &DomEvent) {
        let frame = Frame::draw(&mut self.root, W, H);
        let rect = frame.boxes.get(&self.root.id()).copied().unwrap();
        let id = self.root.id();
        self.root.dispatch_event_to_target(id, e, rect);
    }
}

fn shift_space() -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: KeyCode::Space.vk(),
        shift: true,
        ctrl: false,
        alt: false,
    })
}

#[test]
fn d1_selection_follows_the_row_when_rows_are_removed() {
    // Without a key function the key is the position (compatible, no identity).
    let mut f = fixture(10, true, false, None);
    f.grid_mut().toggle_row(3);
    assert_eq!(f.selected_ids(), vec![3]);
    f.remove(0);
    assert_eq!(
        f.selected_ids(),
        vec![3],
        "the mark stays on the row with id 3"
    );
}

#[test]
fn d2_a_removed_selected_row_leaves_the_selection_and_notifies() {
    let seen = Rc::new(RefCell::new(Vec::<usize>::new()));
    let mut f = fixture(10, false, false, Some(seen.clone()));
    f.grid_mut().toggle_row(9);
    assert_eq!(*seen.borrow(), vec![1]);
    f.remove(9);
    assert!(
        f.grid().selected_keys().is_empty(),
        "stale key left in the selection: {:?}",
        f.grid().selected_keys()
    );
    assert_eq!(*seen.borrow(), vec![1, 0], "one notice for the pruning");
    f.grid_mut().refresh();
    assert_eq!(
        *seen.borrow(),
        vec![1, 0],
        "a refresh with nothing new is silent"
    );
}

#[test]
fn d3_a_data_change_does_not_scroll_the_list() {
    let mut f = fixture(10_000, false, false, None);
    let frame = Frame::draw(&mut f.root, W, H);
    let body = f.grid().body().unwrap().id();
    let rect = frame.boxes.get(&body).copied().unwrap();
    let e = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -8000.0,
        },
        rect.x + 100.0,
        rect.y + 100.0,
    );
    f.root.dispatch_event_to_target(body, &e, rect);
    for _ in 0..120 {
        if !iron_engine_ui::core::widget::tick_child(f.root.as_mut(), 1.0 / 60.0) {
            break;
        }
    }
    Frame::draw(&mut f.root, W, H);
    let offset = |f: &Fixture| f.grid().body().unwrap().controller().offset_y();
    let before = offset(&f);
    assert!(before > 1000.0, "the wheel scrolled the list: {before}");
    f.rows
        .borrow_mut()
        .push(vec![CellValue::Integer(10_000), CellValue::Empty]);
    f.grid_mut().refresh();
    Frame::draw(&mut f.root, W, H);
    assert_eq!(offset(&f), before, "the data change moved the scroll");
}

#[test]
fn d3_removing_the_focused_row_moves_focus_to_a_neighbour() {
    let mut f = fixture(10, true, false, None);
    f.grid_mut().focus_cell_at(6, 0); // id 5
    assert_eq!(f.focus_id(), Some(5));
    f.remove(0);
    assert_eq!(f.focus_id(), Some(5), "focus follows its row by key");
    f.remove(4); // the focused row (id 5)
    assert_eq!(f.focus_id(), Some(6), "the next row takes the focus");
    let last = f.grid().page_range().len();
    f.grid_mut().focus_cell_at(last, 0);
    assert_eq!(f.focus_id(), Some(9));
    f.remove(last - 1);
    assert_eq!(f.focus_id(), Some(8), "no next row: the previous one");
}

#[test]
fn d9_the_range_anchor_does_not_outlive_the_rows() {
    let mut f = fixture(100, false, false, None);
    f.grid_mut().focus_cell_at(80, 0);
    f.send(&shift_space());
    assert!(f.grid().selection_range().is_some());
    for _ in 0..97 {
        f.remove(3);
    }
    let len = f.grid().page_range().len();
    assert_eq!(len, 3);
    if let Some((rows, _)) = f.grid().selection_range() {
        assert!(
            rows.end <= len,
            "range {rows:?} passes the end ({len} rows)"
        );
    }
}

#[test]
fn d10_shift_space_on_a_group_row_selects_no_key() {
    let mut f = fixture(30, false, true, None);
    f.grid_mut().focus_cell_at(1, 1); // first group row
    f.send(&shift_space());
    assert!(
        f.grid().selected_keys().is_empty(),
        "a group key reached the selection: {:?}",
        f.grid().selected_keys()
    );
}

/// The provider is often built on a background thread and handed to the grid
/// (`Md3Deferred::background`): giving it a row key must keep it `Send`.
#[test]
fn a_provider_with_a_row_key_can_be_sent_to_another_thread() {
    fn assert_send<T: Send + 'static>(_: &T) {}
    let provider = iron_engine_ui::prelude::VecRowProvider::new(["id"], Vec::new())
        .with_row_key(|cells| cells.len() as u64);
    assert_send(&provider);
}
