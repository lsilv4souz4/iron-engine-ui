//! Ctrl+C/X/V/A in the text field and code editor go
//! through the widget clipboard. Every test installs an isolated clipboard,
//! so the system clipboard is never touched.

use crate::support::widgets::ctrl;
use crate::support::widgets::isolated_clipboard;
use iron_engine_ui::core::widget::{EventResponse, Widget};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::engine::LayoutRect;
use iron_engine_ui::services::PlatformServices;
use iron_engine_ui::widgets::{Md3CodeEditor, Md3TextField};

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 320.0, 240.0)
}

fn focused_field(value: &str) -> Md3TextField {
    let mut field = Md3TextField::new("Field").with_value(value);
    field.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
    field
}

#[test]
fn text_field_copy_cut_paste_round_trip() {
    let clipboard = isolated_clipboard();
    let mut field = focused_field("Olá mundo");

    assert_eq!(
        field.handle_event(&ctrl(65), rect()),
        EventResponse::Consumed
    );
    assert_eq!(
        field.handle_event(&ctrl(67), rect()),
        EventResponse::Consumed
    );
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("Olá mundo"));
    assert_eq!(
        field.value(),
        "Olá mundo",
        "copy leaves the value untouched"
    );

    field.set_selection_anchor(Some(4));
    field.set_cursor_pos(9);
    assert_eq!(
        field.handle_event(&ctrl(88), rect()),
        EventResponse::Consumed
    );
    assert_eq!(field.value(), "Olá ");
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("mundo"));

    assert!(clipboard.set_text("Rust\r\nfeliz\n").is_ok());
    assert_eq!(
        field.handle_event(&ctrl(86), rect()),
        EventResponse::Consumed
    );
    assert_eq!(
        field.value(),
        "Olá Rustfeliz",
        "single-line field strips breaks"
    );
    assert_eq!(field.cursor_pos(), 13);

    // Undo restores the value before the paste.
    assert_eq!(
        field.handle_event(&ctrl(90), rect()),
        EventResponse::Consumed
    );
    assert_eq!(field.value(), "Olá ");
}

#[test]
fn paste_replaces_the_selection() {
    let clipboard = isolated_clipboard();
    let mut field = focused_field("abcdef");
    field.set_selection_anchor(Some(1));
    field.set_cursor_pos(3);
    assert!(clipboard.set_text("XY").is_ok());
    assert_eq!(
        field.handle_event(&ctrl(86), rect()),
        EventResponse::Consumed
    );
    assert_eq!(field.value(), "aXYdef");
}

#[test]
fn password_is_never_copied_or_cut() {
    let clipboard = isolated_clipboard();
    assert!(clipboard.set_text("anterior").is_ok());
    let mut field = focused_field("segredo");
    field.set_password(true);
    field.set_show_password(true);

    field.handle_event(&ctrl(65), rect());
    assert_eq!(field.selected_text(), None);
    field.handle_event(&ctrl(67), rect());
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("anterior"));
    field.handle_event(&ctrl(88), rect());
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("anterior"));
    assert_eq!(field.value(), "segredo", "cut must not delete a password");

    // Pasting into a password field is allowed.
    field.handle_event(&ctrl(65), rect());
    assert_eq!(
        field.handle_event(&ctrl(86), rect()),
        EventResponse::Consumed
    );
    assert_eq!(field.value(), "anterior");
}

#[test]
fn read_only_field_copies_but_never_cuts_or_pastes() {
    let clipboard = isolated_clipboard();
    let mut field = Md3TextField::new("Read only")
        .with_value("fixo")
        .with_readonly(true);
    field.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
    field.handle_event(&ctrl(65), rect());

    assert_eq!(
        field.handle_event(&ctrl(67), rect()),
        EventResponse::Consumed
    );
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("fixo"));

    assert_eq!(
        field.handle_event(&ctrl(88), rect()),
        EventResponse::Ignored
    );
    assert!(clipboard.set_text("novo").is_ok());
    assert_eq!(
        field.handle_event(&ctrl(86), rect()),
        EventResponse::Ignored
    );
    assert_eq!(field.value(), "fixo");
    assert!(!field.paste_text("novo"));
}

#[test]
fn unfocused_field_ignores_clipboard_shortcuts() {
    let clipboard = isolated_clipboard();
    assert!(clipboard.set_text("x").is_ok());
    let mut field = Md3TextField::new("Field").with_value("abc");
    assert_eq!(
        field.handle_event(&ctrl(86), rect()),
        EventResponse::Ignored
    );
    assert_eq!(field.value(), "abc");
}

#[test]
fn code_editor_copy_cut_paste_keep_newlines() {
    let clipboard = isolated_clipboard();
    let mut editor = Md3CodeEditor::from_text("fn main() {\n    run();\n}");
    editor.is_focused = true;

    assert_eq!(
        editor.handle_event(&ctrl(65), rect()),
        EventResponse::Consumed
    );
    assert_eq!(
        editor.handle_event(&ctrl(67), rect()),
        EventResponse::Consumed
    );
    assert_eq!(
        clipboard.get_text().ok().as_deref(),
        Some("fn main() {\n    run();\n}")
    );

    assert_eq!(
        editor.handle_event(&ctrl(88), rect()),
        EventResponse::Consumed
    );
    assert_eq!(editor.text(), "");

    assert!(clipboard.set_text("a\r\nb\n").is_ok());
    assert_eq!(
        editor.handle_event(&ctrl(86), rect()),
        EventResponse::Consumed
    );
    assert_eq!(editor.text(), "a\nb\n");
    assert_eq!(editor.lines().len(), 3);
}

