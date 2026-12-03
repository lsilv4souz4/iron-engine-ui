//! Document editor model: rich-text paragraphs in a vector,
//! editing by replacing ranges of paragraphs, and history by inverse
//! steps.
//!
//! **Decision (rope vs. vector of paragraphs).** The document is a
//! `Vec<Block>`: each paragraph keeps its spans (typically tens of
//! bytes to a few KB). A common edit touches one paragraph and costs
//! O(paragraph size); splitting or merging paragraphs shifts the vector
//! (`memmove` of ~56 bytes per paragraph: 100 thousand paragraphs ≈ 5.6 MB, well
//! below 1 ms). A rope or piece table would only pay off with huge
//! paragraphs (a single paragraph of megabytes), a case outside the target of a
//! document editor; virtual scrolling (heights in a Fenwick tree, see
//! [`HeightIndex`]) is what makes large documents fluid, and it does not
//! depend on the structure of the text.
//!
//! The history keeps, per step, only the paragraphs that were swapped (before and
//! after), so undoing in a document of 100 thousand lines does not copy the
//! document.

use std::time::Duration;

use iron_engine_core::text::edit::COALESCE_WINDOW;
use iron_engine_core::text::{grapheme_clusters, grapheme_count};
use iron_engine_runtime::conductor::clock_now;

use crate::rich_text::{Block, BlockKind, RichPos, RichText, Span, SpanStyle};

/// Maximum number of steps in the undo history.
pub const DOC_HISTORY_LIMIT: usize = 500;

/// Maximum UTF-8 bytes kept in the undo history (undo and redo), the same budget as the
/// code editor's history. The oldest steps go first.
pub const DOC_HISTORY_BYTES: usize = 1024 * 1024;

/// Search options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FindOptions {
    /// Case-sensitive search.
    pub match_case: bool,
    /// Matches whole words only.
    pub whole_word: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Step {
    start: usize,
    old: Vec<Block>,
    new: Vec<Block>,
    sel_before: (RichPos, RichPos),
    sel_after: (RichPos, RichPos),
    /// Simple typing (may merge with the next one).
    typing: bool,
    /// Clock reading of the last edit of this step (typing groups by time).
    at: Duration,
    /// UTF-8 bytes of the paragraphs kept by this step (before and after).
    bytes: usize,
}

/// UTF-8 bytes of the text in `blocks`.
fn text_bytes(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .flat_map(|b| b.spans.iter())
        .map(|s| s.text.len())
        .sum()
}

/// As the code editor: a single grapheme that is not whitespace is a typing unit;
/// a space, a paste or a multi-grapheme insert opens a new step.
fn is_typing_unit(text: &str) -> bool {
    grapheme_count(text) == 1 && !text.contains(char::is_whitespace)
}

/// Byte offsets where a grapheme cluster starts or ends (the last is `text.len()`).
fn grapheme_edges(text: &str) -> Vec<usize> {
    let mut edges = Vec::new();
    let mut at = 0;
    for cluster in grapheme_clusters(text) {
        edges.push(at);
        at += cluster.len();
    }
    edges.push(at);
    edges
}

/// Document of rich-text paragraphs with undo/redo.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentModel {
    blocks: Vec<Block>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    revision: u64,
    /// First paragraph changed by the last change (for caches).
    changed_from: usize,
    /// (start, paragraphs before, paragraphs after) of the last swap.
    last_change: (usize, usize, usize),
}

impl Default for DocumentModel {
    fn default() -> Self {
        Self::new()
    }
}

fn empty_block() -> Block {
    Block::paragraph(std::iter::empty::<Span>())
}

fn floor_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Merges neighboring spans of the same style and removes empty ones.
pub(crate) fn normalize(spans: &mut Vec<Span>) {
    let mut out: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans.drain(..) {
        if span.text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.style == span.style => last.text.push_str(&span.text),
            _ => out.push(span),
        }
    }
    *spans = out;
}

