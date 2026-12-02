//! "Document editor" page: rich text with undo, search, RTL and virtual
//! scrolling.
//!
//! Uses only the public API (`iron_engine_ui::prelude`). The editor lays out
//! only the visible paragraphs.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{section, Playground};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{DocumentModel, Md3IconButton, StateObserver};

pub const PAGE: Page = Page::new("document_editor",document_editor_demo,GallerySection::Components,"Documents and code","Document editor","Rich text with undo, find and replace, virtual scrolling of 100 thousand lines, IME, RTL and export.","let editor = Md3DocumentEditor::from_markdown(text)\n    .with_height(CssValue::Dp(360.0));\nlet big = Md3DocumentEditor::from_plain_text(&lines)\n    .with_word_wrap(false);").with_playground(build_document_playground);

/// Sample document for the rich text editor.
const DOC: &str = r##"# Status report

This **document** mixes _italic_ and **bold** across several paragraphs, to test editing.

Second paragraph with enough running text to show the automatic line wrap when the window gets narrow.

- Item with bullets
- Another item

1. Step one
2. Step two

> A highlighted quote.

שלום עולם — RTL paragraph
"##;

/// Markdown for the visual (WYSIWYG) editor: what the model does not
/// represent (front matter, comment, footnote) stays as a raw block, shown as
/// source text and exported byte for byte.
const WYSIWYG: &str = r##"---
title: Notes
---

# Markdown editor

Text with a note[^1], <kbd>Ctrl</kbd>, `code` and ~~strikethrough~~.

> [!NOTE]
> GitHub alerts with an icon and a title.

> Quote.

- [x] Finished task
- [ ] Open task

```rust
fn main() {
    println!("Hello");
}
```

| Column | Value |
| --- | --- |
| a | 1 |

---

<!-- review -->

[^1]: Footnote.
"##;

/// The document editor as a visual Markdown editor.
pub fn wysiwyg_editor() -> Md3DocumentEditor {
    Md3DocumentEditor::from_markdown(WYSIWYG).with_height(CssValue::Dp(760.0))
}

/// Toolbar commands of the visual editor, by button label.
type Command = fn(&mut Md3DocumentEditor);

