use super::*;
use iron_engine_core::layout::engine::LayoutBoxes;

#[test]
fn typing_enter_undo() {
    let mut e = Md3DocumentEditor::new();
    e.focused = true;
    // One key at a time, as the widget sends them (a multi-character insert is not typing).
    e.insert("a", true);
    e.insert("b", true);
    e.insert("c", true);
    e.enter();
    e.insert("d", true);
    assert_eq!(e.plain_text(), "abc\nd");
    e.undo();
    e.undo();
    assert_eq!(e.plain_text(), "abc");
    e.undo();
    assert_eq!(e.plain_text(), "");
}

#[test]
fn bold_toggle_on_selection_and_typing_style() {
    let mut e = Md3DocumentEditor::from_plain_text("hello world");
    e.set_selection(RichPos::new(0, 0), RichPos::new(0, 5));
    e.toggle_bold();
    assert!(e
        .model()
        .all_styled(RichPos::new(0, 0), RichPos::new(0, 5), SpanStyle::is_bold));
    e.toggle_bold();
    assert!(!e
        .model()
        .all_styled(RichPos::new(0, 0), RichPos::new(0, 5), SpanStyle::is_bold));
    e.set_selection(RichPos::new(0, 11), RichPos::new(0, 11));
    e.toggle_italic();
    e.insert("x", true);
    assert!(e.to_markdown().contains("*x*"), "{}", e.to_markdown());
    // Italic punctuation glued to a letter (`world*!*`) cannot open in
    // CommonMark, so the exporter no longer writes asterisks that would come
    // back as literal text. The typed text is kept; the mark is lost until
    // the exporter falls back to inline HTML for these cases.
    e.toggle_italic();
    e.toggle_italic();
    e.insert("!", true);
    assert!(e.to_markdown().contains("!"), "{}", e.to_markdown());
    assert!(!e.to_markdown().contains("*!*"), "{}", e.to_markdown());
}

#[test]
fn find_and_replace() {
    let mut e = Md3DocumentEditor::from_plain_text("one two one\nONE");
    e.open_find(true);
    e.set_find_query("one");
    assert_eq!(e.find_matches().len(), 3);
    assert_eq!(e.selection(), (RichPos::new(0, 0), RichPos::new(0, 3)));
    assert!(e.find_next());
    assert_eq!(e.current_match(), Some(1));
    e.replace_current("1");
    assert_eq!(e.plain_text(), "one two 1\nONE");
    let n = e.replace_all(
        "one",
        "x",
        FindOptions {
            match_case: true,
            whole_word: false,
        },
    );
    assert_eq!(n, 1);
    assert_eq!(e.plain_text(), "x two 1\nONE");
    assert!(e.undo());
    assert_eq!(e.plain_text(), "one two 1\nONE");
}

#[test]
fn lists_continue_and_exit_on_empty_enter() {
    let mut e = Md3DocumentEditor::from_plain_text("item");
    e.toggle_list(false);
    e.set_selection(RichPos::new(0, 4), RichPos::new(0, 4));
    e.enter();
    assert!(matches!(
        e.model().block(1).map(|b| b.kind),
        Some(BlockKind::ListItem { .. })
    ));
    e.enter();
    assert_eq!(
        e.model().block(1).map(|b| b.kind),
        Some(BlockKind::Paragraph)
    );
    assert_eq!(e.model().len(), 2);
}

#[test]
fn exports() {
    let e = Md3DocumentEditor::from_markdown("# T\n\n**b** text\n");
    assert!(e.to_html().contains("<h1>T</h1>"));
    assert_eq!(e.plain_text(), "T\nb text");
    assert!(e.to_markdown().starts_with("# T"));
}

/// Document with raw blocks between paragraphs.
const RAW: &str = "Antes.\n\n<!-- nota\ninterna -->\n\nDepois.\n\n[^1]: rodapé\n";

fn raw_index(e: &Md3DocumentEditor) -> usize {
    e.model()
        .blocks()
        .iter()
        .position(|b| b.kind == BlockKind::Raw)
        .unwrap_or(usize::MAX)
}

#[test]
fn raw_block_refuses_typing_and_deleting_inside() {
    let mut e = Md3DocumentEditor::from_markdown(RAW);
    e.focused = true;
    let raw = raw_index(&e);
    assert_eq!(raw, 1);
    let before = e.to_markdown();
    e.set_selection(RichPos::new(raw, 3), RichPos::new(raw, 3));
    e.insert("x", true);
    e.insert_text("y");
    e.backspace(false, false);
    e.backspace(true, true);
    assert_eq!(e.to_markdown(), before);
    assert!(!e.can_undo(), "nothing changed, nothing to undo");
    // Backspace at the start of the next paragraph does not merge the text into the raw block.
    e.set_selection(RichPos::new(raw + 1, 0), RichPos::new(raw + 1, 0));
    e.backspace(false, false);
    assert_eq!(e.to_markdown(), before);
    assert!(
        before.contains("<!-- nota\ninterna -->\n\nDepois."),
        "{before}"
    );
}

#[test]
fn enter_in_raw_block_opens_a_paragraph_after_it() {
    let mut e = Md3DocumentEditor::from_markdown(RAW);
    e.focused = true;
    let raw = raw_index(&e);
    e.set_selection(RichPos::new(raw, 5), RichPos::new(raw, 5));
    e.enter();
    assert_eq!(e.caret(), RichPos::new(raw + 1, 0));
    e.insert("Novo", true);
    let md = e.to_markdown();
    assert!(
        md.contains("<!-- nota\ninterna -->\n\nNovo\n\nDepois."),
        "{md}"
    );
    // An empty paragraph next to the raw block goes away with Backspace/Delete.
    e.undo();
    assert_eq!(e.model().block(raw + 1).map(Block::is_empty), Some(true));
    e.set_selection(RichPos::new(raw + 1, 0), RichPos::new(raw + 1, 0));
    e.backspace(false, false);
    assert_eq!(
        e.to_markdown(),
        Md3DocumentEditor::from_markdown(RAW).to_markdown()
    );
}

#[test]
fn selection_touching_raw_block_takes_it_whole_and_styles_skip_it() {
    let mut e = Md3DocumentEditor::from_markdown(RAW);
    e.focused = true;
    let raw = raw_index(&e);
    // Bold and heading on a selection that crosses the raw block: it does not change.
    e.set_selection(RichPos::new(0, 0), RichPos::new(raw + 1, 3));
    e.toggle_bold();
    e.set_heading(2);
    assert_eq!(e.model().block(raw).map(|b| b.kind), Some(BlockKind::Raw));
    assert!(e.to_markdown().contains("<!-- nota\ninterna -->"));
    // Deleting from the middle of the raw block to the middle of the next
    // paragraph takes the whole block; the rest of the paragraph does not
    // become part of it.
    e.set_selection(RichPos::new(raw, 4), RichPos::new(raw + 1, 3));
    e.delete_selection();
    assert_eq!(
        e.model().block(raw).map(|b| b.kind),
        Some(BlockKind::Heading(2))
    );
    let md = e.to_markdown();
    assert!(!md.contains("<!--"), "{md}");
    assert!(md.contains("## ois."), "{md}");
    e.undo();
    assert!(e.to_markdown().contains("<!-- nota\ninterna -->"));
}

#[test]
fn raw_block_exports_byte_for_byte_after_other_edits() {
    let mut e = Md3DocumentEditor::from_markdown(RAW);
    e.focused = true;
    e.set_selection(RichPos::new(0, 6), RichPos::new(0, 6));
    e.insert(" Mais.", true);
    let md = e.to_markdown();
    assert_eq!(
        md,
        "Antes. Mais.\n\n<!-- nota\ninterna -->\n\nDepois.\n\n[^1]: rodapé\n"
    );
    assert_eq!(Md3DocumentEditor::from_markdown(&md).to_markdown(), md);
}

