//! Data grid level 3 — cell editing (Enter/F2, Esc, Tab)
//! with per-type editors and per-cell validation (error announced and marked),
//! range selection (Shift+arrows and drag), copy/cut/paste in TSV
//! through the widgets clipboard, fill down (Ctrl+D) and
//! undo/redo (Ctrl+Z/Ctrl+Y) with history.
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
use iron_engine_ui::widgets::{
    parse_delimited, to_delimited, CellEditor, CellValue, Column, ColumnWidth, Md3DataGrid,
    RowProvider, VecRowProvider,
};
use md3_design::motion::CalendarDate;

const W: f32 = 900.0;
const H: f32 = 520.0;
const FRUITS: [&str; 3] = ["Banana", "Caju", "Manga"];

fn provider(rows: usize) -> VecRowProvider {
    let data = (0..rows)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64),
                CellValue::Text(format!("Item {i}")),
                CellValue::Number(i as f64 * 1.5),
                CellValue::Integer((i % 10) as i64),
                CellValue::Text(FRUITS[i % 3].into()),
                CellValue::Date(CalendarDate::new(
                    2024,
                    1 + (i % 12) as u8,
                    1 + (i % 28) as u8,
                )),
                CellValue::Bool(i % 2 == 0),
            ]
        })
        .collect();
    VecRowProvider::new(
        ["id", "nome", "preco", "qtd", "fruta", "data", "ativo"],
        data,
    )
}

fn columns() -> Vec<Column> {
    vec![
        Column::new("id", "Código").with_width(ColumnWidth::Fixed(90.0)),
        Column::new("nome", "Nome")
            .with_width(ColumnWidth::Fixed(160.0))
            .with_editor(CellEditor::Text)
            .with_validator(|v| match v {
                CellValue::Text(t) if !t.trim().is_empty() => Ok(()),
                _ => Err("O nome é obrigatório".into()),
            }),
        Column::new("preco", "Preço")
            .with_width(ColumnWidth::Fixed(110.0))
            .with_editor(CellEditor::Number)
            .with_validator(|v| match v.as_f64() {
                Some(x) if x < 0.0 => Err("The price cannot be negative".into()),
                _ => Ok(()),
            }),
        Column::new("qtd", "Qtd.")
            .with_width(ColumnWidth::Fixed(90.0))
            .with_editor(CellEditor::Integer),
        Column::new("fruta", "Fruta")
            .with_width(ColumnWidth::Fixed(120.0))
            .with_editor(CellEditor::Select(
                FRUITS.iter().map(|f| f.to_string()).collect(),
            )),
        Column::new("data", "Data")
            .with_width(ColumnWidth::Fixed(120.0))
            .with_editor(CellEditor::Date),
        Column::new("ativo", "Ativo")
            .with_width(ColumnWidth::Fixed(90.0))
            .with_editor(CellEditor::Checkbox),
    ]
}

fn grid(rows: usize) -> Md3DataGrid {
    Md3DataGrid::new(columns(), provider(rows))
        .with_label("Estoque")
        .with_height(H)
}

fn chord(code: KeyCode, shift: bool, ctrl: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code.vk(),
        shift,
        ctrl,
        alt: false,
    })
}

struct Harness {
    root: Box<dyn Widget>,
    rect: LayoutRect,
    id: WidgetId,
}

impl Harness {
    fn new(grid: Md3DataGrid) -> Result<Self, String> {
        let mut root: Box<dyn Widget> = Box::new(grid);
        let frame = Frame::draw(&mut root, W, H);
        let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
        let id = root.id();
        let mut h = Self { root, rect, id };
        h.send(DomEvent::new(DomEventKind::Focus));
        Ok(h)
    }
    fn send(&mut self, e: DomEvent) -> EventResponse {
        self.root.dispatch_event_to_target(self.id, &e, self.rect)
    }
    fn press(&mut self, code: KeyCode) {
        self.send(chord(code, false, false));
    }
    fn ctrl(&mut self, code: KeyCode) {
        self.send(chord(code, false, true));
    }
    fn shift(&mut self, code: KeyCode) {
        self.send(chord(code, true, false));
    }
    fn type_text(&mut self, text: &str) {
        for e in KeyDsl::type_text(text) {
            self.send(e);
        }
    }
    /// Clears the editor's text (Ctrl+A, Backspace) and types `text`.
    fn retype(&mut self, text: &str) {
        self.ctrl(KeyCode::A);
        self.send(DomEvent::new(DomEventKind::KeyDown {
            key_code: BACKSPACE,
            shift: false,
            ctrl: false,
            alt: false,
        }));
        self.type_text(text);
    }
    fn grid(&self) -> Result<&Md3DataGrid, String> {
        grid_of(self.root.as_ref())
    }
    fn cell(&self, row: usize, column: &str) -> Result<CellValue, String> {
        Ok(self.grid()?.cell_value(row, column))
    }
    /// Moves the focus to (view row 1-based, grid column).
    fn go(&mut self, row: usize, col: usize) -> Result<(), String> {
        grid_mut(&mut self.root)?.focus_cell_at(row, col);
        Ok(())
    }
    fn draw(&mut self) -> Frame {
        Frame::draw(&mut self.root, W, H)
    }
}

