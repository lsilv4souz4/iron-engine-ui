//! Editing and history: applies commands, undoes/redoes and replaces ranges.

use super::*;

impl TextEditState {
    // -- comandos ----------------------------------------------------------------

    /// Applies a command with the conductor's clock (virtual under `TestRuntime`).
    pub fn apply(&mut self, command: EditCommand, layout: &dyn LineLayout) -> EditOutcome {
        let now = crate::core::conductor::Clock::current().now();
        self.apply_at(command, layout, now)
    }

    /// Applies a command at instant `now` (for history coalescing).
    pub fn apply_at(
        &mut self,
        command: EditCommand,
        layout: &dyn LineLayout,
        now: Duration,
    ) -> EditOutcome {
        use EditCommand as C;
        let editing = matches!(
            command,
            C::Insert(_)
                | C::InsertNewline
                | C::Backspace
                | C::Delete
                | C::DeleteWordBack
                | C::DeleteWordForward
                | C::SetText(_)
                | C::Undo
                | C::Redo
                | C::Cut
        );
        if editing && self.readonly {
            return EditOutcome::Ignored;
        }
        if !matches!(command, C::Move { .. } | C::SelectAll | C::Copy) {
            self.sticky_x = None;
        }
        match command {
            C::Insert(text) => {
                let text = if self.single_line {
                    text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect()
                } else {
                    normalize_breaks(&text)
                };
                if text.is_empty() && !self.has_selection() {
                    self.preedit = None;
                    return EditOutcome::Unchanged;
                }
                // Typing (one grapheme at a time, no space) coalesces; a word
                // boundary, a paste or replacing a selection starts a new step.
                let kind = (grapheme_len(&text) == 1
                    && !text.contains(char::is_whitespace)
                    && !self.has_selection())
                .then_some(EditKind::Insert);
                self.preedit = None;
                let range = self.selection();
                self.edit(range, &text, kind, now)
            }
            C::InsertNewline if self.single_line => EditOutcome::Ignored,
            C::InsertNewline => {
                let range = self.selection();
                self.edit(range, "\n", None, now)
            }
            C::Backspace | C::DeleteWordBack => {
                if self.has_selection() {
                    let range = self.selection();
                    return self.edit(range, "", None, now);
                }
                let start = if command == C::Backspace {
                    self.step_back(self.cursor)
                } else {
                    self.word_left(self.cursor)
                };
                if start == self.cursor {
                    return EditOutcome::Unchanged;
                }
                let kind = (command == C::Backspace).then_some(EditKind::DeleteBack);
                let end = self.cursor;
                let mut start = start;
                loop {
                    let outcome = self.edit(start..end, "", kind, now);
                    // When the filter undoes the deletion (a mask puts
                    // the literal back), delete one grapheme further so
                    // Backspace over a literal erases the typed character
                    // before it instead of only moving the caret.
                    if self.filter.is_none()
                        || !matches!(outcome, EditOutcome::Unchanged | EditOutcome::Moved)
                    {
                        return outcome;
                    }
                    let next = self.step_back(start);
                    if next == start {
                        return outcome;
                    }
                    self.cursor = end;
                    self.anchor = None;
                    start = next;
                }
            }
            C::Delete | C::DeleteWordForward => {
                if self.has_selection() {
                    let range = self.selection();
                    return self.edit(range, "", None, now);
                }
                let end = if command == C::Delete {
                    self.step_forward(self.cursor)
                } else {
                    self.word_right(self.cursor)
                };
                if end == self.cursor {
                    return EditOutcome::Unchanged;
                }
                let kind = (command == C::Delete).then_some(EditKind::DeleteForward);
                let start = self.cursor;
                let mut end = end;
                loop {
                    let outcome = self.edit(start..end, "", kind, now);
                    // Delete over a mask literal erases the next typed
                    // character (see Backspace).
                    if self.filter.is_none()
                        || !matches!(outcome, EditOutcome::Unchanged | EditOutcome::Moved)
                    {
                        return outcome;
                    }
                    let next = self.step_forward(end);
                    if next == end {
                        return outcome;
                    }
                    self.cursor = start;
                    self.anchor = None;
                    end = next;
                }
            }
            C::Cut => {
                if !self.has_selection() {
                    return EditOutcome::Unchanged;
                }
                let range = self.selection();
                self.edit(range, "", None, now)
            }
            C::SetText(text) => {
                let all = TextPos::default()..self.end();
                let outcome = self.edit(all, &text, None, now);
                if outcome == EditOutcome::Edited {
                    self.cursor = self.end();
                    self.anchor = None;
                }
                outcome
            }
            C::SetSelection { anchor, focus } => {
                let max = self.len_graphemes();
                if anchor > max || focus > max {
                    return EditOutcome::Ignored;
                }
                let before = (self.anchor, self.cursor);
                self.anchor = Some(self.pos_of(anchor));
                self.cursor = self.pos_of(focus);
                self.last_edit = None;
                self.moved_if(before)
            }
            C::SelectAll => {
                let before = (self.anchor, self.cursor);
                self.anchor = Some(TextPos::default());
                self.cursor = self.end();
                self.sticky_x = None;
                self.last_edit = None;
                self.moved_if(before)
            }
            C::Move { motion, extend } => self.move_cursor(motion, extend, layout),
            C::Undo => self.undo_redo(true),
            C::Redo => self.undo_redo(false),
            C::Copy | C::Paste | C::Submit => EditOutcome::Unchanged,
        }
    }