#[test]
fn raw_block_has_a_named_accessibility_node() {
    use iron_engine_core::core::theme::ThemeManager;
    let e = Md3DocumentEditor::from_markdown(RAW);
    let r = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
    let mut prims = Vec::new();
    e.render(r, r, &ThemeManager::default(), &mut prims);
    let nodes = e.virtual_accessibility_nodes(r);
    assert_eq!(nodes.len(), 2, "{nodes:?}");
    assert!(nodes.iter().all(|n| n.role == AccessibilityRole::StaticText
        && n.label.as_deref() == Some("Non-editable Markdown block")));
    assert_eq!(nodes[0].value.as_deref(), Some("<!-- nota\ninterna -->"));
    // Stable ids between frames.
    assert_eq!(e.virtual_accessibility_nodes(r)[0].id, nodes[0].id);
    for locale in Locale::ALL {
        let name = UiStrings::of(locale).doc_raw_block;
        assert!(!name.is_empty(), "{locale:?}");
    }
}

/// Block types that the editor and `Md3Markdown` draw.
const SHARED: &str = "Texto com `código`, [link](https://e.com) e ~~risco~~.\n\n```rust\nfn f() {}\n```\n\n> Citação.\n\n---\n\n- [x] Tarefa feita\n- [ ] Aberta\n\n> [!WARNING]\n> Cuidado com isto.\n\n<!-- cru -->\n";

/// Signature of a primitive without its position (colors, corners, border, size).
fn signature(p: &GpuPrimitiveInstance) -> String {
    let r = |v: &[f32]| {
        v.iter()
            .map(|x| format!("{:.2}", x))
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "bg[{}] border[{}] radii[{}] bw{:.1} size[{}]",
        r(&p.bg_color),
        r(&p.border_color),
        r(&p.corner_radii),
        p.border_width(),
        r(&p.bounds[2..])
    )
}

/// Primitives and text of a widget drawn by the layout engine (two
/// frames, like the window) in a column of `width` × `height`.
fn draw(
    child: impl Widget + 'static,
    width: f32,
    height: f32,
) -> (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>) {
    use iron_engine_core::core::widget::{render_widget_tree, FlexContainer, RenderOutput};
    let mut column = FlexContainer::col().with_child(child);
    column.style.width = CssValue::Dp(width);
    column.style.height = CssValue::Dp(height);
    let mut root: Box<dyn Widget> = Box::new(column);
    let mut engine = LayoutEngine::new();
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    for _ in 0..2 {
        prims.clear();
        text.clear();
        render_widget_tree(
            &mut root,
            &mut engine,
            &CssContext::new(width, height),
            &theme,
            width,
            height,
            &mut RenderOutput::new(
                &mut prims,
                &mut text,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
                &mut LayoutBoxes::default(),
            ),
        );
    }
    (prims, text)
}

/// The same document drawn by the editor and by `Md3Markdown` (with the
/// same content width) yields the same primitives for the block types
/// that both have: inline code, link, strikethrough, fenced code,
/// quote, horizontal rule, alert (box and border) and raw block.
#[test]
fn editor_and_markdown_preview_draw_the_same_primitives() {
    use crate::rich_text::Md3Markdown;
    let content = 568.0;
    let editor_width = content + 2.0 * PAD + SCROLLBAR;
    let (editor, editor_text) = draw(
        Md3DocumentEditor::from_markdown(SHARED).with_height(CssValue::Dp(700.0)),
        editor_width,
        700.0,
    );
    let (preview, _) = draw(Md3Markdown::new(SHARED), content, 700.0);
    // The editor has its own frame (the first) and no scroll bar.
    let mut a: Vec<String> = editor.iter().skip(1).map(signature).collect();
    let mut b: Vec<String> = preview.iter().map(signature).collect();
    a.sort();
    b.sort();
    assert_eq!(a, b);
    assert!(a.len() >= 9, "{a:#?}");
    // The alert header: title in the interface language and icon.
    assert!(editor_text.iter().any(|t| t.text == "Warning"), "title");
    assert!(
        editor_text.iter().any(|t| t.material_symbol.is_some()),
        "icon"
    );
    assert!(editor_text.iter().any(|t| t.text == "☑"), "task");
}

/// Images go through the same resolution function as `Md3Markdown`, at the same
/// size, above the alt text (which stays editable); without resolution,
/// only the text. The function runs once per source.
#[test]
fn images_use_the_markdown_resolver_and_size() {
    use iron_controls::image::ImageSource;
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    let doc = "Antes.\n\n![um ponto](ponto.png)\n\n![sem](nada.png)\n";
    let editor = Md3DocumentEditor::from_markdown(doc)
        .with_height(CssValue::Dp(500.0))
        .with_image_resolver(move |src| {
            seen.set(seen.get() + 1);
            (src == "ponto.png").then(|| ImageSource::Rgba {
                width: 40,
                height: 30,
                bytes: Arc::from(vec![0u8; 40 * 30 * 4]),
            })
        });
    let plain = Md3DocumentEditor::from_markdown(doc).with_height(CssValue::Dp(500.0));
    let (with, text) = draw(editor, 600.0, 500.0);
    let (without, plain_text) = draw(plain, 600.0, 500.0);
    // The loading marker, at the natural size, is there only until the
    // texture arrives. The decode runs on another thread and may land
    // between the two frames of `draw`, so the marker is counted, not
    // required.
    let markers = with
        .iter()
        .filter(|p| p.bounds[2] == 40.0 && p.bounds[3] == 30.0)
        .count();
    assert!(markers <= 1, "{markers} markers");
    assert_eq!(with.len(), without.len() + markers);
    // The room of the image does not depend on the decode: the caption sits
    // one image and one gap below where the plain editor draws it.
    let caption = |text: &[TextDrawCommand]| {
        text.iter()
            .find(|t| t.text == "um ponto")
            .map(|t| t.baseline_y)
    };
    let below = caption(&text).zip(caption(&plain_text));
    assert_eq!(
        below.map(|(with, plain)| with - plain),
        Some(30.0 + super::images::IMAGE_GAP),
        "legenda"
    );
    assert_eq!(calls.get(), 2, "once per source");
}

fn selected(text: &str, from: usize, to: usize) -> Md3DocumentEditor {
    let mut e = Md3DocumentEditor::from_markdown(text);
    e.focused = true;
    e.set_selection(RichPos::new(0, from), RichPos::new(0, to));
    e
}

/// Span commands write the Markdown of the app toolbar, and the
/// same command again undoes the mark.
#[test]
fn inline_commands_write_the_toolbar_markdown() {
    type Cmd = fn(&mut Md3DocumentEditor);
    let cases: [(Cmd, &str); 9] = [
        (Md3DocumentEditor::toggle_bold, "um **dois** três\n"),
        (Md3DocumentEditor::toggle_italic, "um *dois* três\n"),
        (
            Md3DocumentEditor::toggle_strikethrough,
            "um ~~dois~~ três\n",
        ),
        (Md3DocumentEditor::toggle_inline_code, "um `dois` três\n"),
        (Md3DocumentEditor::toggle_highlight, "um ==dois== três\n"),
        (
            Md3DocumentEditor::toggle_subscript,
            "um <sub>dois</sub> três\n",
        ),
        (
            Md3DocumentEditor::toggle_superscript,
            "um <sup>dois</sup> três\n",
        ),
        (Md3DocumentEditor::toggle_kbd, "um <kbd>dois</kbd> três\n"),
        (Md3DocumentEditor::toggle_inline_math, "um $dois$ três\n"),
    ];
    for (cmd, expected) in cases {
        let mut e = selected("um dois três", 3, 7);
        cmd(&mut e);
        assert_eq!(e.to_markdown(), expected);
        assert_eq!(e.selected_text().as_deref(), Some("dois"), "{expected}");
        cmd(&mut e);
        assert_eq!(e.to_markdown(), "um dois três\n", "{expected}: turns off");
    }
    // Link on the selection and link inserted without a selection.
    let mut e = selected("um dois", 3, 7);
    e.insert_link("https://e.com");
    assert_eq!(e.to_markdown(), "um [dois](https://e.com)\n");
    e.remove_link();
    assert_eq!(e.to_markdown(), "um dois\n");
    let mut e = selected("ver .", 4, 4);
    e.insert_link("https://e.com");
    assert_eq!(e.to_markdown(), "ver [https://e.com](https://e.com).\n");
}

