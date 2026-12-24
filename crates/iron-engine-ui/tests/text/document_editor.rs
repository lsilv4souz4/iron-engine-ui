//! Document editor (`Md3DocumentEditor`) — virtual scrolling on
//! large documents, editing, search and export.

use crate::support;
use support::*;

use std::time::Instant;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;

fn big_text(lines: usize) -> String {
    (0..lines)
        .map(|i| format!("Linha {i}: o editor de documento rola sem dispor tudo."))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 100 thousand lines: opening, painting and scrolling stay within budget and only the
/// visible paragraphs are laid out.
/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn hundred_thousand_lines_open_and_scroll() -> Result<(), String> {
    let text = big_text(100_000);
    let t0 = Instant::now();
    let mut editor = Md3DocumentEditor::from_plain_text(&text);
    let open = t0.elapsed();
    let rect = std_layout(&mut editor, 900.0)?;
    let rect = LayoutRect::new(rect.x, rect.y, rect.width, 600.0);
    let t1 = Instant::now();
    let _ = paint(&editor, rect);
    let first_paint = t1.elapsed();
    assert_eq!(editor.model().len(), 100_000);
    let laid = editor.laid_out_paragraphs();
    assert!(laid < 200, "first paint laid out {laid} paragraphs");

    // 200 wheel steps (~2 frames each) and a jump to the end.
    let t2 = Instant::now();
    for _ in 0..200 {
        let wheel = DomEvent::new(DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -120.0,
        })
        .with_coords_of(rect.x + 50.0, rect.y + 50.0);
        editor.handle_event(&wheel, rect);
        let _ = paint(&editor, rect);
    }
    let per_frame = t2.elapsed() / 200;
    assert!(editor.scroll_offset() > 10_000.0);
    let t3 = Instant::now();
    let end = editor.content_height();
    editor.scroll_to(end);
    let _ = paint(&editor, rect);
    let jump = t3.elapsed();
    assert!(
        editor.visible_paragraphs().end >= 99_990,
        "{:?}",
        editor.visible_paragraphs()
    );

    // Typing at the end of a large document.
    editor.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    editor.handle_event(&key_ctrl(END), rect);
    let t4 = Instant::now();
    for c in ["a", "b", "c", "d", "e"] {
        editor.handle_event(&DomEvent::new(DomEventKind::TextInput(c.into())), rect);
        let _ = paint(&editor, rect);
    }
    let typing = t4.elapsed() / 5;
    assert!(editor.plain_text().ends_with("tudo.abcde"));
    let laid = editor.laid_out_paragraphs();
    println!(
        "100k lines: open {open:?}, 1st paint {first_paint:?}, scroll {per_frame:?}/frame, \
         jump to end {jump:?}, typing {typing:?}/key, paragraphs laid out {laid}"
    );
    assert!(laid < 20_000, "laid out {laid} paragraphs");
    // Wall-clock budgets only with IRON_TIME_BUDGETS; the laid-out
    // paragraph count above is the work check.
    if time_budgets() {
        assert!(per_frame.as_millis() < 50, "scroll {per_frame:?}");
        assert!(typing.as_millis() < 100, "typing {typing:?}");
    }
    Ok(())
}

fn key_ctrl(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl: true,
        alt: false,
    })
}

trait WithCoords {
    fn with_coords_of(self, x: f32, y: f32) -> Self;
}

impl WithCoords for DomEvent {
    fn with_coords_of(mut self, x: f32, y: f32) -> Self {
        self.client_x = x;
        self.client_y = y;
        self
    }
}

// ---------------------------------------------------------------------------
// Document editor: editing, selection, search, IME, RTL, accessibility and
// idleness. Every test paints before sending events, because the editor only
// knows the visible area after painting.
// ---------------------------------------------------------------------------

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::locale::{Locale, UiStrings};
use iron_engine_ui::services::{install_widget_clipboard, ClipboardService};
use iron_engine_ui::text::layout::TextLayout;
use iron_engine_ui::widgets::rich_text::{RichPos, SpanStyle};

fn kd(code: u32, shift: bool, ctrl: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift,
        ctrl,
        alt: false,
    })
}

fn focus_event() -> DomEvent {
    DomEvent::new(DomEventKind::Focus)
}

