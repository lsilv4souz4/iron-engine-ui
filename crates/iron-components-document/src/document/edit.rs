//! Editing in `Md3DocumentEditor`: insert, delete, undo, redo and styles.

use super::*;

impl Md3DocumentEditor {
    // ------------------------------------------------------------ editing

    /// Inserts text at the caret (replaces the selection).
    pub fn insert_text(&mut self, text: &str) {
        self.insert(text, false);
    }

    pub(super) fn insert(&mut self, text: &str, typing: bool) {
        if self.readonly {
            return;
        }
        let (a, b) = self.selection();
        // Nothing is typed inside a raw block; a selection that touches
        // it takes the whole block.
        if a == b && self.is_raw_block(a.block) {
            return;
        }
        // Inside a code block, the text (line breaks too) stays in it.
        if self.code_block_of(a, b).is_some() {
            self.code_replace(a, b, text, typing);
            return;
        }
        // A selection that crosses cells only deletes the text; inside a
        // cell, line breaks become spaces (the table is not split).
        if self.crosses_table(a, b) {
            self.clear_across(a, b);
            if !text.is_empty() {
                self.insert(text, false);
            }
            return;
        }
        if a.block == b.block && self.is_cell(a.block) && text.contains(['\n', '\r']) {
            let flat = text.replace("\r\n", " ").replace(['\n', '\r'], " ");
            self.insert(&flat, typing);
            return;
        }
        let (a, b) = self.whole_raw(a, b);
        let style = self.typing_style.clone().unwrap_or_else(|| {
            self.model
                .block(a.block)
                .map(|bl| model::style_at(bl, a.offset))
                .unwrap_or_default()
        });
        if !typing || a != b {
            self.model.break_coalescing();
        }
        let caret = self.model.replace_with(a, b, text, &style, typing);
        self.anchor = caret;
        self.caret = caret;
        self.after_edit();
        if !typing {
            self.model.break_coalescing();
        }
    }

    /// Deletes the selection (with no selection, nothing).
    pub fn delete_selection(&mut self) {
        let (a, b) = self.selection();
        if self.crosses_table(a, b) && !self.readonly {
            self.clear_across(a, b);
            return;
        }
        let (a, b) = self.whole_raw(a, b);
        if a != b && !self.readonly {
            let c = self.model.delete(a, b);
            self.anchor = c;
            self.caret = c;
            self.after_edit();
        }
    }

    /// Is block `b` raw (protected from editing as rich text)?
    pub(super) fn is_raw_block(&self, b: usize) -> bool {
        self.model.block(b).is_some_and(|x| x.kind.is_raw())
    }

    /// The range `a..b` (ordered) extended to contain the raw blocks
    /// that it touches entirely: a raw block goes or stays, never halfway.
    /// The same for code blocks when the range leaves them (inside
    /// a single code block, the range stays as it is).
    pub(super) fn whole_raw(&self, a: RichPos, b: RichPos) -> (RichPos, RichPos) {
        let (mut a, mut b) = order(a, b);
        let crossing = a.block != b.block;
        let whole = |i: usize| self.is_raw_block(i) || (crossing && self.is_protected_block(i));
        if a != b && whole(a.block) {
            a.offset = 0;
        }
        if a != b && whole(b.block) {
            b.offset = self.model.block(b.block).map_or(0, Block::len);
        }
        (a, b)
    }

    /// Undoes the last edit; returns `true` if something was undone.
    pub fn undo(&mut self) -> bool {
        match self.model.undo() {
            Some((a, b)) => {
                self.anchor = a;
                self.caret = b;
                self.after_edit();
                true
            }
            None => false,
        }
    }
    /// Redoes the last undone edit; returns `true` if something was redone.
    pub fn redo(&mut self) -> bool {
        match self.model.redo() {
            Some((a, b)) => {
                self.anchor = a;
                self.caret = b;
                self.after_edit();
                true
            }
            None => false,
        }
    }