#[test]
fn enter_edits_escape_cancels_and_tab_moves_to_the_next_editable_cell() -> Result<(), String> {
    let mut h = Harness::new(grid(50))?;
    // Código (column 0) is read only: Enter does not edit it.
    h.go(1, 0)?;
    h.press(KeyCode::Enter);
    assert!(!h.grid()?.is_editing());
    // Nome: Enter edits, typing replaces, Enter commits.
    h.go(1, 1)?;
    h.press(KeyCode::Enter);
    assert!(h.grid()?.is_editing());
    h.draw();
    h.retype("Abacaxi");
    h.press(KeyCode::Enter);
    let g = h.grid()?;
    assert!(!g.is_editing());
    assert_eq!(h.cell(0, "nome")?, CellValue::Text("Abacaxi".into()));
    assert!(g.can_undo());
    // F2 then Escape: nothing changes.
    h.press(KeyCode::F2);
    assert!(h.grid()?.is_editing());
    h.retype("Outro");
    h.press(KeyCode::Escape);
    assert!(!h.grid()?.is_editing());
    assert_eq!(h.cell(0, "nome")?, CellValue::Text("Abacaxi".into()));
    // Tab commits and edits the next editable cell (Preço), with the
    // number editor in the locale (decimal point).
    h.press(KeyCode::F2);
    h.retype("Abacate");
    h.press(KeyCode::Tab);
    let g = h.grid()?;
    assert!(g.is_editing());
    assert_eq!(g.focus_cell(), (1, 2));
    assert_eq!(h.cell(0, "nome")?, CellValue::Text("Abacate".into()));
    h.retype("12.75");
    h.press(KeyCode::Tab);
    assert_eq!(h.cell(0, "preco")?, CellValue::Number(12.75));
    // Integer, then the select (by typing a known option), then the date.
    h.retype("7");
    h.press(KeyCode::Tab);
    assert_eq!(h.cell(0, "qtd")?, CellValue::Integer(7));
    assert_eq!(h.grid()?.focus_cell(), (1, 4));
    h.press(KeyCode::Escape);
    h.press(KeyCode::ArrowRight);
    h.press(KeyCode::F2);
    h.retype("03/15/2025");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.cell(0, "data")?,
        CellValue::Date(CalendarDate::new(2025, 3, 15))
    );
    // The checkbox column toggles with Enter (no editor), undoable.
    h.press(KeyCode::ArrowRight);
    h.press(KeyCode::Enter);
    assert_eq!(h.cell(0, "ativo")?, CellValue::Bool(false));
    assert!(!h.grid()?.is_editing());
    // Shift+Tab from the last editable cell goes back.
    h.go(1, 2)?;
    h.press(KeyCode::F2);
    h.shift(KeyCode::Tab);
    assert_eq!(h.grid()?.focus_cell(), (1, 1));
    assert!(h.grid()?.is_editing());
    h.press(KeyCode::Escape);
    Ok(())
}

#[test]
fn select_editor_picks_an_option_with_the_keyboard() -> Result<(), String> {
    let mut h = Harness::new(grid(10))?;
    h.go(1, 4)?;
    assert_eq!(h.cell(0, "fruta")?, CellValue::Text("Banana".into()));
    h.press(KeyCode::Enter);
    assert!(h.grid()?.is_editing());
    h.draw();
    // Open the list, move to the next option, confirm, commit.
    h.press(KeyCode::ArrowDown);
    h.press(KeyCode::Enter);
    h.press(KeyCode::Enter);
    assert!(!h.grid()?.is_editing());
    assert_eq!(h.cell(0, "fruta")?, CellValue::Text("Caju".into()));
    Ok(())
}

