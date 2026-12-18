//! The open edit and the undo history follow the row by its
//! key; a failed write reaches `on_error` and leaves the old value; a sorted
//! grid reorders after an edit; the announcement uses the layout language.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use crate::support;
use crate::support::grid::{grid_mut, grid_of};
use support::*;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_ui::core::accessibility::take_announcements;
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::locale::Locale;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CellEditor, CellValue, Column, GridError, GridWriteError, Md3DataGrid, RowProvider,
    SortDirection, SortKey, VecRowProvider,
};

const W: f32 = 700.0;
const H: f32 = 400.0;

/// The owner keeps the rows; the grid reads and writes through this handle.
#[derive(Clone)]
struct Shared {
    rows: Rc<RefCell<VecRowProvider>>,
    /// When set, `set_cell` refuses the write.
    refuse: Rc<Cell<bool>>,
}

impl RowProvider for Shared {
    fn len(&self) -> usize {
        self.rows.borrow().len()
    }
    fn key(&self, row: usize) -> u64 {
        self.rows.borrow().key(row)
    }
    fn row_of_key(&self, key: u64) -> Option<usize> {
        self.rows.borrow().row_of_key(key)
    }
    fn cell(&self, row: usize, column: &str) -> CellValue {
        self.rows.borrow().cell(row, column)
    }
    fn columns(&self) -> Option<Vec<String>> {
        self.rows.borrow().columns()
    }
    fn set_cell(&mut self, row: usize, column: &str, value: CellValue) -> Result<(), String> {
        if self.refuse.get() {
            return Err("refused by the store".into());
        }
        self.rows.borrow_mut().set_cell(row, column, value)
    }
    fn is_editable(&self) -> bool {
        true
    }
}

fn name(i: i64) -> String {
    format!("N{i:02}")
}

fn rows(n: i64, keyed: bool) -> VecRowProvider {
    let data = (0..n)
        .map(|i| {
            vec![
                CellValue::Integer(i),
                CellValue::Text(name(i)),
                CellValue::Bool(false),
            ]
        })
        .collect();
    let p = VecRowProvider::new(["id", "name", "ok"], data);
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
    refuse: Rc<Cell<bool>>,
    errors: Rc<RefCell<Vec<GridError>>>,
    edits: Rc<RefCell<Vec<usize>>>,
}

fn fixture(n: i64, keyed: bool) -> Fixture {
    let rows = Rc::new(RefCell::new(rows(n, keyed)));
    let refuse = Rc::new(Cell::new(false));
    let errors = Rc::new(RefCell::new(Vec::new()));
    let edits = Rc::new(RefCell::new(Vec::new()));
    let (e1, e2) = (errors.clone(), edits.clone());
    let g = Md3DataGrid::new(
        vec![
            Column::new("id", "Id"),
            Column::new("name", "Name").with_editor(CellEditor::Text),
            Column::new("ok", "Ok").with_editor(CellEditor::Checkbox),
        ],
        Shared {
            rows: rows.clone(),
            refuse: refuse.clone(),
        },
    )
    .with_height(H)
    .with_on_error(move |e| e1.borrow_mut().push(e.clone()))
    .with_on_cell_edit(move |b| e2.borrow_mut().push(b.len()));
    let mut root: Box<dyn Widget> = Box::new(g);
    Frame::draw(&mut root, W, H);
    Fixture {
        root,
        rows,
        refuse,
        errors,
        edits,
    }
}

fn key(code: KeyCode, ctrl: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code.vk(),
        shift: false,
        ctrl,
        alt: false,
    })
}

impl Fixture {
    fn grid(&self) -> &Md3DataGrid {
        grid_of(self.root.as_ref()).unwrap()
    }
    fn grid_mut(&mut self) -> &mut Md3DataGrid {
        grid_mut(&mut self.root).unwrap()
    }
    fn send(&mut self, e: &DomEvent) {
        let frame = Frame::draw(&mut self.root, W, H);
        let rect = frame.boxes.get(&self.root.id()).copied().unwrap();
        let id = self.root.id();
        self.root.dispatch_event_to_target(id, e, rect);
    }
    /// Opens the editor of the name in view row `view_row` (from 1).
    fn open(&mut self, view_row: usize) {
        self.grid_mut().focus_cell_at(view_row, 1);
        assert!(self.grid_mut().begin_edit());
        Frame::draw(&mut self.root, W, H);
    }
    fn type_and_commit(&mut self, text: &str) {
        self.send(&key(KeyCode::A, true));
        self.send(&DomEvent::new(DomEventKind::KeyDown {
            key_code: BACKSPACE,
            shift: false,
            ctrl: false,
            alt: false,
        }));
        for e in KeyDsl::type_text(text) {
            self.send(&e);
        }
        self.send(&key(KeyCode::Enter, false));
    }
    /// Names in the provider, in provider order.
    fn names(&self) -> Vec<String> {
        let p = self.rows.borrow();
        (0..p.len())
            .map(|r| match p.cell(r, "name") {
                CellValue::Text(t) => t,
                _ => String::new(),
            })
            .collect()
    }
    fn remove_first(&mut self, n: usize) {
        self.rows.borrow_mut().rows_mut().drain(0..n);
        self.grid_mut().refresh();
    }
}