/// Block commands and the caret block style ("Styles" menu).
#[test]
fn block_commands_and_caret_style() {
    let mut e = selected("linha", 2, 2);
    assert_eq!(e.caret_heading_level(), 0);
    e.set_heading(3);
    assert_eq!(e.caret_heading_level(), 3);
    assert_eq!(e.to_markdown(), "### linha\n");
    e.set_paragraph();
    assert_eq!(e.caret_block_kind(), BlockKind::Paragraph);
    e.toggle_bullet_list();
    assert_eq!(e.to_markdown(), "- linha\n");
    e.indent();
    assert_eq!(e.to_markdown(), "    - linha\n");
    e.outdent();
    e.toggle_numbered_list();
    assert_eq!(e.to_markdown(), "1. linha\n");
    e.toggle_task_list();
    assert_eq!(e.to_markdown(), "- [ ] linha\n");
    e.toggle_task();
    assert_eq!(e.to_markdown(), "- [x] linha\n");
    e.toggle_quote();
    assert_eq!(e.to_markdown(), "> linha\n");
    e.toggle_alert(crate::rich_text::MarkdownAlert::Tip);
    assert_eq!(e.to_markdown(), "> [!TIP]\n> linha\n");
    e.set_paragraph();
    assert_eq!(e.to_markdown(), "linha\n");
    let mut bold = selected("ab", 0, 2);
    bold.toggle_bold();
    bold.set_selection(RichPos::new(0, 1), RichPos::new(0, 1));
    assert!(bold.caret_style().is_bold());
}

/// Insertions (line, image, table, code, footnote,
/// comment, line break).
#[test]
fn insert_commands_write_markdown() {
    let mut e = selected("texto", 5, 5);
    e.insert_horizontal_rule();
    e.insert_text("fim");
    assert_eq!(e.to_markdown(), "texto\n\n---\n\nfim\n");

    let mut e = selected("texto", 5, 5);
    e.insert_image("a.png", "um a");
    assert_eq!(e.to_markdown(), "texto\n\n![um a](a.png)\n");

    let mut e = selected("texto", 5, 5);
    e.insert_table(2, 3);
    let cells = e
        .model()
        .blocks()
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::TableCell { .. }))
        .count();
    assert_eq!(cells, 6);
    assert!(matches!(
        e.caret_block_kind(),
        BlockKind::TableCell { header: true, .. }
    ));
    let md = e.to_markdown();
    assert!(
        md.contains("|  |  |  |\n| --- | --- | --- |\n|  |  |  |"),
        "{md}"
    );

    let mut e = selected("fn f() {}", 0, 0);
    e.insert_code_block("rust");
    assert_eq!(e.to_markdown(), "```rust\nfn f() {}\n```\n");

    let mut e = selected("Nota[^1] e mais.\n\n[^1]: primeira", 10, 10);
    assert_eq!(e.insert_footnote("segunda").as_deref(), Some("2"));
    let md = e.to_markdown();
    assert!(
        md.starts_with("Nota[^1] e[^2] mais.\n\n[^2]: segunda\n"),
        "{md}"
    );
    assert_eq!(Md3DocumentEditor::from_markdown(&md).to_markdown(), md);

    let mut e = selected("texto", 5, 5);
    e.insert_comment("revisar");
    assert_eq!(e.to_markdown(), "texto\n\n<!-- revisar -->\n\n\n");

    let mut e = selected("ab", 1, 1);
    e.insert_line_break();
    assert_eq!(e.to_markdown(), "a\\\nb\n");
    assert_eq!(e.model().len(), 1);
}

/// Each command is one undo step; undo returns to the document
/// from before and redo to the one from after. Read-only: nothing changes.
#[test]
fn every_command_is_one_undo_step() {
    type Cmd = Box<dyn Fn(&mut Md3DocumentEditor)>;
    let cmds: Vec<Cmd> = vec![
        Box::new(Md3DocumentEditor::toggle_bold),
        Box::new(Md3DocumentEditor::toggle_strikethrough),
        Box::new(Md3DocumentEditor::toggle_highlight),
        Box::new(Md3DocumentEditor::toggle_subscript),
        Box::new(|e| e.set_heading(2)),
        Box::new(Md3DocumentEditor::set_paragraph),
        Box::new(Md3DocumentEditor::toggle_numbered_list),
        Box::new(Md3DocumentEditor::toggle_task_list),
        Box::new(Md3DocumentEditor::toggle_quote),
        Box::new(Md3DocumentEditor::indent),
        Box::new(|e| e.insert_link("https://e.com")),
        Box::new(|e| e.insert_image("a.png", "a")),
        Box::new(|e| e.insert_table(2, 2)),
        Box::new(|e| e.insert_code_block("")),
        Box::new(Md3DocumentEditor::insert_horizontal_rule),
        Box::new(|e| {
            e.insert_footnote("n");
        }),
        Box::new(|e| e.insert_comment("c")),
        Box::new(Md3DocumentEditor::insert_line_break),
    ];
    for (i, cmd) in cmds.iter().enumerate() {
        let mut e = Md3DocumentEditor::from_markdown("- item um\n- item dois\n");
        e.focused = true;
        e.set_selection(RichPos::new(0, 0), RichPos::new(0, 4));
        let before = e.to_markdown();
        cmd(&mut e);
        let after = e.to_markdown();
        assert_ne!(after, before, "comando {i} mudou algo");
        assert!(e.undo(), "comando {i}");
        assert_eq!(e.to_markdown(), before, "comando {i}: desfazer");
        assert!(!e.can_undo(), "command {i}: a single step");
        assert!(e.redo());
        assert_eq!(e.to_markdown(), after, "comando {i}: refazer");

        let mut ro = Md3DocumentEditor::from_markdown("- item um\n").with_readonly(true);
        ro.set_selection(RichPos::new(0, 0), RichPos::new(0, 4));
        cmd(&mut ro);
        assert_eq!(
            ro.to_markdown(),
            "- item um\n",
            "comando {i}: somente leitura"
        );
    }
}

/// `undo()`/`redo()` are the same commands as Ctrl+Z and Ctrl+Y (the
/// pattern in Md3CodeEditor): same text, selection and availability.
#[test]
fn undo_and_redo_methods_match_the_shortcuts() {
    let script = |e: &mut Md3DocumentEditor| {
        e.focused = true;
        e.insert("um", true);
        e.enter();
        e.insert("dois", true);
        e.set_selection(RichPos::new(0, 0), RichPos::new(0, 2));
        e.toggle_bold();
    };
    let (mut by_method, mut by_key) = (Md3DocumentEditor::new(), Md3DocumentEditor::new());
    script(&mut by_method);
    script(&mut by_key);
    let state =
        |e: &Md3DocumentEditor| (e.to_markdown(), e.selection(), e.can_undo(), e.can_redo());
    for _ in 0..4 {
        by_method.undo();
        by_key.handle_key(90, false, true);
        assert_eq!(state(&by_method), state(&by_key));
    }
    assert!(!by_method.can_undo());
    for _ in 0..4 {
        by_method.redo();
        by_key.handle_key(89, false, true);
        assert_eq!(state(&by_method), state(&by_key));
    }
    assert_eq!(by_method.to_markdown(), "**um**\n\ndois\n");
    // Ctrl+Shift+Z also redoes.
    by_method.undo();
    by_key.handle_key(90, false, true);
    by_method.redo();
    by_key.handle_key(90, true, true);
    assert_eq!(state(&by_method), state(&by_key));
}

