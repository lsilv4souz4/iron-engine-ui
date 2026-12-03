//! Cursor and movement: words, visual lines, vertical axis and pointer hit-testing.

use super::*;

impl TextEditState {
    // -- movimentos ----------------------------------------------------------------

    pub(super) fn step_back(&self, pos: TextPos) -> TextPos {
        let pos = self.clamp(pos);
        if pos.col > 0 {
            TextPos::new(pos.line, pos.col - 1)
        } else if pos.line > 0 {
            TextPos::new(pos.line - 1, grapheme_len(self.line(pos.line - 1)))
        } else {
            pos
        }
    }

    pub(super) fn step_forward(&self, pos: TextPos) -> TextPos {
        let pos = self.clamp(pos);
        if pos.col < grapheme_len(self.line(pos.line)) {
            TextPos::new(pos.line, pos.col + 1)
        } else if pos.line + 1 < self.lines.len() {
            TextPos::new(pos.line + 1, 0)
        } else {
            pos
        }
    }

    /// Start of the word before `pos` (crosses lines).
    pub fn word_left(&self, pos: TextPos) -> TextPos {
        let pos = self.clamp(pos);
        if pos.col == 0 {
            return self.step_back(pos);
        }
        let classes: Vec<GraphemeClass> = self
            .line(pos.line)
            .graphemes(true)
            .take(pos.col)
            .map(grapheme_class)
            .collect();
        let mut col = pos.col;
        while col > 0 && classes.get(col - 1) == Some(&GraphemeClass::Space) {
            col -= 1;
        }
        if let Some(&class) = col.checked_sub(1).and_then(|i| classes.get(i)) {
            while col > 0 && classes.get(col - 1) == Some(&class) {
                col -= 1;
            }
        }
        TextPos::new(pos.line, col)
    }

    /// End of the word after `pos` (crosses lines).
    pub fn word_right(&self, pos: TextPos) -> TextPos {
        let pos = self.clamp(pos);
        let classes: Vec<GraphemeClass> = self
            .line(pos.line)
            .graphemes(true)
            .map(grapheme_class)
            .collect();
        if pos.col >= classes.len() {
            return self.step_forward(pos);
        }
        let mut col = pos.col;
        while classes.get(col) == Some(&GraphemeClass::Space) {
            col += 1;
        }
        if let Some(&class) = classes.get(col) {
            while classes.get(col) == Some(&class) {
                col += 1;
            }
        }
        TextPos::new(pos.line, col)
    }

    /// Visual line of `pos`: the index of the range and the byte range.
    fn visual_row(&self, pos: TextPos, layout: &dyn LineLayout) -> (usize, Range<usize>, usize) {
        let line = self.line(pos.line);
        let ranges = layout.wrap_ranges(line);
        let byte = byte_of_col(line, pos.col);
        let mut row = 0;
        for (i, r) in ranges.iter().enumerate() {
            if r.start <= byte {
                row = i;
            }
        }
        // At a soft break the Trailing affinity keeps the caret on the row end.
        if row > 0
            && self.affinity == CaretAffinity::Trailing
            && ranges.get(row).is_some_and(|r| r.start == byte)
        {
            row -= 1;
        }
        let range = ranges.get(row).cloned().unwrap_or(0..line.len());
        (row, range, ranges.len())
    }

    /// x of the caret within its visual line.
    pub fn caret_x(&self, layout: &dyn LineLayout) -> f32 {
        let (_, range, _) = self.visual_row(self.cursor, layout);
        let line = self.line(self.cursor.line);
        let row_text = line.get(range.clone()).unwrap_or("");
        let start_col = grapheme_len(line.get(..range.start).unwrap_or(""));
        layout
            .caret(
                row_text,
                self.cursor.col.saturating_sub(start_col),
                self.affinity,
            )
            .x
    }

