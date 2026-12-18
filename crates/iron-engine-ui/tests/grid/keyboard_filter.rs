//! Grid with APG range shortcuts (Ctrl/Shift+Space,
//! Ctrl+Shift+Home/End, Ctrl+A), set filter without silent truncation,
//! reported clipboard failures, deferred Ctrl+V (web) and editor that follows
//! scrolling.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::locale::{Locale, UiStrings};
use iron_engine_ui::prelude::*;
use iron_engine_ui::services::{install_widget_clipboard, ClipboardService};
use iron_engine_ui::services::{FileDialogService, ServiceError};
use iron_engine_ui::widgets::data_grid_model::FilterKind;
use iron_engine_ui::widgets::{
    CellEditor, CellValue, Column, ColumnWidth, GridError, Md3DataGrid, VecRowProvider,
    PASTE_WAIT_SECS,
};
use iron_platform::mock::MockPlatform;
use iron_platform::{Clipboard, PlatformError, PlatformResult};

const W: f32 = 700.0;
const H: f32 = 400.0;

fn provider(rows: usize) -> VecRowProvider {
    let data = (0..rows)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64),
                CellValue::Text(format!("v{i:03}")),
                CellValue::Number(i as f64),
            ]
        })
        .collect();
    VecRowProvider::new(["id", "nome", "valor"], data)
}

fn grid(rows: usize) -> Md3DataGrid {
    Md3DataGrid::new(
        vec![
            Column::new("id", "Código").with_width(ColumnWidth::Fixed(90.0)),
            Column::new("nome", "Nome")
                .with_width(ColumnWidth::Fixed(160.0))
                .with_filter(FilterKind::Values),
            Column::new("valor", "Valor")
                .with_width(ColumnWidth::Fixed(120.0))
                .with_editor(CellEditor::Number),
        ],
        provider(rows),
    )
    .with_label("Dados")
    .with_height(H)
}

struct Mounted {
    root: Box<dyn Widget>,
    rect: LayoutRect,
}

impl Mounted {
    fn new(g: Md3DataGrid) -> Result<Self, String> {
        let mut root: Box<dyn Widget> = Box::new(g);
        let frame = Frame::draw(&mut root, W, H);
        let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
        let mut m = Self { root, rect };
        m.send(&DomEvent::new(DomEventKind::Focus));
        Ok(m)
    }
    fn send(&mut self, e: &DomEvent) -> EventResponse {
        let id = self.root.id();
        self.root.dispatch_event_to_target(id, e, self.rect)
    }
    fn key(&mut self, code: KeyCode, shift: bool, ctrl: bool) {
        self.send(&DomEvent::new(DomEventKind::KeyDown {
            key_code: code.vk(),
            shift,
            ctrl,
            alt: false,
        }));
    }
    fn grid(&self) -> Result<&Md3DataGrid, String> {
        self.root
            .as_any()
            .downcast_ref::<Md3DataGrid>()
            .ok_or_else(|| "not a grid".to_string())
    }
    fn grid_mut(&mut self) -> Result<&mut Md3DataGrid, String> {
        self.root
            .as_any_mut()
            .downcast_mut::<Md3DataGrid>()
            .ok_or_else(|| "not a grid".to_string())
    }
}

#[test]
fn ctrl_space_selects_the_column_and_shift_space_the_row() -> Result<(), String> {
    let mut m = Mounted::new(grid(10))?;
    m.grid_mut()?.focus_cell_at(3, 1);
    m.key(KeyCode::Space, false, true);
    let (rows, cols) = m.grid()?.selection_range().ok_or("no range")?;
    assert_eq!((rows.len(), cols), (10, 1..2), "whole column");
    m.grid_mut()?.focus_cell_at(3, 1);
    m.key(KeyCode::Space, true, false);
    let (rows, cols) = m.grid()?.selection_range().ok_or("no range")?;
    assert_eq!(rows, 2..3, "only the row");
    assert_eq!(cols.len(), 3, "all the columns");
    Ok(())
}

#[test]
fn ctrl_shift_end_and_home_extend_from_the_anchor() -> Result<(), String> {
    let mut m = Mounted::new(grid(10))?;
    m.grid_mut()?.focus_cell_at(4, 1);
    m.key(KeyCode::End, true, true);
    let (rows, cols) = m.grid()?.selection_range().ok_or("no range")?;
    assert_eq!((rows, cols), (3..10, 1..3));
    m.key(KeyCode::Home, true, true);
    let (rows, cols) = m.grid()?.selection_range().ok_or("no range")?;
    assert_eq!(
        (rows, cols),
        (0..4, 0..2),
        "the anchor stays on the start cell"
    );
    Ok(())
}

#[test]
fn ctrl_a_marks_every_cell() -> Result<(), String> {
    let mut m = Mounted::new(grid(6))?;
    m.grid_mut()?.focus_cell_at(2, 0);
    m.key(KeyCode::A, false, true);
    let (rows, cols) = m.grid()?.selection_range().ok_or("no range")?;
    assert_eq!((rows, cols), (0..6, 0..3));
    let copied = m.grid()?.copy_selection();
    assert_eq!(copied.lines().count(), 6);
    Ok(())
}

