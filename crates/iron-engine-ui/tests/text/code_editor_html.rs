//! Incremental syntax highlighting in `Md3CodeEditor`, rich-text
//! HTML, `Md3RichText` (links, selection, copy, accessibility) and
//! selectable `Md3Text`. Every test that copies uses an isolated clipboard,
//! so the system clipboard is never touched.

use crate::support;
use crate::support::widgets::ctrl;
use crate::support::widgets::isolated_clipboard;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::widget::{EventResponse, TextDrawCommand, Widget};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::engine::LayoutRect;
use iron_engine_ui::prelude::*;
use iron_engine_ui::services::OpenUrlService;
use iron_engine_ui::text::layout::TextLayout;
use iron_engine_ui::widgets::syntax::{
    tokenize_all, Highlighter, Language, LineState, SyntaxCache, SyntaxPalette, Token, TokenKind,
};
use iron_engine_ui::widgets::{
    Block, BlockKind, Md3CodeEditor, Md3RichText, Md3Text, RichPos, RichText, Span,
};

const CTRL_A: u32 = 65;
const CTRL_C: u32 = 67;
const SHIFT_RIGHT: u32 = 39;

fn area() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 800.0, 600.0)
}

fn need<T>(value: Option<T>, what: &str) -> Result<T, String> {
    value.ok_or_else(|| format!("missing: {what}"))
}

fn shift(key_code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code,
        shift: true,
        ctrl: false,
        alt: false,
    })
    .with_modifiers(false, true, false)
}

fn focus() -> DomEvent {
    DomEvent::new(DomEventKind::Focus)
}

/// Rich text with a ready widget: isolated opener (never opens the browser).
fn rich(doc: RichText) -> Md3RichText {
    Md3RichText::new(doc).with_url_opener(OpenUrlService::new_isolated())
}

fn two_paragraphs() -> RichText {
    RichText::from_blocks([
        Block::paragraph([Span::new("ab")]),
        Block::paragraph([Span::new("cd")]),
    ])
}

fn linked_doc() -> RichText {
    RichText::from_blocks([
        Block::paragraph([
            Span::new("Veja "),
            Span::new("primeiro").link("https://one.example/"),
        ]),
        Block::paragraph([
            Span::new("e "),
            Span::new("segundo").link("https://two.example/"),
            Span::new(" aqui"),
        ]),
    ])
}

