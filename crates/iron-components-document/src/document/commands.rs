//! Formatting commands of `Md3DocumentEditor`, the same ones as the toolbar
//! of a Markdown editor (bold, italic, strikethrough,
//! highlight, code, subscript/superscript, headings, lists, tasks, quote,
//! indent, link, image, table, code block, horizontal rule, footnote,
//! line break, comment, alert). Each command is one undo step
//! ([`undo`](Md3DocumentEditor::undo) /
//! [`redo`](Md3DocumentEditor::redo)); nothing changes in a read-only editor
//! and raw blocks are never altered.
//!
//! What the model does not represent (`==` highlight, `<sub>`, `<sup>`, `<kbd>`,
//! `$…$` formula) enters as raw spans around the selection: it appears as
//! the source text and comes out in Markdown as is.

use super::*;
use crate::rich_text::{CellAlign, MarkdownAlert, Span};

impl Md3DocumentEditor {
    fn editable(&self) -> bool {
        !self.readonly
    }

    /// Range of blocks of the selection.
    fn selected_blocks(&self) -> (usize, usize) {
        let (a, b) = self.selection();
        (a.block, b.block)
    }

    fn after_command(&mut self, anchor: RichPos, caret: RichPos) {
        self.anchor = self.model.clamp(anchor);
        self.caret = self.model.clamp(caret);
        self.after_edit();
        self.model.break_coalescing();
    }

    // ------------------------------------------------------ spans

    /// Toggles strikethrough on the selection (or on what is typed
    /// next, with no selection).
    pub fn toggle_strikethrough(&mut self) {
        self.toggle_style(|s| s.strike, |s, on| s.strike = on);
    }
    /// Toggles inline code on the selection (or on what is
    /// typed next).
    pub fn toggle_inline_code(&mut self) {
        self.toggle_style(|s| s.code, |s, on| s.code = on);
    }

    /// Wraps the selection (in the block where it starts) with the raw
    /// spans `open` and `close`, or removes them if it is already between them. With no
    /// selection, inserts both with the caret in the middle.
    pub fn toggle_raw_wrap(&mut self, open: &str, close: &str) {
        if !self.editable() || open.is_empty() || close.is_empty() {
            return;
        }
        let (a, b) = self.selection();
        if self.is_raw_block(a.block) {
            return;
        }
        self.model.break_coalescing();
        let (sa, sb) = self.model.toggle_raw_wrap(a, b, open, close);
        self.after_command(sa, sb);
    }
    /// Highlight (`==text==`).
    pub fn toggle_highlight(&mut self) {
        self.toggle_raw_wrap("==", "==");
    }
    /// Subscript (`<sub>text</sub>`).
    pub fn toggle_subscript(&mut self) {
        self.toggle_raw_wrap("<sub>", "</sub>");
    }
    /// Superscript (`<sup>text</sup>`).
    pub fn toggle_superscript(&mut self) {
        self.toggle_raw_wrap("<sup>", "</sup>");
    }
    /// Key (`<kbd>Ctrl</kbd>`).
    pub fn toggle_kbd(&mut self) {
        self.toggle_raw_wrap("<kbd>", "</kbd>");
    }
    /// Inline formula (`$x^2$`).
    pub fn toggle_inline_math(&mut self) {
        self.toggle_raw_wrap("$", "$");
    }

    /// The selection becomes a link to `href` (with no selection, inserts `href`
    /// as the link text at the caret). An empty `href` removes the link from the selection.
    pub fn insert_link(&mut self, href: &str) {
        if !self.editable() {
            return;
        }
        let (a, b) = self.selection();
        if a == b {
            if href.is_empty() || self.is_raw_block(a.block) {
                return;
            }
            let mut style = self
                .model
                .block(a.block)
                .map(|bl| model::style_at(bl, a.offset))
                .unwrap_or_default();
            style.link = Some(href.to_owned());
            self.model.break_coalescing();
            let end = self.model.insert_in_block(a, href, &style, false);
            self.after_command(a, end);
            return;
        }
        let link = (!href.is_empty()).then(|| href.to_owned());
        self.model.break_coalescing();
        self.model.restyle(a, b, |s| s.link = link.clone());
        self.after_command(a, b);
    }
    /// Removes the link from the selection.
    pub fn remove_link(&mut self) {
        self.insert_link("");
    }

