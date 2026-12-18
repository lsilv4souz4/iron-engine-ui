//! Caret and selection movement in `Md3DocumentEditor`.

use super::*;

#[cfg(test)]
iron_thread_store::thread_store! {
    /// Bytes of paragraph text built by the caret code (test counter).
    static BLOCK_TEXT_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn block_text_bytes_reset() {
    BLOCK_TEXT_BYTES.with(|c| c.set(0));
}

#[cfg(test)]
pub(super) fn block_text_bytes() -> usize {
    BLOCK_TEXT_BYTES.with(std::cell::Cell::get)
}

impl Md3DocumentEditor {
    // ------------------------------------------------------------ movement

    pub(super) fn block_text(&self, b: usize) -> String {
        let text = self.model.block_text(b);
        #[cfg(test)]
        BLOCK_TEXT_BYTES.with(|c| c.set(c.get() + text.len()));
        text
    }

    pub(super) fn step(&self, pos: RichPos, forward: bool, word: bool) -> RichPos {
        if !word {
            return self.grapheme_step(pos, forward);
        }
        let text = self.block_text(pos.block);
        if forward {
            if pos.offset >= text.len() {
                return if pos.block + 1 < self.model.len() {
                    RichPos::new(pos.block + 1, 0)
                } else {
                    pos
                };
            }
            let rest = text.get(pos.offset..).unwrap_or("");
            // The step runs over grapheme clusters, so it lands on a
            // boundary of the text, never inside a cluster.
            let mut it = iron_engine_core::text::grapheme_clusters(rest)
                .into_iter()
                .peekable();
            let mut n = 0;
            while let Some(g) = it.peek() {
                if is_word_grapheme(g) {
                    break;
                }
                n += g.len();
                it.next();
            }
            while let Some(g) = it.peek() {
                if !is_word_grapheme(g) {
                    break;
                }
                n += g.len();
                it.next();
            }
            RichPos::new(pos.block, pos.offset + n.max(1).min(rest.len()))
        } else {
            if pos.offset == 0 {
                return match pos.block.checked_sub(1) {
                    Some(p) => RichPos::new(p, self.block_text(p).len()),
                    None => pos,
                };
            }
            let head = text.get(..pos.offset).unwrap_or("");
            // Same as the forward step, read backwards over clusters.
            let mut end = head.len();
            let mut clusters = iron_engine_core::text::grapheme_clusters(head)
                .into_iter()
                .rev()
                .peekable();
            while let Some(g) = clusters.peek() {
                if is_word_grapheme(g) {
                    break;
                }
                end -= g.len();
                clusters.next();
            }
            while let Some(g) = clusters.peek() {
                if !is_word_grapheme(g) {
                    break;
                }
                end -= g.len();
                clusters.next();
            }
            RichPos::new(pos.block, end.min(pos.offset.saturating_sub(1)))
        }
    }

    /// One grapheme cluster forward or back from `pos`. It reads only the
    /// text next to the caret: the cost does not grow with the length
    /// of the paragraph.
    fn grapheme_step(&self, pos: RichPos, forward: bool) -> RichPos {
        let len = self.model.block(pos.block).map_or(0, Block::len);
        if forward {
            if pos.offset >= len {
                return if pos.block + 1 < self.model.len() {
                    RichPos::new(pos.block + 1, 0)
                } else {
                    pos
                };
            }
            let Some(block) = self.model.block(pos.block) else {
                return pos;
            };
            RichPos::new(pos.block, pos.offset + next_grapheme_len(block, pos.offset))
        } else {
            if pos.offset == 0 {
                return match pos.block.checked_sub(1) {
                    Some(p) => RichPos::new(p, self.model.block(p).map_or(0, Block::len)),
                    None => pos,
                };
            }
            let Some(block) = self.model.block(pos.block) else {
                return pos;
            };
            let g = prev_grapheme_len(block, pos.offset);
            RichPos::new(pos.block, pos.offset.saturating_sub(g))
        }
    }

    /// Visual line (index into `layout.lines`) that contains the offset.
    pub(super) fn line_index(layout: &RichLayout, offset: usize) -> usize {
        let mut found = 0;
        for (i, l) in layout.lines.iter().enumerate() {
            if offset >= l.range.start {
                found = i;
            }
            if offset < l.range.end {
                break;
            }
        }
        found
    }

    pub(super) fn vertical(&mut self, pos: RichPos, down: bool) -> RichPos {
        let Some(layout) = self.layout_of(pos.block) else {
            return pos;
        };
        let x = self
            .sticky_x
            .or_else(|| self.caret_geom(pos).map(|g| g.0))
            .unwrap_or(0.0);
        self.sticky_x = Some(x);
        let li = Self::line_index(&layout, pos.offset);
        let target = if down {
            if li + 1 < layout.lines.len() {
                Some((
                    pos.block,
                    layout.lines.get(li + 1).map_or(0.0, |l| l.top + 1.0),
                ))
            } else if self.is_cell(pos.block) {
                // The cell below (or the block after the table).
                self.table_vertical_target(pos.block, true)
                    .map(|b| (b, 1.0))
            } else if pos.block + 1 < self.model.len() {
                Some((pos.block + 1, 1.0))
            } else {
                None
            }
        } else if li > 0 {
            Some((
                pos.block,
                layout.lines.get(li - 1).map_or(0.0, |l| l.top + 1.0),
            ))
        } else if self.is_cell(pos.block) {
            // The cell above (or the block before the table).
            self.table_vertical_target(pos.block, false).map(|b| {
                let y = self
                    .layout_of(b)
                    .and_then(|l| l.lines.last().map(|l| l.top + 1.0))
                    .unwrap_or(0.0);
                (b, y)
            })
        } else if pos.block > 0 {
            let prev = self.layout_of(pos.block - 1);
            let y = prev
                .as_ref()
                .and_then(|l| l.lines.last())
                .map_or(0.0, |l| l.top + 1.0);
            Some((pos.block - 1, y))
        } else {
            None
        };
        match target {
            Some((b, y)) => {
                let Some(l) = self.layout_of(b) else {
                    return pos;
                };
                let shift = self.rtl_shift(&l, self.text_view(self.view.get()));
                let p = l.hit_test(x - shift, y);
                RichPos::new(b, p.offset)
            }
            None if down => RichPos::new(pos.block, self.block_text(pos.block).len()),
            None => RichPos::new(pos.block, 0),
        }
    }

    pub(super) fn line_edge(&self, pos: RichPos, end: bool) -> RichPos {
        let Some(layout) = self.layout_of(pos.block) else {
            return pos;
        };
        let li = Self::line_index(&layout, pos.offset);
        let Some(line) = layout.lines.get(li) else {
            return pos;
        };
        let text = self.block_text(pos.block);
        let offset = if end {
            let mut e = line.range.end;
            // Automatic wrapping leaves the space at the end of the line; the caret
            // stays before it (except on the last line).
            if li + 1 < layout.lines.len()
                && text.get(..e).is_some_and(|s| s.ends_with(' '))
                && e > line.range.start
            {
                e -= 1;
            }
            e
        } else {
            line.range.start
        };
        RichPos::new(pos.block, offset)
    }

    pub(super) fn move_to(&mut self, pos: RichPos, extend: bool, keep_sticky: bool) {
        self.caret = self.model.clamp(pos);
        if !extend {
            self.anchor = self.caret;
        }
        if !keep_sticky {
            self.sticky_x = None;
        }
        self.typing_style = None;
        self.model.break_coalescing();
        self.reveal_caret();
        self.restart_blink();
        self.flags.mark(Dirty::PAINT);
    }

    pub(super) fn restart_blink(&mut self) {
        if self.focused {
            self.blink.restart(self.wake.as_ref());
            if self.blink.armed() {
                self.flags.mark(Dirty::TICK);
            }
        }
    }

    pub(super) fn block_is_rtl(&self, b: usize) -> bool {
        self.layout_of(b)
            .and_then(|l| l.blocks.first().map(|g| g.rtl))
            .unwrap_or(self.rtl)
    }
}

/// Bytes `lo..hi` of the paragraph, read span by span, so that only the
/// spans that overlap the range are touched. Both ends move inward to
/// character boundaries.
fn text_window(block: &Block, lo: usize, hi: usize) -> String {
    let mut out = String::new();
    let mut at = 0;
    for span in &block.spans {
        let end = at + span.text.len();
        if end > lo && at < hi {
            let mut from = lo.max(at) - at;
            let mut to = hi.min(end) - at;
            while from < to && !span.text.is_char_boundary(from) {
                from += 1;
            }
            while from < to && !span.text.is_char_boundary(to) {
                to -= 1;
            }
            if from < to {
                out.push_str(&span.text[from..to]);
            }
        }
        at = end;
    }
    out
}

/// Byte length of the grapheme cluster that starts at `offset`. The window
/// grows until it holds two clusters, so the first one is complete.
fn next_grapheme_len(block: &Block, offset: usize) -> usize {
    let len = block.len();
    let mut want = 64;
    loop {
        let hi = offset.saturating_add(want).min(len);
        let window = text_window(block, offset, hi);
        let clusters = iron_engine_core::text::grapheme_clusters(&window);
        if clusters.len() >= 2 || hi == len {
            return clusters.first().map_or(1, |g| g.len());
        }
        want *= 2;
    }
}

/// Byte length of the grapheme cluster that ends at `offset`, read from a
/// window that grows until it holds two clusters (or reaches the start).
fn prev_grapheme_len(block: &Block, offset: usize) -> usize {
    let mut want = 64;
    loop {
        let lo = offset.saturating_sub(want);
        let window = text_window(block, lo, offset);
        let clusters = iron_engine_core::text::grapheme_clusters(&window);
        if clusters.len() >= 2 || lo == 0 {
            return clusters.last().map_or(1, |g| g.len());
        }
        want *= 2;
    }
}