/// Rust document with `n` lines (each with a keyword, number and text).
fn rust_source(n: usize) -> String {
    (0..n)
        .map(|i| format!("fn f{i}() -> u32 {{ let s = \"x\"; {i} }}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn command_color(out: &[TextDrawCommand], text: &str) -> Result<[f32; 4], String> {
    out.iter()
        .find(|c| c.icon_path.is_none() && c.text.as_str() == text)
        .map(|c| c.color)
        .ok_or_else(|| format!("no text command {text:?}"))
}

// ---------------------------------------------------------------------------
// Editor: realce incremental (Language / SyntaxCache)
// ---------------------------------------------------------------------------

#[test]
fn editor_tokenizes_only_visible_lines_on_first_render() -> Result<(), String> {
    let editor = Md3CodeEditor::from_text(&rust_source(10_000)).with_language(Language::Rust);
    assert_eq!(
        editor.tokenized_lines(),
        0,
        "nothing tokenized before paint"
    );
    let theme = ThemeManager::default();
    let mut out = Vec::new();
    editor.render_text(area(), area(), &theme, &mut out);
    let tokenized = editor.tokenized_lines();
    assert!(tokenized > 0, "the visible window is highlighted");
    assert!(
        tokenized < 100,
        "only the visible window: {tokenized} lines"
    );
    Ok(())
}

/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn syntax_cache_highlights_10k_lines_within_budget() {
    let text = rust_source(10_000);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 10_000);
    let mut cache = SyntaxCache::new();
    let start = Instant::now();
    cache.highlight(&lines, lines.len(), Language::Rust.highlighter());
    let elapsed = start.elapsed();
    println!("timing: 10k-line Rust highlight took {elapsed:?}");
    assert_eq!(cache.tokenized_lines(), 10_000);
    // Wall-clock bound only with IRON_TIME_BUDGETS.
    if crate::support::time_budgets() {
        assert!(
            elapsed.as_secs_f64() < 2.0,
            "10k-line highlight too slow: {elapsed:?}"
        );
    }
    // Line 0: `fn` is a keyword.
    assert!(cache.tokens(0).iter().any(|t| t.kind == TokenKind::Keyword));
}

#[test]
fn syntax_cache_matches_tokenize_all() {
    let text = "/* a\n b */ fn x() {}\n\"s\" 42";
    let lines: Vec<&str> = text.lines().collect();
    let expected = tokenize_all(Language::Rust.highlighter(), text);
    let mut cache = SyntaxCache::new();
    cache.highlight(&lines, lines.len(), Language::Rust.highlighter());
    assert_eq!(expected.len(), lines.len());
    for (i, tokens) in expected.iter().enumerate() {
        assert_eq!(cache.tokens(i), tokens.as_slice(), "line {i}");
    }
}

#[test]
fn editor_edit_of_one_line_retokenizes_few_lines() -> Result<(), String> {
    let mut editor = Md3CodeEditor::from_text(&rust_source(10_000)).with_language(Language::Rust);
    let theme = ThemeManager::default();
    let mut out = Vec::new();
    editor.render_text(area(), area(), &theme, &mut out);
    let before = editor.tokenized_lines();
    editor.cursor_line = 0;
    editor.cursor_col = 0;
    editor.insert_text("pub ");
    out.clear();
    editor.render_text(area(), area(), &theme, &mut out);
    let delta = editor.tokenized_lines() - before;
    assert!(delta >= 1, "the edited line is re-tokenized");
    assert!(delta <= 3, "one-line edit re-tokenized {delta} lines");
    Ok(())
}

#[test]
fn editor_opening_block_comment_is_lazy() -> Result<(), String> {
    let mut editor = Md3CodeEditor::from_text(&rust_source(10_000)).with_language(Language::Rust);
    let theme = ThemeManager::default();
    let mut out = Vec::new();
    editor.render_text(area(), area(), &theme, &mut out);
    let before = editor.tokenized_lines();
    // `/*` at the top: the state of all the following lines changes, but only the
    // visible ones are re-tokenized now.
    editor.cursor_line = 0;
    editor.cursor_col = 0;
    editor.insert_text("/*\n");
    out.clear();
    editor.render_text(area(), area(), &theme, &mut out);
    let delta = editor.tokenized_lines() - before;
    assert!(delta > 0, "the edit is highlighted");
    assert!(
        delta < 100,
        "block comment re-tokenized {delta} lines, expected only the visible window"
    );
    Ok(())
}

#[test]
fn editor_without_language_keeps_legacy_behaviour() -> Result<(), String> {
    let editor = Md3CodeEditor::from_text(&rust_source(50));
    assert!(editor.language().is_none());
    let theme = ThemeManager::default();
    let mut out = Vec::new();
    editor.render_text(area(), area(), &theme, &mut out);
    assert_eq!(
        editor.tokenized_lines(),
        0,
        "legacy path never touches the cache"
    );
    Ok(())
}

#[test]
fn editor_keyword_and_string_have_distinct_colours() -> Result<(), String> {
    let editor = Md3CodeEditor::from_text("fn main() {\n    let s = \"hi\";\n}")
        .with_language(Language::Rust);
    let theme = ThemeManager::default();
    let mut out = Vec::new();
    editor.render_text(area(), area(), &theme, &mut out);
    let keyword = command_color(&out, "fn")?;
    let string = command_color(&out, "\"hi\"")?;
    assert_ne!(keyword, string, "keyword and string use different colours");
    let palette = SyntaxPalette::from_scheme(theme.scheme());
    let plain = palette.text.to_f32_rgba();
    assert_ne!(keyword, plain, "keyword is not the plain text colour");
    assert_ne!(string, plain, "string is not the plain text colour");
    Ok(())
}

/// Test tokenizer: marks each `BOOM` as a keyword.
#[derive(Debug)]
struct BoomHighlighter;

impl Highlighter for BoomHighlighter {
    fn name(&self) -> &str {
        "Boom"
    }
    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        for (start, found) in line.match_indices("BOOM") {
            out.push(Token::new(start, start + found.len(), TokenKind::Keyword));
        }
        state
    }
}