    // ------------------------------------------------------ blocks

    /// Type of the caret's block (the app's "Styles" menu reads from here).
    pub fn caret_block_kind(&self) -> BlockKind {
        self.model
            .block(self.caret.block)
            .map_or(BlockKind::Paragraph, |b| b.kind)
    }
    /// Heading level of the caret's block (1 to 6), or 0 in a block that
    /// is not a heading (normal paragraph, list, quote…).
    pub fn caret_heading_level(&self) -> u8 {
        match self.caret_block_kind() {
            BlockKind::Heading(level) => level,
            _ => 0,
        }
    }
    /// Text style at the caret (what the next letter will have), to
    /// mark the toolbar buttons (bold, italic…).
    pub fn caret_style(&self) -> SpanStyle {
        self.typing_style.clone().unwrap_or_else(|| {
            self.model
                .block(self.caret.block)
                .map(|bl| model::style_at(bl, self.caret.offset))
                .unwrap_or_default()
        })
    }

    /// The blocks of the selection become normal paragraphs (no heading,
    /// list, quote or indent).
    pub fn set_paragraph(&mut self) {
        if !self.editable() {
            return;
        }
        let (first, last) = self.selected_blocks();
        let sel = self.selection();
        self.model.break_coalescing();
        if self.model.map_blocks(first, last, sel, |b| {
            b.kind = BlockKind::Paragraph;
            b.depth = 0;
        }) {
            self.after_command(sel.0, sel.1);
        }
    }
    /// Toggles the bulleted list on the selection.
    pub fn toggle_bullet_list(&mut self) {
        self.toggle_list(false);
    }
    /// Toggles the numbered list on the selection.
    pub fn toggle_numbered_list(&mut self) {
        self.toggle_list(true);
    }
    /// Toggles the task list on the selection.
    pub fn toggle_task_list(&mut self) {
        let is = matches!(self.caret_block_kind(), BlockKind::TaskItem { .. });
        self.set_block_kind(if is {
            BlockKind::Paragraph
        } else {
            BlockKind::TaskItem { checked: false }
        });
    }
    /// Checks/unchecks the tasks of the selection (`[ ]` ↔ `[x]`).
    pub fn toggle_task(&mut self) {
        if !self.editable() {
            return;
        }
        let (first, last) = self.selected_blocks();
        let sel = self.selection();
        self.model.break_coalescing();
        if self.model.map_blocks(first, last, sel, |b| {
            if let BlockKind::TaskItem { checked } = b.kind {
                b.kind = BlockKind::TaskItem { checked: !checked };
            }
        }) {
            self.after_command(sel.0, sel.1);
        }
    }
    /// Toggles the quote on the selection.
    pub fn toggle_quote(&mut self) {
        let is = self.caret_block_kind() == BlockKind::Quote;
        self.set_block_kind(if is {
            BlockKind::Paragraph
        } else {
            BlockKind::Quote
        });
    }
    /// Toggles the GitHub alert of type `kind` (`> [!NOTE]`)
    /// on the blocks of the selection.
    pub fn toggle_alert(&mut self, kind: MarkdownAlert) {
        let is = self.caret_block_kind() == BlockKind::Alert(kind);
        self.set_block_kind(if is {
            BlockKind::Paragraph
        } else {
            BlockKind::Alert(kind)
        });
    }
    /// Increases the indent level of the list and task items of the
    /// selection by one (sublist).
    pub fn indent(&mut self) {
        self.shift_depth(true);
    }
    /// Decreases the indent level of the list and task items of the
    /// selection by one.
    pub fn outdent(&mut self) {
        self.shift_depth(false);
    }
    fn shift_depth(&mut self, deeper: bool) {
        if !self.editable() {
            return;
        }
        let (first, last) = self.selected_blocks();
        let sel = self.selection();
        self.model.break_coalescing();
        let changed = self.model.map_blocks(first, last, sel, |b| {
            if matches!(
                b.kind,
                BlockKind::ListItem { .. } | BlockKind::TaskItem { .. }
            ) {
                b.depth = if deeper {
                    (b.depth + 1).min(31)
                } else {
                    b.depth.saturating_sub(1)
                };
            }
        });
        if changed {
            self.after_command(sel.0, sel.1);
        }
    }