/// Toolbar button: Material symbol, label (accessible name and tooltip), shortcut and command.
type Tool = (&'static str, &'static str, &'static str, Command);

/// Toolbar groups, in the order of Word and Google Docs: history, paragraph
/// style, character formatting, lists and blocks, insert and table.
const TOOLBAR: [&[Tool]; 6] = [
    &[
        ("undo", "Undo", "Ctrl+Z", |e| {
            e.undo();
        }),
        ("redo", "Redo", "Ctrl+Y", |e| {
            e.redo();
        }),
    ],
    &[
        (
            "format_paragraph",
            "Paragraph",
            "",
            Md3DocumentEditor::set_paragraph,
        ),
        ("format_h1", "Heading 1", "", |e| e.set_heading(1)),
        ("format_h2", "Heading 2", "", |e| e.set_heading(2)),
        ("format_h3", "Heading 3", "", |e| e.set_heading(3)),
    ],
    &[
        (
            "format_bold",
            "Bold",
            "Ctrl+B",
            Md3DocumentEditor::toggle_bold,
        ),
        (
            "format_italic",
            "Italic",
            "Ctrl+I",
            Md3DocumentEditor::toggle_italic,
        ),
        (
            "format_strikethrough",
            "Strikethrough",
            "",
            Md3DocumentEditor::toggle_strikethrough,
        ),
        (
            "ink_highlighter",
            "Highlight",
            "",
            Md3DocumentEditor::toggle_highlight,
        ),
        (
            "subscript",
            "Subscript",
            "",
            Md3DocumentEditor::toggle_subscript,
        ),
        (
            "superscript",
            "Superscript",
            "",
            Md3DocumentEditor::toggle_superscript,
        ),
        ("code", "Code", "", Md3DocumentEditor::toggle_inline_code),
    ],
    &[
        (
            "format_list_bulleted",
            "Bulleted list",
            "",
            Md3DocumentEditor::toggle_bullet_list,
        ),
        (
            "format_list_numbered",
            "Numbered list",
            "",
            Md3DocumentEditor::toggle_numbered_list,
        ),
        ("checklist", "Task", "", Md3DocumentEditor::toggle_task_list),
        ("format_quote", "Quote", "", Md3DocumentEditor::toggle_quote),
    ],
    &[
        ("link", "Link", "", |e| e.insert_link("https://")),
        ("data_object", "Code block", "", |e| e.insert_code_block("")),
        ("table", "Table", "", |e| e.insert_table(2, 2)),
        (
            "horizontal_rule",
            "Horizontal rule",
            "",
            Md3DocumentEditor::insert_horizontal_rule,
        ),
    ],
    &[
        ("add_row_below", "Row below", "", |e| {
            e.insert_table_row(true)
        }),
        ("add_column_right", "Column after", "", |e| {
            e.insert_table_column(true)
        }),
    ],
];

/// The visual editor with the icon toolbar: each button leaves a request and
/// the editor fulfils it before the next layout, through the command API (one
/// undo step each). Each icon has an accessible name and a tooltip with the
/// shortcut.
pub fn wysiwyg_with_toolbar() -> FlexContainer {
    // The click writes the request into a signal the observer declares as a
    // layout input (applied once per click; a `Cell` polled on every layout
    // kept the page from resting).
    let pending = Signal::new(None::<(usize, usize)>);
    let mut bar = crate::demos::common::wrap_row(16.0);
    for (g, group) in TOOLBAR.iter().enumerate() {
        let mut row = crate::demos::common::wrap_row(0.0);
        for (i, &(icon, label, shortcut, _)) in group.iter().enumerate() {
            let request = pending;
            let click = move || request.set(Some((g, i)));
            // The web gallery does not embed the symbol font: there, text labels.
            if !md3_icons::MaterialSymbolStyle::Outlined.is_available() {
                row.add_child(Md3Button::new(tr(label), ButtonVariant::Text).with_on_click(click));
                continue;
            }
            let label = tr(label);
            let button = Md3IconButton::new(icon, label).with_symbol(icon);
            let button = if shortcut.is_empty() {
                button.with_tooltip(label)
            } else {
                button.with_tooltip_shortcut(label, shortcut)
            };
            row.add_child(button.with_on_click(click));
        }
        bar.add_child(row);
    }
    let mut col = FlexContainer::col();
    col.style.width = CssValue::Percent(100.0);
    col.style.gap_row = CssValue::Dp(8.0);
    col.add_child(bar);
    col.add_child(
        StateObserver::new(wysiwyg_editor(), |_| {}).with_layout_input(
            move || pending.get(),
            |e: &mut Md3DocumentEditor, request| {
                let tool = request.and_then(|(g, i)| TOOLBAR.get(g).and_then(|group| group.get(i)));
                if let Some(&(_, _, _, cmd)) = tool {
                    cmd(e);
                }
            },
        ),
    );
    col
}

/// "Document editor" page: rich text in several paragraphs, with shortcuts,
/// RTL and a 100 thousand line document with virtual scrolling.
pub fn document_editor_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Md3Text::new(
        tr("Shortcuts: Ctrl+B bold, Ctrl+I italic, Ctrl+U underline, Ctrl+Z undo, Ctrl+Y redo, Ctrl+F find, Ctrl+H replace, F3 next match."),
    ));
    col.add_child(section(
        tr("Sample document"),
        "",
        Md3DocumentEditor::from_markdown(DOC).with_height(CssValue::Dp(360.0)),
    ));
    col.add_child(section(
        tr("Visual Markdown (WYSIWYG)"),
        tr("Front matter, comments and footnotes stay as raw blocks: they show as source text, are not edited as rich text and go back to the file byte for byte."),
        wysiwyg_with_toolbar(),
    ));

    // The 100 000 lines and their model are built on the compute executor;
    // the editor mounts with the model in a later frame.
    col.add_child(section(
        tr("Large document: 100 thousand lines (virtual scrolling)"),
        "",
        Md3Deferred::background(
            || {
                let big = (0..100_000)
                    .map(|i| format!("{i:06} line of text to test virtual scrolling"))
                    .collect::<Vec<_>>()
                    .join("\n");
                DocumentModel::from_plain_text(&big)
            },
            |model| {
                Box::new(
                    Md3DocumentEditor::from_model(model)
                        .with_height(CssValue::Dp(320.0))
                        .with_word_wrap(false),
                ) as Box<dyn Widget>
            },
        )
        .with_placeholder_height(320.0)
        .with_staggered(true),
    ));
    Box::new(col)
}