#[test]
fn custom_highlighter_is_used_by_the_editor() -> Result<(), String> {
    let language = Language::Custom(Arc::new(BoomHighlighter));
    let editor = Md3CodeEditor::from_text("BOOM plain").with_language(language);
    assert!(matches!(editor.language(), Some(Language::Custom(_))));
    let theme = ThemeManager::default();
    let mut out = Vec::new();
    editor.render_text(area(), area(), &theme, &mut out);
    assert!(editor.tokenized_lines() > 0, "custom tokenizer ran");
    let boom = command_color(&out, "BOOM")?;
    let plain = command_color(&out, " plain")?;
    assert_ne!(boom, plain, "the custom keyword is coloured");
    Ok(())
}

#[test]
fn language_from_extension_maps_known_and_unknown() {
    let cases = [
        ("rs", Language::Rust),
        ("RS", Language::Rust),
        ("json", Language::Json),
        ("toml", Language::Toml),
        ("md", Language::Markdown),
        ("js", Language::JavaScript),
        ("ts", Language::TypeScript),
        ("py", Language::Python),
        ("sql", Language::Sql),
        ("html", Language::Html),
        ("css", Language::Css),
    ];
    for (ext, expected) in cases {
        assert_eq!(Language::from_extension(ext), expected, "ext {ext}");
    }
    for ext in ["xyz", "", "exe"] {
        assert_eq!(
            Language::from_extension(ext),
            Language::PlainText,
            "ext {ext:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Rich-text HTML
// ---------------------------------------------------------------------------

#[test]
fn html_decodes_entities() {
    let doc = RichText::from_html("<p>a &amp; b &lt;c&gt; &quot;d&quot; &#65;&#x42;</p>");
    assert_eq!(doc.plain_text(), "a & b <c> \"d\" AB");
}

#[test]
fn html_nested_lists_keep_depth() -> Result<(), String> {
    let doc = RichText::from_html("<ul><li>a<ul><li>b</li></ul></li><li>c</li></ul>");
    let texts: Vec<String> = doc.blocks.iter().map(Block::text).collect();
    let depths: Vec<u8> = doc.blocks.iter().map(|b| b.depth).collect();
    assert_eq!(texts, ["a", "b", "c"]);
    assert_eq!(depths, [0, 1, 0]);
    let first = need(doc.blocks.first(), "first block")?;
    assert!(matches!(
        first.kind,
        BlockKind::ListItem { ordered: false, .. }
    ));
    Ok(())
}

#[test]
fn html_ignores_script_style_and_comments() {
    let doc = RichText::from_html(
        "<p>x</p><script>alert(1)</script><style>p{color:red}</style><!-- hidden --><p>y</p>",
    );
    let text = doc.plain_text();
    assert!(text.contains('x') && text.contains('y'), "kept: {text:?}");
    for banned in ["alert", "color", "hidden", "p{"] {
        assert!(!text.contains(banned), "{banned} leaked into {text:?}");
    }
}

#[test]
fn html_strips_javascript_links_but_keeps_text() {
    let doc = RichText::from_html(
        "<a href=\"javascript:alert(1)\">clic</a> <a href=\"data:text/html,x\">d</a>",
    );
    assert!(doc.plain_text().contains("clic"));
    assert!(doc.links().is_empty(), "unsafe hrefs are dropped");
    assert!(!doc.to_html().contains("javascript:"));
}

#[test]
fn html_hostile_and_truncated_input_never_panics() {
    let hostile = [
        "",
        "<",
        "<<<<>>>>",
        "<p",
        "<p a=\"",
        "&",
        "&#",
        "&#xFFFFFFFFFFFF;",
        "&unknown;&amp",
        "<a href=javascript:x>",
        "</p></p></li>",
        "<ul><li><ul><li><ul>",
        "<!--",
        "<script>",
        "<span style=\"color:",
        "é€😀<p>日本</p>",
        "\u{0}\u{1}\u{7f}",
    ];
    for input in hostile {
        let doc = RichText::from_html(input);
        let _ = doc.to_html();
        let _ = RichText::from_html(&doc.to_html());
    }
    // Every prefix of a medium document (including in the middle of tags/entities).
    let medium =
        "<h1>Título &amp; <b>forte</b></h1><ul><li><a href=\"https://x.example/a\">link</a>\
        <ul><li>aninhado &#233;</li></ul></li></ul><pre>código</pre><blockquote>cit</blockquote>\
        <p>fim<br>linha <span style=\"color:primary\">cor</span></p>";
    let chars: Vec<char> = medium.chars().collect();
    for end in 0..=chars.len() {
        let prefix: String = chars[..end].iter().collect();
        let doc = RichText::from_html(&prefix);
        let _ = RichText::from_html(&doc.to_html());
    }
}

#[test]
fn html_round_trip_of_api_document_is_equal() {
    let doc = RichText::from_blocks([
        Block::heading(1, [Span::new("Título")]),
        Block::paragraph([
            Span::new("a "),
            Span::new("negrito").bold(),
            Span::new(" e "),
            Span::new("link").link("https://ex.example/?q=1&r=2"),
        ]),
        Block::bullet([Span::new("item um")]),
        Block::numbered(2, [Span::new("item dois").italic()]),
        Block::quote([Span::new("citação")]),
        Block::code("let x = 1 < 2;"),
    ]);
    let html = doc.to_html();
    assert_eq!(RichText::from_html(&html), doc, "html: {html}");
}

// ---------------------------------------------------------------------------
// Md3RichText
// ---------------------------------------------------------------------------

#[test]
fn rich_links_are_in_document_order() {
    let links = linked_doc().links();
    let hrefs: Vec<&str> = links.iter().map(|(_, _, h)| h.as_str()).collect();
    assert_eq!(hrefs, ["https://one.example/", "https://two.example/"]);
    assert_eq!(links[0].0, 0, "first link is in block 0");
    assert_eq!(links[1].0, 1, "second link is in block 1");
}

#[test]
fn rich_tab_cycles_links_and_leaves_past_the_last() -> Result<(), String> {
    let mut w = rich(linked_doc());
    w.handle_event(&focus(), area());
    let tab = || {
        DomEvent::new(DomEventKind::KeyDown {
            key_code: 9,
            shift: false,
            ctrl: false,
            alt: false,
        })
    };
    assert_eq!(w.handle_event(&tab(), area()), EventResponse::Consumed);
    assert_eq!(w.focused_link(), Some(0), "first Tab focuses first link");
    assert_eq!(w.handle_event(&tab(), area()), EventResponse::Consumed);
    assert_eq!(w.focused_link(), Some(1), "second Tab focuses second link");
    assert_eq!(
        w.handle_event(&tab(), area()),
        EventResponse::Ignored,
        "Tab past the last link leaves the widget"
    );
    assert_eq!(w.focused_link(), None);
    Ok(())
}

#[test]
fn rich_enter_activates_focused_link_with_href() -> Result<(), String> {
    let seen: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    let mut w =
        rich(linked_doc()).with_on_link(move |href| sink.borrow_mut().push(href.to_owned()));
    w.handle_event(&focus(), area());
    let enter = DomEvent::new(DomEventKind::KeyDown {
        key_code: 13,
        shift: false,
        ctrl: false,
        alt: false,
    });
    assert_eq!(
        w.handle_event(&enter, area()),
        EventResponse::Ignored,
        "no link focused"
    );
    w.handle_event(
        &DomEvent::new(DomEventKind::KeyDown {
            key_code: 9,
            shift: false,
            ctrl: false,
            alt: false,
        }),
        area(),
    );
    w.handle_event(
        &DomEvent::new(DomEventKind::KeyDown {
            key_code: 9,
            shift: false,
            ctrl: false,
            alt: false,
        }),
        area(),
    );
    assert_eq!(w.handle_event(&enter, area()), EventResponse::Consumed);
    assert_eq!(seen.borrow().as_slice(), ["https://two.example/"]);
    Ok(())
}

#[test]
fn rich_accessibility_exposes_one_link_node_per_link() -> Result<(), String> {
    let seen: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    let mut w =
        rich(linked_doc()).with_on_link(move |href| sink.borrow_mut().push(href.to_owned()));
    let nodes = w.virtual_accessibility_nodes(area());
    assert_eq!(nodes.len(), linked_doc().links().len());
    assert!(nodes.iter().all(|n| n.role == AccessibilityRole::Link));
    let target = need(nodes.get(1), "second link node")?.id;
    let activate = DomEvent::new(DomEventKind::AccessibilityItem {
        target,
        activate: true,
    });
    assert_eq!(w.handle_event(&activate, area()), EventResponse::Consumed);
    assert_eq!(w.focused_link(), Some(1));
    assert_eq!(seen.borrow().as_slice(), ["https://two.example/"]);
    Ok(())
}

#[test]
fn rich_select_all_matches_plain_text_and_needs_selectable() {
    let doc = linked_doc();
    let plain = doc.plain_text();

    let mut selectable = rich(doc.clone()).with_selectable(true);
    selectable.handle_event(&focus(), area());
    assert_eq!(
        selectable.handle_event(&ctrl(CTRL_A), area()),
        EventResponse::Consumed
    );
    assert_eq!(selectable.selected_text().as_deref(), Some(plain.as_str()));

    let mut fixed = rich(doc).with_selectable(false);
    fixed.handle_event(&focus(), area());
    assert_eq!(
        fixed.handle_event(&ctrl(CTRL_A), area()),
        EventResponse::Ignored,
        "Ctrl+A is ignored when not selectable"
    );
    assert_eq!(fixed.selected_text(), None);
}

#[test]
fn rich_copy_selection_puts_plain_text_in_clipboard() {
    let clipboard = isolated_clipboard();
    let doc = linked_doc();
    let plain = doc.plain_text();
    let mut w = rich(doc).with_selectable(true);
    w.handle_event(&focus(), area());
    assert!(!w.copy_selection(), "no selection, nothing copied");
    w.select_all();
    assert!(w.copy_selection());
    assert_eq!(clipboard.get_text().ok().as_deref(), Some(plain.as_str()));
    // Ctrl+C from the keyboard gives the same result.
    clipboard.set_text("antes").ok();
    assert_eq!(
        w.handle_event(&ctrl(CTRL_C), area()),
        EventResponse::Consumed
    );
    assert_eq!(clipboard.get_text().ok().as_deref(), Some(plain.as_str()));
}

#[test]
fn rich_shift_right_extends_selection_across_block_boundary() -> Result<(), String> {
    let mut w = rich(two_paragraphs()).with_selectable(true);
    w.handle_event(&focus(), area());
    for _ in 0..2 {
        assert_eq!(
            w.handle_event(&shift(SHIFT_RIGHT), area()),
            EventResponse::Consumed
        );
    }
    assert_eq!(w.selected_text().as_deref(), Some("ab"), "two graphemes");
    // The third step crosses to the start of the second block.
    assert_eq!(
        w.handle_event(&shift(SHIFT_RIGHT), area()),
        EventResponse::Consumed
    );
    let (a, b) = need(w.selection(), "selection after boundary step")?;
    assert_eq!(a, RichPos::new(0, 0));
    assert_eq!(b, RichPos::new(1, 0));
    assert_eq!(w.selected_text().as_deref(), Some("ab\n"));
    Ok(())
}

#[test]
fn rich_widget_is_idle_when_nothing_animates() -> Result<(), String> {
    let mut w = rich(linked_doc()).with_selectable(true);
    assert_idle(&mut w, area())?;
    w.handle_event(&focus(), area());
    w.handle_event(&ctrl(CTRL_A), area());
    w.handle_event(&DomEvent::pointer_up(1.0, 1.0, 0), area());
    // Focus and selection create no tick work after settling.
    assert_idle(&mut w, area())
}

// ---------------------------------------------------------------------------
// Selectable Md3Text
// ---------------------------------------------------------------------------

#[test]
fn text_is_not_hit_testable_or_focusable_by_default() {
    let plain = Md3Text::new("Plain text");
    assert!(!plain.is_hit_testable());
    assert!(!plain.is_focusable());
    let selectable = Md3Text::new("Plain text").with_selectable(true);
    assert!(selectable.is_hit_testable());
    assert!(selectable.is_focusable());
}

#[test]
fn text_selectable_ctrl_a_and_ctrl_c_copy_all() -> Result<(), String> {
    let clipboard = isolated_clipboard();
    let mut w = Md3Text::new("Copy all").with_selectable(true);
    w.handle_event(&focus(), area());
    assert_eq!(
        w.handle_event(&ctrl(CTRL_A), area()),
        EventResponse::Consumed
    );
    assert_eq!(w.selected_text().as_deref(), Some("Copy all"));
    assert_eq!(
        w.handle_event(&ctrl(CTRL_C), area()),
        EventResponse::Consumed
    );
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("Copy all"));
    Ok(())
}

#[test]
fn text_drag_selects_a_non_empty_prefix() -> Result<(), String> {
    if !TextLayout::has_font() {
        // With no font at all the text geometry does not exist: nothing to measure.
        eprintln!("SKIPPED (no font): the drag needs text geometry");
        return Ok(());
    }
    let text = "Arraste sobre este texto para selecionar";
    let mut w = Md3Text::new(text).with_selectable(true);
    let rect = std_layout(&mut w, 320.0)?;
    let (_, cy) = center(rect);
    w.handle_event(&DomEvent::pointer_down(rect.x + 0.5, cy, 0), rect);
    w.handle_event(&DomEvent::pointer_move(rect.x + rect.width - 1.0, cy), rect);
    w.handle_event(
        &DomEvent::pointer_up(rect.x + rect.width - 1.0, cy, 0),
        rect,
    );
    let selected = need(w.selected_text(), "drag selection")?;
    assert!(!selected.is_empty(), "drag selected something");
    assert!(
        text.starts_with(&selected),
        "selection is a prefix: {selected:?}"
    );
    Ok(())
}

/// Tab to the first link, then Enter: the keyboard route to a link's activation.
fn press_first_link(w: &mut Md3RichText) -> Result<(), String> {
    w.handle_event(&focus(), area());
    let key = |key_code: u32| {
        DomEvent::new(DomEventKind::KeyDown {
            key_code,
            shift: false,
            ctrl: false,
            alt: false,
        })
    };
    w.handle_event(&key(9), area());
    if w.focused_link() != Some(0) {
        return Err("the first Tab must focus the first link".into());
    }
    w.handle_event(&key(13), area());
    Ok(())
}

#[test]
fn rich_tel_link_kept_by_the_policy_opens_through_the_service() -> Result<(), String> {
    // The policy keeps `tel:`, so the opening must accept it too.
    let opener = OpenUrlService::new_isolated();
    let mut w = Md3RichText::from_html("<a href=\"tel:+5511999999999\">ligar</a>")
        .with_url_opener(opener.clone());
    press_first_link(&mut w)?;
    assert_eq!(
        opener.opened(),
        vec!["tel:+5511999999999".to_owned()],
        "the tel: link reaches the opener"
    );
    Ok(())
}

#[test]
fn rich_link_refused_by_the_service_announces_the_failure() -> Result<(), String> {
    // A refused opening is said aloud, not dropped in silence.
    use iron_engine_ui::core::accessibility::{take_announcements, AccessibleLive};
    let _ = take_announcements();
    let opener = OpenUrlService::new_isolated();
    let mut w = Md3RichText::from_html("<a href=\"https://user:pw@example.org/\">entrar</a>")
        .with_url_opener(opener.clone());
    press_first_link(&mut w)?;
    assert!(opener.opened().is_empty(), "nothing was opened");
    let spoken = take_announcements();
    assert!(
        spoken
            .iter()
            .any(|a| a.live == AccessibleLive::Assertive && !a.text.trim().is_empty()),
        "a refused link announces the failure: {spoken:?}"
    );
    Ok(())
}

#[test]
fn rich_refused_link_announces_in_the_context_locale() -> Result<(), String> {
    // The announcement reads the locale of the layout context.
    use iron_engine_ui::core::accessibility::{take_announcements, AccessibleLive};
    let theme = crate::support::widgets::english();
    let _ = take_announcements();
    let opener = OpenUrlService::new_isolated();
    let mut w = Md3RichText::from_html("<a href=\"https://user:pw@example.org/\">entrar</a>")
        .with_url_opener(opener.clone());
    crate::support::widgets::layout_in(&mut w, &theme)?;
    press_first_link(&mut w)?;
    let spoken = take_announcements();
    let said = spoken
        .iter()
        .find(|a| a.live == AccessibleLive::Assertive)
        .ok_or_else(|| format!("no announcement: {spoken:?}"))?;
    assert!(
        said.text.starts_with("Failed to open URL"),
        "en-US context must speak English: {}",
        said.text
    );
    Ok(())
}