/// Splits the spans at byte `at`: (before, after).
fn split_spans(spans: &[Span], at: usize) -> (Vec<Span>, Vec<Span>) {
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
            let cut = floor_boundary(&span.text, at - pos);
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

/// Style of the text before `at` (what typing inherits).
pub(crate) fn style_at(block: &Block, at: usize) -> SpanStyle {
    // Typed text never inherits the raw-span mark.
    let mut style = style_at_raw(block, at);
    style.raw = false;
    style
}

fn style_at_raw(block: &Block, at: usize) -> SpanStyle {
    let mut pos = 0;
    let mut last = None;
    for span in &block.spans {
        let end = pos + span.text.len();
        if at > pos && at <= end {
            return span.style.clone();
        }
        if pos >= at && last.is_none() {
            last = Some(span.style.clone());
        }
        pos = end;
    }
    last.or_else(|| block.spans.last().map(|s| s.style.clone()))
        .unwrap_or_default()
}

/// Kind of the paragraph that follows a break (Enter).
fn continued_kind(kind: BlockKind) -> BlockKind {
    match kind {
        BlockKind::ListItem { ordered, number } => BlockKind::ListItem {
            ordered,
            number: if ordered { number.saturating_add(1) } else { 0 },
        },
        BlockKind::TaskItem { .. } => BlockKind::TaskItem { checked: false },
        BlockKind::Quote | BlockKind::CodeBlock | BlockKind::FencedCode(_) => kind,
        _ => BlockKind::Paragraph,
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl DocumentModel {
    /// Creates an empty model.
    pub fn new() -> Self {
        Self::from_blocks(Vec::new())
    }
    /// Creates the model from rich text.
    pub fn from_rich_text(doc: RichText) -> Self {
        Self::from_blocks(doc.blocks)
    }
    /// One paragraph per line.
    pub fn from_plain_text(text: &str) -> Self {
        Self::from_blocks(
            text.split('\n')
                .map(|l| Block::paragraph([l.trim_end_matches('\r')]))
                .collect(),
        )
    }
    fn from_blocks(mut blocks: Vec<Block>) -> Self {
        if blocks.is_empty() {
            blocks.push(empty_block());
        }
        for b in &mut blocks {
            normalize(&mut b.spans);
        }
        Self {
            blocks,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            changed_from: 0,
            last_change: (0, 0, 0),
        }
    }

    /// Blocks of the document, in order.
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }
    /// Block at the given index, if it exists.
    pub fn block(&self, index: usize) -> Option<&Block> {
        self.blocks.get(index)
    }
    /// Number of blocks.
    pub fn len(&self) -> usize {
        self.blocks.len()
    }
    /// Tells whether the document has no blocks.
    pub fn is_empty(&self) -> bool {
        self.blocks.len() == 1 && self.blocks.first().is_some_and(Block::is_empty)
    }
    /// Change counter (each edit, undo or redo adds 1).
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Last paragraph swap: (start, how many left, how many
    /// entered). Per-paragraph caches adjust using this.
    pub fn last_change(&self) -> (usize, usize, usize) {
        self.last_change
    }
    /// First paragraph touched by the last change.
    pub fn changed_from(&self) -> usize {
        self.changed_from
    }
    /// Copy as [`RichText`].
    pub fn to_rich_text(&self) -> RichText {
        RichText {
            blocks: self.blocks.clone(),
        }
    }
    /// Plain text of the document.
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            for s in &b.spans {
                out.push_str(&s.text);
            }
        }
        out
    }
    /// Exports the document as HTML.
    pub fn to_html(&self) -> String {
        self.to_rich_text().to_html()
    }
    /// Exports the document as Markdown.
    pub fn to_markdown(&self) -> String {
        self.to_rich_text().to_markdown()
    }
    /// End of the document.
    pub fn end(&self) -> RichPos {
        let last = self.blocks.len().saturating_sub(1);
        RichPos::new(last, self.blocks.get(last).map_or(0, Block::len))
    }
    /// Nearest valid position (existing paragraph, character
    /// boundary).
    pub fn clamp(&self, pos: RichPos) -> RichPos {
        let block = pos.block.min(self.blocks.len().saturating_sub(1));
        let text = self.block_text(block);
        RichPos::new(block, floor_boundary(&text, pos.offset))
    }
    pub(crate) fn block_text(&self, index: usize) -> String {
        self.blocks.get(index).map(Block::text).unwrap_or_default()
    }
    /// Plain text between two positions.
    pub fn text_between(&self, a: RichPos, b: RichPos) -> String {
        let (a, b) = order(self.clamp(a), self.clamp(b));
        let mut out = String::new();
        for i in a.block..=b.block {
            let text = self.block_text(i);
            let from = if i == a.block { a.offset } else { 0 };
            let to = if i == b.block { b.offset } else { text.len() };
            out.push_str(text.get(from..to.max(from)).unwrap_or(""));
            if i < b.block {
                out.push('\n');
            }
        }
        out
    }
    /// Clip with styles between two positions.
    pub fn slice(&self, a: RichPos, b: RichPos) -> RichText {
        let (a, b) = order(self.clamp(a), self.clamp(b));
        RichText {
            blocks: self
                .blocks
                .get(a.block..=b.block)
                .map_or_else(Vec::new, |b| b.to_vec()),
        }
        .slice(
            RichPos::new(0, a.offset),
            RichPos::new(b.block - a.block, b.offset),
        )
    }

    // ------------------------------------------------------------ editing

    fn commit(&mut self, mut step: Step) {
        self.redo.clear();
        self.revision += 1;
        self.changed_from = step.start;
        let now = clock_now();
        step.at = now;
        step.bytes = text_bytes(&step.old) + text_bytes(&step.new);
        if step.typing {
            if let Some(last) = self.undo.last_mut() {
                // Same rule as the code editor: contiguous typing, and each key within
                // the coalescing window of the previous one.
                if last.typing
                    && last.start == step.start
                    && last.new.len() == 1
                    && step.old.len() == 1
                    && last.sel_after == step.sel_before
                    && now.saturating_sub(last.at) < COALESCE_WINDOW
                {
                    last.new = std::mem::take(&mut step.new);
                    last.sel_after = step.sel_after;
                    last.at = now;
                    last.bytes = text_bytes(&last.old) + text_bytes(&last.new);
                    self.trim_history();
                    return;
                }
            }
        }
        self.undo.push(step);
        self.trim_history();
    }

    /// Drops the oldest steps while the history has too many steps or too many bytes.
    fn trim_history(&mut self) {
        while self.undo.len() > DOC_HISTORY_LIMIT {
            self.undo.remove(0);
        }
        let mut bytes = self.history_bytes();
        while bytes > DOC_HISTORY_BYTES {
            let dropped = if !self.undo.is_empty() {
                self.undo.remove(0)
            } else if !self.redo.is_empty() {
                self.redo.remove(0)
            } else {
                break;
            };
            bytes -= dropped.bytes;
        }
    }

    /// UTF-8 bytes kept by the history (undo and redo).
    fn history_bytes(&self) -> usize {
        self.undo.iter().chain(&self.redo).map(|s| s.bytes).sum()
    }

    /// Closes the typing merge (the next character opens another step).
    pub fn break_coalescing(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.typing = false;
        }
    }

    fn splice(&mut self, start: usize, count: usize, new: Vec<Block>) -> Vec<Block> {
        let end = (start + count).min(self.blocks.len());
        let start = start.min(end);
        let new_len = new.len();
        let old: Vec<Block> = self.blocks.splice(start..end, new).collect();
        let mut added = new_len;
        if self.blocks.is_empty() {
            self.blocks.push(empty_block());
            added += 1;
        }
        self.last_change = (start, old.len(), added);
        old
    }

    /// Replaces `a..b` with `text` (with `\n` opening paragraphs) in the given style.
    /// Returns the position right after the inserted text.
    pub fn replace(&mut self, a: RichPos, b: RichPos, text: &str, style: &SpanStyle) -> RichPos {
        self.replace_with(a, b, text, style, false)
    }

    pub(crate) fn replace_with(
        &mut self,
        a: RichPos,
        b: RichPos,
        text: &str,
        style: &SpanStyle,
        typing: bool,
    ) -> RichPos {
        let (a, b) = order(self.clamp(a), self.clamp(b));
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let first = self
            .blocks
            .get(a.block)
            .cloned()
            .unwrap_or_else(empty_block);
        let last = self
            .blocks
            .get(b.block)
            .cloned()
            .unwrap_or_else(empty_block);
        let (head, _) = split_spans(&first.spans, a.offset);
        let (_, tail) = split_spans(&last.spans, b.offset);
        let lines: Vec<&str> = text.split('\n').collect();
        let mut new: Vec<Block> = Vec::with_capacity(lines.len());
        let mut kind = first.kind;
        let mut depth = first.depth;
        // Replacing a raw block from its start does not leave the rest inside
        // it: the result takes the type of the last block (or paragraph).
        if first.kind.is_raw() && a.offset == 0 {
            (kind, depth) = if b.block == a.block || last.kind.is_raw() {
                (BlockKind::Paragraph, 0)
            } else {
                (last.kind, last.depth)
            };
        }
        let n = lines.len();
        let mut caret = a;
        for (i, line) in lines.iter().enumerate() {
            let mut spans = if i == 0 { head.clone() } else { Vec::new() };
            if !line.is_empty() {
                spans.push(Span {
                    text: (*line).to_owned(),
                    style: style.clone(),
                });
            }
            let offset: usize = spans.iter().map(|s| s.text.len()).sum();
            if i + 1 == n {
                caret = RichPos::new(a.block + i, offset);
                spans.extend(tail.iter().cloned());
            }
            normalize(&mut spans);
            new.push(Block { kind, spans, depth });
            kind = continued_kind(kind);
        }
        let sel_before = (a, b);
        let old = self.splice(a.block, b.block - a.block + 1, new.clone());
        self.commit(Step {
            start: a.block,
            old,
            new,
            sel_before,
            sel_after: (caret, caret),
            typing: typing && n == 1 && a == b && is_typing_unit(&text),
            at: Duration::ZERO,
            bytes: 0,
        });
        caret
    }

    /// Deletes `a..b`. Returns the resulting position.
    pub fn delete(&mut self, a: RichPos, b: RichPos) -> RichPos {
        let (a, b) = order(self.clamp(a), self.clamp(b));
        if a == b {
            return a;
        }
        let style = self
            .blocks
            .get(a.block)
            .map(|bl| style_at(bl, a.offset))
            .unwrap_or_default();
        self.replace(a, b, "", &style)
    }

    /// Replaces whole paragraphs (`start..start+count`) with `blocks`, as
    /// one undo step.
    pub fn replace_blocks(&mut self, start: usize, count: usize, blocks: Vec<Block>) {
        let start = start.min(self.blocks.len());
        let p = RichPos::new(start, 0);
        let old = self.splice(start, count, blocks.clone());
        self.commit(Step {
            start,
            old,
            new: blocks,
            sel_before: (p, p),
            sel_after: (p, p),
            typing: false,
            at: Duration::ZERO,
            bytes: 0,
        });
    }

    /// Like [`replace_blocks`](Self::replace_blocks), storing the
    /// selection from before and from after (undo and redo return to them).
    pub(crate) fn replace_blocks_selecting(
        &mut self,
        start: usize,
        count: usize,
        blocks: Vec<Block>,
        before: (RichPos, RichPos),
        after: (RichPos, RichPos),
    ) {
        let start = start.min(self.blocks.len());
        let old = self.splice(start, count, blocks.clone());
        self.commit(Step {
            start,
            old,
            new: blocks,
            sel_before: before,
            sel_after: after,
            typing: false,
            at: Duration::ZERO,
            bytes: 0,
        });
    }

    /// Replaces block `index` with `block` (one step; `typing` merges with
    /// the previous typing in the same block, as in ordinary text).
    pub(crate) fn replace_block(
        &mut self,
        index: usize,
        block: Block,
        before: (RichPos, RichPos),
        after: (RichPos, RichPos),
        typing: bool,
    ) {
        if index >= self.blocks.len() {
            return;
        }
        let old = self.splice(index, 1, vec![block.clone()]);
        self.commit(Step {
            start: index,
            old,
            new: vec![block],
            sel_before: before,
            sel_after: after,
            typing,
            at: Duration::ZERO,
            bytes: 0,
        });
    }

    /// Applies `f` to each block of `first..=last` that is not raw (one
    /// step; nothing changes if `f` changes none). Returns whether something changed.
    pub(crate) fn map_blocks(
        &mut self,
        first: usize,
        last: usize,
        sel: (RichPos, RichPos),
        mut f: impl FnMut(&mut Block),
    ) -> bool {
        let last = last.min(self.blocks.len().saturating_sub(1));
        let Some(old) = self.blocks.get(first..=last) else {
            return false;
        };
        let mut new = old.to_vec();
        for b in new
            .iter_mut()
            .filter(|b| !b.kind.is_raw() && !matches!(b.kind, BlockKind::TableCell { .. }))
        {
            f(b);
        }
        if new.as_slice() == old {
            return false;
        }
        self.replace_blocks_selecting(first, new.len(), new, sel, sel);
        true
    }

    /// Inserts `text` at `at` without opening paragraphs (a `\n` becomes a line
    /// break inside the block), in the given style. Returns the position after.
    pub(crate) fn insert_in_block(
        &mut self,
        at: RichPos,
        text: &str,
        style: &SpanStyle,
        typing: bool,
    ) -> RichPos {
        self.replace_in_block(at, at, text, style, typing)
    }

    /// Replaces `a..b` (in the same block; `b` in another block counts as the end
    /// of the block of `a`) with `text`, without opening paragraphs. One step.
    pub(crate) fn replace_in_block(
        &mut self,
        a: RichPos,
        b: RichPos,
        text: &str,
        style: &SpanStyle,
        typing: bool,
    ) -> RichPos {
        let (at, b) = order(self.clamp(a), self.clamp(b));
        let Some(block) = self.blocks.get(at.block) else {
            return at;
        };
        let end = if b.block == at.block {
            b.offset
        } else {
            block.len()
        };
        let (mut spans, rest) = split_spans(&block.spans, at.offset);
        let (_, tail) = split_spans(&rest, end - at.offset);
        spans.push(Span {
            text: text.to_owned(),
            style: style.clone(),
        });
        spans.extend(tail);
        normalize(&mut spans);
        let new = Block {
            kind: block.kind,
            spans,
            depth: block.depth,
        };
        let caret = RichPos::new(at.block, at.offset + text.len());
        let old = self.splice(at.block, 1, vec![new.clone()]);
        self.commit(Step {
            start: at.block,
            old,
            new: vec![new],
            sel_before: (at, b),
            sel_after: (caret, caret),
            typing: typing && at == b && is_typing_unit(text),
            at: Duration::ZERO,
            bytes: 0,
        });
        caret
    }

    /// Wraps `a..b` (in a single block) with the raw spans `open` and
    /// `close`; if it is already wrapped by them, removes them (one step). Returns the
    /// new selection over the same text.
    pub(crate) fn toggle_raw_wrap(
        &mut self,
        a: RichPos,
        b: RichPos,
        open: &str,
        close: &str,
    ) -> (RichPos, RichPos) {
        let (a, b) = order(self.clamp(a), self.clamp(b));
        let Some(block) = self.blocks.get(a.block).filter(|bl| !bl.kind.is_raw()) else {
            return (a, b);
        };
        let b = if b.block == a.block {
            b
        } else {
            RichPos::new(a.block, block.len())
        };
        let (head, rest) = split_spans(&block.spans, a.offset);
        let (mid, tail) = split_spans(&rest, b.offset - a.offset);
        let raw = |text: &str| Span {
            text: text.to_owned(),
            style: SpanStyle {
                raw: true,
                ..SpanStyle::default()
            },
        };
        let wrapped = head
            .last()
            .is_some_and(|s| s.style.raw && s.text.ends_with(open))
            && tail
                .first()
                .is_some_and(|s| s.style.raw && s.text.starts_with(close));
        let mut spans = head;
        let (sel_a, sel_b);
        if wrapped {
            if let Some(last) = spans.last_mut() {
                last.text.truncate(last.text.len() - open.len());
            }
            sel_a = RichPos::new(a.block, a.offset - open.len());
            sel_b = RichPos::new(a.block, b.offset - open.len());
            spans.extend(mid);
            let mut tail = tail;
            if let Some(first) = tail.first_mut() {
                first.text.replace_range(..close.len(), "");
            }
            spans.extend(tail);
        } else {
            spans.push(raw(open));
            spans.extend(mid);
            spans.push(raw(close));
            spans.extend(tail);
            sel_a = RichPos::new(a.block, a.offset + open.len());
            sel_b = RichPos::new(a.block, b.offset + open.len());
        }
        normalize(&mut spans);
        let new = Block {
            kind: block.kind,
            spans,
            depth: block.depth,
        };
        self.replace_blocks_selecting(a.block, 1, vec![new], (a, b), (sel_a, sel_b));
        (sel_a, sel_b)
    }

    /// Applies `f` to the style of all the text in `a..b` (one step).
    pub fn restyle(&mut self, a: RichPos, b: RichPos, f: impl Fn(&mut SpanStyle)) {
        let (a, b) = order(self.clamp(a), self.clamp(b));
        if a == b {
            return;
        }
        let mut new = Vec::new();
        for i in a.block..=b.block {
            let Some(block) = self.blocks.get(i) else {
                break;
            };
            // A raw block does not change style.
            if block.kind.is_raw() {
                new.push(block.clone());
                continue;
            }
            let from = if i == a.block { a.offset } else { 0 };
            let to = if i == b.block { b.offset } else { block.len() };
            let (left, rest) = split_spans(&block.spans, from);
            let (mut mid, right) = split_spans(&rest, to.saturating_sub(from));
            for s in &mut mid {
                f(&mut s.style);
            }
            let mut spans = left;
            spans.extend(mid);
            spans.extend(right);
            normalize(&mut spans);
            new.push(Block {
                kind: block.kind,
                spans,
                depth: block.depth,
            });
        }
        let old = self.splice(a.block, new.len(), new.clone());
        self.commit(Step {
            start: a.block,
            old,
            new,
            sel_before: (a, b),
            sel_after: (a, b),
            typing: false,
            at: Duration::ZERO,
            bytes: 0,
        });
    }

    /// Does all the text in `a..b` satisfy `pred`?
    pub fn all_styled(&self, a: RichPos, b: RichPos, pred: impl Fn(&SpanStyle) -> bool) -> bool {
        let (a, b) = order(self.clamp(a), self.clamp(b));
        let mut any = false;
        for i in a.block..=b.block {
            let Some(block) = self.blocks.get(i) else {
                break;
            };
            let from = if i == a.block { a.offset } else { 0 };
            let to = if i == b.block { b.offset } else { block.len() };
            let mut pos = 0;
            for s in &block.spans {
                let end = pos + s.text.len();
                if end > from && pos < to {
                    any = true;
                    if !pred(&s.style) {
                        return false;
                    }
                }
                pos = end;
            }
        }
        any
    }

    /// Changes the kind of paragraphs `first..=last` (one step). Items of a
    /// numbered list are renumbered in sequence.
    pub fn set_kind(&mut self, first: usize, last: usize, kind: BlockKind) {
        let last = last.min(self.blocks.len().saturating_sub(1));
        if first > last {
            return;
        }
        let mut new: Vec<Block> = self
            .blocks
            .get(first..=last)
            .map_or_else(Vec::new, |b| b.to_vec());
        for (i, b) in new.iter_mut().enumerate() {
            // A raw block does not change type (nor does a table cell).
            if b.kind.is_raw() || matches!(b.kind, BlockKind::TableCell { .. }) {
                continue;
            }
            b.kind = match kind {
                BlockKind::ListItem {
                    ordered: true,
                    number,
                } => BlockKind::ListItem {
                    ordered: true,
                    number: number.saturating_add(i as u32),
                },
                k => k,
            };
        }
        // Nothing changed (only protected blocks): no undo step.
        if self.blocks.get(first..=last) == Some(new.as_slice()) {
            return;
        }
        let p = RichPos::new(first, 0);
        let old = self.splice(first, new.len(), new.clone());
        self.commit(Step {
            start: first,
            old,
            new,
            sel_before: (p, p),
            sel_after: (p, p),
            typing: false,
            at: Duration::ZERO,
            bytes: 0,
        });
    }

    /// Tells whether there are steps to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    /// Tells whether there are steps to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// Undoes one step; returns the selection from before it.
    pub fn undo(&mut self) -> Option<(RichPos, RichPos)> {
        let step = self.undo.pop()?;
        self.splice(step.start, step.new.len(), step.old.clone());
        self.revision += 1;
        self.changed_from = step.start;
        let sel = step.sel_before;
        self.redo.push(step);
        Some((self.clamp(sel.0), self.clamp(sel.1)))
    }
    /// Redoes one step; returns the selection from after it.
    pub fn redo(&mut self) -> Option<(RichPos, RichPos)> {
        let step = self.redo.pop()?;
        self.splice(step.start, step.old.len(), step.new.clone());
        self.revision += 1;
        self.changed_from = step.start;
        let sel = step.sel_after;
        let mut step = step;
        step.typing = false;
        self.undo.push(step);
        Some((self.clamp(sel.0), self.clamp(sel.1)))
    }

    // ------------------------------------------------------------ search

    /// Occurrences of `query` (they do not cross paragraphs), in order.
    pub fn find_all(&self, query: &str, options: FindOptions) -> Vec<(RichPos, RichPos)> {
        let mut out = Vec::new();
        if query.is_empty() {
            return out;
        }
        let q: Vec<char> = if options.match_case {
            query.chars().collect()
        } else {
            query.chars().flat_map(char::to_lowercase).collect()
        };
        for (bi, block) in self.blocks.iter().enumerate() {
            let text = block.text();
            find_in(&text, &q, options, |s, e| {
                out.push((RichPos::new(bi, s), RichPos::new(bi, e)));
            });
        }
        out
    }

    /// Replaces all occurrences with `with` (one step). Returns how many.
    pub fn replace_all(&mut self, query: &str, with: &str, options: FindOptions) -> usize {
        // Raw blocks are not edited.
        let mut hits = self.find_all(query, options);
        hits.retain(|(s, _)| !self.blocks.get(s.block).is_some_and(|b| b.kind.is_raw()));
        let (Some(first), Some(last)) = (hits.first(), hits.last()) else {
            return 0;
        };
        let (b0, b1) = (first.0.block, last.0.block);
        let mut new: Vec<Block> = self
            .blocks
            .get(b0..=b1)
            .map_or_else(Vec::new, |b| b.to_vec());
        // From back to front: the earlier offsets stay valid.
        for (s, e) in hits.iter().rev() {
            let Some(block) = new.get_mut(s.block - b0) else {
                continue;
            };
            let style = style_at(block, s.offset + 1);
            let (left, rest) = split_spans(&block.spans, s.offset);
            let (_, right) = split_spans(&rest, e.offset - s.offset);
            let mut spans = left;
            spans.push(Span {
                text: with.to_owned(),
                style,
            });
            spans.extend(right);
            normalize(&mut spans);
            block.spans = spans;
        }
        let p = RichPos::new(b0, 0);
        let old = self.splice(b0, new.len(), new.clone());
        self.commit(Step {
            start: b0,
            old,
            new,
            sel_before: (p, p),
            sel_after: (p, p),
            typing: false,
            at: Duration::ZERO,
            bytes: 0,
        });
        hits.len()
    }
}