/// Creates the editor, lays it out, paints (sets the visible area) and focuses it.
fn focused(text: &str) -> Result<(Md3DocumentEditor, LayoutRect), String> {
    let mut editor = Md3DocumentEditor::from_plain_text(text);
    let lay = std_layout(&mut editor, 800.0)?;
    let rect = LayoutRect::new(lay.x, lay.y, lay.width, 400.0);
    let _ = paint(&editor, rect);
    editor.handle_event(&focus_event(), rect);
    let _ = paint(&editor, rect);
    Ok((editor, rect))
}

fn type_str(editor: &mut Md3DocumentEditor, rect: LayoutRect, s: &str) {
    for event in KeyDsl::type_text(s) {
        editor.handle_event(&event, rect);
    }
}

fn press(editor: &mut Md3DocumentEditor, rect: LayoutRect, chord: &str) -> Result<(), String> {
    let event = KeyDsl::press(chord)?;
    editor.handle_event(&event, rect);
    let _ = paint(editor, rect);
    Ok(())
}

#[test]
fn typing_and_enter_split_paragraphs() -> Result<(), String> {
    let (mut e, rect) = focused("")?;
    type_str(&mut e, rect, "ab");
    e.handle_event(&kd(ENTER, false, false), rect);
    type_str(&mut e, rect, "cd");
    assert_eq!(e.plain_text(), "ab\ncd");
    assert_eq!(e.model().len(), 2);
    assert_eq!(e.caret(), RichPos::new(1, 2));
    Ok(())
}

#[test]
fn backspace_at_paragraph_start_joins_with_previous() -> Result<(), String> {
    let (mut e, rect) = focused("ab\ncd")?;
    e.set_selection(RichPos::new(1, 0), RichPos::new(1, 0));
    let _ = paint(&e, rect);
    e.handle_event(&key(BACKSPACE), rect);
    assert_eq!(e.plain_text(), "abcd");
    assert_eq!(e.model().len(), 1);
    assert_eq!(e.caret(), RichPos::new(0, 2));
    Ok(())
}

#[test]
fn ctrl_z_and_ctrl_y_undo_and_redo_typing() -> Result<(), String> {
    let (mut e, rect) = focused("")?;
    type_str(&mut e, rect, "abc");
    press(&mut e, rect, "Ctrl+Z")?;
    assert_eq!(e.plain_text(), "");
    press(&mut e, rect, "Ctrl+Y")?;
    assert_eq!(e.plain_text(), "abc");
    assert!(e.can_undo());
    Ok(())
}

#[test]
fn consecutive_typing_coalesces_into_one_undo_step() -> Result<(), String> {
    let (mut e, rect) = focused("")?;
    type_str(&mut e, rect, "hello");
    press(&mut e, rect, "Ctrl+Z")?;
    assert_eq!(e.plain_text(), "", "continuous typing is one step");
    assert!(!e.can_undo());
    Ok(())
}

#[test]
fn typed_words_undo_one_word_at_a_time() -> Result<(), String> {
    // A space opens a new undo step, as in the code editor (same clock, so the
    // only break here is the word boundary).
    let clock = iron_engine_runtime::conductor::VirtualClock::new();
    let _time = clock.enter();
    let (mut e, rect) = focused("")?;
    type_str(&mut e, rect, "um dois");
    press(&mut e, rect, "Ctrl+Z")?;
    assert_eq!(e.plain_text(), "um ", "only 'dois' goes on the first undo");
    Ok(())
}

#[test]
fn shift_arrows_extend_selection() -> Result<(), String> {
    let (mut e, rect) = focused("hello")?;
    e.set_selection(RichPos::new(0, 0), RichPos::new(0, 0));
    let _ = paint(&e, rect);
    for _ in 0..3 {
        e.handle_event(&kd(RIGHT, true, false), rect);
    }
    assert_eq!(e.selected_text().as_deref(), Some("hel"));
    Ok(())
}

#[test]
fn ctrl_a_selects_whole_document() -> Result<(), String> {
    let (mut e, rect) = focused("ab\ncd")?;
    press(&mut e, rect, "Ctrl+A")?;
    assert_eq!(e.selected_text().as_deref(), Some("ab\ncd"));
    Ok(())
}

#[test]
fn home_and_end_move_to_line_edges() -> Result<(), String> {
    let (mut e, rect) = focused("hello world")?;
    if !TextLayout::has_font() {
        eprintln!("SKIPPED (no font): Home and End need text geometry");
        return Ok(());
    }
    e.set_selection(RichPos::new(0, 5), RichPos::new(0, 5));
    let _ = paint(&e, rect);
    e.handle_event(&key(END), rect);
    assert_eq!(e.caret(), RichPos::new(0, 11));
    e.handle_event(&key(HOME), rect);
    assert_eq!(e.caret(), RichPos::new(0, 0));
    Ok(())
}