    fn moved_if(&self, before: (Option<TextPos>, TextPos)) -> EditOutcome {
        if before == (self.anchor, self.cursor) {
            EditOutcome::Unchanged
        } else {
            EditOutcome::Moved
        }
    }

    /// Applies a history step to the current text; returns the inverse
    /// step (the one that returns to the current text), without copying lines: the
    /// replaced ones go straight from the text into the inverse step.
    fn apply_step(&mut self, step: Snapshot) -> Snapshot {
        let start = step.start.min(self.lines.len());
        let end = (step.start + step.replaced).clamp(start, self.lines.len());
        let kept = self.lines.len() - (end - start);
        let removed: Vec<String> = self.lines.splice(start..end, step.lines).collect();
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        let inserted = self.lines.len() - kept;
        self.note_change(start, end, start + inserted);
        let inverse = Snapshot {
            start,
            replaced: inserted,
            lines: removed,
            cursor: self.cursor,
            anchor: self.anchor,
        };
        self.cursor = self.clamp(step.cursor);
        self.anchor = step.anchor.map(|a| self.clamp(a));
        self.preedit = None;
        self.sticky_x = None;
        self.last_edit = None;
        inverse
    }

    fn undo_redo(&mut self, undo: bool) -> EditOutcome {
        let source = if undo { &mut self.undo } else { &mut self.redo };
        let Some(step) = source.pop() else {
            return EditOutcome::Ignored;
        };
        let inverse = self.apply_step(step);
        self.top_group = None;
        if undo {
            self.redo.push(inverse);
        } else {
            self.undo.push(inverse);
        }
        self.trim_history();
        EditOutcome::Edited
    }

    fn push_undo(&mut self, step: Snapshot) {
        if step.bytes() > HISTORY_BYTES {
            // Larger than the whole budget: a new history starts.
            self.undo.clear();
            return;
        }
        self.undo.push(step);
        self.trim_history();
    }

    /// Continuous typing: the top step (from the start of the group) now starts
    /// from the current text; the group remains a single step.
    fn merge_undo(&mut self, step: &Snapshot) {
        if let Some(top) = self.undo.pop() {
            self.undo.push(top.after(step, &self.lines));
            self.trim_history();
        }
    }

    pub(super) fn trim_history(&mut self) {
        while self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        let mut bytes = self.history_bytes();
        while bytes > HISTORY_BYTES {
            let dropped = if !self.undo.is_empty() {
                self.undo.remove(0)
            } else if !self.redo.is_empty() {
                self.redo.remove(0)
            } else {
                break;
            };
            bytes -= dropped.bytes();
        }
    }