fn order(a: RichPos, b: RichPos) -> (RichPos, RichPos) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Searches for `q` (already lowercase if `!match_case`) in `text`; calls `hit`
/// with the byte range of each occurrence (non-overlapping).
fn find_in(text: &str, q: &[char], options: FindOptions, mut hit: impl FnMut(usize, usize)) {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    // Grapheme boundaries of `text`, computed once and only if something matches.
    let mut edges: Option<Vec<usize>> = None;
    let mut i = 0;
    while i < chars.len() {
        let mut j = i;
        let mut k = 0;
        // Each character of the text can become more than one in lowercase.
        let mut pending: Vec<char> = Vec::new();
        let matched = loop {
            if k == q.len() && pending.is_empty() {
                break true;
            }
            if pending.is_empty() {
                let Some(&(_, c)) = chars.get(j) else {
                    break false;
                };
                j += 1;
                if options.match_case {
                    pending.push(c);
                } else {
                    pending.extend(c.to_lowercase());
                }
            }
            let c = pending.remove(0);
            if q.get(k) != Some(&c) {
                break false;
            }
            k += 1;
        };
        if matched {
            let start = chars.get(i).map_or(text.len(), |x| x.0);
            let end = chars.get(j).map_or(text.len(), |x| x.0);
            // A match starts and ends on grapheme boundaries: "e" does not match the
            // "e" of "e" + combining accent (the accent would be left behind).
            let cache = edges.get_or_insert_with(|| grapheme_edges(text));
            let on_edges = cache.binary_search(&start).is_ok() && cache.binary_search(&end).is_ok();
            let whole = !options.whole_word || {
                let before = text.get(..start).and_then(|s| s.chars().next_back());
                let after = text.get(end..).and_then(|s| s.chars().next());
                !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
            };
            let ok = on_edges && whole;
            if ok && end > start {
                hit(start, end);
                i = j;
                continue;
            }
        }
        i += 1;
    }
}