#[test]
fn up_and_down_keep_a_sticky_column() -> Result<(), String> {
    let (mut e, rect) = focused("abcdef\nab\nabcdef")?;
    if !TextLayout::has_font() {
        eprintln!("SKIPPED (no font): the sticky column needs text geometry");
        return Ok(());
    }
    e.set_selection(RichPos::new(0, 4), RichPos::new(0, 4));
    let _ = paint(&e, rect);
    e.handle_event(&key(DOWN), rect);
    assert_eq!(e.caret().block, 1, "Down goes to the next paragraph");
    assert!(e.caret().offset <= 2, "a short line limits the column");
    e.handle_event(&key(DOWN), rect);
    assert_eq!(e.caret().block, 2);
    assert_eq!(e.caret().offset, 4, "the column returns to the original x");
    Ok(())
}

#[test]
fn mouse_drag_selects_text() -> Result<(), String> {
    let text = "hello world, this is a drag test";
    let (mut e, rect) = focused(text)?;
    if !TextLayout::has_font() {
        eprintln!("SKIPPED (no font): the drag needs text geometry");
        return Ok(());
    }
    let y = rect.y + 24.0;
    e.handle_event(&DomEvent::pointer_down(rect.x + 20.0, y, 0), rect);
    e.handle_event(&DomEvent::pointer_move(rect.x + 160.0, y), rect);
    e.handle_event(&DomEvent::pointer_up(rect.x + 160.0, y, 0), rect);
    let selected = e.selected_text().unwrap_or_default();
    assert!(!selected.is_empty(), "the drag selects text");
    assert!(selected.len() < text.len());
    Ok(())
}

#[test]
fn double_click_selects_a_word() -> Result<(), String> {
    let (mut e, rect) = focused("alpha beta gamma")?;
    if !TextLayout::has_font() {
        eprintln!("SKIPPED (no font): the double click needs text geometry");
        return Ok(());
    }
    let _ = paint(&e, rect);
    e.handle_event(&DomEvent::double_click(rect.x + 22.0, rect.y + 24.0), rect);
    assert_eq!(e.selected_text().as_deref(), Some("alpha"));
    Ok(())
}

#[test]
fn ctrl_right_moves_over_a_combining_accent_without_splitting_it() -> Result<(), String> {
    // "é" written as e + U+0301 is one grapheme; the word step must not stop
    // between the letter and its accent.
    let (mut e, rect) = focused("cafe\u{301} bar")?;
    e.set_selection(RichPos::new(0, 0), RichPos::new(0, 0));
    let _ = paint(&e, rect);
    e.handle_event(&kd(39, false, true), rect);
    assert_eq!(
        e.caret(),
        RichPos::new(0, 6),
        "the word 'café' ends after the accent"
    );
    Ok(())
}

#[test]
fn ctrl_left_moves_back_over_a_combining_accent_without_splitting_it() -> Result<(), String> {
    let (mut e, rect) = focused("cafe\u{301} bar")?;
    e.set_selection(RichPos::new(0, 10), RichPos::new(0, 10));
    let _ = paint(&e, rect);
    e.handle_event(&kd(37, false, true), rect);
    assert_eq!(e.caret(), RichPos::new(0, 7), "back to the start of 'bar'");
    e.handle_event(&kd(37, false, true), rect);
    assert_eq!(
        e.caret(),
        RichPos::new(0, 0),
        "back to the start of the whole 'café'"
    );
    Ok(())
}

#[test]
fn double_click_keeps_a_combining_accent_inside_the_word() -> Result<(), String> {
    let (mut e, rect) = focused("cafe\u{301} bar")?;
    assert!(
        TextLayout::has_font(),
        "no embedded font: double click not measured"
    );
    let _ = paint(&e, rect);
    e.handle_event(&DomEvent::double_click(rect.x + 22.0, rect.y + 24.0), rect);
    assert_eq!(e.selected_text().as_deref(), Some("cafe\u{301}"));
    Ok(())
}