    // ------------------------------------------------------ insertions

    /// Inserts `blocks` after the caret's block (in its place, if it is an
    /// empty paragraph) and moves the caret to block `focus` of the inserted ones.
    fn insert_blocks(&mut self, blocks: Vec<Block>, focus: usize) {
        if !self.editable() || blocks.is_empty() {
            return;
        }
        let c = self.caret;
        let empty = self
            .model
            .block(c.block)
            .is_some_and(|b| b.kind == BlockKind::Paragraph && b.is_empty());
        // In a cell, the new block goes after the whole table.
        let (start, count) = if let Some(table) = self.table_at(c.block) {
            (table.end, 0)
        } else if empty {
            (c.block, 1)
        } else {
            (c.block + 1, 0)
        };
        let caret = RichPos::new(start + focus.min(blocks.len() - 1), 0);
        self.model.break_coalescing();
        self.model
            .replace_blocks_selecting(start, count, blocks, (c, c), (caret, caret));
        self.after_command(caret, caret);
    }

    /// Inserts a horizontal rule after the caret's block, with an
    /// empty paragraph after it to keep writing.
    pub fn insert_horizontal_rule(&mut self) {
        self.insert_blocks(
            vec![Block::rule(), Block::paragraph(std::iter::empty::<Span>())],
            1,
        );
    }
    /// Inserts the image `src` with the alternative text `alt` after the
    /// caret's block.
    pub fn insert_image(&mut self, src: &str, alt: &str) {
        self.insert_blocks(vec![Block::image(src, alt)], 0);
    }
    /// Inserts an empty table of `rows` rows (the first is the
    /// header) and `columns` columns after the caret's block; the caret goes
    /// to the first cell.
    pub fn insert_table(&mut self, rows: usize, columns: usize) {
        let (rows, columns) = (rows.clamp(1, 1000), columns.clamp(1, 64));
        let mut blocks = Vec::with_capacity(rows * columns + 1);
        for r in 0..rows {
            for c in 0..columns {
                blocks.push(Block::table_cell(
                    c as u16,
                    r == 0,
                    CellAlign::None,
                    std::iter::empty::<Span>(),
                ));
            }
        }
        blocks.push(Block::paragraph(std::iter::empty::<Span>()));
        self.insert_blocks(blocks, 0);
    }
    /// The blocks of the selection become a fenced code block in the
    /// language `lang` (empty: no language), with one line per block; with no
    /// text, inserts an empty code block.
    pub fn insert_code_block(&mut self, lang: &str) {
        if !self.editable() {
            return;
        }
        let (first, last) = self.selected_blocks();
        let blocks = self.model.blocks();
        if blocks.get(first..=last).is_some_and(|bs| {
            bs.iter().any(|b| {
                b.kind.is_raw() || b.kind.is_code() || matches!(b.kind, BlockKind::TableCell { .. })
            })
        }) {
            return;
        }
        let text: Vec<String> = blocks
            .get(first..=last)
            .map_or_else(Vec::new, |bs| bs.iter().map(Block::text).collect());
        let code = Block::fenced_code(lang, &text.join("\n"));
        let sel = self.selection();
        let caret = RichPos::new(first, 0);
        self.model.break_coalescing();
        self.model.replace_blocks_selecting(
            first,
            last - first + 1,
            vec![code],
            sel,
            (caret, caret),
        );
        self.after_command(caret, caret);
    }
    /// Inserts the footnote `note`: the reference `[^n]` (the next free
    /// number) at the caret and the definition `[^n]: note` as a raw block right
    /// after the block (a single step). Returns the label (`"3"`).
    pub fn insert_footnote(&mut self, note: &str) -> Option<String> {
        if !self.editable() {
            return None;
        }
        let c = self.caret;
        let block = self.model.block(c.block).filter(|b| !b.kind.is_raw())?;
        let label = next_footnote(self.model.blocks()).to_string();
        let reference = format!("[^{label}]");
        let mut text = block.clone();
        let (mut spans, tail) = split_at(&text.spans, c.offset);
        let mut raw = Span::new(reference.clone());
        raw.style.raw = true;
        spans.push(raw);
        spans.extend(tail);
        model::normalize(&mut spans);
        text.spans = spans;
        let caret = RichPos::new(c.block, c.offset + reference.len());
        self.model.break_coalescing();
        // The definition goes right after the block (in a cell, after the
        // whole table).
        let end = self.table_at(c.block).map_or(c.block + 1, |t| t.end);
        let mut new = vec![text];
        new.extend(
            self.model
                .blocks()
                .get(c.block + 1..end)
                .unwrap_or_default()
                .iter()
                .cloned(),
        );
        new.push(Block::raw(format!("[^{label}]: {note}")));
        self.model
            .replace_blocks_selecting(c.block, end - c.block, new, (c, c), (caret, caret));
        self.after_command(caret, caret);
        Some(label)
    }
    /// Inserts a raw block with the source text `source` (HTML,
    /// `$$` formula, `<details>`…) after the caret's block.
    pub fn insert_raw_block(&mut self, source: &str) {
        if source.trim().is_empty() {
            return;
        }
        self.insert_blocks(
            vec![
                Block::raw(source),
                Block::paragraph(std::iter::empty::<Span>()),
            ],
            1,
        );
    }
    /// Inserts the comment `<!-- text -->` (does not appear in the HTML) as a
    /// raw block after the caret's block.
    pub fn insert_comment(&mut self, text: &str) {
        self.insert_raw_block(&format!("<!-- {text} -->"));
    }
    /// Line break inside the block (Shift+Enter; `\` at the end of the
    /// line in Markdown), in place of the selection (a single step). A selection that
    /// spans more than one block is deleted first (two steps).
    pub fn insert_line_break(&mut self) {
        if !self.editable() {
            return;
        }
        let (a, b) = self.selection();
        if a.block != b.block {
            self.delete_selection();
        }
        let (a, b) = self.selection();
        if self.is_raw_block(a.block) {
            return;
        }
        let style = self
            .model
            .block(a.block)
            .map(|bl| model::style_at(bl, a.offset))
            .unwrap_or_default();
        self.model.break_coalescing();
        let c = self.model.replace_in_block(a, b, "\n", &style, false);
        self.after_command(c, c);
    }
    /// Enter at the caret (the same as the key): new paragraph, next list
    /// item, leaving the list on an empty item.
    pub fn insert_newline(&mut self) {
        self.enter();
    }
}