#[test]
fn validation_keeps_the_editor_and_marks_the_cell() -> Result<(), String> {
    let mut h = Harness::new(grid(20))?;
    h.go(2, 2)?;
    h.press(KeyCode::F2);
    h.retype("-3");
    h.press(KeyCode::Enter);
    let g = h.grid()?;
    assert!(g.is_editing(), "an invalid value keeps editing");
    assert_eq!(g.edit_error(), Some("The price cannot be negative"));
    assert_eq!(h.cell(1, "preco")?, CellValue::Number(1.5));
    // Fixing the value commits.
    h.retype("2.5");
    h.press(KeyCode::Enter);
    assert!(!h.grid()?.is_editing());
    assert_eq!(h.cell(1, "preco")?, CellValue::Number(2.5));
    // Unparseable text is an error too (31 February).
    h.go(2, 5)?;
    h.press(KeyCode::F2);
    h.retype("02/31/2024");
    h.press(KeyCode::Enter);
    assert_eq!(h.grid()?.edit_error(), Some("Invalid date"));
    // The tooltip is painted and the cell is invalid for screen readers.
    let frame = h.draw();
    assert!(frame.overlay_text.iter().any(|t| t.text == "Invalid date"));
    let a11y = A11yQuery::of_frame(h.root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    let invalid = a11y
        .by_role(AccessibilityRole::GridCell)
        .into_iter()
        .find(|c| c.is_invalid)
        .ok_or("invalid cell")?;
    assert_eq!(invalid.description.as_deref(), Some("Invalid date"));
    h.press(KeyCode::Escape);
    // An empty required name is refused.
    h.go(2, 1)?;
    h.press(KeyCode::F2);
    h.retype("");
    h.press(KeyCode::Enter);
    assert_eq!(h.grid()?.edit_error(), Some("O nome é obrigatório"));
    h.press(KeyCode::Escape);
    assert_eq!(h.cell(1, "nome")?, CellValue::Text("Item 1".into()));
    assert_idle(h.root.as_mut(), h.rect)?;
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "on wasm32 Ctrl+V waits for the browser's paste event (deferred paste)"
)]
fn range_copy_cut_paste_fill_down_and_undo() -> Result<(), String> {
    let clipboard = iron_engine_ui::services::ClipboardService::new_isolated();
    let previous = iron_engine_ui::services::install_widget_clipboard(clipboard.clone());
    let result = (|| -> Result<(), String> {
        let mut h = Harness::new(grid(30))?;
        // Shift+arrows from (row 1, Nome) to (row 3, Preço).
        h.go(1, 1)?;
        h.shift(KeyCode::ArrowDown);
        h.shift(KeyCode::ArrowDown);
        h.shift(KeyCode::ArrowRight);
        assert_eq!(h.grid()?.selection_range(), Some((0..3, 1..3)));
        h.ctrl(KeyCode::C);
        let text = clipboard.get_text().map_err(|e| e.to_string())?;
        assert_eq!(text, "Item 0\t0\r\nItem 1\t1.5\r\nItem 2\t3\r\n");
        // The range is painted and its cells are selected for screen readers.
        let frame = h.draw();
        let a11y = A11yQuery::of_frame(h.root.as_ref(), &frame);
        let selected = a11y
            .by_role(AccessibilityRole::GridCell)
            .into_iter()
            .filter(|c| c.selected == Some(true))
            .count();
        assert_eq!(selected, 6);
        // Paste at (row 10, Nome): the block lands there.
        h.go(10, 1)?;
        h.ctrl(KeyCode::V);
        assert_eq!(h.cell(9, "nome")?, CellValue::Text("Item 0".into()));
        assert_eq!(h.cell(11, "preco")?, CellValue::Number(3.0));
        // Cut clears the editable cells of the range; the required name and
        // the read-only Código stay.
        h.go(5, 0)?;
        h.shift(KeyCode::ArrowRight);
        h.shift(KeyCode::ArrowRight);
        h.ctrl(KeyCode::X);
        assert_eq!(h.cell(4, "preco")?, CellValue::Empty);
        assert_eq!(h.cell(4, "nome")?, CellValue::Text("Item 4".into()));
        assert_eq!(h.cell(4, "id")?, CellValue::Integer(4));
        let cut = clipboard.get_text().map_err(|e| e.to_string())?;
        assert_eq!(cut, "4\tItem 4\t6\r\n");
        // Undo restores the cut, then the paste; redo reapplies the paste.
        h.ctrl(KeyCode::Z);
        assert_eq!(h.cell(4, "preco")?, CellValue::Number(6.0));
        h.ctrl(KeyCode::Z);
        assert_eq!(h.cell(9, "nome")?, CellValue::Text("Item 9".into()));
        assert_eq!(h.cell(11, "preco")?, CellValue::Number(16.5));
        h.ctrl(KeyCode::Y);
        assert_eq!(h.cell(9, "nome")?, CellValue::Text("Item 0".into()));
        // Invalid pasted values are skipped and counted.
        h.go(6, 2)?;
        let report = grid_mut(&mut h.root)?.paste_text("-1\tabc\r\n");
        assert_eq!((report.cells, report.errors), (0, 2));
        // Fill down: rows 20..23 of Qtd. take row 20's value.
        h.go(20, 3)?;
        h.shift(KeyCode::ArrowDown);
        h.shift(KeyCode::ArrowDown);
        h.shift(KeyCode::ArrowDown);
        h.ctrl(KeyCode::D);
        for r in 19..23 {
            assert_eq!(h.cell(r, "qtd")?, CellValue::Integer(9));
        }
        h.ctrl(KeyCode::Z);
        assert_eq!(h.cell(21, "qtd")?, CellValue::Integer(1));
        // A single value pasted over a range fills it.
        clipboard.set_text("Manga").map_err(|e| e.to_string())?;
        h.go(1, 4)?;
        h.shift(KeyCode::ArrowDown);
        h.ctrl(KeyCode::V);
        assert_eq!(h.cell(0, "fruta")?, CellValue::Text("Manga".into()));
        assert_eq!(h.cell(1, "fruta")?, CellValue::Text("Manga".into()));
        // Delete clears the range.
        h.press(KeyCode::Delete);
        assert_eq!(h.cell(1, "fruta")?, CellValue::Empty);
        Ok(())
    })();
    match previous {
        Some(p) => {
            iron_engine_ui::services::install_widget_clipboard(p);
        }
        None => {
            iron_engine_ui::services::take_widget_clipboard();
        }
    }
    result
}