#[test]
fn ctrl_arrows_and_ctrl_home_end_keep_word_and_document_moves() -> Result<(), String> {
    // Guard: keys of the shared map that already work on Windows keep their result.
    let (mut e, rect) = focused("ab cd ef")?;
    e.set_selection(RichPos::new(0, 0), RichPos::new(0, 0));
    let _ = paint(&e, rect);
    e.handle_event(&kd(39, false, true), rect);
    assert_eq!(e.caret(), RichPos::new(0, 2));
    e.handle_event(&kd(39, false, true), rect);
    assert_eq!(e.caret(), RichPos::new(0, 5));
    e.handle_event(&kd(37, false, true), rect);
    assert_eq!(e.caret(), RichPos::new(0, 3));
    e.handle_event(&kd(35, false, true), rect);
    assert_eq!(
        e.caret(),
        RichPos::new(0, 8),
        "Ctrl+End goes to the end of the document"
    );
    e.handle_event(&kd(36, false, true), rect);
    assert_eq!(
        e.caret(),
        RichPos::new(0, 0),
        "Ctrl+Home goes to the start of the document"
    );
    Ok(())
}

#[test]
fn ctrl_backspace_and_ctrl_delete_erase_by_word() -> Result<(), String> {
    // Guard: Ctrl+Backspace erases the word before; Ctrl+Delete, the word after.
    let (mut e, rect) = focused("ab cd ef")?;
    e.set_selection(RichPos::new(0, 5), RichPos::new(0, 5));
    let _ = paint(&e, rect);
    e.handle_event(&kd(8, false, true), rect);
    assert_eq!(e.plain_text(), "ab  ef");
    assert_eq!(e.caret(), RichPos::new(0, 3));
    e.handle_event(&kd(46, false, true), rect);
    assert_eq!(e.plain_text(), "ab ");
    Ok(())
}

#[test]
fn ctrl_b_on_selection_writes_bold_markdown() -> Result<(), String> {
    let (mut e, rect) = focused("hello")?;
    e.set_selection(RichPos::new(0, 0), RichPos::new(0, 5));
    press(&mut e, rect, "Ctrl+B")?;
    assert!(e.to_markdown().contains("**hello**"), "{}", e.to_markdown());
    assert!(e
        .model()
        .all_styled(RichPos::new(0, 0), RichPos::new(0, 5), SpanStyle::is_bold));
    Ok(())
}

#[test]
fn heading_and_list_export_to_html() -> Result<(), String> {
    let mut e = Md3DocumentEditor::from_plain_text("Título\nitem");
    e.set_selection(RichPos::new(0, 0), RichPos::new(0, 0));
    e.set_heading(2);
    e.set_selection(RichPos::new(1, 0), RichPos::new(1, 0));
    e.toggle_list(false);
    let html = e.to_html();
    assert!(html.contains("<h2>"), "{html}");
    assert!(html.contains("<ul>"), "{html}");
    Ok(())
}

#[test]
fn ctrl_f_opens_find_and_f3_cycles_matches() -> Result<(), String> {
    let (mut e, rect) = focused("foo bar foo baz foo")?;
    press(&mut e, rect, "Ctrl+F")?;
    assert!(e.is_find_open());
    type_str(&mut e, rect, "foo");
    assert_eq!(
        e.find_matches().len(),
        3,
        "the typed text goes to the search"
    );
    assert_eq!(
        e.plain_text(),
        "foo bar foo baz foo",
        "the document does not change"
    );
    let first = e.current_match().ok_or("no current match")?;
    press(&mut e, rect, "F3")?;
    assert_eq!(e.current_match(), Some((first + 1) % 3));
    press(&mut e, rect, "F3")?;
    assert_eq!(e.current_match(), Some((first + 2) % 3));
    Ok(())
}

#[test]
fn ctrl_h_replace_all_is_one_undo_step() -> Result<(), String> {
    let (mut e, rect) = focused("a-a-a")?;
    press(&mut e, rect, "Ctrl+H")?;
    assert!(e.is_find_open());
    e.set_find_query("a");
    let n = e.replace_all("a", "b", DocumentFindOptions::default());
    assert_eq!(n, 3);
    assert_eq!(e.plain_text(), "b-b-b");
    assert!(e.undo());
    assert_eq!(e.plain_text(), "a-a-a", "replace all is one step");
    assert!(!e.can_undo());
    Ok(())
}