/// Spans before and after byte `at`.
fn split_at(spans: &[Span], at: usize) -> (Vec<Span>, Vec<Span>) {
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut pos = 0;
    for span in spans {
        let end = pos + span.text.len();
        if end <= at {
            left.push(span.clone());
        } else if pos >= at {
            right.push(span.clone());
        } else {
            let mut cut = at - pos;
            while cut > 0 && !span.text.is_char_boundary(cut) {
                cut -= 1;
            }
            left.push(Span {
                text: span.text.get(..cut).unwrap_or("").to_owned(),
                style: span.style.clone(),
            });
            right.push(Span {
                text: span.text.get(cut..).unwrap_or("").to_owned(),
                style: span.style.clone(),
            });
        }
        pos = end;
    }
    (left, right)
}

/// Next free footnote number (largest numeric `[^n]` + 1).
fn next_footnote(blocks: &[Block]) -> u32 {
    let mut max = 0;
    for block in blocks {
        for span in block.spans.iter().filter(|s| s.style.raw) {
            let mut rest = span.text.as_str();
            while let Some(i) = rest.find("[^") {
                rest = rest.get(i + 2..).unwrap_or("");
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                if rest.get(digits.len()..).is_some_and(|r| r.starts_with(']')) {
                    max = max.max(digits.parse().unwrap_or(0));
                }
            }
        }
    }
    max + 1
}
