//! Editing inside code blocks of `Md3DocumentEditor`.
//!
//! A code block is a single block, with lines separated by `\n` in its
//! text: Enter opens a line inside the block (with the indent of the current
//! line), Tab indents and Shift+Tab removes the indent of the selected lines,
//! Backspace at the start and Delete at the end do not merge the block with its neighbors
//! (it never becomes a paragraph) and Ctrl+Enter opens a paragraph after it.
//! Each edit redoes the highlighting of the whole block (only that one) and is one
//! undo step; consecutive typing merges into one step, as in ordinary text.
//!
//! Keyboard and focus (APG pattern for an editor with Tab): inside code, Tab is
//! indent; Esc and then Tab hand Tab back to navigation, and focus leaves the
//! editor. The block's accessible node says so in its description.

use super::*;

/// Indent of one Tab inside code.
pub(super) const CODE_INDENT: &str = "    ";

impl Md3DocumentEditor {
    /// Index of the code block that contains all of `a..b` (both
    /// ends in the same code block).
    pub(super) fn code_block_of(&self, a: RichPos, b: RichPos) -> Option<usize> {
        (a.block == b.block && self.model.block(a.block).is_some_and(|x| x.kind.is_code()))
            .then_some(a.block)
    }

    /// Block protected against merges with neighbors (raw or code).
    pub(super) fn is_protected_block(&self, b: usize) -> bool {
        self.model.block(b).is_some_and(|x| {
            x.kind.is_raw() || x.kind.is_code() || matches!(x.kind, BlockKind::TableCell { .. })
        })
    }

    /// Replaces `a..b` (in the same code block) with `text`, with the
    /// `\n` inside the block, and redoes its highlighting. One step; `typing` merges
    /// with the previous typing.
    pub(super) fn code_replace(&mut self, a: RichPos, b: RichPos, text: &str, typing: bool) {
        let (a, b) = order(a, b);
        let Some(block) = self.model.block(a.block) else {
            return;
        };
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let old = block.text();
        let new_text = format!(
            "{}{}{}",
            old.get(..a.offset).unwrap_or(""),
            text,
            old.get(b.offset..).unwrap_or("")
        );
        let new = crate::rich_text::code_block_with_text(block.kind, &new_text, block.depth);
        let caret = RichPos::new(a.block, a.offset + text.len());
        let typing = typing && a == b && !text.contains('\n');
        if !typing {
            self.model.break_coalescing();
        }
        self.model
            .replace_block(a.block, new, (a, b), (caret, caret), typing);
        self.anchor = caret;
        self.caret = caret;
        self.after_edit();
        if !typing {
            self.model.break_coalescing();
        }
    }

    /// Enter in code: new line inside the block, with the indent of the
    /// current line.
    pub(super) fn code_enter(&mut self, a: RichPos, b: RichPos) {
        let text = self.block_text(a.block);
        let line_start = text
            .get(..a.offset)
            .and_then(|h| h.rfind('\n').map(|i| i + 1))
            .unwrap_or(0);
        let indent: String = text
            .get(line_start..)
            .unwrap_or("")
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let indent = &indent[..indent.len().min(a.offset - line_start)];
        self.code_replace(a, b, &format!("\n{indent}"), false);
    }

    /// Ctrl+Enter in code: empty paragraph after the block, with the
    /// caret in it.
    pub(super) fn code_exit(&mut self, index: usize) {
        let caret = RichPos::new(index + 1, 0);
        let before = self.selection();
        self.model.break_coalescing();
        self.model.replace_blocks_selecting(
            index + 1,
            0,
            vec![Block::paragraph(std::iter::empty::<&str>())],
            before,
            (caret, caret),
        );
        self.anchor = caret;
        self.caret = caret;
        self.after_edit();
    }

    /// Tab (indent) or Shift+Tab (remove indent) on the lines of the
    /// selection inside code. Without a selection, Tab inserts the indent at the caret.
    pub(super) fn code_tab(&mut self, a: RichPos, b: RichPos, outdent: bool) {
        if !outdent && a == b {
            self.code_replace(a, b, CODE_INDENT, false);
            return;
        }
        let text = self.block_text(a.block);
        let first = text
            .get(..a.offset)
            .and_then(|h| h.rfind('\n').map(|i| i + 1))
            .unwrap_or(0);
        let last_end = text
            .get(b.offset..)
            .and_then(|t| t.find('\n').map(|i| b.offset + i))
            .unwrap_or(text.len());
        let Some(region) = text.get(first..last_end) else {
            return;
        };
        let mut out = String::with_capacity(region.len() + 16);
        // Shift of each end of the selection.
        let (mut da, mut db) = (0isize, 0isize);
        let mut at = first;
        for (k, line) in region.split('\n').enumerate() {
            if k > 0 {
                out.push('\n');
                at += 1;
            }
            let delta: isize = if outdent {
                let n = if line.starts_with('\t') {
                    1
                } else {
                    line.chars()
                        .take(CODE_INDENT.len())
                        .take_while(|c| *c == ' ')
                        .count()
                };
                out.push_str(line.get(n..).unwrap_or(""));
                -(n as isize)
            } else {
                out.push_str(CODE_INDENT);
                out.push_str(line);
                CODE_INDENT.len() as isize
            };
            if at <= a.offset {
                da += delta.max(-((a.offset - at) as isize));
            }
            if at <= b.offset {
                db += delta.max(-((b.offset - at) as isize));
            }
            at += line.len();
        }
        if out == region {
            return;
        }
        let Some(block) = self.model.block(a.block) else {
            return;
        };
        let new_text = format!(
            "{}{}{}",
            text.get(..first).unwrap_or(""),
            out,
            text.get(last_end..).unwrap_or("")
        );
        let new = crate::rich_text::code_block_with_text(block.kind, &new_text, block.depth);
        let shift =
            |p: RichPos, d: isize| RichPos::new(p.block, (p.offset as isize + d).max(0) as usize);
        let (na, nb) = (shift(a, da), shift(b, db));
        self.model.break_coalescing();
        self.model
            .replace_block(a.block, new, (a, b), (na, nb), false);
        self.anchor = na;
        self.caret = nb;
        self.after_edit();
        self.model.break_coalescing();
    }
}