/// Document with a fenced code block between paragraphs.
const CODE: &str = "Antes.\n\n```rust\nfn f() {\n    x\n}\n```\n\nDepois.\n";

fn code_editor() -> Md3DocumentEditor {
    let mut e = Md3DocumentEditor::from_markdown(CODE);
    e.focused = true;
    e
}

fn code_text(e: &Md3DocumentEditor) -> String {
    e.model().block(1).map(Block::text).unwrap_or_default()
}

#[test]
fn enter_in_code_adds_a_line_inside_the_block_with_its_indent() {
    let mut e = code_editor();
    assert!(e.model().block(1).is_some_and(|b| b.kind.is_code()));
    // End of "    x".
    e.set_selection(RichPos::new(1, 14), RichPos::new(1, 14));
    e.enter();
    e.insert("y", true);
    assert_eq!(e.model().len(), 3, "a single block");
    assert_eq!(code_text(&e), "fn f() {\n    x\n    y\n}");
    assert_eq!(
        e.to_markdown(),
        "Antes.\n\n```rust\nfn f() {\n    x\n    y\n}\n```\n\nDepois.\n"
    );
    // Pasting several lines also stays in the block.
    e.insert_text("\nz\nw");
    assert_eq!(e.model().len(), 3);
    assert!(code_text(&e).contains("y\nz\nw\n}"));
}

#[test]
fn code_block_never_turns_into_a_paragraph_or_merges() {
    let mut e = code_editor();
    let before = e.to_markdown();
    e.set_selection(RichPos::new(1, 0), RichPos::new(1, 0));
    e.backspace(false, false);
    let end = code_text(&e).len();
    e.set_selection(RichPos::new(1, end), RichPos::new(1, end));
    e.backspace(true, false);
    // Backspace at the start of the paragraph after the code and Delete at the
    // end of the one before do not merge the texts into the code.
    e.set_selection(RichPos::new(2, 0), RichPos::new(2, 0));
    e.backspace(false, false);
    e.set_selection(RichPos::new(0, 6), RichPos::new(0, 6));
    e.backspace(true, false);
    assert_eq!(e.to_markdown(), before);
    assert!(!e.can_undo());
    // Inside the code, Backspace deletes a new line like text.
    e.set_selection(RichPos::new(1, 9), RichPos::new(1, 9));
    e.backspace(false, false);
    assert_eq!(code_text(&e), "fn f() {    x\n}");
    // Ctrl+Enter opens a paragraph after the block.
    e.handle_key(13, false, true);
    assert_eq!(e.caret(), RichPos::new(2, 0));
    assert_eq!(
        e.model().block(2).map(|b| b.kind),
        Some(BlockKind::Paragraph)
    );
}

#[test]
fn tab_indents_inside_code_and_escape_releases_it() {
    let mut e = code_editor();
    assert!(e.wants_tab());
    e.set_selection(RichPos::new(1, 9), RichPos::new(1, 9));
    assert_eq!(e.handle_key(9, false, false), EventResponse::Consumed);
    assert_eq!(code_text(&e), "fn f() {\n        x\n}");
    // Shift+Tab on the lines of the selection.
    e.set_selection(RichPos::new(1, 0), RichPos::new(1, 20));
    assert_eq!(e.handle_key(9, true, false), EventResponse::Consumed);
    assert_eq!(code_text(&e), "fn f() {\n    x\n}");
    e.set_selection(RichPos::new(1, 0), RichPos::new(1, 14));
    e.handle_key(9, false, false);
    assert_eq!(code_text(&e), "    fn f() {\n        x\n}");
    assert_eq!(e.selected_text().as_deref(), Some("fn f() {\n        x"));
    // Esc and then Tab: the Tab leaves the editor (the focus moves).
    e.set_selection(RichPos::new(1, 4), RichPos::new(1, 4));
    assert_eq!(e.handle_key(27, false, false), EventResponse::Consumed);
    assert_eq!(e.handle_key(9, false, false), EventResponse::Ignored);
    assert_eq!(
        e.handle_key(9, false, false),
        EventResponse::Consumed,
        "held again"
    );
    // Outside the code, Tab moves the focus.
    e.set_selection(RichPos::new(0, 1), RichPos::new(0, 1));
    assert_eq!(e.handle_key(9, false, false), EventResponse::Ignored);
}

#[test]
fn typing_in_code_rehighlights_and_undoes_in_one_step() {
    use crate::rich_text::ColorRole;
    let mut e = code_editor();
    e.set_selection(RichPos::new(1, 14), RichPos::new(1, 14));
    for c in [";", " ", "l", "e", "t"] {
        e.insert(c, true);
    }
    // "let" is a keyword: the highlight was redone with the new text.
    let block = e.model().block(1).cloned().unwrap_or_default();
    let let_span = block.spans.iter().find(|s| s.text.contains("let"));
    assert!(
        let_span
            .is_some_and(|s| matches!(s.style.color, Some(ColorRole::Token(_))) && s.style.code),
        "{block:?}"
    );
    assert!(e.undo());
    assert_eq!(code_text(&e), "fn f() {\n    x\n}");
    assert!(!e.can_undo(), "consecutive typing is one step");
}

#[test]
fn code_block_shows_its_language_and_has_an_accessible_node() {
    use iron_engine_core::core::theme::ThemeManager;
    let e = code_editor();
    let r = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    let theme = ThemeManager::default();
    e.render(r, r, &theme, &mut prims);
    e.render_text(r, r, &theme, &mut text);
    let label = text.iter().find(|t| t.text == "rust").map(|t| t.baseline_y);
    let code = text
        .iter()
        .find(|t| t.text.contains("fn"))
        .map(|t| t.baseline_y);
    assert!(
        matches!((label, code), (Some(l), Some(c)) if l < c),
        "language above the code"
    );
    let nodes = e.virtual_accessibility_nodes(r);
    let node = nodes
        .iter()
        .find(|n| n.role == AccessibilityRole::Group)
        .cloned()
        .unwrap_or_else(|| AccessibleNode::new(WidgetId::next(), AccessibilityRole::Group, r));
    assert_eq!(node.label.as_deref(), Some("rust code block"));
    assert!(node
        .description
        .as_deref()
        .is_some_and(|d| d.contains("Esc then Tab")));
    assert_eq!(node.value.as_deref(), Some("fn f() {\n    x\n}"));
}

/// Editing a code line in a long document re-lays out only
/// that block (count of `laid_out_paragraphs`), and idling does not lay out
/// anything.
#[test]
fn editing_one_code_line_lays_out_only_that_block() {
    use iron_engine_core::core::theme::ThemeManager;
    let doc: String = (0..200)
        .map(|i| {
            format!("## Seção {i}\n\nTexto {i}.\n\n```rust\nfn f{i}() {{}}\nlet x = {i};\n```\n\n")
        })
        .collect();
    let mut e = Md3DocumentEditor::from_markdown(&doc).with_height(CssValue::Dp(2000.0));
    e.focused = true;
    let r = LayoutRect::new(0.0, 0.0, 800.0, 2000.0);
    let theme = ThemeManager::default();
    let mut prims = Vec::new();
    e.render(r, r, &theme, &mut prims);
    let before = e.laid_out_paragraphs();
    assert!(
        before > 20 && before < 200,
        "{before} of {} blocks",
        e.model().len()
    );
    e.set_selection(RichPos::new(2, 5), RichPos::new(2, 5));
    let edits: [fn(&mut Md3DocumentEditor); 3] = [
        |e| e.insert("1", true),
        Md3DocumentEditor::enter,
        |e| {
            e.handle_key(9, false, false);
        },
    ];
    let mut count = before;
    for edit in edits {
        edit(&mut e);
        prims.clear();
        e.render(r, r, &theme, &mut prims);
        assert_eq!(e.laid_out_paragraphs() - count, 1, "only the edited block");
        count = e.laid_out_paragraphs();
    }
    let rest = e.laid_out_paragraphs();
    for _ in 0..3 {
        prims.clear();
        e.render(r, r, &theme, &mut prims);
    }
    assert_eq!(e.laid_out_paragraphs(), rest, "repouso");
}

