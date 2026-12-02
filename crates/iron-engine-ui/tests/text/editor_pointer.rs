//! The code editor and the text area take the same
//! pointer gestures as the document: Shift+click extends the selection and a
//! double click selects the word. A line wider than the view scrolls so the
//! caret stays in view. Every test builds its own widgets; none depends on
//! another test's state.

use crate::support;
use support::*;

use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::engine::LayoutRect;
use iron_engine_ui::prelude::{Md3DocumentEditor, Md3TextArea};
use iron_engine_ui::widgets::Md3CodeEditor;

const TEXT: &str = "alpha beta gamma";

fn area() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 800.0, 400.0)
}

fn need<T>(value: Option<T>, what: &str) -> Result<T, String> {
    value.ok_or_else(|| format!("missing: {what}"))
}

fn focus() -> DomEvent {
    DomEvent::new(DomEventKind::Focus)
}

fn select_at(anchor: usize, focus: usize) -> DomEvent {
    DomEvent::new(DomEventKind::AccessibilitySetSelection { anchor, focus })
}

fn text_input(text: &str) -> DomEvent {
    DomEvent::new(DomEventKind::TextInput(text.to_owned()))
}

fn code_editor() -> Md3CodeEditor {
    Md3CodeEditor::from_text(TEXT).with_line_numbers(false)
}

fn text_area() -> Md3TextArea {
    Md3TextArea::new("Notes").with_value(TEXT)
}

/// Screen point on the caret of character `col`, measured on a fresh widget
/// made by `make`, so the probe never changes the widget under test.
fn point_at<T: Widget>(
    make: &dyn Fn() -> T,
    rect: LayoutRect,
    col: usize,
) -> Result<(f32, f32), String> {
    let mut probe = make();
    probe.handle_event(&focus(), rect);
    probe.handle_event(&select_at(col, col), rect);
    let caret = need(probe.ime_caret_area(rect), "caret")?;
    Ok((caret.x + 1.0, caret.y + caret.height * 0.5))
}

/// Plain click on `from`, then Shift+click on `col`: the selection runs
/// from `from` to `col`.
fn shift_click<T: Widget>(
    make: &dyn Fn() -> T,
    rect: LayoutRect,
    from: usize,
    col: usize,
) -> Result<T, String> {
    let mut widget = make();
    let (x0, y0) = point_at(make, rect, from)?;
    let (x1, y1) = point_at(make, rect, col)?;
    click(&mut widget, rect, x0, y0);
    widget.handle_event(
        &DomEvent::pointer_down(x1, y1, 0).with_modifiers(false, true, false),
        rect,
    );
    widget.handle_event(&DomEvent::pointer_up(x1, y1, 0), rect);
    Ok(widget)
}

#[test]
fn code_editor_shift_click_extends_the_selection_from_the_caret() -> Result<(), String> {
    let rect = area();
    let mut editor = shift_click(&code_editor, rect, 0, 5)?;
    editor.handle_event(&text_input("X"), rect);
    assert_eq!(editor.text(), "X beta gamma");
    Ok(())
}

#[test]
fn text_area_shift_click_extends_the_selection_from_the_caret() -> Result<(), String> {
    let rect = area();
    let mut area = shift_click(&text_area, rect, 0, 5)?;
    area.handle_event(&text_input("X"), rect);
    assert_eq!(area.text(), "X beta gamma");
    Ok(())
}

#[test]
fn code_editor_double_click_selects_the_word_under_the_pointer() -> Result<(), String> {
    let rect = area();
    let mut editor = code_editor();
    let (x, y) = point_at(&code_editor, rect, 7)?;
    click(&mut editor, rect, x, y);
    editor.handle_event(&DomEvent::double_click(x, y), rect);
    editor.handle_event(&text_input("X"), rect);
    assert_eq!(editor.text(), "alpha X gamma");
    Ok(())
}

#[test]
fn text_area_double_click_selects_the_word_under_the_pointer() -> Result<(), String> {
    let rect = area();
    let mut area = text_area();
    let (x, y) = point_at(&text_area, rect, 7)?;
    click(&mut area, rect, x, y);
    area.handle_event(&DomEvent::double_click(x, y), rect);
    area.handle_event(&text_input("X"), rect);
    assert_eq!(area.text(), "alpha X gamma");
    Ok(())
}

#[test]
fn code_editor_scrolls_a_long_line_so_the_caret_stays_in_view() -> Result<(), String> {
    let rect = LayoutRect::new(0.0, 0.0, 200.0, 200.0);
    let text = "x".repeat(400);
    let mut editor = Md3CodeEditor::from_text(&text).with_line_numbers(false);
    editor.handle_event(&focus(), rect);
    editor.handle_event(&select_at(400, 400), rect);
    let caret = need(editor.ime_caret_area(rect), "caret")?;
    assert!(
        caret.x >= rect.x && caret.x <= rect.x + rect.width,
        "caret at x {} is outside the view 0..{}",
        caret.x,
        rect.width
    );
    Ok(())
}

#[test]
fn document_sideways_wheel_stops_at_the_content_edge() -> Result<(), String> {
    let mut doc = Md3DocumentEditor::from_plain_text("Olá").with_word_wrap(false);
    let rect = std_layout(&mut doc, 300.0)?;
    let rect = LayoutRect::new(rect.x, rect.y, rect.width, 200.0);
    for _ in 0..20 {
        let mut wheel = DomEvent::new(DomEventKind::Wheel {
            delta_x: 500.0,
            delta_y: 0.0,
        });
        wheel.client_x = rect.x + 50.0;
        wheel.client_y = rect.y + 50.0;
        doc.handle_event(&wheel, rect);
    }
    let (_, text) = paint(&doc, rect);
    assert!(!text.is_empty(), "the line must stay drawn");
    let left = text.iter().map(|c| c.x).fold(f32::MAX, f32::min);
    assert!(
        left >= rect.x,
        "text drawn at x {left}, left of the view start {}",
        rect.x
    );
    Ok(())
}

/// The failure was seen (the text after the preedit was drawn at
/// the line start, under the preedit); the line is now split at the caret.
#[test]
fn code_editor_ime_preedit_in_the_middle_pushes_the_text_after_it() -> Result<(), String> {
    let rect = area();
    let mut editor = code_editor();
    editor.handle_event(&focus(), rect);
    editor.handle_event(&select_at(5, 5), rect);
    editor.handle_event(
        &DomEvent::new(DomEventKind::ImePreedit("ni".to_owned(), None)),
        rect,
    );
    let (_, text) = paint(&editor, rect);
    let preedit = need(
        text.iter().find(|c| c.text.as_str() == "ni"),
        "preedit drawn",
    )?;
    let tail = need(
        text.iter().find(|c| c.text.as_str().contains("beta")),
        "text after the caret drawn",
    )?;
    assert!(
        tail.x > preedit.x,
        "text after the preedit drawn at x {} under the preedit at x {}",
        tail.x,
        preedit.x
    );
    Ok(())
}