#[test]
fn match_case_and_whole_word_options_filter_matches() -> Result<(), String> {
    let mut e = Md3DocumentEditor::from_plain_text("Foo foo foobar");
    e.open_find(false);
    e.set_find_query("foo");
    assert_eq!(e.find_matches().len(), 3, "default: case-insensitive");
    e.set_find_options(DocumentFindOptions {
        match_case: true,
        whole_word: false,
    });
    assert_eq!(e.find_matches().len(), 2);
    e.set_find_options(DocumentFindOptions {
        match_case: true,
        whole_word: true,
    });
    assert_eq!(e.find_matches().len(), 1, "only lowercase, isolated 'foo'");
    Ok(())
}

#[test]
fn ime_preedit_is_shown_then_commit_inserts_text() -> Result<(), String> {
    let (mut e, rect) = focused("")?;
    let preedit = KeyDsl::ime(&["ni"], "");
    KeyDsl::send(&mut e, rect, &preedit[..1]);
    let (_, text) = paint(&e, rect);
    assert!(
        text.iter().any(|c| c.text.as_str() == "ni"),
        "the preedit appears at the caret"
    );
    assert!(e.ime_caret_area(rect).is_some(), "IME area with focus");
    assert_eq!(e.plain_text(), "", "preedit does not change the document");

    KeyDsl::send(&mut e, rect, &KeyDsl::ime(&[], "你"));
    assert_eq!(e.plain_text(), "你");
    Ok(())
}

#[test]
fn ime_caret_area_is_none_without_focus() -> Result<(), String> {
    let mut e = Md3DocumentEditor::from_plain_text("abc");
    let lay = std_layout(&mut e, 800.0)?;
    let rect = LayoutRect::new(lay.x, lay.y, lay.width, 400.0);
    let _ = paint(&e, rect);
    assert!(e.ime_caret_area(rect).is_none());
    Ok(())
}

#[test]
fn rtl_paragraph_left_arrow_moves_forward_logically() -> Result<(), String> {
    let (mut e, rect) = focused("שלום עולם")?;
    if !TextLayout::has_font() {
        eprintln!("SKIPPED (no font): the right-to-left arrows need text geometry");
        return Ok(());
    }
    e.set_selection(RichPos::new(0, 0), RichPos::new(0, 0));
    let _ = paint(&e, rect);
    e.handle_event(&key(LEFT), rect);
    assert!(
        e.caret().offset > 0,
        "in an RTL paragraph the left arrow moves forward in the text: {:?}",
        e.caret()
    );
    Ok(())
}

#[test]
fn readonly_editor_refuses_typing() -> Result<(), String> {
    let mut e = Md3DocumentEditor::from_plain_text("fixo").with_readonly(true);
    let lay = std_layout(&mut e, 800.0)?;
    let rect = LayoutRect::new(lay.x, lay.y, lay.width, 400.0);
    let _ = paint(&e, rect);
    e.handle_event(&focus_event(), rect);
    type_str(&mut e, rect, "x");
    e.handle_event(&kd(ENTER, false, false), rect);
    e.handle_event(&key(BACKSPACE), rect);
    assert_eq!(e.plain_text(), "fixo");
    Ok(())
}

#[test]
fn copy_and_paste_use_isolated_clipboard() -> Result<(), String> {
    let clipboard = ClipboardService::new_isolated();
    install_widget_clipboard(clipboard.clone());
    let (mut e, rect) = focused("copia")?;
    e.set_selection(RichPos::new(0, 0), RichPos::new(0, 5));
    press(&mut e, rect, "Ctrl+C")?;
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("copia"));
    e.set_selection(RichPos::new(0, 5), RichPos::new(0, 5));
    press(&mut e, rect, "Ctrl+V")?;
    assert_eq!(e.plain_text(), "copiacopia");
    Ok(())
}

#[test]
fn exports_plain_html_and_markdown() -> Result<(), String> {
    let e = Md3DocumentEditor::from_markdown("# Título\n\n**forte** e *itálico*\n");
    assert_eq!(e.plain_text(), "Título\nforte e itálico");
    let html = e.to_html();
    assert!(html.contains("<h1>Título</h1>"), "{html}");
    assert!(html.contains("<strong>forte</strong>") || html.contains("<b>forte</b>"));
    let md = e.to_markdown();
    assert!(md.starts_with("# Título"), "{md}");
    assert!(md.contains("**forte**"), "{md}");
    let back = Md3DocumentEditor::from_markdown(&md);
    assert_eq!(back.plain_text(), e.plain_text());
    Ok(())
}

#[test]
fn unfocused_editor_is_idle() -> Result<(), String> {
    let mut e = Md3DocumentEditor::from_plain_text("repouso\nsem foco");
    let lay = std_layout(&mut e, 800.0)?;
    let rect = LayoutRect::new(lay.x, lay.y, lay.width, 400.0);
    assert_idle(&mut e, rect)
}