/// Document with a 2 × 2 table between paragraphs.
const TABLE: &str = "Antes.\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\nDepois.\n";

fn table_editor() -> Md3DocumentEditor {
    let mut e = Md3DocumentEditor::from_markdown(TABLE);
    e.focused = true;
    e
}

fn render_editor(e: &Md3DocumentEditor, r: LayoutRect) -> Vec<GpuPrimitiveInstance> {
    use iron_engine_core::core::theme::ThemeManager;
    let mut prims = Vec::new();
    e.render(r, r, &ThemeManager::default(), &mut prims);
    prims
}

#[test]
fn table_is_drawn_as_a_grid_with_cells_side_by_side() {
    let e = table_editor();
    let r = LayoutRect::new(0.0, 0.0, 632.0, 400.0);
    let prims = render_editor(&e, r);
    // Cell frames: thin border, no corners.
    let cells: Vec<&GpuPrimitiveInstance> = prims
        .iter()
        .filter(|p| p.border_width() == 1.0 && p.corner_radii == [0.0; 4])
        .collect();
    assert_eq!(cells.len(), 4, "{cells:?}");
    let (a, b, c, d) = (cells[0], cells[1], cells[2], cells[3]);
    assert_eq!(a.bounds[1], b.bounds[1], "same row, same top");
    assert_eq!(b.bounds[0] - a.bounds[0], 300.0, "column of 600 / 2");
    assert!(
        (c.bounds[1] - (a.bounds[1] + a.bounds[3])).abs() < 0.01,
        "row below"
    );
    assert_eq!(d.bounds[0], b.bounds[0]);
    // The header has a background; the body cells do not.
    assert!(a.bg_color[3] > 0.0 && c.bg_color[3] == 0.0);
    // The cells take the width of the column.
    let layout = e.layout_of(4);
    assert!(layout.is_some_and(|l| l.blocks[0].indent >= 300.0));
}

#[test]
fn cells_are_editable_and_never_merge() {
    let mut e = table_editor();
    // Cell (1, 1) = "2".
    let cell = 4;
    assert_eq!(e.model().block(cell).map(Block::text).as_deref(), Some("2"));
    e.set_selection(RichPos::new(cell, 1), RichPos::new(cell, 1));
    e.insert("x", true);
    e.insert_text("\nlinha");
    assert!(
        e.to_markdown().contains("| 1 | 2x linha |"),
        "{}",
        e.to_markdown()
    );
    let before = e.to_markdown();
    // Backspace at the start and Delete at the end do not merge cells.
    e.set_selection(RichPos::new(cell, 0), RichPos::new(cell, 0));
    e.backspace(false, false);
    let len = e.model().block(cell).map_or(0, Block::len);
    e.set_selection(RichPos::new(cell, len), RichPos::new(cell, len));
    e.backspace(true, false);
    e.set_selection(RichPos::new(5, 0), RichPos::new(5, 0));
    e.backspace(false, false);
    assert_eq!(e.to_markdown(), before);
    // A selection that crosses cells only deletes the text; the grid stays.
    e.set_selection(RichPos::new(2, 0), RichPos::new(cell, 1));
    e.delete_selection();
    let md = e.to_markdown();
    assert!(
        md.contains("| a |  |\n| --- | --- |\n|  | x linha |"),
        "{md}"
    );
    e.set_heading(2);
    assert_eq!(e.to_markdown(), md, "cells do not change type");
    assert!(e.undo());
    assert_eq!(e.to_markdown(), before);
}

#[test]
fn tab_moves_between_cells_and_leaves_from_the_last_one() {
    let mut e = table_editor();
    e.set_selection(RichPos::new(1, 0), RichPos::new(1, 0));
    let mut seen = Vec::new();
    while e.handle_key(9, false, false) == EventResponse::Consumed {
        seen.push((e.caret_table_cell(), e.selected_text()));
    }
    assert_eq!(
        seen,
        [
            (Some((0, 1)), Some("b".to_owned())),
            (Some((1, 0)), Some("1".to_owned())),
            (Some((1, 1)), Some("2".to_owned())),
        ]
    );
    // In the last cell the Tab was handed back (the focus leaves); the caret stayed.
    assert_eq!(e.caret_table_cell(), Some((1, 1)));
    while e.handle_key(9, true, false) == EventResponse::Consumed {}
    assert_eq!(
        e.caret_table_cell(),
        Some((0, 0)),
        "Shift+Tab back to the first"
    );
    // Arrows: down in the same column, then out of the table.
    e.set_selection(RichPos::new(2, 0), RichPos::new(2, 0));
    e.handle_key(40, false, false);
    assert_eq!(e.caret_table_cell(), Some((1, 1)));
    e.handle_key(40, false, false);
    assert_eq!(e.caret().block, 5, "the block after the table");
    e.handle_key(38, false, false);
    assert!(e.caret_table_cell().is_some());
    // Enter goes to the cell below; on the last row it opens a row.
    e.set_selection(RichPos::new(1, 1), RichPos::new(1, 1));
    e.enter();
    assert_eq!(e.caret_table_cell(), Some((1, 0)));
    e.enter();
    assert_eq!(e.caret_table_cell(), Some((2, 0)));
    assert!(e.to_markdown().contains("| 1 | 2 |\n|  |  |"));
}

#[test]
fn row_and_column_commands_are_one_undo_step_each() {
    let mut e = table_editor();
    e.set_selection(RichPos::new(3, 0), RichPos::new(3, 0));
    let original = e.to_markdown();
    type Cmd = fn(&mut Md3DocumentEditor);
    let cases: [(Cmd, &str); 5] = [
        (
            |e| e.insert_table_row(true),
            "| a | b |\n| --- | --- |\n| 1 | 2 |\n|  |  |",
        ),
        (
            |e| e.insert_table_row(false),
            "| a | b |\n| --- | --- |\n|  |  |\n| 1 | 2 |",
        ),
        (
            |e| e.insert_table_column(true),
            "| a |  | b |\n| --- | --- | --- |\n| 1 |  | 2 |",
        ),
        (
            Md3DocumentEditor::remove_table_row,
            "| a | b |\n| --- | --- |\n\nDepois.",
        ),
        (
            Md3DocumentEditor::remove_table_column,
            "| b |\n| --- |\n| 2 |",
        ),
    ];
    for (cmd, expected) in cases {
        cmd(&mut e);
        let md = e.to_markdown();
        assert!(md.contains(expected), "{expected:?} in\n{md}");
        assert!(e.undo());
        assert_eq!(e.to_markdown(), original);
        assert!(!e.can_undo(), "{expected:?}: one step");
    }
    // Read-only: nothing changes.
    let mut ro = Md3DocumentEditor::from_markdown(TABLE).with_readonly(true);
    ro.set_selection(RichPos::new(3, 0), RichPos::new(3, 0));
    ro.insert_table_row(true);
    ro.remove_table_column();
    assert_eq!(ro.to_markdown(), original);
}