#[test]
fn drag_selects_a_range() -> Result<(), String> {
    let mut h = Harness::new(grid(40))?;
    let frame = h.draw();
    let _ = frame;
    let g = h.grid()?;
    let body = g.body().ok_or("body")?;
    let r0 = body.item_rect(1);
    let r3 = body.item_rect(4);
    let name_col = g.column_rect("nome").ok_or("nome")?;
    let qtd = g.column_rect("qtd").ok_or("qtd")?;
    let (x0, y0) = (name_col.x + 10.0, r0.y + r0.height * 0.5);
    let (x1, y1) = (qtd.x + 10.0, r3.y + r3.height * 0.5);
    h.send(DomEvent::pointer_down(x0, y0, 0));
    assert_eq!(h.root.active_capture_widget(), Some(h.id));
    h.send(DomEvent::pointer_move(x1, y1));
    h.send(DomEvent::pointer_up(x1, y1, 0));
    h.send(DomEvent::click(x1, y1));
    assert_eq!(h.grid()?.selection_range(), Some((1..5, 1..4)));
    Ok(())
}

/// Builds a 1 000 x 10 block of valid values for the editable columns.
fn block(rows: usize) -> String {
    let lines: Vec<Vec<String>> = (0..rows)
        .map(|i| {
            let mut line = vec![
                format!("Novo {i}"),
                format!("{}.25", i),
                (i % 7).to_string(),
                FRUITS[(i + 1) % 3].to_string(),
                format!("{:02}/{:02}/2023", 1 + i % 12, 1 + i % 28),
                if i % 3 == 0 { "Sim" } else { "Não" }.to_string(),
            ];
            // Four more editable text columns (the wide grid below).
            line.extend((0..4).map(|k| format!("t{k}-{i}")));
            line
        })
        .collect();
    to_delimited(&lines, '\t')
}