    pub(super) fn toggle_style(
        &mut self,
        has: fn(&SpanStyle) -> bool,
        set: fn(&mut SpanStyle, bool),
    ) {
        if self.readonly {
            return;
        }
        let (a, b) = self.selection();
        if a == b {
            let mut st = self.typing_style.clone().unwrap_or_else(|| {
                self.model
                    .block(a.block)
                    .map(|bl| model::style_at(bl, a.offset))
                    .unwrap_or_default()
            });
            let on = !has(&st);
            set(&mut st, on);
            self.typing_style = Some(st);
            self.flags.mark(Dirty::PAINT);
            return;
        }
        let on = !self.model.all_styled(a, b, has);
        self.model.restyle(a, b, |s| set(s, on));
        self.after_edit();
    }
    /// Bold on the selection (or on what is typed next).
    pub fn toggle_bold(&mut self) {
        self.toggle_style(SpanStyle::is_bold, |s, on| {
            s.weight = if on { 700 } else { 0 }
        });
    }
    /// Toggles italic on the selection.
    pub fn toggle_italic(&mut self) {
        self.toggle_style(|s| s.italic, |s, on| s.italic = on);
    }
    /// Toggles underline on the selection.
    pub fn toggle_underline(&mut self) {
        self.toggle_style(|s| s.underline, |s, on| s.underline = on);
    }
    /// Kind of the paragraphs of the selection (heading, list, quote...).
    pub fn set_block_kind(&mut self, kind: BlockKind) {
        if self.readonly {
            return;
        }
        let (a, b) = self.selection();
        self.model.set_kind(a.block, b.block, kind);
        self.after_edit();
    }
    /// Heading of level `level` (0 goes back to paragraph).
    pub fn set_heading(&mut self, level: u8) {
        let kind = if level == 0 {
            BlockKind::Paragraph
        } else {
            BlockKind::Heading(level.min(6))
        };
        self.set_block_kind(kind);
    }
    /// Toggles a list (numbered or bulleted) on the selection.
    pub fn toggle_list(&mut self, ordered: bool) {
        let (a, _) = self.selection();
        let is = matches!(
            self.model.block(a.block).map(|b| b.kind),
            Some(BlockKind::ListItem { ordered: o, .. }) if o == ordered
        );
        self.set_block_kind(if is {
            BlockKind::Paragraph
        } else {
            BlockKind::ListItem { ordered, number: 1 }
        });
    }

    pub(super) fn after_edit(&mut self) {
        let (start, old, new) = self.model.last_change();
        {
            let width = self.cache.borrow().width;
            let estimates: Vec<f64> = (start..start + new)
                .map(|i| self.estimate(i, width))
                .collect();
            let mut c = self.cache.borrow_mut();
            let end = (start + old).min(c.layouts.len());
            let s = start.min(end);
            let single = old == 1 && new == 1;
            let before = if single {
                c.layouts.get(s).cloned().flatten()
            } else {
                None
            };
            let removed = c
                .layouts
                .splice(s..end, std::iter::repeat_n(None, new))
                .filter(Option::is_some)
                .count();
            c.live = c.live.saturating_sub(removed);
            // An edit inside one paragraph keeps its previous layout
            // (the older one if it was not laid out since) to rebuild only the
            // lines near the edit.
            c.edited = match (before, c.edited.take()) {
                (Some(layout), _) => Some((s, layout)),
                (None, Some((i, layout))) if single && i == s => Some((i, layout)),
                _ => None,
            };
            c.heights.splice(s, end - s, estimates);
        }
        if self.cache.borrow().layouts.len() != self.model.len() {
            self.reset_cache();
        }
        if old != new {
            self.node_ids.borrow_mut().clear();
        }
        self.typing_style = None;
        self.sticky_x = None;
        self.preedit = None;
        if self.find.open {
            self.update_matches_after_edit(start, old, new);
        }
        self.reveal_caret();
        self.restart_blink();
        self.flags.mark(Dirty::PAINT);
        if let Some(f) = self.on_change.as_mut() {
            f(&self.model);
        }
    }

    // ------------------------------------------------------------ search
}