    pub(super) fn move_cursor(
        &mut self,
        motion: Motion,
        extend: bool,
        layout: &dyn LineLayout,
    ) -> EditOutcome {
        let before = (self.anchor, self.cursor, self.affinity);
        let vertical = matches!(
            motion,
            Motion::Up | Motion::Down | Motion::PageUp(_) | Motion::PageDown(_)
        );
        if !vertical {
            self.sticky_x = None;
        }
        let selection = self.selection();
        let collapsing = !extend && selection.start != selection.end;
        let target = match motion {
            Motion::Left if collapsing => selection.start,
            Motion::Right if collapsing => selection.end,
            Motion::Left | Motion::Right => {
                self.visual_step(matches!(motion, Motion::Right), layout)
            }
            Motion::WordLeft => self.word_left(self.cursor),
            Motion::WordRight => self.word_right(self.cursor),
            Motion::Up => self.vertical_target(-1, layout),
            Motion::Down => self.vertical_target(1, layout),
            Motion::PageUp(n) => self.vertical_target(-(n.max(1) as isize), layout),
            Motion::PageDown(n) => self.vertical_target(n.max(1) as isize, layout),
            Motion::LineStart | Motion::LineEnd => {
                let (_, range, rows) = self.visual_row(self.cursor, layout);
                let line = self.line(self.cursor.line);
                let start = grapheme_len(line.get(..range.start).unwrap_or(""));
                if motion == Motion::LineStart {
                    self.affinity = CaretAffinity::Leading;
                    TextPos::new(self.cursor.line, start)
                } else {
                    let mut end = grapheme_len(line.get(..range.end).unwrap_or(line));
                    // A wrapped row ending in a hanging space stops before it.
                    if rows > 1 && range.end < line.len() && line[..range.end].ends_with(' ') {
                        end = end.saturating_sub(1);
                    }
                    // Ending on a soft break keeps the caret on this row.
                    self.affinity = if range.end < line.len() {
                        CaretAffinity::Trailing
                    } else {
                        CaretAffinity::Leading
                    };
                    TextPos::new(self.cursor.line, end)
                }
            }
            Motion::DocStart => TextPos::default(),
            Motion::DocEnd => self.end(),
        };
        if extend {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        if !matches!(motion, Motion::Left | Motion::Right | Motion::LineEnd) && !vertical {
            self.affinity = CaretAffinity::Leading;
        }
        self.cursor = self.clamp(target);
        if self.anchor == Some(self.cursor) && !extend {
            self.anchor = None;
        }
        self.last_edit = None;
        if before == (self.anchor, self.cursor, self.affinity) {
            EditOutcome::Unchanged
        } else {
            EditOutcome::Moved
        }
    }

    fn visual_step(&mut self, right: bool, layout: &dyn LineLayout) -> TextPos {
        let line = self.line(self.cursor.line).to_owned();
        let current = layout.caret(&line, self.cursor.col, self.affinity);
        let caret = layout.visual_neighbor(&line, current, right);
        if caret.index != self.cursor.col || (caret.x - current.x).abs() > 1e-4 {
            self.affinity = caret.affinity;
            TextPos::new(self.cursor.line, caret.index)
        } else if !right && self.cursor.line > 0 {
            self.affinity = CaretAffinity::Leading;
            TextPos::new(
                self.cursor.line - 1,
                grapheme_len(self.line(self.cursor.line - 1)),
            )
        } else if right && self.cursor.line + 1 < self.lines.len() {
            self.affinity = CaretAffinity::Leading;
            TextPos::new(self.cursor.line + 1, 0)
        } else {
            self.cursor
        }
    }

    fn vertical_target(&mut self, delta: isize, layout: &dyn LineLayout) -> TextPos {
        let x = match self.sticky_x {
            Some(x) => x,
            None => {
                let x = self.caret_x(layout);
                self.sticky_x = Some(x);
                x
            }
        };
        let (mut row, _, _) = self.visual_row(self.cursor, layout);
        let mut line = self.cursor.line;
        let mut remaining = delta;
        while remaining != 0 {
            if remaining < 0 {
                if row > 0 {
                    row -= 1;
                } else if line > 0 {
                    line -= 1;
                    row = layout.wrap_ranges(self.line(line)).len().saturating_sub(1);
                } else {
                    break;
                }
                remaining += 1;
            } else {
                let rows = layout.wrap_ranges(self.line(line)).len();
                if row + 1 < rows {
                    row += 1;
                } else if line + 1 < self.lines.len() {
                    line += 1;
                    row = 0;
                } else {
                    break;
                }
                remaining -= 1;
            }
        }
        let text = self.line(line);
        let ranges = layout.wrap_ranges(text);
        let range = ranges.get(row).cloned().unwrap_or(0..text.len());
        let row_text = text.get(range.clone()).unwrap_or("");
        let start_col = grapheme_len(text.get(..range.start).unwrap_or(""));
        let row_len = grapheme_len(row_text);
        let caret = layout.hit_test(row_text, x);
        let last_row = row + 1 >= ranges.len();
        let mut offset = caret.index.min(row_len);
        self.affinity = caret.affinity;
        if !last_row && offset == row_len {
            // The end of a wrapped row is the start of the next one: keep the
            // caret on this row.
            if row_len > 0 {
                self.affinity = CaretAffinity::Trailing;
            } else {
                offset = 0;
            }
        }
        TextPos::new(line, start_col + offset)
    }

    /// Cursor at the point `(row_x, line, visual_row)` (click or drag):
    /// `visual_row` counts the visual lines from the start of the logical line.
    pub fn hit_test(
        &self,
        line: usize,
        visual_row: usize,
        x: f32,
        layout: &dyn LineLayout,
    ) -> (TextPos, CaretAffinity) {
        let line = line.min(self.lines.len().saturating_sub(1));
        let text = self.line(line);
        let ranges = layout.wrap_ranges(text);
        let row = visual_row.min(ranges.len().saturating_sub(1));
        let range = ranges.get(row).cloned().unwrap_or(0..text.len());
        let row_text = text.get(range.clone()).unwrap_or("");
        let start_col = grapheme_len(text.get(..range.start).unwrap_or(""));
        let caret = layout.hit_test(row_text, x);
        (
            TextPos::new(line, start_col + caret.index.min(grapheme_len(row_text))),
            caret.affinity,
        )
    }

    /// Number of visual lines of the logical line `line`.
    pub fn visual_rows(&self, line: usize, layout: &dyn LineLayout) -> usize {
        layout.wrap_ranges(self.line(line)).len().max(1)
    }
}
