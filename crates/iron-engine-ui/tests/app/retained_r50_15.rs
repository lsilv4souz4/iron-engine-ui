//! The text inputs and editors take part in the retained contract:
//! the code editor, the text area, the rich text, the number, OTP and
//! password fields, the search bar and the document editor. Before, none of
//! them was ever clean, so every frame of a page holding one laid the whole
//! page out again and repainted: paid on every hover and key, hidden at rest
//! only because the window draws no frame then.
//!
//! Each widget alone settles to frames the paint cache skips whole (also
//! focused, under reduced motion, where the caret does not blink); and every
//! input it handles (hover, focus, typing, IME, selection, deleting, undo,
//! scrolling, blur, a bound value changed by the app, a field changed on the
//! mounted widget) is on the next frames exactly as a twin window that
//! paints everything from scratch every frame draws it.
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    ListItem, Md3CodeEditor, Md3DocumentEditor, Md3NumberField, Md3OtpField, Md3PasswordField,
    Md3RichText, Md3SearchBar, Md3TextArea, RichText,
};

use crate::retained_twin::Twin;

/// Far from every widget under test: a press there blurs it.
const OUTSIDE: LogicalPoint = LogicalPoint::new(580.0, 390.0);

fn column(widget: impl Widget + 'static, below: &str) -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(40.0).with_gap(12.0);
    col.add_child(widget);
    col.add_child(Md3Text::new(below));
    col
}

fn code_page() -> (FlexContainer, WidgetId) {
    let editor = Md3CodeEditor::from_text(
        "// R50 editor\nfn main() {\n    println!(\"R50\");\n}\nlet a = 1;\nlet b = 2;\nlet c = 3;\nlet d = 4;\nlet e = 5;\nlet f = 6;\nlet g = 7;\nlet h = 8;",
    )
    .with_title("R50 code")
    .with_height(CssValue::Dp(160.0));
    let id = editor.id;
    (column(editor, "R50 below the editor"), id)
}

fn area_page(value: Signal<String>) -> (FlexContainer, WidgetId) {
    let area = Md3TextArea::new("R50 Comment")
        .with_rows(2, Some(4))
        .with_supporting_text("R50 support")
        .with_max_length(200)
        .with_value_prop(value);
    let id = area.id;
    (column(area, "R50 below the area"), id)
}

fn rich_page() -> (FlexContainer, WidgetId) {
    let rich = Md3RichText::new(RichText::from_html(
        "<h2>R50 title</h2><p>R50 text with <a href=\"https://example.com\">a link</a> and more text.</p><p>R50 second paragraph.</p>",
    ))
    .with_on_link(|_| {});
    let id = rich.id();
    (column(rich, "R50 below the text"), id)
}

fn number_page(value: Signal<f64>) -> (FlexContainer, WidgetId) {
    let field = Md3NumberField::new("R50 Quantity", value)
        .with_range(0.0, 100.0)
        .with_supporting_text("R50 from 0 to 100");
    let id = field.id();
    (column(field, "R50 below the number"), id)
}

fn otp_page(value: Signal<String>) -> (FlexContainer, WidgetId) {
    let otp = Md3OtpField::new(6).with_value(value);
    let id = otp.id();
    (column(otp, "R50 below the code"), id)
}

fn password_page(value: Signal<String>) -> (FlexContainer, WidgetId) {
    let field = Md3PasswordField::new("R50 Password")
        .with_supporting_text("R50 password support")
        .with_value(value);
    let id = field.id();
    (column(field, "R50 below the password"), id)
}

fn search_page(value: Signal<String>) -> (FlexContainer, WidgetId) {
    let bar = Md3SearchBar::new("R50 Search")
        .with_suggestions(vec![
            ListItem::new("R50 apple"),
            ListItem::new("R50 banana"),
            ListItem::new("R50 cashew"),
        ])
        .with_value_prop(value);
    let id = bar.id;
    (column(bar, "R50 below the search"), id)
}

fn document_page() -> (FlexContainer, WidgetId) {
    let editor = Md3DocumentEditor::from_markdown(
        "# R50 document\n\nR50 first paragraph with **bold**.\n\nR50 second paragraph.",
    )
    .with_height(CssValue::Dp(200.0));
    let id = editor.id();
    (column(editor, "R50 below the document"), id)
}