fn wide_grid(rows: usize) -> Md3DataGrid {
    let mut cols = columns();
    let mut ids = vec!["id", "nome", "preco", "qtd", "fruta", "data", "ativo"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
    for k in 0..4 {
        cols.push(
            Column::new(format!("t{k}"), format!("Texto {k}"))
                .with_width(ColumnWidth::Fixed(100.0))
                .with_editor(CellEditor::Text),
        );
        ids.push(format!("t{k}"));
    }
    let base = provider(rows);
    let data = base
        .rows()
        .iter()
        .map(|r| {
            let mut r = r.clone();
            r.extend((0..4).map(|_| CellValue::Empty));
            r
        })
        .collect();
    Md3DataGrid::new(cols, VecRowProvider::new(ids, data)).with_height(H)
}

fn paste_thousand() -> Result<u64, String> {
    let mut h = Harness::new(wide_grid(1000))?;
    h.go(1, 1)?;
    let text = block(1000);
    assert_eq!(parse_delimited(&text, '\t').len(), 1000);
    let report = grid_mut(&mut h.root)?.paste_text(&text);
    assert_eq!(report.cells, 10_000, "{report:?}");
    assert_eq!(report.errors, 0);
    let g = h.grid()?;
    assert_eq!(
        g.cell_value(999, "nome"),
        CellValue::Text("Novo 999".into())
    );
    assert_eq!(g.cell_value(999, "t3"), CellValue::Text("t3-999".into()));
    assert_eq!(g.cell_value(500, "preco"), CellValue::Number(500.25));
    let micros = g.last_paste_micros();
    // One undo restores everything.
    grid_mut(&mut h.root)?.undo();
    let g = h.grid()?;
    assert_eq!(
        g.cell_value(999, "nome"),
        CellValue::Text("Item 999".into())
    );
    assert_eq!(g.cell_value(500, "t0"), CellValue::Empty);
    Ok(micros)
}

/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
fn paste_a_thousand_rows_by_ten_columns() -> Result<(), String> {
    let micros = paste_thousand()?;
    eprintln!(
        "paste 1 000 x 10 in {:.1} ms (debug)",
        micros as f64 / 1000.0
    );
    // Wall-clock bound only with IRON_TIME_BUDGETS; the pasted cells
    // were already checked by `paste_thousand`.
    if support::time_budgets() {
        assert!(micros < 2_000_000, "{micros} us");
    }
    Ok(())
}

/// `cargo test --release -p iron-engine-ui --test revision_9_grid_l3 -- --ignored`
#[test]
#[ignore = "measurement: run in release"]
fn paste_a_thousand_rows_by_ten_columns_release() -> Result<(), String> {
    let best = (0..5)
        .map(|_| paste_thousand())
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .min()
        .unwrap_or(u64::MAX);
    eprintln!(
        "paste 1 000 x 10 in {:.2} ms (release)",
        best as f64 / 1000.0
    );
    assert!(best < 50_000, "{best} us >= 50 ms");
    Ok(())
}

#[test]
fn provider_sink_and_matrix() -> Result<(), String> {
    // The default provider sink is read only.
    struct ReadOnly;
    impl RowProvider for ReadOnly {
        fn len(&self) -> usize {
            1
        }
        fn cell(&self, _: usize, _: &str) -> CellValue {
            CellValue::Text("x".into())
        }
    }
    let mut ro = ReadOnly;
    assert!(!ro.is_editable());
    assert!(ro.set_cell(0, "a", CellValue::Empty).is_err());
    let mut h = Harness::new(Md3DataGrid::new(
        vec![Column::new("a", "A").with_editor(CellEditor::Text)],
        ReadOnly,
    ))?;
    h.go(1, 0)?;
    h.press(KeyCode::Enter);
    assert!(!h.grid()?.is_editing(), "a read-only provider never edits");

    for case in matrix() {
        let mut theme = ThemeManager::default();
        theme.set_ui_metrics(case.metrics);
        let mut root: Box<dyn Widget> = Box::new(grid(200));
        Frame::draw_with(&mut root, W, H, &theme);
        let rect = Frame::draw_with(&mut root, W, H, &theme)
            .boxes
            .get(&root.id())
            .copied()
            .ok_or("box")?;
        let id = root.id();
        root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
        grid_mut(&mut root)?.focus_cell_at(1, 2);
        root.dispatch_event_to_target(id, &chord(KeyCode::F2, false, false), rect);
        let frame = Frame::draw_with(&mut root, W, H, &theme);
        let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
        a11y.assert_tree_valid()?;
        let editor = a11y.active_descendant_of(id).ok_or("editor")?;
        assert_ne!(editor.role, AccessibilityRole::GridCell, "{case:?}");
        assert_idle(root.as_mut(), rect)?;
    }
    Ok(())
}