// ======================================================================
// Height index (Fenwick tree)
// ======================================================================

/// Heights per paragraph with prefix sums in O(log n): vertical position
/// of a paragraph and paragraph under a coordinate, for virtual scrolling.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeightIndex {
    values: Vec<f64>,
    tree: Vec<f64>,
}

impl HeightIndex {
    /// Creates the index from the height values of each paragraph.
    pub fn new(values: Vec<f64>) -> Self {
        let mut s = Self {
            tree: vec![0.0; values.len() + 1],
            values,
        };
        s.rebuild();
        s
    }
    fn rebuild(&mut self) {
        let n = self.values.len();
        self.tree = vec![0.0; n + 1];
        for i in 1..=n {
            let v = self.values.get(i - 1).copied().unwrap_or(0.0);
            if let Some(t) = self.tree.get_mut(i) {
                *t += v;
            }
            let parent = i + (i & i.wrapping_neg());
            if parent <= n {
                let ti = self.tree.get(i).copied().unwrap_or(0.0);
                if let Some(p) = self.tree.get_mut(parent) {
                    *p += ti;
                }
            }
        }
    }
    /// Number of values.
    pub fn len(&self) -> usize {
        self.values.len()
    }
    /// Tells whether the index has no values.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
    /// Value at index `i`.
    pub fn get(&self, i: usize) -> f64 {
        self.values.get(i).copied().unwrap_or(0.0)
    }
    /// Sets the value at index `i`.
    pub fn set(&mut self, i: usize, value: f64) {
        let Some(old) = self.values.get_mut(i) else {
            return;
        };
        let delta = value - *old;
        if delta == 0.0 {
            return;
        }
        *old = value;
        let mut k = i + 1;
        while k < self.tree.len() {
            if let Some(t) = self.tree.get_mut(k) {
                *t += delta;
            }
            k += k & k.wrapping_neg();
        }
    }
    /// Sum of the heights of `0..i`.
    pub fn prefix(&self, i: usize) -> f64 {
        let mut k = i.min(self.values.len());
        let mut sum = 0.0;
        while k > 0 {
            sum += self.tree.get(k).copied().unwrap_or(0.0);
            k -= k & k.wrapping_neg();
        }
        sum
    }
    /// Sum of all the values.
    pub fn total(&self) -> f64 {
        self.prefix(self.values.len())
    }
    /// Paragraph that contains `y` and its top.
    pub fn find(&self, y: f64) -> (usize, f64) {
        let n = self.values.len();
        if n == 0 {
            return (0, 0.0);
        }
        let mut pos = 0;
        let mut rem = y.max(0.0);
        let mut step = n.next_power_of_two();
        while step > 0 {
            let next = pos + step;
            if next <= n {
                let t = self.tree.get(next).copied().unwrap_or(0.0);
                if t <= rem {
                    pos = next;
                    rem -= t;
                }
            }
            step >>= 1;
        }
        let index = pos.min(n - 1);
        (index, self.prefix(index))
    }
    /// Replaces the heights of `start..start+count` with `values` (rebuilds).
    pub fn splice(&mut self, start: usize, count: usize, values: impl IntoIterator<Item = f64>) {
        let end = (start + count).min(self.values.len());
        let start = start.min(end);
        self.values.splice(start..end, values);
        self.rebuild();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_runtime::conductor::VirtualClock;

    fn step_text_bytes(blocks: &[Block]) -> usize {
        blocks
            .iter()
            .flat_map(|b| b.spans.iter())
            .map(|s| s.text.len())
            .sum()
    }

    fn p(b: usize, o: usize) -> RichPos {
        RichPos::new(b, o)
    }

    #[test]
    fn typing_coalesces_and_undo_restores() {
        let mut m = DocumentModel::from_plain_text("ab");
        let st = SpanStyle::default();
        let mut c = p(0, 2);
        for ch in ["c", "d", "e"] {
            c = m.replace_with(c, c, ch, &st, true);
        }
        assert_eq!(m.plain_text(), "abcde");
        assert_eq!(m.undo(), Some((p(0, 2), p(0, 2))));
        assert_eq!(m.plain_text(), "ab");
        m.redo();
        assert_eq!(m.plain_text(), "abcde");
    }

    #[test]
    fn newline_splits_and_continues_lists() {
        let mut m =
            DocumentModel::from_rich_text(RichText::from_blocks([Block::numbered(1, ["one"])]));
        let c = m.replace(p(0, 3), p(0, 3), "\ntwo", &SpanStyle::default());
        assert_eq!(c, p(1, 3));
        assert_eq!(
            m.block(1).map(|b| b.kind),
            Some(BlockKind::ListItem {
                ordered: true,
                number: 2
            })
        );
        m.delete(p(0, 3), p(1, 0));
        assert_eq!(m.plain_text(), "onetwo");
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn restyle_splits_spans_and_toggle_detects() {
        let mut m = DocumentModel::from_plain_text("hello world");
        m.restyle(p(0, 0), p(0, 5), |s| s.weight = 700);
        assert!(m.all_styled(p(0, 0), p(0, 5), SpanStyle::is_bold));
        assert!(!m.all_styled(p(0, 0), p(0, 7), SpanStyle::is_bold));
        assert_eq!(m.block(0).map(|b| b.spans.len()), Some(2));
        m.undo();
        assert_eq!(m.block(0).map(|b| b.spans.len()), Some(1));
    }

    #[test]
    fn find_case_and_whole_word() {
        let m = DocumentModel::from_plain_text("Cat cat concat\nCAT");
        let all = m.find_all("cat", FindOptions::default());
        assert_eq!(all.len(), 4);
        let case = m.find_all(
            "cat",
            FindOptions {
                match_case: true,
                whole_word: false,
            },
        );
        assert_eq!(case.len(), 2);
        let word = m.find_all(
            "cat",
            FindOptions {
                match_case: false,
                whole_word: true,
            },
        );
        assert_eq!(word.len(), 3);
        let accents = DocumentModel::from_plain_text("AÇÃO ação");
        assert_eq!(accents.find_all("ação", FindOptions::default()).len(), 2);
    }

    #[test]
    fn replace_all_is_one_step() {
        let mut m = DocumentModel::from_plain_text("a-b\nb-a\nccc");
        assert_eq!(m.replace_all("a", "xyz", FindOptions::default()), 2);
        assert_eq!(m.plain_text(), "xyz-b\nb-xyz\nccc");
        m.undo();
        assert_eq!(m.plain_text(), "a-b\nb-a\nccc");
    }

    #[test]
    fn height_index_prefix_and_find() {
        let mut h = HeightIndex::new(vec![10.0, 20.0, 30.0, 40.0]);
        assert_eq!(h.prefix(2), 30.0);
        assert_eq!(h.find(0.0), (0, 0.0));
        assert_eq!(h.find(29.9), (1, 10.0));
        assert_eq!(h.find(30.0), (2, 30.0));
        assert_eq!(h.find(1e9).0, 3);
        h.set(0, 15.0);
        assert_eq!(h.total(), 105.0);
        h.splice(1, 1, [1.0, 2.0]);
        assert_eq!(h.len(), 5);
        assert_eq!(h.prefix(3), 18.0);
    }

    #[test]
    fn hostile_positions_are_clamped() {
        let mut m = DocumentModel::from_plain_text("日本");
        let c = m.replace(p(9, 99), p(0, 1), "x", &SpanStyle::default());
        assert_eq!(m.plain_text(), "x");
        assert_eq!(c, p(0, 1));
        assert!(m.undo().is_some());
        assert_eq!(m.plain_text(), "日本");
    }

    /// Types `text` one character at a time, `gap` apart on the virtual clock.
    fn type_chars(
        m: &mut DocumentModel,
        clock: &VirtualClock,
        mut c: RichPos,
        text: &str,
        gap: Duration,
    ) -> RichPos {
        for ch in text.chars() {
            clock.advance(gap);
            c = m.replace_with(c, c, &ch.to_string(), &SpanStyle::default(), true);
        }
        c
    }

    #[test]
    fn undo_history_stays_within_the_byte_budget() {
        // 500 steps of big paragraphs used to be kept whole (no byte cap).
        let mut m = DocumentModel::new();
        let chunk = "x".repeat(100_000);
        for _ in 0..30 {
            m.replace_blocks(0, 0, vec![Block::paragraph([chunk.as_str()])]);
        }
        let kept: usize = m
            .undo
            .iter()
            .map(|s| step_text_bytes(&s.old) + step_text_bytes(&s.new))
            .sum();
        assert!(kept <= DOC_HISTORY_BYTES, "history keeps {kept} bytes");
        assert!(m.undo.len() < 30, "the oldest steps leave the history");
        // The newest step is still undoable.
        assert!(m.undo().is_some());
    }

    #[test]
    fn typed_words_undo_one_word_at_a_time() {
        // Typing a paragraph used to be one undo step. As in the code editor,
        // a space (or a paste) starts a new step.
        let clock = VirtualClock::new();
        let _guard = clock.enter();
        let mut m = DocumentModel::new();
        type_chars(
            &mut m,
            &clock,
            p(0, 0),
            "um dois",
            Duration::from_millis(10),
        );
        assert_eq!(m.plain_text(), "um dois");
        m.undo();
        assert_eq!(m.plain_text(), "um ", "only 'dois' goes on the first undo");
        m.undo();
        assert_eq!(m.plain_text(), "um");
    }

    #[test]
    fn typing_pause_of_half_a_second_starts_a_new_step() {
        // The coalescing window is the code editor's 500 ms.
        let clock = VirtualClock::new();
        let _guard = clock.enter();
        let mut m = DocumentModel::new();
        let c = type_chars(&mut m, &clock, p(0, 0), "ab", Duration::from_millis(10));
        clock.advance(Duration::from_millis(600));
        type_chars(&mut m, &clock, c, "c", Duration::ZERO);
        assert_eq!(m.plain_text(), "abc");
        m.undo();
        assert_eq!(m.plain_text(), "ab", "a pausa de 600 ms abre outro passo");
    }

    #[test]
    fn search_does_not_match_inside_a_grapheme() {
        // Hypothesis: "e" must not match the "e" of "e" + combining acute accent.
        let m = DocumentModel::from_plain_text("e\u{301}");
        assert!(m.find_all("e", FindOptions::default()).is_empty());
        assert_eq!(m.find_all("e\u{301}", FindOptions::default()).len(), 1);
    }
}