#[test]
fn table_has_table_row_and_cell_accessibility_nodes() {
    let mut e = table_editor();
    e.set_selection(RichPos::new(4, 0), RichPos::new(4, 0));
    let r = LayoutRect::new(0.0, 0.0, 632.0, 400.0);
    render_editor(&e, r);
    let nodes = e.virtual_accessibility_nodes(r);
    let of = |role| nodes.iter().filter(|n| n.role == role).count();
    assert_eq!(of(AccessibilityRole::Table), 1);
    assert_eq!(of(AccessibilityRole::Row), 2);
    assert_eq!(of(AccessibilityRole::ColumnHeader), 2);
    assert_eq!(of(AccessibilityRole::Cell), 2);
    let table = nodes.iter().find(|n| n.role == AccessibilityRole::Table);
    assert_eq!(table.and_then(|t| t.label.as_deref()), Some("Table"));
    let focused = nodes.iter().find(|n| n.is_focused);
    assert_eq!(
        focused.map(|n| (n.role, n.row_index, n.column_index, n.value.clone())),
        Some((
            AccessibilityRole::Cell,
            Some(1),
            Some(1),
            Some("2".to_owned())
        ))
    );
    let again = e.virtual_accessibility_nodes(r);
    assert_eq!(
        nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
        again.iter().map(|n| n.id).collect::<Vec<_>>(),
        "stable ids"
    );
}

/// Editing a cell in a long document re-lays out only that
/// cell (count of `laid_out_paragraphs`), and idling lays out nothing.
#[test]
fn editing_one_cell_lays_out_only_that_cell() {
    let doc: String = (0..100)
        .map(|i| format!("Texto {i}.\n\n| a{i} | b | c |\n| --- | --- | --- |\n| 1 | 2 | 3 |\n| 4 | 5 | 6 |\n\n"))
        .collect();
    let mut e = Md3DocumentEditor::from_markdown(&doc).with_height(CssValue::Dp(2000.0));
    e.focused = true;
    let r = LayoutRect::new(0.0, 0.0, 800.0, 2000.0);
    render_editor(&e, r);
    let before = e.laid_out_paragraphs();
    assert!(before < 400, "{before} of {} blocks", e.model().len());
    // Cell "5" of the first table.
    let cell = 1 + 3 + 3 + 1;
    assert_eq!(e.model().block(cell).map(Block::text).as_deref(), Some("5"));
    e.set_selection(RichPos::new(cell, 1), RichPos::new(cell, 1));
    let mut count = before;
    for c in ["x", "y", "z"] {
        e.insert(c, true);
        render_editor(&e, r);
        assert_eq!(e.laid_out_paragraphs() - count, 1, "only the edited cell");
        count = e.laid_out_paragraphs();
    }
    for _ in 0..3 {
        render_editor(&e, r);
    }
    assert_eq!(e.laid_out_paragraphs(), count, "repouso");
}

/// Replacing occurrences one at a time searches only the paragraph
/// that changed, not the whole document, on every step.
#[test]
fn replacing_occurrences_one_by_one_searches_only_the_edited_paragraph() {
    let doc: String = (0..5000).map(|i| format!("linha {i} alvo fim\n")).collect();
    let mut e = Md3DocumentEditor::from_plain_text(doc.trim_end());
    e.focused = true;
    e.open_find(true);
    e.set_find_query("alvo");
    assert_eq!(e.find_matches().len(), 5000);
    super::find::searched_reset();
    for _ in 0..1000 {
        assert!(e.replace_current("x"));
    }
    assert_eq!(e.find_matches().len(), 4000);
    let searched = super::find::searched();
    assert!(
        searched <= 5 * 1000,
        "{searched} paragraphs searched for 1000 replacements of 5000"
    );
}

/// Typing with the find bar open searches only the typed paragraph.
#[test]
fn typing_with_find_open_searches_only_the_typed_paragraph() {
    let doc: String = (0..5000).map(|i| format!("linha {i} alvo fim\n")).collect();
    let mut e = Md3DocumentEditor::from_plain_text(doc.trim_end());
    e.focused = true;
    e.open_find(true);
    e.set_find_query("alvo");
    e.set_selection(RichPos::new(2500, 0), RichPos::new(2500, 0));
    super::find::searched_reset();
    for c in "digitando ".chars() {
        e.insert(&c.to_string(), true);
    }
    let searched = super::find::searched();
    assert!(
        searched <= 5 * 10,
        "{searched} paragraphs searched for 10 letters"
    );
    assert_eq!(e.find_matches().len(), 5000);
}

/// Guard: after each kind of edit, the incremental matches equal a full
/// search of the document (same positions, same order).
#[test]
fn find_matches_equal_a_full_search_after_each_edit() {
    let opts = FindOptions {
        match_case: false,
        whole_word: false,
    };
    let mut e = Md3DocumentEditor::from_plain_text("alvo um\nDois alvo\nalvo");
    e.focused = true;
    e.open_find(true);
    e.set_find_query("alvo");
    let same = |e: &Md3DocumentEditor, step: &str| {
        let full = e.model().find_all("alvo", opts);
        assert_eq!(e.find_matches(), full.as_slice(), "after {step}");
    };
    e.insert("alvo ", true);
    same(&e, "digitar");
    e.enter();
    same(&e, "paragraph break");
    e.set_selection(RichPos::new(1, 0), RichPos::new(2, 0));
    e.delete_selection();
    same(&e, "delete between paragraphs");
    e.undo();
    same(&e, "desfazer");
    e.redo();
    same(&e, "refazer");
    let first = e.find_matches()[0];
    e.set_selection(first.0, first.1);
    assert!(e.replace_current("x"));
    same(&e, "replace an occurrence");
    e.set_selection(RichPos::new(0, 1), RichPos::new(0, 1));
    e.insert("alvo", true);
    same(&e, "type an equal word");
    assert!(e.replace_all("alvo", "y", opts) > 0);
    same(&e, "trocar todas");
    e.undo();
    same(&e, "desfazer trocar todas");
}

/// A step with the arrow keys reads only the grapheme next to the caret,
/// not the text of the whole paragraph.
#[test]
fn arrow_steps_in_a_megabyte_paragraph_read_only_the_neighbour() {
    let text = "ab".repeat(500_000);
    let e = Md3DocumentEditor::from_plain_text(&text);
    let mid = RichPos::new(0, 500_000);
    super::caret::block_text_bytes_reset();
    assert_eq!(e.step(mid, true, false), RichPos::new(0, 500_001));
    assert_eq!(e.step(mid, false, false), RichPos::new(0, 499_999));
    let bytes = super::caret::block_text_bytes();
    assert!(
        bytes <= 1024,
        "{bytes} bytes of the paragraph built by two arrows"
    );
}

/// Guard: a step over a combining accent in a long paragraph lands on
/// the cluster boundary, both ways.
#[test]
fn arrow_steps_in_a_long_paragraph_move_over_whole_graphemes() {
    let text = format!("{}e\u{301}z", "a".repeat(100_000));
    let e = Md3DocumentEditor::from_plain_text(&text);
    let before = RichPos::new(0, 100_000);
    let after = e.step(before, true, false);
    assert_eq!(after, RichPos::new(0, 100_003));
    assert_eq!(e.step(after, false, false), before);
}

/// Cost of an arrow step and of a Delete in a 1 MB
/// paragraph, at the model (no layout). Prints the numbers; with
/// `IRON_TIME_BUDGETS` it holds the Delete and the layout to a budget.
/// Measure with `cargo test --release -p iron-components-document --lib r67_document_bench -- --nocapture`.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn r67_document_bench_arrow_and_delete_in_a_megabyte_paragraph() {
    // Each font set by the test. The default one came from the features
    // the build unified (Geist when another crate of the same `cargo test`
    // turns it on), so the battery measured another font than a run alone.
    for (font, set) in [("roboto", with_roboto as fn()), ("geist", with_geist)] {
        set();
        r67_bench_megabyte_paragraphs(font);
    }
}