#[test]
fn focused_editor_settles_without_a_host_wake() -> Result<(), String> {
    let (mut e, _rect) = focused("com foco")?;
    let frames = settle(&mut e);
    assert!(
        frames.is_some(),
        "the cursor blinks without running forever"
    );
    assert!(!e.tick(FRAME), "tick() is false after settling");
    Ok(())
}

#[test]
fn wheel_scrolls_twenty_thousand_lines_lazily() -> Result<(), String> {
    let mut e = Md3DocumentEditor::from_plain_text(&big_text(20_000));
    let lay = std_layout(&mut e, 800.0)?;
    let rect = LayoutRect::new(lay.x, lay.y, lay.width, 400.0);
    let _ = paint(&e, rect);
    for _ in 0..30 {
        let wheel = DomEvent::new(DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -200.0,
        })
        .with_coords_of(rect.x + 40.0, rect.y + 40.0);
        e.handle_event(&wheel, rect);
        let _ = paint(&e, rect);
    }
    assert!(e.scroll_offset() > 1_000.0, "{}", e.scroll_offset());
    assert!(
        e.laid_out_paragraphs() < 500,
        "laid out {} paragraphs",
        e.laid_out_paragraphs()
    );
    Ok(())
}

#[test]
fn accessibility_node_is_a_labelled_text_field() -> Result<(), String> {
    let (e, rect) = focused("acessível")?;
    let strings = UiStrings::of(Locale::EnUs);
    let query = A11yQuery::of_widget(&e, rect);
    let fields = query.by_role(AccessibilityRole::TextField);
    assert_eq!(fields.len(), 1);
    assert_eq!(
        fields[0].label.as_deref(),
        Some(strings.document_editor_label)
    );
    query.assert_tree_valid()?;
    Ok(())
}

/// Clipboard private to the calling test: nothing is shared between tests.
fn isolated_clipboard() -> ClipboardService {
    let clipboard = ClipboardService::new_isolated();
    install_widget_clipboard(clipboard.clone());
    clipboard
}

#[test]
fn find_field_ctrl_v_pastes_into_the_query_not_the_document() -> Result<(), String> {
    let clipboard = isolated_clipboard();
    assert!(clipboard.set_text("alvo").is_ok());
    let (mut e, rect) = focused("alvo")?;
    press(&mut e, rect, "Ctrl+F")?;
    press(&mut e, rect, "Ctrl+V")?;
    assert_eq!(
        e.plain_text(),
        "alvo",
        "the document does not receive the paste"
    );
    assert_eq!(
        e.find_matches().len(),
        1,
        "the paste goes to the search field"
    );
    Ok(())
}

#[test]
fn find_field_ctrl_z_undoes_the_query_edit_not_the_document() -> Result<(), String> {
    let _clipboard = isolated_clipboard();
    let (mut e, rect) = focused("alvo alv")?;
    press(&mut e, rect, "Ctrl+F")?;
    type_str(&mut e, rect, "alvo");
    assert_eq!(e.find_matches().len(), 1, "search for 'alvo'");
    press(&mut e, rect, "Ctrl+Z")?;
    assert_eq!(
        e.find_matches().len(),
        2,
        "Ctrl+Z removes the last letter of the field"
    );
    assert_eq!(e.plain_text(), "alvo alv", "the document undoes nothing");
    Ok(())
}

#[test]
fn find_field_ctrl_y_redoes_the_undone_query_edit() -> Result<(), String> {
    let _clipboard = isolated_clipboard();
    let (mut e, rect) = focused("alvo alv")?;
    press(&mut e, rect, "Ctrl+F")?;
    type_str(&mut e, rect, "alvo");
    press(&mut e, rect, "Ctrl+Z")?;
    assert_eq!(e.find_matches().len(), 2, "Ctrl+Z before redo");
    press(&mut e, rect, "Ctrl+Y")?;
    assert_eq!(
        e.find_matches().len(),
        1,
        "Ctrl+Y redoes the letter in the field"
    );
    assert_eq!(e.plain_text(), "alvo alv");
    Ok(())
}