#[test]
fn value_filter_counts_instead_of_cutting_silently() -> Result<(), String> {
    let mut m = Mounted::new(grid(300).with_column_menu(true))?;
    m.grid_mut()?.open_filter("nome");
    let frame = Frame::draw(&mut m.root, W, H);
    let texts: Vec<String> = frame
        .text
        .iter()
        .chain(&frame.overlay_text)
        .map(|t| t.text.to_string())
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("200 / 300")),
        "a contagem aparece: {texts:?}"
    );
    Ok(())
}

struct Broken;
impl Clipboard for Broken {
    fn get_text(&self) -> PlatformResult<String> {
        Err(PlatformError::Failed("denied".into()))
    }
    fn set_text(&self, _text: &str) -> PlatformResult<()> {
        Err(PlatformError::Failed("denied".into()))
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "on wasm32 Ctrl+V waits for the browser's paste event (deferred paste)"
)]
fn clipboard_failures_reach_on_error() -> Result<(), String> {
    install_widget_clipboard(ClipboardService::with_backend(Arc::new(Broken)));
    let errors = Rc::new(RefCell::new(Vec::new()));
    let sink = errors.clone();
    let mut m = Mounted::new(grid(5).with_on_error(move |e| sink.borrow_mut().push(e.clone())))?;
    // The app runs in English; the message follows the layout locale.
    let mut engine = LayoutEngine::new();
    m.root.layout(
        &mut engine,
        &CssContext::new(W, H).with_locale(Locale::EnUs),
    );
    m.grid_mut()?.focus_cell_at(1, 0);
    m.key(KeyCode::C, false, true);
    m.key(KeyCode::V, false, true);
    install_widget_clipboard(ClipboardService::new_isolated());
    let errors = errors.borrow();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors.iter().all(|e| matches!(e, GridError::Clipboard(_))));
    let failure = ServiceError::Clipboard("denied".into());
    for e in errors.iter() {
        // The named source, not its text: `{e}`, `source()` and
        // `to_string_in` all work on what `on_error` receives.
        let source = std::error::Error::source(e).map(ToString::to_string);
        assert_eq!(source, Some(failure.to_string()), "{e:?}");
        assert_eq!(
            e.to_string_in(Locale::EnUs),
            failure.to_string_in(Locale::EnUs)
        );
        assert_eq!(
            e.to_string_in(Locale::PtBr),
            failure.to_string_in(Locale::PtBr)
        );
    }
    assert_ne!(
        failure.to_string_in(Locale::EnUs),
        failure.to_string_in(Locale::PtBr)
    );
    Ok(())
}

/// The save dialog of the CSV export is titled in the layout locale
/// (it was the literal "Exportar CSV").
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn csv_export_dialog_title_follows_the_layout_locale() -> Result<(), String> {
    let mock = Arc::new(MockPlatform::new());
    mock.push_file_response(Ok(None));
    let dialogs = FileDialogService::with_dialogs(mock.clone());
    let mut m = Mounted::new(grid(3))?;
    let mut engine = LayoutEngine::new();
    m.root.layout(
        &mut engine,
        &CssContext::new(W, H).with_locale(Locale::DeDe),
    );
    let (done, answered) = std::sync::mpsc::channel();
    m.grid()?
        .export_csv_to_file(&dialogs, move |result| {
            let _ = done.send(result);
        })
        .map_err(|e| e.to_string())?;
    let result = answered
        .recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    assert_eq!(result, Ok(None));
    let requests = mock.file_requests();
    let german = UiStrings::of(Locale::DeDe);
    assert_eq!(
        requests
            .iter()
            .map(|r| r.title.as_str())
            .collect::<Vec<_>>(),
        [german.grid_export_dialog_title]
    );
    assert_ne!(german.grid_export_dialog_title, "Exportar CSV");
    Ok(())
}

#[test]
fn deferred_paste_waits_for_the_paste_event() -> Result<(), String> {
    let clipboard = ClipboardService::new_isolated();
    install_widget_clipboard(clipboard.clone());
    clipboard.set_text("velho").map_err(|e| e.to_string())?;
    let mut m = Mounted::new(grid(5).with_deferred_paste(true))?;
    m.grid_mut()?.focus_cell_at(1, 2);
    m.key(KeyCode::V, false, true);
    assert!(m.grid()?.is_paste_pending(), "Ctrl+V espera");
    assert!(!m.root.tick_idle(), "waiting is not rest");
    // The browser paste event arrives and writes the new text.
    clipboard.set_text("42").map_err(|e| e.to_string())?;
    m.root.tick(0.016);
    assert!(!m.grid()?.is_paste_pending());
    assert_eq!(m.grid()?.copy_selection().trim(), "42");
    // Without paste, the deadline passes and it pastes whatever is there.
    m.grid_mut()?.focus_cell_at(2, 2);
    m.key(KeyCode::V, false, true);
    m.root.tick(PASTE_WAIT_SECS + 0.01);
    assert!(!m.grid()?.is_paste_pending());
    Ok(())
}

#[test]
fn wheel_keeps_the_editor_open() -> Result<(), String> {
    let mut m = Mounted::new(grid(200))?;
    m.grid_mut()?.focus_cell_at(2, 2);
    assert!(m.grid_mut()?.begin_edit());
    m.send(&DomEvent::new(DomEventKind::Wheel {
        delta_x: 0.0,
        delta_y: 10.0,
    }));
    m.root.tick(0.016);
    assert!(m.grid()?.is_editing(), "the wheel no longer commits");
    Ok(())
}