fn r67_bench_megabyte_paragraphs(font: &str) {
    // One 1 MB "word" (no break point: one line, one fragment).
    r67_bench_megabyte_paragraph(font, "single_word", &"ab".repeat(500_000));
    // Realistic text, words of varied length and spaces (many lines).
    let words = [
        "texto ",
        "de ",
        "exemplo ",
        "com ",
        "palavras ",
        "normais ",
        "e ",
        "frases ",
    ];
    let mut text = String::with_capacity(1_000_100);
    let mut i = 0usize;
    while text.len() < 1_000_000 {
        text.push_str(words[i % words.len()]);
        i = i.wrapping_mul(31).wrapping_add(7) % 1_009;
    }
    r67_bench_megabyte_paragraph(font, "realistic", &text);
}

/// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
/// battery sets it, alone and in release).
fn time_budgets() -> bool {
    std::env::var_os("IRON_TIME_BUDGETS").is_some()
}

fn r67_bench_megabyte_paragraph(font: &str, label: &str, text: &str) {
    let median = |samples: &mut Vec<u128>| {
        samples.sort_unstable();
        samples[samples.len() / 2]
    };
    let mut e = Md3DocumentEditor::from_plain_text(text);
    // A real view (without one the layout width is 1 px).
    e.view.set(LayoutRect::new(0.0, 0.0, 800.0, 600.0));
    // The wrap width comes from the layout cache, which only a layout
    // pass fills; without it the paragraph never wraps (one line).
    e.ensure_cache(800.0);
    e.focused = true;
    let mid = RichPos::new(0, 500_000);
    let mut arrow = Vec::new();
    for _ in 0..5 {
        let start = std::time::Instant::now();
        let to = e.step(mid, true, false);
        e.set_selection(to, to);
        arrow.push(start.elapsed().as_nanos());
    }
    let mut delete = Vec::new();
    for i in 0..5 {
        e.set_selection(RichPos::new(0, 400_000 + i), RichPos::new(0, 400_001 + i));
        let start = std::time::Instant::now();
        e.delete_selection();
        delete.push(start.elapsed().as_nanos());
    }
    let delete_us = median(&mut delete) / 1_000;
    println!(
        "document {font} {label} paragraph=1MB arrow={}us delete={delete_us}us",
        median(&mut arrow) / 1_000,
    );
    if time_budgets() {
        // About 15 ms (one word) and 2.5 ms (realistic text) (release,
        // Windows); the limit leaves room for a slower run.
        let limit_us = if label == "single_word" {
            40_000
        } else {
            7_000
        };
        assert!(delete_us < limit_us, "Delete in {label}: {delete_us} us");
    }
    // Where the time goes, split between model, layout and caret.
    let (mut model, mut layout, mut caret) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..5 {
        let start = std::time::Instant::now();
        let _ = e
            .model
            .delete(RichPos::new(0, 300_000 + i), RichPos::new(0, 300_001 + i));
        model.push(start.elapsed().as_nanos());
        if let Some(slot) = e.cache.borrow_mut().layouts.get_mut(0) {
            *slot = None;
        }
        let start = std::time::Instant::now();
        let _ = e.layout_of(0);
        layout.push(start.elapsed().as_nanos());
        let start = std::time::Instant::now();
        let _ = e.caret_geom(RichPos::new(0, 300_000));
        caret.push(start.elapsed().as_nanos());
    }
    let layout_us = median(&mut layout) / 1_000;
    println!(
        "document {font} {label} paragraph=1MB lines={} model={}us layout={layout_us}us cursor={}us",
        e.layout_of(0).map_or(0, |l| l.lines.len()),
        median(&mut model) / 1_000,
        median(&mut caret) / 1_000
    );
    if time_budgets() {
        // About 415 ms (one word) and 470 ms (realistic text) (release,
        // Windows); the limit leaves room for a slower run.
        assert!(layout_us < 1_200_000, "layout of {label}: {layout_us} us");
    }
}

/// Editor over one paragraph of `text` (soft line breaks wrap it even
/// without a font), laid out at the width of its view.
fn long_paragraph_editor(spans: Vec<crate::rich_text::Span>) -> Md3DocumentEditor {
    let mut e = Md3DocumentEditor::from_rich_text(RichText::from_blocks([Block::paragraph(spans)]));
    e.focused = true;
    e.view.set(LayoutRect::new(0.0, 0.0, 800.0, 600.0));
    e.ensure_cache(e.layout_width(e.text_view(e.view.get())));
    let _ = e.layout_of(0);
    e
}

/// The layout of paragraph 0 made from scratch, at the editor's width.
fn layout_from_scratch(e: &Md3DocumentEditor) -> Option<RichLayout> {
    let block = e.model.block(0)?.clone();
    let width = e.cache.borrow().width;
    Some(RichLayout::compute(
        &RichText {
            blocks: vec![block],
        },
        width,
        &e.metrics,
        e.rtl,
    ))
}

/// A Delete or a key in a paragraph of ~10 thousand lines lays out
/// again only the lines near the edit (it laid out the whole paragraph: one
/// shaped run per line, ~10 thousand per edit).
#[test]
fn edit_in_a_long_paragraph_reshapes_only_nearby_lines() {
    use crate::rich_text::layout::RUNS_SHAPED;
    let text: String = (0..10_000)
        .map(|i| format!("linha {i} com texto\n"))
        .collect();
    let mut e = long_paragraph_editor(vec![crate::rich_text::Span::new(text.clone())]);
    let lines = e.layout_of(0).map_or(0, |l| l.lines.len());
    assert!(lines >= 10_000, "lines: {lines}");
    let mid = text.len() / 2;
    for typed in [None, Some("x"), Some(" "), Some("palavra "), None] {
        e.set_selection(RichPos::new(0, mid), RichPos::new(0, mid + 1));
        RUNS_SHAPED.with(|n| n.set(0));
        match typed {
            Some(t) => e.insert(t, true),
            None => e.delete_selection(),
        }
        let _ = e.layout_of(0);
        let shaped = RUNS_SHAPED.with(std::cell::Cell::get);
        assert!(shaped <= 16, "{typed:?}: {shaped} trechos remoldados");
        assert_eq!(e.layout_of(0).as_deref(), layout_from_scratch(&e).as_ref());
    }
}

/// After many random edits (deletes and inserts, inside and across
/// spans and soft breaks), the incremental layout equals the layout made from
/// scratch: lines, fragments, positions and height.
#[test]
fn incremental_paragraph_layout_matches_layout_from_scratch() {
    use crate::rich_text::Span;
    let rows: String = (0..400).map(|i| format!("linha {i} ação\n")).collect();
    let mut e = long_paragraph_editor(vec![
        Span::new(rows.clone()),
        Span::new("negrito no meio\n").bold(),
        Span::new(rows),
    ]);
    let inserts = ["x", " ", "palavra ", "ab cd", "ç", "", ""];
    let mut seed: u64 = 0x5eed;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % n.max(1)
    };
    for step in 0..300 {
        let text = e.model.block(0).map(|b| b.text()).unwrap_or_default();
        let mut a = next(text.len() + 1);
        while !text.is_char_boundary(a) {
            a -= 1;
        }
        let mut b = (a + next(4)).min(text.len());
        while !text.is_char_boundary(b) {
            b += 1;
        }
        e.set_selection(RichPos::new(0, a), RichPos::new(0, b));
        let typed = inserts.get(next(inserts.len())).copied().unwrap_or("");
        if typed.is_empty() {
            e.delete_selection();
        } else {
            e.insert(typed, true);
        }
        if step % 3 == 0 {
            let _ = e.layout_of(0);
        }
        if step % 7 == 0 {
            assert_eq!(
                e.layout_of(0).as_deref(),
                layout_from_scratch(&e).as_ref(),
                "passo {step}"
            );
        }
    }
    assert_eq!(e.layout_of(0).as_deref(), layout_from_scratch(&e).as_ref());
}