#[test]
fn d4_an_open_edit_follows_its_row_when_rows_are_removed() {
    let mut f = fixture(10, true);
    f.open(6); // id 5
    f.remove_first(3);
    assert!(
        f.grid().is_editing(),
        "the row still exists: the edit stays"
    );
    f.type_and_commit("X");
    let names = f.names();
    assert_eq!(names[2], "X", "the row with id 5 got the text: {names:?}");
    assert_eq!(names.iter().filter(|n| *n == "X").count(), 1);
    assert_eq!(names[5], name(8), "no other row was written: {names:?}");
}

#[test]
fn d4_the_edit_is_cancelled_when_its_row_is_removed() {
    let mut f = fixture(10, true);
    f.open(2); // id 1
    f.remove_first(3);
    assert!(!f.grid().is_editing(), "the row is gone: the edit ends");
    let names = f.names();
    assert!(!names.iter().any(|n| n == "X"), "{names:?}");
    assert!(!f.grid().can_undo());
}

#[test]
fn d4_a_provider_without_ids_cancels_instead_of_writing_elsewhere() {
    let mut f = fixture(10, false);
    f.open(6); // position 5
    f.remove_first(3);
    f.type_and_commit("X");
    let names = f.names();
    assert!(
        !names.iter().any(|n| n == "X"),
        "a position is not an identity; nothing is written: {names:?}"
    );
}

#[test]
fn d5_a_refused_write_reaches_on_error_and_keeps_the_old_value() {
    let mut f = fixture(5, true);
    f.refuse.set(true);
    f.open(2);
    f.type_and_commit("X");
    assert_eq!(f.names()[1], name(1), "the cell keeps the value it had");
    assert!(!f.grid().can_undo(), "nothing was written: nothing to undo");
    assert!(f.edits.borrow().is_empty(), "on_cell_edit only for writes");
    let errors = f.errors.borrow();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(
        errors[0],
        GridError::Write(GridWriteError::Refused("refused by the store".into()))
    );
    // The provider's own text is shown as written, in any language.
    assert_eq!(errors[0].to_string_in(Locale::PtBr), "refused by the store");
}

#[test]
fn d6_undo_writes_the_row_by_key_after_an_insert_at_the_top() {
    let mut f = fixture(10, true);
    f.open(6); // id 5, at position 5
    f.type_and_commit("X");
    assert_eq!(f.names()[5], "X");
    f.rows.borrow_mut().rows_mut().insert(
        0,
        vec![
            CellValue::Integer(99),
            CellValue::Text("TOP".into()),
            CellValue::Bool(false),
        ],
    );
    f.grid_mut().refresh();
    assert!(f.grid_mut().undo());
    let names = f.names();
    assert_eq!(names[0], "TOP", "the inserted row is untouched: {names:?}");
    assert_eq!(names[6], name(5), "the edited row is restored: {names:?}");
    assert!(f.grid_mut().redo());
    assert_eq!(f.names()[6], "X");
}

#[test]
fn d7_an_edit_in_the_sorted_column_reorders_like_a_patch_would() {
    let mut f = fixture(5, true);
    f.grid_mut().set_sort(vec![SortKey {
        column: "name".into(),
        direction: SortDirection::Ascending,
    }]);
    assert_eq!(f.grid().row_at(0), Some(0));
    f.open(1); // N00
    f.type_and_commit("Z");
    assert_eq!(f.names()[0], "Z");
    assert_eq!(
        f.grid().row_at(4),
        Some(0),
        "the edited row moved to the end of the sorted view"
    );
}

#[test]
fn d8_the_toggle_announcement_uses_the_layout_language() {
    let mut f = fixture(3, true);
    let mut engine = LayoutEngine::new();
    f.root.layout(
        &mut engine,
        &CssContext::new(W, H).with_locale(Locale::EnUs),
    );
    f.grid_mut().focus_cell_at(1, 2);
    take_announcements();
    assert!(!f.grid_mut().begin_edit(), "a checkbox toggles, no editor");
    let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    assert!(
        said.iter().any(|t| t.contains("Yes")),
        "English announcement expected: {said:?}"
    );
    assert!(
        !said.iter().any(|t| t.contains("marcado")),
        "fixed pt-BR text leaked: {said:?}"
    );
}