/// The editing inputs every text widget handles, each compared with the
/// twin painted from scratch.
fn edits(twin: &mut Twin, what: &str) {
    let at = twin.center();
    twin.both(|app| {
        app.pointer_moved(at);
    });
    twin.assert_same(&format!("{what}: hover"));
    twin.click(at);
    twin.assert_same(&format!("{what}: focus by click"));
    twin.both(|app| {
        app.inject_text_commit("abc".into());
    });
    twin.assert_same(&format!("{what}: typing"));
    twin.both(|app| {
        app.inject_ime_preedit("ã".into(), Some((1, 1)));
    });
    twin.assert_same(&format!("{what}: IME preedit"));
    twin.both(|app| {
        app.inject_text_commit("ã".into());
    });
    twin.assert_same(&format!("{what}: IME commit"));
    // Shift+Left twice: a selection of two graphemes.
    twin.both(|app| {
        app.inject_key_with(37, true, false, false);
        app.inject_key_with(37, true, false, false);
    });
    twin.assert_same(&format!("{what}: selection"));
    twin.both(|app| {
        app.inject_key_with(8, false, false, false);
    });
    twin.assert_same(&format!("{what}: Backspace over the selection"));
    twin.both(|app| {
        app.inject_key_with(90, false, true, false);
    });
    twin.assert_same(&format!("{what}: undo"));
    twin.both(|app| {
        app.inject_key_with(36, false, false, false);
    });
    twin.assert_same(&format!("{what}: Home"));
    twin.both(|app| {
        app.inject_wheel(at, 0.0, 60.0);
    });
    twin.assert_same(&format!("{what}: wheel"));
    twin.click(OUTSIDE);
    twin.assert_same(&format!("{what}: blur by a press outside"));
    twin.assert_rests(&format!("{what} after the edits"));
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_code_editor_at_rest_skips_its_frames() {
    let mut twin = Twin::new(code_page);
    twin.assert_rests("code editor");
    let at = twin.center();
    twin.click(at);
    twin.assert_rests("focused code editor");
}

#[test]
fn the_code_editor_shows_every_edit_on_the_next_frame() {
    let mut twin = Twin::new(code_page);
    edits(&mut twin, "code editor");
    // The app changes the mounted editor (text and a public field).
    twin.change_first::<Md3CodeEditor>(|e| e.set_text("// R50 new text\nfn r50() {}"));
    twin.assert_same("code editor: set_text on the mounted editor");
    twin.change_first::<Md3CodeEditor>(|e| e.height = CssValue::Dp(220.0));
    twin.assert_same("code editor: height changed on the mounted editor");
    twin.change_first::<Md3CodeEditor>(|e| e.set_line_numbers(false));
    twin.assert_same("code editor: gutter hidden");
    twin.assert_rests("code editor after the changes");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_text_area_at_rest_skips_its_frames() {
    let mut twin = Twin::new(|| area_page(Signal::new("R50 line".into())));
    twin.assert_rests("text area");
    let at = twin.center();
    twin.click(at);
    twin.assert_rests("focused text area");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_text_area_shows_every_edit_on_the_next_frame() {
    let values = std::cell::RefCell::new(Vec::new());
    let mut twin = Twin::new(|| {
        let value = Signal::new(String::from("R50 line"));
        values.borrow_mut().push(value);
        area_page(value)
    });
    let values = values.into_inner();
    edits(&mut twin, "text area");
    // Enter adds rows: the area grows and moves the text below.
    let before = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    let at = twin.center();
    twin.click(at);
    twin.both(|app| {
        app.inject_key_with(35, false, true, false);
        app.inject_key_with(13, false, false, false);
        app.inject_key_with(13, false, false, false);
        app.inject_key_with(13, false, false, false);
    });
    twin.assert_same("text area: new lines");
    let grown = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    assert!(
        grown.height > before.height,
        "the rows are laid out: {before:?} -> {grown:?}"
    );
    twin.click(OUTSIDE);
    twin.assert_rests("text area after the new lines");
    // A bound value changes outside any event.
    twin.outside(&values, |value| {
        value.set("R50 app value\nwith two lines\nand three\nand four".into())
    });
    twin.assert_same("text area: bound value changed");
    twin.assert_rests("text area after the bound value");
    twin.change_first::<Md3TextArea>(|a| a.set_error(Some("R50 error".into())));
    twin.assert_same("text area: error set on the mounted area");
    twin.assert_rests("text area after the error");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_rich_text_at_rest_skips_its_frames() {
    let mut twin = Twin::new(rich_page);
    twin.assert_rests("rich text");
    let at = twin.center();
    twin.click(at);
    twin.assert_rests("focused rich text");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_rich_text_shows_selection_links_and_content_on_the_next_frame() {
    let mut twin = Twin::new(rich_page);
    let r = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    let start = LogicalPoint::new(r.x + 4.0, r.y + 8.0);
    let end = LogicalPoint::new(r.x + r.width * 0.6, r.y + r.height * 0.7);
    // A drag selection.
    twin.both(|app| {
        app.pointer_moved(start);
        app.pointer_button(true, 0);
        app.pointer_moved(end);
    });
    twin.assert_same("rich text: dragging a selection");
    twin.both(|app| {
        app.pointer_button(false, 0);
    });
    twin.assert_same("rich text: selection released");
    twin.both(|app| {
        app.inject_key_with(39, true, false, false);
    });
    twin.assert_same("rich text: Shift+Right");
    twin.both(|app| {
        app.inject_key_with(27, false, false, false);
    });
    twin.assert_same("rich text: Escape clears the selection");
    twin.both(|app| {
        app.inject_key_with(65, false, true, false);
    });
    twin.assert_same("rich text: Ctrl+A");
    twin.both(|app| {
        app.inject_key_with(9, false, false, false);
    });
    twin.assert_same("rich text: Tab to the link");
    twin.click(OUTSIDE);
    twin.assert_same("rich text: blur");
    twin.assert_rests("rich text after the inputs");
    twin.change_first::<Md3RichText>(|w| {
        w.set_content(RichText::from_html(
            "<p>R50 new content, longer, taking more than one line at the test window width to move the text below.</p><p>R50 other.</p><p>R50 one more.</p>",
        ))
    });
    twin.assert_same("rich text: content replaced");
    twin.assert_rests("rich text after the new content");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_number_field_at_rest_skips_its_frames() {
    let mut twin = Twin::new(|| number_page(Signal::new(5.0)));
    twin.assert_rests("number field");
    let at = twin.center();
    twin.click(at);
    twin.assert_rests("focused number field");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_number_field_shows_steps_text_and_its_value_on_the_next_frame() {
    let values = std::cell::RefCell::new(Vec::new());
    let mut twin = Twin::new(|| {
        let value = Signal::new(5.0);
        values.borrow_mut().push(value);
        number_page(value)
    });
    let values = values.into_inner();
    let r = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    let at = twin.center();
    twin.both(|app| {
        app.pointer_moved(at);
    });
    twin.assert_same("number field: hover");
    twin.click(at);
    twin.assert_same("number field: focus");
    twin.both(|app| {
        app.inject_key_with(38, false, false, false);
    });
    twin.assert_same("number field: arrow up");
    twin.both(|app| {
        app.inject_key_with(33, false, false, false);
    });
    twin.assert_same("number field: Page Up");
    twin.both(|app| {
        app.inject_text_commit("x".into());
    });
    twin.assert_same("number field: invalid text");
    twin.both(|app| {
        app.inject_key_with(13, false, false, false);
    });
    twin.assert_same("number field: Enter on invalid text");
    twin.both(|app| {
        app.inject_key_with(8, false, false, false);
        app.inject_text_commit("7".into());
    });
    twin.assert_same("number field: typed a digit");
    twin.click(OUTSIDE);
    twin.assert_same("number field: blur commits");
    // The plus button (at the trailing end of the field).
    let plus = LogicalPoint::new(r.x + r.width - 20.0, r.y + 28.0);
    twin.click(plus);
    twin.assert_same("number field: plus button");
    twin.click(OUTSIDE);
    twin.assert_rests("number field after the inputs");
    twin.outside(&values, |value| value.set(42.0));
    twin.assert_same("number field: bound value changed");
    twin.assert_rests("number field after the bound value");
    twin.change_first::<Md3NumberField>(|f| f.set_value(9.0));
    twin.assert_same("number field: set_value on the mounted field");
    twin.assert_rests("number field after set_value");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn an_otp_field_at_rest_skips_its_frames() {
    let mut twin = Twin::new(|| otp_page(Signal::new(String::new())));
    twin.assert_rests("OTP field");
    let at = twin.center();
    twin.click(at);
    twin.assert_rests("focused OTP field");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_otp_field_shows_every_digit_on_the_next_frame() {
    let values = std::cell::RefCell::new(Vec::new());
    let mut twin = Twin::new(|| {
        let value = Signal::new(String::new());
        values.borrow_mut().push(value);
        otp_page(value)
    });
    let values = values.into_inner();
    let r = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    let first = LogicalPoint::new(r.x + 24.0, r.y + r.height * 0.5);
    twin.click(first);
    twin.assert_same("OTP field: focus");
    twin.both(|app| {
        app.inject_text_commit("1".into());
        app.inject_text_commit("2".into());
    });
    twin.assert_same("OTP field: two digits");
    twin.both(|app| {
        app.inject_key_with(8, false, false, false);
    });
    twin.assert_same("OTP field: Backspace");
    twin.both(|app| {
        app.inject_key_with(35, false, false, false);
    });
    twin.assert_same("OTP field: End");
    twin.both(|app| {
        app.inject_text_commit("345678".into());
    });
    twin.assert_same("OTP field: pasted code");
    twin.click(OUTSIDE);
    twin.assert_same("OTP field: blur");
    twin.assert_rests("OTP field after the inputs");
    twin.outside(&values, |value| value.set("9876".into()));
    twin.assert_same("OTP field: bound value changed");
    twin.assert_rests("OTP field after the bound value");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_password_field_at_rest_skips_its_frames() {
    let mut twin = Twin::new(|| password_page(Signal::new(String::new())));
    twin.assert_rests("password field");
    let at = twin.center();
    twin.click(at);
    twin.assert_rests("focused password field");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_password_field_shows_every_edit_and_its_meter_on_the_next_frame() {
    let values = std::cell::RefCell::new(Vec::new());
    let mut twin = Twin::new(|| {
        let value = Signal::new(String::new());
        values.borrow_mut().push(value);
        password_page(value)
    });
    let values = values.into_inner();
    edits(&mut twin, "password field");
    let at = twin.center();
    twin.click(at);
    twin.both(|app| {
        app.inject_text_commit("Abc123!xyz".into());
    });
    twin.assert_same("password field: a strong password");
    twin.click(OUTSIDE);
    twin.assert_rests("password field after the strong password");
    twin.change_first::<Md3PasswordField>(|f| {
        f.toggle_visibility();
    });
    twin.assert_same("password field: shown");
    twin.assert_rests("password field after showing");
    twin.outside(&values, |value| value.set("ab".into()));
    twin.assert_same("password field: bound value changed");
    twin.assert_rests("password field after the bound value");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_search_bar_at_rest_skips_its_frames() {
    let mut twin = Twin::new(|| search_page(Signal::new(String::new())));
    twin.assert_rests("search bar");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_search_bar_shows_hover_typing_and_its_view_on_the_next_frame() {
    let values = std::cell::RefCell::new(Vec::new());
    let mut twin = Twin::new(|| {
        let value = Signal::new(String::new());
        values.borrow_mut().push(value);
        search_page(value)
    });
    let values = values.into_inner();
    let at = twin.center();
    twin.both(|app| {
        app.pointer_moved(at);
    });
    twin.assert_same("search bar: hover");
    twin.both(|app| {
        app.pointer_button(true, 0);
    });
    twin.assert_same("search bar: press");
    twin.both(|app| {
        app.pointer_button(false, 0);
    });
    twin.assert_same("search bar: opened by a click");
    twin.both(|app| {
        app.inject_text_commit("ma".into());
    });
    twin.assert_same("search bar: typing");
    twin.both(|app| {
        app.inject_key_with(37, true, false, false);
    });
    twin.assert_same("search bar: selection");
    twin.both(|app| {
        app.inject_key_with(40, false, false, false);
    });
    twin.assert_same("search bar: into the suggestions");
    twin.both(|app| {
        app.inject_key_with(27, false, false, false);
    });
    twin.assert_same("search bar: closed by Escape");
    twin.both(|app| {
        app.pointer_moved(OUTSIDE);
    });
    twin.assert_same("search bar: hover left");
    twin.click(OUTSIDE);
    twin.assert_rests("search bar after the inputs");
    twin.outside(&values, |value| value.set("R50 from the app".into()));
    twin.assert_same("search bar: bound value changed");
    twin.assert_rests("search bar after the bound value");
    twin.change_first::<Md3SearchBar>(|b| b.set_query("R50 code"));
    twin.assert_same("search bar: set_query on the mounted bar");
    twin.change_first::<Md3SearchBar>(|b| {
        b.set_suggestions(vec![ListItem::new("R50 new")]);
        b.set_expanded(true);
    });
    twin.assert_same("search bar: opened by the app");
    twin.change_first::<Md3SearchBar>(|b| b.set_expanded(false));
    twin.assert_same("search bar: closed by the app");
    twin.assert_rests("search bar after the app changes");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_document_editor_at_rest_skips_its_frames() {
    let mut twin = Twin::new(document_page);
    twin.assert_rests("document editor");
    let at = twin.center();
    twin.click(at);
    twin.assert_rests("focused document editor");
}

#[test]
fn the_document_editor_shows_every_edit_on_the_next_frame() {
    let mut twin = Twin::new(document_page);
    edits(&mut twin, "document editor");
    twin.change_first::<Md3DocumentEditor>(|e| e.style.height = CssValue::Dp(240.0));
    twin.assert_same("document editor: style changed on the mounted editor");
    twin.assert_rests("document editor after the style");
}