    /// Replaces `range` with `text` (already normalized), with history and filter.
    ///
    /// Without a filter, the undo step keeps only the lines that the
    /// replacement reaches (before: the whole text, assembled and compared on every
    /// keystroke).
    fn edit(
        &mut self,
        range: Range<TextPos>,
        text: &str,
        kind: Option<EditKind>,
        now: Duration,
    ) -> EditOutcome {
        let (cursor, anchor) = (self.cursor, self.anchor);
        let coalesce = match (kind, self.last_edit) {
            (Some(kind), Some(last)) => {
                last.kind == kind
                    && now.saturating_sub(last.at) < COALESCE_WINDOW
                    && last.end == self.cursor
                    && !self.has_selection()
            }
            _ => false,
        };
        let (start, old, new_end) = match self.filter.clone() {
            None => {
                let (s, e) = (self.clamp(range.start).line, self.clamp(range.end).line);
                let old = self
                    .lines
                    .get(s..=e)
                    .map(<[String]>::to_vec)
                    .unwrap_or_default();
                let new_end = self.splice(range, text);
                (s, old, new_end)
            }
            // The filter sees the whole text from before and the proposed one.
            Some(filter) => {
                let before = self.lines.clone();
                self.splice(range, text);
                let previous = before.join("\n");
                let proposed = self.text();
                let request = FilterRequest {
                    previous: &previous,
                    proposed: &proposed,
                    caret: self.cursor_flat(),
                };
                match filter.check(&request) {
                    FilterVerdict::Accept => {}
                    FilterVerdict::Reject => {
                        let replaced = self.lines.len();
                        self.apply_step(Snapshot {
                            start: 0,
                            replaced,
                            lines: before,
                            cursor,
                            anchor,
                        });
                        return EditOutcome::Rejected;
                    }
                    FilterVerdict::Replace { text, caret } => {
                        let text = normalize_breaks(&text);
                        let old_len = self.lines.len();
                        self.lines = text.split('\n').map(str::to_owned).collect();
                        self.note_whole_change(old_len);
                        self.cursor = self.pos_of(caret);
                        self.anchor = None;
                    }
                }
                let (s, old_end, new_end) = diff_region(&before, &self.lines);
                let old = before
                    .get(s..old_end)
                    .map(<[String]>::to_vec)
                    .unwrap_or_default();
                (s, old, new_end)
            }
        };
        if self.lines.get(start..new_end) == Some(old.as_slice()) {
            // Nothing changed (a mask re-added the literal, for example).
            self.last_edit = None;
            return if (cursor, anchor) == (self.cursor, self.anchor) {
                EditOutcome::Unchanged
            } else {
                EditOutcome::Moved
            };
        }
        let step = Snapshot {
            start,
            replaced: new_end - start,
            lines: old,
            cursor,
            anchor,
        };
        // An edit of the group the top step was recorded in joins it.
        let group = self.group.or_else(input_undo_group);
        let grouped = group.is_some() && group == self.top_group && !self.undo.is_empty();
        if coalesce || grouped {
            self.merge_undo(&step);
        } else {
            self.push_undo(step);
        }
        self.top_group = group;
        self.redo.clear();
        self.last_edit = kind.map(|kind| LastEdit {
            kind,
            at: now,
            end: self.cursor,
        });
        EditOutcome::Edited
    }

    /// Replaces the range with the text and puts the cursor at the end of the inserted text; returns
    /// the end (exclusive) of the new lines.
    fn splice(&mut self, range: Range<TextPos>, text: &str) -> usize {
        let (s, e) = (self.clamp(range.start), self.clamp(range.end));
        let first = self.line(s.line).to_owned();
        let last = self.line(e.line).to_owned();
        let prefix = &first[..byte_of_col(&first, s.col)];
        let suffix = &last[byte_of_col(&last, e.col)..];
        let joined = format!("{prefix}{text}");
        let mut new_lines: Vec<String> = joined.split('\n').map(str::to_owned).collect();
        let cursor_line = s.line + new_lines.len() - 1;
        // The caret column counts the graphemes of the prefix as merged (a
        // combining mark joins the grapheme before it).
        let cursor_col = new_lines.last().map_or(0, |l| grapheme_len(l));
        if let Some(tail) = new_lines.last_mut() {
            tail.push_str(suffix);
        }
        let end_line = e.line.min(self.lines.len().saturating_sub(1));
        let inserted = new_lines.len();
        self.lines.splice(s.line..=end_line, new_lines);
        self.note_change(s.line, end_line + 1, s.line + inserted);
        let line_len = grapheme_len(self.line(cursor_line));
        self.cursor = TextPos::new(cursor_line, cursor_col.min(line_len));
        self.anchor = None;
        self.affinity = CaretAffinity::Leading;
        s.line + inserted
    }
}