#[test]
fn find_field_ctrl_shift_z_redoes_the_undone_query_edit() -> Result<(), String> {
    let _clipboard = isolated_clipboard();
    let (mut e, rect) = focused("alvo alv")?;
    press(&mut e, rect, "Ctrl+F")?;
    type_str(&mut e, rect, "alvo");
    press(&mut e, rect, "Ctrl+Z")?;
    assert_eq!(e.find_matches().len(), 2, "Ctrl+Z before redo");
    press(&mut e, rect, "Ctrl+Shift+Z")?;
    assert_eq!(
        e.find_matches().len(),
        1,
        "Ctrl+Shift+Z redoes in the field"
    );
    assert_eq!(e.plain_text(), "alvo alv");
    Ok(())
}

#[test]
fn find_field_ctrl_a_selects_the_query_and_typing_replaces_it() -> Result<(), String> {
    let _clipboard = isolated_clipboard();
    let (mut e, rect) = focused("x y")?;
    press(&mut e, rect, "Ctrl+F")?;
    type_str(&mut e, rect, "ab");
    press(&mut e, rect, "Ctrl+A")?;
    let (a, b) = e.selection();
    assert_eq!(a, b, "Ctrl+A does not select the document");
    type_str(&mut e, rect, "x");
    assert_eq!(
        e.find_matches().len(),
        1,
        "the typed 'x' replaced 'ab' in the field"
    );
    assert_eq!(e.plain_text(), "x y");
    Ok(())
}

#[test]
fn find_field_ctrl_c_copies_the_query_selection() -> Result<(), String> {
    let clipboard = isolated_clipboard();
    let (mut e, rect) = focused("x y")?;
    press(&mut e, rect, "Ctrl+F")?;
    type_str(&mut e, rect, "abc");
    press(&mut e, rect, "Ctrl+A")?;
    press(&mut e, rect, "Ctrl+C")?;
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("abc"));
    assert_eq!(e.plain_text(), "x y", "the document is not copied");
    Ok(())
}

#[test]
fn find_field_ctrl_x_cuts_the_query_selection() -> Result<(), String> {
    let clipboard = isolated_clipboard();
    let (mut e, rect) = focused("x y")?;
    press(&mut e, rect, "Ctrl+F")?;
    type_str(&mut e, rect, "abc");
    press(&mut e, rect, "Ctrl+A")?;
    press(&mut e, rect, "Ctrl+X")?;
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("abc"));
    assert_eq!(e.find_matches().len(), 0, "the field became empty");
    assert_eq!(e.plain_text(), "x y", "the document is not cut");
    Ok(())
}

#[test]
fn find_field_ime_composition_is_drawn_in_the_bar() -> Result<(), String> {
    let _clipboard = isolated_clipboard();
    let (mut e, rect) = focused("你 abc")?;
    press(&mut e, rect, "Ctrl+F")?;
    let preedit = KeyDsl::ime(&["ni"], "");
    KeyDsl::send(&mut e, rect, &preedit[..1]);
    let (_, text) = paint(&e, rect);
    let composed: Vec<_> = text.iter().filter(|c| c.text.as_str() == "ni").collect();
    assert!(!composed.is_empty(), "the composition appears");
    assert!(
        composed.iter().all(|c| c.baseline_y < rect.y + 48.0),
        "the composition stays in the search bar, not at the document caret"
    );
    assert_eq!(
        e.plain_text(),
        "你 abc",
        "composition does not change the document"
    );
    KeyDsl::send(&mut e, rect, &KeyDsl::ime(&[], "你"));
    assert_eq!(
        e.find_matches().len(),
        1,
        "the committed text goes to the field"
    );
    assert_eq!(e.plain_text(), "你 abc");
    Ok(())
}

#[test]
fn find_field_escape_closes_the_bar_and_typing_returns_to_the_document() -> Result<(), String> {
    let _clipboard = isolated_clipboard();
    let (mut e, rect) = focused("abc")?;
    press(&mut e, rect, "Ctrl+F")?;
    type_str(&mut e, rect, "a");
    press(&mut e, rect, "Escape")?;
    assert!(!e.is_find_open(), "Esc closes the search");
    type_str(&mut e, rect, "x");
    assert!(e.plain_text().contains('x'), "{}", e.plain_text());
    Ok(())
}