/// This thread's shaper gets Roboto (unit tests have no font: every
/// width is 0 and a word never splits). Same as the diff view tests.
fn with_roboto() {
    use iron_engine_core::text::layout::TextLayout;
    let roboto: &[u8] = include_bytes!("../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
    assert!(TextLayout::set_primary_font(std::sync::Arc::from(roboto), 0).is_ok());
    assert!(TextLayout::shape("w", 16).width > 0.0);
}

/// This thread's shaper gets Geist (kerning on almost every pair).
fn with_geist() {
    use iron_engine_core::text::layout::TextLayout;
    let geist: &[u8] = include_bytes!("../../../md3-fonts/assets/geist/Geist-Variable.ttf");
    assert!(TextLayout::set_primary_font(std::sync::Arc::from(geist), 0).is_ok());
    assert!(TextLayout::shape("w", 16).width > 0.0);
}

/// One word of `n` bytes without any break point: pseudo-random
/// lowercase letters (an `f` before `i` or `l` makes a ligature), so the
/// forced splits fall at varied places, as in a long hash or base64 blob.
fn giant_word(n: usize, seed: u64) -> String {
    let letters = b"abcdefghijklmnopqrstuvwxyzfflfi";
    let mut seed = seed;
    (0..n)
        .map(|_| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let i = (seed >> 33) as usize % letters.len();
            char::from(letters.get(i).copied().unwrap_or(b'a'))
        })
        .collect()
}

/// A Delete or a key in the middle of one giant word lays out again
/// only the lines near the edit. No line start inside the word follows a
/// space, so the window used to cover the whole word: every line before the
/// edit was shaped again (hundreds of runs per edit).
#[test]
fn edit_in_a_giant_word_reshapes_only_nearby_lines() {
    with_roboto();
    edit_in_a_giant_word_reshapes_only_nearby_lines_with_this_font();
}

/// The same with Geist, the facade's default font, which kerns almost
/// every pair of letters (the adjustment goes on the left glyph). No cut
/// inside a word was clean on both sides, so every edit wrapped the whole
/// word again: 350 ms for a Delete in a 1 MB word, against 15 ms in Roboto.
#[test]
fn edit_in_a_giant_word_reshapes_only_nearby_lines_with_kerning() {
    with_geist();
    edit_in_a_giant_word_reshapes_only_nearby_lines_with_this_font();
}

fn edit_in_a_giant_word_reshapes_only_nearby_lines_with_this_font() {
    use crate::rich_text::layout::RUNS_SHAPED;
    let text = giant_word(40_000, 0x68_02);
    let mut e = long_paragraph_editor(vec![crate::rich_text::Span::new(text.clone())]);
    let lines = e.layout_of(0).map_or(0, |l| l.lines.len());
    assert!(lines >= 300, "lines: {lines}");
    let mid = text.len() / 2;
    for typed in [None, Some("x"), Some("fi"), Some("ab"), None, Some("x")] {
        let old = line_ranges(&e);
        let old_text = e.model.block(0).map(|b| b.text()).unwrap_or_default();
        e.set_selection(RichPos::new(0, mid), RichPos::new(0, mid + 1));
        RUNS_SHAPED.with(|n| n.set(0));
        match typed {
            Some(t) => e.insert(t, true),
            None => e.delete_selection(),
        }
        let _ = e.layout_of(0);
        let shaped = RUNS_SHAPED.with(std::cell::Cell::get);
        let new_text = e.model.block(0).map(|b| b.text()).unwrap_or_default();
        // The lines whose breaks the edit really moved must be built again
        // (in Geist they can take dozens of lines to meet the old ones);
        // anything past that and a few probes is waste.
        let changed = changed_lines(&old, &old_text, &line_ranges(&e), &new_text);
        assert!(
            shaped <= changed + 16,
            "{typed:?}: {shaped} runs reshaped for {changed} changed lines"
        );
        assert_eq!(e.layout_of(0).as_deref(), layout_from_scratch(&e).as_ref());
    }
}

fn line_ranges(e: &Md3DocumentEditor) -> Vec<std::ops::Range<usize>> {
    e.layout_of(0)
        .map(|l| l.lines.iter().map(|line| line.range.clone()).collect())
        .unwrap_or_default()
}

/// Lines of `new` that are not a line of `old` (moved by the edit, found as
/// the common prefix and suffix of the two texts).
fn changed_lines(
    old: &[std::ops::Range<usize>],
    old_text: &str,
    new: &[std::ops::Range<usize>],
    new_text: &str,
) -> usize {
    let p = old_text
        .bytes()
        .zip(new_text.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let room = old_text.len().min(new_text.len()) - p;
    let q = old_text
        .bytes()
        .rev()
        .zip(new_text.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    let (new_end, old_end) = (new_text.len() - q, old_text.len() - q);
    new.iter()
        .filter(|r| {
            let same = if r.end <= p {
                Some(r.start..r.end)
            } else if r.start >= new_end {
                Some(r.start - new_end + old_end..r.end - new_end + old_end)
            } else {
                None
            };
            !same.is_some_and(|o| old.contains(&o))
        })
        .count()
}

/// Random edits inside giant words (and next to the normal text and
/// soft breaks between them) laid out incrementally equal the layout made
/// from scratch. With the font the words split at graphemes; without it
/// nothing wraps but the soft breaks.
fn giant_word_edits_match_layout_from_scratch(steps: usize) {
    use crate::rich_text::Span;
    let mut e = long_paragraph_editor(vec![
        Span::new(giant_word(9_000, 1)),
        Span::new(giant_word(700, 2)).bold(),
        Span::new(giant_word(4_000, 3)),
        Span::new(" texto normal com palavras\n"),
        Span::new(giant_word(6_000, 4)),
        Span::new(" mais texto ").italic(),
        Span::new(giant_word(5_000, 5)),
    ]);
    let inserts = ["x", "fi", "ab", "ç", " ", "ffl", "", "", ""];
    let mut seed: u64 = 0x68;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % n.max(1)
    };
    for step in 0..steps {
        let text = e.model.block(0).map(|b| b.text()).unwrap_or_default();
        let mut a = next(text.len() + 1);
        while !text.is_char_boundary(a) {
            a -= 1;
        }
        let mut b = (a + next(4)).min(text.len());
        while !text.is_char_boundary(b) {
            b += 1;
        }
        e.set_selection(RichPos::new(0, a), RichPos::new(0, b));
        let typed = inserts.get(next(inserts.len())).copied().unwrap_or("");
        if typed.is_empty() {
            e.delete_selection();
        } else {
            e.insert(typed, true);
        }
        if step % 3 == 0 {
            let _ = e.layout_of(0);
        }
        if step % 5 == 0 {
            assert_eq!(
                e.layout_of(0).as_deref(),
                layout_from_scratch(&e).as_ref(),
                "passo {step}"
            );
        }
    }
    assert_eq!(e.layout_of(0).as_deref(), layout_from_scratch(&e).as_ref());
}

#[test]
fn giant_word_edits_match_layout_from_scratch_with_font() {
    with_roboto();
    giant_word_edits_match_layout_from_scratch(150);
}

#[test]
fn giant_word_edits_match_layout_from_scratch_with_kerning() {
    with_geist();
    giant_word_edits_match_layout_from_scratch(150);
}

#[test]
fn giant_word_edits_match_layout_from_scratch_without_font() {
    giant_word_edits_match_layout_from_scratch(150);
}