#[test]
fn read_only_editor_copies_only() {
    let clipboard = isolated_clipboard();
    let mut editor = Md3CodeEditor::from_text("let x = 1;").with_readonly(true);
    editor.is_focused = true;
    editor.handle_event(&ctrl(65), rect());
    assert_eq!(
        editor.handle_event(&ctrl(67), rect()),
        EventResponse::Consumed
    );
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("let x = 1;"));
    assert_eq!(
        editor.handle_event(&ctrl(88), rect()),
        EventResponse::Ignored
    );
    assert!(clipboard.set_text("outro").is_ok());
    assert_eq!(
        editor.handle_event(&ctrl(86), rect()),
        EventResponse::Ignored
    );
    assert_eq!(editor.text(), "let x = 1;");
}

#[test]
fn isolated_platform_services_never_reach_the_system() {
    let services = PlatformServices::new_isolated();
    assert!(services.clipboard.is_isolated());
    assert!(services.open_url.is_isolated());
    services.install_for_widgets();

    let mut field = focused_field("via serviços");
    field.handle_event(&ctrl(65), rect());
    field.handle_event(&ctrl(67), rect());
    assert_eq!(
        services.clipboard.get_text().ok().as_deref(),
        Some("via serviços")
    );

    assert!(services.open_url("https://example.com/docs").is_ok());
    assert!(services
        .open_url("file:///C:/Windows/System32/calc.exe")
        .is_err());
    assert_eq!(services.open_url.opened(), vec!["https://example.com/docs"]);
    assert_eq!(
        services.file_dialog.open_file("Open", None).ok().flatten(),
        Some(std::path::PathBuf::from("snapshot.json"))
    );
}

// ---- Outside text, line breaks, history, scroll ----

use iron_engine_ui::widgets::Md3TextArea;

fn focused_area(value: &str) -> Md3TextArea {
    let mut area = Md3TextArea::new("Notes").with_value(value);
    area.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
    area
}

/// One break rule, CRLF and lone CR both become one break, in both editors.
#[test]
fn r62_e4_set_text_normalizes_breaks_in_both_editors() {
    let mut code = Md3CodeEditor::from_text("a\r\nb\rc");
    assert_eq!(code.lines().len(), 3, "from_text: {:?}", code.lines());
    code.set_text("a\rb\r\nc");
    assert_eq!(code.text(), "a\nb\nc");
    assert_eq!(code.lines().len(), 3);

    let mut area = Md3TextArea::new("Notes");
    area.set_text("a\rb\r\nc");
    assert_eq!(area.text(), "a\nb\nc");
}

#[test]
fn r62_e4_accessibility_set_value_normalizes_lone_cr() {
    let mut area = focused_area("x");
    area.handle_event(
        &DomEvent::new(DomEventKind::AccessibilitySetValue("a\rb\r\nc".into())),
        rect(),
    );
    assert_eq!(area.text(), "a\nb\nc");
}

/// Replacing the whole text clears the undo history in both.
#[test]
fn r62_e5_set_text_clears_history_in_both_editors() {
    let mut code = Md3CodeEditor::from_text("old file");
    code.is_focused = true;
    code.set_text("new file");
    code.handle_event(&ctrl(90), rect());
    assert_eq!(
        code.text(),
        "new file",
        "Ctrl+Z must not bring the old file"
    );

    let mut area = focused_area("old");
    area.set_text("new");
    area.handle_event(&ctrl(90), rect());
    assert_eq!(area.text(), "new");
}

/// Scrolled to line 900, then a short text: the view is not blank.
#[test]
fn r62_e6_scroll_is_clamped_after_set_text() {
    let long = (0..1000)
        .map(|i| format!("l{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut code = Md3CodeEditor::from_text(&long);
    code.scroll_line_offset = 900;
    code.set_text("curto");
    assert_eq!(code.scroll_line_offset, 0);
}

/// Paste above the cap is refused with a flag, history kept.
#[test]
fn r62_e7_oversized_paste_is_refused_and_keeps_history() {
    let clipboard = isolated_clipboard();
    let big = "x".repeat(2 * 1024 * 1024);

    let mut code = Md3CodeEditor::from_text("");
    code.is_focused = true;
    assert!(clipboard.set_text("ab").is_ok());
    code.handle_event(&ctrl(86), rect());
    assert!(clipboard.set_text(&big).is_ok());
    code.handle_event(&ctrl(86), rect());
    assert_eq!(code.text(), "ab", "oversized paste refused");
    assert!(code.paste_refused());
    code.handle_event(&ctrl(90), rect());
    assert_eq!(code.text(), "", "history kept: the first paste undoes");

    let mut area = focused_area("");
    assert!(clipboard.set_text("ab").is_ok());
    area.handle_event(&ctrl(86), rect());
    assert!(!area.paste_text(&big));
    assert_eq!(area.text(), "ab");
    assert!(area.paste_refused());
    area.handle_event(&ctrl(90), rect());
    assert_eq!(area.text(), "");
}

/// Controls and direction marks go, tab and breaks stay.
#[test]
fn r62_e15_paste_strips_controls_and_direction_marks() {
    let clipboard = isolated_clipboard();
    let dirty = "a\0b\u{1b}c\u{202e}d\te\u{2066}f\r\ng\u{7f}";
    assert!(clipboard.set_text(dirty).is_ok());

    let mut code = Md3CodeEditor::from_text("");
    code.is_focused = true;
    code.handle_event(&ctrl(86), rect());
    assert_eq!(code.text(), "abcd\tef\ng");

    let mut area = focused_area("");
    area.handle_event(&ctrl(86), rect());
    assert_eq!(area.text(), "abcd\tef\ng");
}