#[test]
fn find_field_enter_and_shift_enter_go_to_next_and_previous_match() -> Result<(), String> {
    let _clipboard = isolated_clipboard();
    let (mut e, rect) = focused("a b a c a")?;
    press(&mut e, rect, "Ctrl+F")?;
    type_str(&mut e, rect, "a");
    assert_eq!(e.current_match(), Some(0));
    press(&mut e, rect, "Enter")?;
    assert_eq!(e.current_match(), Some(1), "Enter goes to the next");
    press(&mut e, rect, "Shift+Enter")?;
    assert_eq!(
        e.current_match(),
        Some(0),
        "Shift+Enter goes back to the previous"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// The screen reader gets value, caret and selection, and the
// document answers its set-value and set-selection actions.
// ---------------------------------------------------------------------------

fn field_text(e: &Md3DocumentEditor, rect: LayoutRect) -> Option<(String, usize, usize, bool)> {
    let query = A11yQuery::of_widget(e, rect);
    let fields = query.by_role(AccessibilityRole::TextField);
    fields.first().and_then(|n| {
        n.text
            .as_ref()
            .map(|t| (t.value.clone(), t.anchor, t.focus, t.readonly))
    })
}

#[test]
fn a11y_publishes_plain_value_caret_and_selection() -> Result<(), String> {
    let (mut e, rect) = focused("ab\ncd")?;
    e.set_selection(RichPos::new(0, 1), RichPos::new(1, 1));
    let (value, anchor, focus, readonly) =
        field_text(&e, rect).ok_or("the node does not publish AccessibleText")?;
    assert_eq!(value, "ab\ncd");
    assert_eq!((anchor, focus, readonly), (1, 4, false));
    Ok(())
}

#[test]
fn a11y_value_is_the_whole_document_not_only_the_visible_part() -> Result<(), String> {
    let text = big_text(2_000);
    let mut e = Md3DocumentEditor::from_plain_text(&text);
    let rect = std_layout(&mut e, 900.0)?;
    let rect = LayoutRect::new(rect.x, rect.y, rect.width, 300.0);
    let _ = paint(&e, rect);
    let (value, ..) = field_text(&e, rect).ok_or("no AccessibleText")?;
    assert_eq!(value, text);
    Ok(())
}

#[test]
fn a11y_set_selection_moves_the_caret() -> Result<(), String> {
    let (mut e, rect) = focused("ab\ncd")?;
    let r = e.handle_event(
        &DomEvent::new(DomEventKind::AccessibilitySetSelection {
            anchor: 1,
            focus: 4,
        }),
        rect,
    );
    assert_eq!(r, EventResponse::Consumed);
    assert_eq!(e.selection(), (RichPos::new(0, 1), RichPos::new(1, 1)));
    assert_eq!(e.caret(), RichPos::new(1, 1));
    let (_, anchor, focus, _) = field_text(&e, rect).ok_or("no AccessibleText")?;
    assert_eq!((anchor, focus), (1, 4));
    Ok(())
}

#[test]
fn a11y_indices_count_graphemes_not_bytes() -> Result<(), String> {
    let (mut e, rect) = focused("é👍\nçb")?;
    e.set_selection(RichPos::new(1, 0), RichPos::new(1, "ç".len()));
    let (_, anchor, focus, _) = field_text(&e, rect).ok_or("no AccessibleText")?;
    assert_eq!((anchor, focus), (3, 4));
    e.handle_event(
        &DomEvent::new(DomEventKind::AccessibilitySetSelection {
            anchor: 1,
            focus: 2,
        }),
        rect,
    );
    assert_eq!(e.selected_text().as_deref(), Some("👍"));
    Ok(())
}

#[test]
fn a11y_set_value_replaces_the_text() -> Result<(), String> {
    let (mut e, rect) = focused("antigo")?;
    let r = e.handle_event(
        &DomEvent::new(DomEventKind::AccessibilitySetValue(
            "novo\ntexto".to_owned(),
        )),
        rect,
    );
    assert_eq!(r, EventResponse::Consumed);
    assert_eq!(e.plain_text(), "novo\ntexto");
    let (value, ..) = field_text(&e, rect).ok_or("no AccessibleText")?;
    assert_eq!(value, "novo\ntexto");
    Ok(())
}

#[test]
fn a11y_readonly_ignores_set_value_and_reports_readonly() -> Result<(), String> {
    let (e, rect) = focused("fixo")?;
    let mut e = e.with_readonly(true);
    let r = e.handle_event(
        &DomEvent::new(DomEventKind::AccessibilitySetValue("x".to_owned())),
        rect,
    );
    assert_eq!(r, EventResponse::Ignored);
    assert_eq!(e.plain_text(), "fixo");
    let (_, _, _, readonly) = field_text(&e, rect).ok_or("no AccessibleText")?;
    assert!(readonly);
    Ok(())
}