/// Document editor playground: line wrap and height.
pub fn build_document_playground() -> Box<dyn Widget> {
    let wrap = Signal::new(true);
    let height = Signal::new(360.0f32);
    let key = move || {
        (
            wrap.try_get().unwrap_or(true),
            height.try_get().unwrap_or(360.0),
        )
    };
    Playground::new(key, |&(wrap, height)| {
        Box::new(
            Md3DocumentEditor::from_markdown(DOC)
                .with_height(CssValue::Dp(height))
                .with_word_wrap(wrap),
        )
    })
    .switch(tr("Line wrap"), wrap)
    .slider(tr("Height (dp)"), 200.0, 600.0, height)
    .code(move || {
        let (wrap, height) = key();
        format!(
            "let editor = Md3DocumentEditor::from_markdown(text)\n    .with_height(CssValue::Dp({height:.0}))\n    .with_word_wrap({wrap});"
        )
    })
    .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn document_playground_builds_and_lays_out() {
        let mut root = build_document_playground();
        let mut frame = Frame::default();
        frame.draw(&mut root);
        assert!(frame.text.iter().any(|t| t.text == "Properties"));
    }

    /// The toolbar buttons apply the editor commands, and Undo / Redo use
    /// the same history.
    #[test]
    fn wysiwyg_toolbar_buttons_apply_editor_commands() -> Result<(), String> {
        use crate::demos::common::test_frame::{button_id, find_mut};
        use iron_engine_ui::js::events::{DomEvent, DomEventKind};
        type Editor = StateObserver<Md3DocumentEditor>;
        let mut root: Box<dyn Widget> = Box::new(wysiwyg_with_toolbar());
        let mut f = Frame::default();
        f.draw(&mut root);
        let observed = find_mut::<Editor>(root.as_mut()).ok_or("editor")?;
        // "Markdown editor": the sample title.
        observed.update(|e| e.set_selection(RichPos::new(1, 0), RichPos::new(1, 8)));
        let click = |root: &mut Box<dyn Widget>, f: &Frame, label: &str| -> Result<(), String> {
            let id = button_id(root.as_ref(), label).ok_or(label.to_string())?;
            let rect = *f.boxes.get(&id).ok_or("button box")?;
            let mut event = DomEvent::new(DomEventKind::Click);
            event.client_x = rect.x + rect.width * 0.5;
            event.client_y = rect.y + rect.height * 0.5;
            root.dispatch_event_to_target(id, &event, rect);
            Ok(())
        };
        let markdown = |root: &mut Box<dyn Widget>| -> Result<String, String> {
            Ok(find_mut::<Editor>(root.as_mut())
                .ok_or("editor")?
                .inner()
                .to_markdown())
        };
        click(&mut root, &f, "Bold")?;
        f.draw(&mut root);
        assert!(markdown(&mut root)?.contains("# **Markdown** editor"));
        click(&mut root, &f, "Bulleted list")?;
        f.draw(&mut root);
        assert!(markdown(&mut root)?.contains("- **Markdown** editor"));
        click(&mut root, &f, "Undo")?;
        f.draw(&mut root);
        click(&mut root, &f, "Undo")?;
        f.draw(&mut root);
        assert_eq!(markdown(&mut root)?, WYSIWYG);
        click(&mut root, &f, "Redo")?;
        f.draw(&mut root);
        assert!(markdown(&mut root)?.contains("# **Markdown** editor"));
        Ok(())
    }

    /// The web gallery draws the toolbar icons from the font subset
    /// (`icons.toml` + `iron icons`): every toolbar symbol must be in
    /// `icons.lock` and have a glyph in the generated font, or the icon
    /// disappears on the web.
    #[test]
    fn toolbar_symbols_are_in_the_web_subset() -> Result<(), String> {
        use md3_icons::subset::SfntFont;
        let font = include_bytes!("../../../assets/icons/material-symbols-subset-outlined.ttf");
        let font = SfntFont::parse(font).map_err(|e| e.to_string())?;
        let names = crate::icon_subset::names();
        let used = TOOLBAR
            .iter()
            .flat_map(|group| group.iter().map(|t| t.0))
            .chain(Md3MarkdownEditor::TOOLBAR_SYMBOLS);
        for name in used {
            assert!(
                names.contains(&name),
                "{name} is not in icons.lock: run iron icons -p iron-gallery"
            );
            let symbol = md3_icons::find_symbol(name).ok_or(name)?;
            let glyph = font.glyph_id(symbol.codepoint).map_err(|e| e.to_string())?;
            assert_ne!(glyph, 0, "{name} has no glyph in the subset");
        }
        Ok(())
    }

    /// The toolbar is icon-only (accessible name and tooltip on each), in
    /// groups as in Word, and covers headings, lists, table and inserts.
    #[test]
    fn wysiwyg_toolbar_is_icon_only_and_word_like() -> Result<(), String> {
        use crate::demos::common::test_frame::{button_id, find_mut};
        let mut root: Box<dyn Widget> = Box::new(wysiwyg_with_toolbar());
        Frame::default().draw(&mut root);
        let bar = root.children().first().ok_or("toolbar")?;
        assert!(
            crate::demos::common::test_frame::find_id::<Md3Button>(bar.as_ref(), |_| true)
                .is_none()
        );
        for label in [
            "Undo",
            "Heading 1",
            "Bold",
            "Numbered list",
            "Table",
            "Link",
        ] {
            assert!(button_id(root.as_ref(), label).is_some(), "{label}");
        }
        let _ = find_mut::<Md3IconButton>(root.as_mut()).ok_or("icon")?;
        Ok(())
    }

    /// The code block shows the language, Enter opens a line inside it and
    /// Tab indents (Esc and Tab release the Tab).
    #[test]
    fn wysiwyg_code_block_shows_language_and_edits_inside() {
        use iron_engine_ui::js::events::{DomEvent, DomEventKind};
        let mut editor = wysiwyg_editor();
        let mut root: Box<dyn Widget> = Box::new(wysiwyg_editor());
        let mut frame = Frame::default();
        frame.draw(&mut root);
        assert!(frame.text.iter().any(|t| t.text == "rust"), "language");
        let code = editor
            .model()
            .blocks()
            .iter()
            .position(|b| b.kind.is_code())
            .unwrap_or(0);
        let blocks = editor.model().len();
        let r = LayoutRect::new(0.0, 0.0, 320.0, 600.0);
        editor.handle_event(&DomEvent::new(DomEventKind::Focus), r);
        editor.set_selection(RichPos::new(code, 11), RichPos::new(code, 11));
        let key = |code: u32| {
            DomEvent::new(DomEventKind::KeyDown {
                key_code: code,
                shift: false,
                ctrl: false,
                alt: false,
            })
        };
        editor.handle_event(&key(13), r);
        assert_eq!(editor.handle_event(&key(9), r), EventResponse::Consumed);
        editor.insert_text("let x = 1;");
        assert_eq!(
            editor.model().len(),
            blocks,
            "the new line stays in the block"
        );
        assert!(editor
            .to_markdown()
            .contains("fn main() {\n    let x = 1;\n    println!"));
    }

    /// The table is a grid (cells side by side), Tab moves between the cells
    /// and the row and column buttons change it (one step each).
    #[test]
    fn wysiwyg_table_is_a_grid_with_cell_navigation() -> Result<(), String> {
        use crate::demos::common::test_frame::{button_id, find_mut};
        use iron_engine_ui::js::events::{DomEvent, DomEventKind};
        let mut root: Box<dyn Widget> = Box::new(wysiwyg_with_toolbar());
        let mut f = Frame::default();
        f.draw(&mut root);
        let at = |text: &str| {
            f.text
                .iter()
                .find(|t| t.text == text)
                .map(|t| (t.x, t.baseline_y))
        };
        let (Some(left), Some(right)) = (at("Column"), at("Value")) else {
            return Err("cells not drawn".into());
        };
        assert_eq!(left.1, right.1, "same row");
        assert!(right.0 > left.0 + 50.0, "side by side");
        type Editor = StateObserver<Md3DocumentEditor>;
        let observed = find_mut::<Editor>(root.as_mut()).ok_or("editor")?;
        observed.update(|e| {
            let first = e
                .model()
                .blocks()
                .iter()
                .position(|b| matches!(b.kind, RichBlockKind::TableCell { .. }))
                .unwrap_or(0);
            e.set_selection(RichPos::new(first, 0), RichPos::new(first, 0));
        });
        let id = button_id(root.as_ref(), "Row below").ok_or("button")?;
        let rect = *f.boxes.get(&id).ok_or("button box")?;
        let mut event = DomEvent::new(DomEventKind::Click);
        event.client_x = rect.x + rect.width * 0.5;
        event.client_y = rect.y + rect.height * 0.5;
        root.dispatch_event_to_target(id, &event, rect);
        f.draw(&mut root);
        let editor = find_mut::<Editor>(root.as_mut()).ok_or("editor")?;
        let md = editor.inner().to_markdown();
        assert!(
            md.contains("| Column | Value |\n| --- | --- |\n|  |  |\n| a | 1 |"),
            "{md}"
        );
        let mut tabs = 0;
        editor.update(|e| {
            let first = e
                .model()
                .blocks()
                .iter()
                .position(|b| matches!(b.kind, RichBlockKind::TableCell { .. }))
                .unwrap_or(0);
            e.set_selection(RichPos::new(first, 0), RichPos::new(first, 0));
            let r = LayoutRect::new(0.0, 0.0, 320.0, 600.0);
            e.handle_event(&DomEvent::new(DomEventKind::Focus), r);
            let tab = DomEvent::new(DomEventKind::KeyDown {
                key_code: 9,
                shift: false,
                ctrl: false,
                alt: false,
            });
            while e.handle_event(&tab, r) == EventResponse::Consumed {
                tabs += 1;
            }
        });
        assert_eq!(
            tabs, 5,
            "first to last cell; the last one hands the Tab back"
        );
        Ok(())
    }

    /// The alert (icon and title), tasks and the rest are drawn as in
    /// Md3Markdown. The alert title comes from the library (default locale
    /// en-US).
    #[test]
    fn wysiwyg_draws_alerts_and_tasks_like_the_preview() {
        let mut root: Box<dyn Widget> = Box::new(wysiwyg_editor());
        let mut frame = Frame::default();
        frame.draw(&mut root);
        for piece in ["Note", "☑", "☐", "Quote."] {
            assert!(
                frame.text.iter().any(|t| t.text == piece),
                "{piece} not drawn"
            );
        }
        assert!(
            frame.text.iter().any(|t| t.material_symbol.is_some()),
            "alert icon"
        );
    }

    /// Raw blocks show as source text and come out unchanged in the Markdown.
    #[test]
    fn wysiwyg_raw_blocks_are_drawn_as_source_and_exported_intact() {
        let editor = wysiwyg_editor();
        assert_eq!(editor.to_markdown(), WYSIWYG);
        let mut root: Box<dyn Widget> = Box::new(editor);
        let mut frame = Frame::default();
        frame.draw(&mut root);
        for piece in ["title: Notes", "<!-- review -->", "[^1]: Footnote."] {
            assert!(
                frame.text.iter().any(|t| t.text == piece),
                "{piece} not drawn"
            );
        }
    }
}
