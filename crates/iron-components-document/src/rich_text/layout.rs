//! Rich-text layout: line wrapping per block, fragments per span,
//! hit-testing, caret position and selection rectangles.
//!
//! Breaks come from `wrap_line_ranges_weighted` with the block's style (the
//! same measure used for the height), and the spans are positioned with the
//! real width of their weight. RTL blocks (first strong letter RTL, or the
//! theme direction) are mirrored: right-aligned, marker on the right.

use super::paint::alert_header_height;
use super::{Block, BlockKind, RichPos, RichText};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::text::layout::{
    is_clean_start, wrap_line_ranges_in_pieces, wrap_line_ranges_weighted, CaretAffinity,
    TextLayout,
};
use md3_design::RichTextMetrics;
use std::ops::Range;
use std::sync::Arc;

// The indentation per level, the space between blocks and the padding of the
// code block come from the theme (`RichTextMetrics`).
/// Slack beyond the clip when painting (glyphs may extend past the line).
pub(crate) const PAINT_MARGIN: f32 = 48.0;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Frag {
    /// Byte range in the block's text.
    pub range: Range<usize>,
    pub span: usize,
    pub x: f32,
    pub width: f32,
    pub weight: u16,
    /// The span is italic (measured and drawn with the italic face).
    pub italic: bool,
    /// The shaping made by the layout, reused by caret, hit test and
    /// selection (a long fragment is never shaped again per arrow).
    pub shaped: ShapedRun,
}

/// Shaped run of a [`Frag`]. Always compares equal: it is a pure
/// function of the fragment's text, size, weight and italic, which the
/// fragment and its block already compare.
#[derive(Clone)]
pub(crate) struct ShapedRun(pub Arc<TextLayout>);

impl PartialEq for ShapedRun {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for ShapedRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ShapedRun(width: {})", self.0.width)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub block: usize,
    pub range: Range<usize>,
    pub top: f32,
    pub baseline: f32,
    /// Top relative to the top of the block (the line does not depend on where the
    /// block lands in the document).
    pub rel_top: f32,
    pub frags: Vec<Frag>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BlockGeom {
    pub top: f32,
    pub bottom: f32,
    /// Height of the block (`bottom - top`, kept for repositioning).
    pub height: f32,
    /// Start of the content (start side; mirrored in RTL).
    pub indent: f32,
    pub style: TypeStyle,
    pub rtl: bool,
    pub lines: Range<usize>,
    /// Block text (concatenated spans).
    pub text: String,
    /// Frame of the lines (what an edited paragraph must keep to
    /// reuse its lines).
    pub frame: Frame,
    /// Span boundaries and faces (the fragments of a line follow them).
    pub spans: Vec<SpanKey>,
}

/// What places the lines of a block, besides its text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frame {
    pub style: TypeStyle,
    pub rtl: bool,
    pub indent: f32,
    pub pad_end: f32,
    /// Space above the first line.
    pub head: f32,
    /// Space below the last line.
    pub tail: f32,
}

/// End (byte in the block text) and face of a span.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpanKey {
    pub end: usize,
    pub weight: u16,
    pub italic: bool,
}

/// Does a line starting at `start` begin after a space or a line
/// break (a break no edit after it can move)? Other line starts serve only
/// with a clean cut ([`clean_cut`]) and away from the edit.
fn natural_start(text: &str, start: usize) -> bool {
    start == 0
        || text
            .get(..start)
            .and_then(|t| t.chars().next_back())
            .is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
}

/// Bytes of unchanged text a line start that does not follow a space
/// keeps between itself and the edit to serve as a restart or a sync point
/// (shaping reads a few neighbours: kerning, ligatures, joining).
const CUT_CONTEXT: usize = 32;
/// Line starts tried with [`clean_start`] per search (each costs
/// three tiny shapes; a script that joins everywhere fails them all).
const CUT_TRIES: usize = 8;

/// Can a window start at `at`? Text shaped alone from `at` keeps the
/// graphemes and widths of the whole paragraph (no ligature or joining across
/// the cut). The line breaker is greedy and each line restarts from nothing
/// (no width nor opportunity carried over), so wrapping from such a line
/// start, as a forced split inside a giant word, gives the lines of the whole
/// paragraph from there.
/// Only the right side counts. Kerning across the cut goes on the glyph
/// before it, which belongs to a settled line; asking for both sides (as the
/// wrap in pieces does) refused every cut in a font that kerns each pair
/// (Geist, the default), and an edit wrapped the whole word again. The end of
/// a window is shaped with the text after it ([`window_with_context`]).
fn clean_start(text: &str, at: usize, size: u32, weight: u16) -> bool {
    is_clean_start(text, at, size, weight)
}

/// The end of the text shaped for a window that ends at `end`: `end`
/// plus [`CUT_CONTEXT`] bytes (on a char boundary), so the glyphs before
/// `end` get their kerning and joining with what follows, as in the whole
/// paragraph. Only line starts up to `end` of that wrap are used.
fn window_with_context(text: &str, end: usize) -> usize {
    let mut e = (end + CUT_CONTEXT).min(text.len());
    while !text.is_char_boundary(e) {
        e += 1;
    }
    e
}

/// Windows longer than this wrap in pieces
/// ([`wrap_line_ranges_in_pieces`]); shorter ones use the wrap cache.
const PIECES_FROM: usize = 16 * 1024;

/// The line ranges of `window`, the same either way.
fn wrap_window(window: &str, size: u32, weight: u16, avail: f32) -> Vec<Range<usize>> {
    if window.len() > PIECES_FROM {
        wrap_line_ranges_in_pieces(window, size, weight, avail)
    } else {
        wrap_line_ranges_weighted(window, size, weight, avail).to_vec()
    }
}

/// Frame of `block` (text `text`).
fn block_frame(block: &Block, text: &str, metrics: &UiMetrics, rtl: bool) -> Frame {
    let style = metrics.type_style(block_role(block.kind));
    let block_rtl = rtl || starts_rtl(text);
    let rich = metrics.components().rich_text;
    let mut indent = block_indent(block, &rich);
    let preformatted = block.kind.is_preformatted();
    let mut pad_end = if preformatted { rich.code_padding } else { 0.0 };
    let mut head = 0.0;
    let mut tail = 0.0;
    if preformatted {
        head += 8.0;
        tail += 8.0;
    }
    // The alert is a box with a border on the start side, a header
    // (icon and title) and inner margins, like the Md3Markdown box.
    if matches!(block.kind, BlockKind::Alert(_)) {
        let base = rich.indent * f32::from(block.depth);
        let (start, end) = (
            rich.alert_border + rich.alert_padding_x,
            rich.alert_padding_x,
        );
        (indent, pad_end) = if block_rtl {
            (base + end, start)
        } else {
            (base + start, end)
        };
        head += rich.alert_padding_y + alert_header_height(metrics) + rich.alert_header_gap;
        tail += rich.alert_padding_y;
    }
    Frame {
        style,
        rtl: block_rtl,
        indent,
        pad_end,
        head,
        tail,
    }
}

/// Span boundaries and faces of `block`.
fn span_keys(block: &Block, base_weight: u16) -> Vec<SpanKey> {
    let mut end = 0;
    block
        .spans
        .iter()
        .map(|span| {
            end += span.text.len();
            SpanKey {
                end,
                weight: effective_weight(base_weight, span.style.weight),
                italic: span.style.italic,
            }
        })
        .collect()
}

/// Line `range` of `block` (text `text`): one shaped fragment per span piece,
/// mirrored in RTL. `rel_top` is set by the caller.
fn build_line(
    b: usize,
    block: &Block,
    text: &str,
    range: Range<usize>,
    frame: &Frame,
    width: f32,
) -> Line {
    let mut frags = Vec::new();
    let mut x = frame.indent;
    let mut at = 0;
    for (s, span) in block.spans.iter().enumerate() {
        let (s0, s1) = (at, at + span.text.len());
        at = s1;
        let (lo, hi) = (range.start.max(s0), range.end.min(s1));
        if lo >= hi {
            continue;
        }
        let Some(piece) = text.get(lo..hi) else {
            continue;
        };
        let weight = effective_weight(frame.style.weight, span.style.weight);
        let italic = span.style.italic;
        let shaped = shape_run(piece, frame.style.size, weight, italic);
        let w = shaped.width;
        frags.push(Frag {
            range: lo..hi,
            span: s,
            x,
            width: w,
            weight,
            italic,
            shaped: ShapedRun(shaped),
        });
        x += w;
    }
    if frame.rtl {
        for f in &mut frags {
            f.x = width - frame.pad_end - (f.x - frame.indent) - f.width;
        }
    }
    Line {
        block: b,
        range,
        top: 0.0,
        baseline: 0.0,
        rel_top: 0.0,
        frags,
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct RichLayout {
    pub width: f32,
    pub height: f32,
    pub lines: Vec<Line>,
    pub blocks: Vec<BlockGeom>,
}

pub(crate) fn block_role(kind: BlockKind) -> TypeRole {
    match kind {
        BlockKind::Heading(1) => TypeRole::HeadlineMedium,
        BlockKind::Heading(2) => TypeRole::HeadlineSmall,
        BlockKind::Heading(3) => TypeRole::TitleLarge,
        BlockKind::Heading(4) => TypeRole::TitleMedium,
        BlockKind::Heading(_) => TypeRole::TitleSmall,
        BlockKind::CodeBlock | BlockKind::FencedCode(_) | BlockKind::Raw => TypeRole::BodyMedium,
        BlockKind::TableCell { header: true, .. } => TypeRole::TitleSmall,
        BlockKind::TableCell { .. } => TypeRole::BodyMedium,
        _ => TypeRole::BodyLarge,
    }
}

/// Initial indentation of the block's content.
pub(crate) fn block_indent(block: &Block, rich: &RichTextMetrics) -> f32 {
    let depth = f32::from(block.depth);
    match block.kind {
        BlockKind::ListItem { .. } | BlockKind::TaskItem { .. } => rich.indent * (depth + 1.0),
        BlockKind::Quote | BlockKind::Alert(_) => 16.0 + rich.indent * depth,
        BlockKind::CodeBlock | BlockKind::FencedCode(_) | BlockKind::Raw => {
            rich.code_padding + rich.indent * depth
        }
        // Continuation paragraphs inside list items.
        _ => rich.indent * depth,
    }
}

/// Is the first strong letter of an RTL script?
pub(crate) fn starts_rtl(text: &str) -> bool {
    text.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| iron_text::syntax::has_rtl(c.encode_utf8(&mut [0; 4])))
}

fn effective_weight(base: u16, span: u16) -> u16 {
    if span == 0 {
        base
    } else {
        span
    }
}

#[cfg(test)]
iron_thread_store::thread_store! {
    /// Tests: blocks wrapped and measured on this thread.
    pub(crate) static BLOCKS_LAID_OUT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Tests: runs shaped by the rich-text layout on this thread.
    pub(crate) static RUNS_SHAPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Shapes one run of a fragment (the only shaping entry of the layout).
fn shape_run(piece: &str, size: u32, weight: u16, italic: bool) -> Arc<TextLayout> {
    #[cfg(test)]
    RUNS_SHAPED.with(|n| n.set(n.get() + 1));
    TextLayout::shape_face(piece, size, weight, italic)
}

/// Effective layout width (finite, at least 1).
fn layout_width(width: f32) -> f32 {
    if width.is_finite() {
        width.max(1.0)
    } else {
        600.0
    }
}

/// Top of block `b` right below `y` (the end of the previous block).
fn block_top(b: usize, block: &Block, y: f32, rich: &RichTextMetrics) -> f32 {
    if b == 0 {
        return y;
    }
    let y = y + rich.block_gap;
    if matches!(block.kind, BlockKind::Heading(_)) {
        y + 4.0
    } else {
        y
    }
}

impl RichLayout {
    pub(crate) fn compute(doc: &RichText, width: f32, metrics: &UiMetrics, rtl: bool) -> Self {
        let mut out = RichLayout {
            width: layout_width(width),
            ..Default::default()
        };
        let mut y = 0.0;
        for (b, block) in doc.blocks.iter().enumerate() {
            y = out.push_block(
                b,
                block,
                block_top(b, block, y, &metrics.components().rich_text),
                metrics,
                rtl,
            );
        }
        out.height = y.ceil();
        out
    }

    /// The layout of `doc` reusing `old`, made for `old_doc` at the
    /// same width, metrics and direction: the equal blocks at the start and
    /// end are only repositioned; wrapping and measuring run only on the blocks in the
    /// middle. Also returns how many blocks were laid out again. The
    /// result is the same as [`Self::compute`] (the block does not depend on where it
    /// lands in the document).
    pub(crate) fn compute_reusing(
        doc: &RichText,
        width: f32,
        metrics: &UiMetrics,
        rtl: bool,
        old: RichLayout,
        old_doc: &RichText,
    ) -> (Self, usize) {
        let (new_blocks, old_blocks) = (&doc.blocks, &old_doc.blocks);
        if old.width != layout_width(width) || old.blocks.len() != old_blocks.len() {
            let width = layout_width(width);
            return (Self::compute(doc, width, metrics, rtl), new_blocks.len());
        }
        let shared = new_blocks.len().min(old_blocks.len());
        let prefix = new_blocks
            .iter()
            .zip(old_blocks)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = new_blocks
            .iter()
            .rev()
            .zip(old_blocks.iter().rev())
            .take(shared - prefix)
            .take_while(|(a, b)| a == b)
            .count();
        let kept = (prefix, suffix);
        Self::compute_reusing_ranges(doc, width, metrics, rtl, old, old_blocks.len(), kept)
    }

    /// [`compute_reusing`](Self::compute_reusing) with the blocks kept
    /// already known: the first `prefix` and the last `suffix` blocks are the
    /// same as in the old document, which had `old_len` blocks. No comparison
    /// of blocks, so a document that grows at the end costs what it gained.
    pub(crate) fn compute_reusing_ranges(
        doc: &RichText,
        width: f32,
        metrics: &UiMetrics,
        rtl: bool,
        mut old: RichLayout,
        old_len: usize,
        (prefix, suffix): (usize, usize),
    ) -> (Self, usize) {
        let width = layout_width(width);
        let new_blocks = &doc.blocks;
        if old.width != width
            || old.blocks.len() != old_len
            || prefix + suffix > new_blocks.len().min(old_len)
        {
            return (Self::compute(doc, width, metrics, rtl), new_blocks.len());
        }
        // Start: lines and blocks stay where they are.
        let old_tail = old_len - suffix;
        let tail_line = old
            .blocks
            .get(old_tail)
            .map_or(old.lines.len(), |g| g.lines.start);
        let tail_lines = old.lines.split_off(tail_line);
        let tail_blocks = old.blocks.split_off(old_tail);
        let head_line = old
            .blocks
            .get(prefix)
            .map_or(old.lines.len(), |g| g.lines.start);
        old.lines.truncate(head_line);
        old.blocks.truncate(prefix);
        let mut out = RichLayout {
            width,
            height: 0.0,
            lines: old.lines,
            blocks: old.blocks,
        };
        let mut y = out.blocks.last().map_or(0.0, |g| g.bottom);
        // Middle: wrap and measure again.
        let middle = prefix..new_blocks.len() - suffix;
        for b in middle.clone() {
            if let Some(block) = new_blocks.get(b) {
                y = out.push_block(
                    b,
                    block,
                    block_top(b, block, y, &metrics.components().rich_text),
                    metrics,
                    rtl,
                );
            }
        }
        // End: the same blocks, with a new index and position.
        let first_tail = middle.end;
        let mut tail_lines = tail_lines.into_iter();
        for (i, mut geom) in tail_blocks.into_iter().enumerate() {
            let b = first_tail + i;
            let Some(block) = new_blocks.get(b) else {
                break;
            };
            let start = out.lines.len();
            for mut line in tail_lines.by_ref().take(geom.lines.len()) {
                line.block = b;
                out.lines.push(line);
            }
            geom.lines = start..out.lines.len();
            y = out.place(
                geom,
                block_top(b, block, y, &metrics.components().rich_text),
            );
        }
        out.height = y.ceil();
        (out, middle.len())
    }

    /// Wraps and measures block `b` with top at `top`; returns its end.
    fn push_block(
        &mut self,
        b: usize,
        block: &Block,
        top: f32,
        metrics: &UiMetrics,
        rtl: bool,
    ) -> f32 {
        #[cfg(test)]
        BLOCKS_LAID_OUT.with(|n| n.set(n.get() + 1));
        let width = self.width;
        let text = block.text();
        let frame = block_frame(block, &text, metrics, rtl);
        let avail = (width - frame.indent - frame.pad_end).max(1.0);
        let first_line = self.lines.len();
        let ranges = wrap_line_ranges_weighted(&text, frame.style.size, frame.style.weight, avail);
        let ranges: Vec<Range<usize>> = if ranges.is_empty() {
            std::iter::once(0..0).collect()
        } else {
            ranges.to_vec()
        };
        let mut y = frame.head;
        for range in ranges {
            let mut line = build_line(b, block, &text, range, &frame, width);
            line.rel_top = y;
            self.lines.push(line);
            y += frame.style.line_height;
        }
        y += frame.tail;
        let geom = BlockGeom {
            top: 0.0,
            bottom: 0.0,
            height: y,
            indent: frame.indent,
            style: frame.style,
            rtl: frame.rtl,
            lines: first_line..self.lines.len(),
            text,
            frame,
            spans: span_keys(block, frame.style.weight),
        };
        self.place(geom, top)
    }

    /// The layout of the single block `block` after an edit, reusing
    /// `old` (the layout of an earlier text of the same block, alone, at
    /// `width`). The edit is found by comparing the texts. The lines before
    /// the edit stay; only a window from the line before it is wrapped and
    /// shaped again, growing until a new line start lands on an old one
    /// shifted by the size of the edit; from there the old lines are reused,
    /// shifted. Windows start and end at line starts after a space or a line
    /// break, never at a fixed size (joined scripts stay whole), or
    /// at line starts whose cut is clean ([`clean_cut`]), as the forced
    /// splits of a giant word: an edit in it no longer wraps the whole word.
    /// A window that does not meet the old lines again moves on from its last
    /// settled line instead of wrapping from its start again. Returns the
    /// layout and the number of lines built, or `None` when the old layout
    /// cannot serve (other width, frame or span faces; then lay it out whole).
    /// The result equals [`Self::compute`] of the block.
    pub(crate) fn relayout_edited(
        old: RichLayout,
        block: &Block,
        width: f32,
        metrics: &UiMetrics,
        rtl: bool,
    ) -> Option<(Self, usize)> {
        let width = layout_width(width);
        let [geom] = old.blocks.as_slice() else {
            return None;
        };
        let text = block.text();
        let frame = block_frame(block, &text, metrics, rtl);
        let keys = span_keys(block, frame.style.weight);
        let (old_text, lines) = (geom.text.as_str(), &old.lines);
        if old.width != width
            || geom.frame != frame
            || text.is_empty()
            || old_text.is_empty()
            || geom.spans.len() != keys.len()
            || lines.len() != geom.lines.len()
        {
            return None;
        }
        // The edit: `p..old_end` of the old text became `p..new_end`.
        let (ob, nb) = (old_text.as_bytes(), text.as_bytes());
        let mut p = ob.iter().zip(nb).take_while(|(a, b)| a == b).count();
        while !text.is_char_boundary(p) {
            p -= 1;
        }
        let room = ob.len().min(nb.len()) - p;
        let mut q = ob
            .iter()
            .rev()
            .zip(nb.iter().rev())
            .take(room)
            .take_while(|(a, b)| a == b)
            .count();
        while !text.is_char_boundary(nb.len() - q) {
            q -= 1;
        }
        let (old_end, new_end) = (ob.len() - q, nb.len() - q);
        let shift = |at: usize| at - old_end + new_end;
        // Span boundaries before the edit stay, inside it stay inside, after
        // it move with it; faces do not change.
        for (o, n) in geom.spans.iter().zip(&keys) {
            let place = if o.end < p {
                n.end == o.end
            } else if o.end <= old_end {
                (p..=new_end).contains(&n.end)
            } else {
                n.end == shift(o.end)
            };
            if !place || (o.weight, o.italic) != (n.weight, n.italic) {
                return None;
            }
        }
        // First line of the window: two natural starts back from the line
        // before the edit (a shortened first word may climb one line).
        let natural_before = |from: usize| {
            (0..=from)
                .rev()
                .find(|&i| {
                    lines
                        .get(i)
                        .is_some_and(|l| natural_start(old_text, l.range.start))
                })
                .unwrap_or(0)
        };
        let edit_line = lines
            .partition_point(|l| l.range.start < p)
            .saturating_sub(1);
        let near = natural_before(edit_line);
        let natural_first = natural_before(near.saturating_sub(1));
        let (size, weight) = (frame.style.size, frame.style.weight);
        let clean = |at: usize| clean_start(&text, at, size, weight);
        // Or a later line start with a clean cut (a forced split
        // inside a giant word), whose line and the next end well before the
        // edit (what decided the split is not touched by it).
        let first = (natural_first + 1..edit_line)
            .rev()
            .filter(|&i| {
                lines
                    .get(i + 2)
                    .is_some_and(|l| l.range.start + CUT_CONTEXT <= p)
            })
            .take(CUT_TRIES)
            .find(|&i| lines.get(i).is_some_and(|l| clean(l.range.start)))
            .unwrap_or(natural_first);
        let avail = (width - frame.indent - frame.pad_end).max(1.0);
        // The window starts at `from`, a line start of the new text (the
        // lines before it are settled), and grows by `step` lines.
        let (mut from, mut step) = (lines.get(first).map_or(0, |l| l.range.start), 4);
        let mut reach = edit_line + step;
        let mut fresh: Vec<Range<usize>> = Vec::new();
        let reused_from = loop {
            let natural_end = (reach..lines.len()).find(|&j| {
                lines.get(j).is_some_and(|l| {
                    l.range.start > old_end && natural_start(old_text, l.range.start)
                })
            });
            // Or an earlier old line start (any; the window is
            // shaped with the text after its end).
            let end_line = (reach..natural_end.unwrap_or(lines.len()))
                .find(|&j| {
                    lines
                        .get(j)
                        .is_some_and(|l| l.range.start > old_end && shift(l.range.start) > from)
                })
                .or(natural_end);
            let e = end_line
                .and_then(|j| lines.get(j))
                .map_or(text.len(), |l| shift(l.range.start));
            let window = text.get(from..window_with_context(&text, e))?;
            let mut ranges = wrap_window(window, size, weight, avail);
            // The lines that start after `e` read the cut context end.
            ranges.truncate(ranges.partition_point(|r| r.start + from <= e));
            if ranges.is_empty() {
                return None;
            }
            let sync = ranges.iter().enumerate().skip(1).find_map(|(i, r)| {
                let at = r.start + from;
                // A start inside a word needs the old text around it.
                if at < new_end || (at < new_end + CUT_CONTEXT && !natural_start(&text, at)) {
                    return None;
                }
                let old_at = at - new_end + old_end;
                lines
                    .binary_search_by_key(&old_at, |l| l.range.start)
                    .ok()
                    .map(|j| (i, j))
            });
            let moved = |r: &Range<usize>| r.start + from..r.end + from;
            match (sync, end_line) {
                (Some((i, j)), _) => {
                    fresh.extend(ranges.iter().take(i).map(moved));
                    break j;
                }
                (None, None) => {
                    fresh.extend(ranges.iter().map(moved));
                    break lines.len();
                }
                (None, Some(j)) => {
                    // The lines before the last restart point of the
                    // window are settled (its end was shaped with the
                    // text after it); wrap on from there, not from the
                    // start again (a giant word whose splits never meet
                    // the old ones again costs one pass, not two).
                    let keep = (1..ranges.len())
                        .rev()
                        .filter_map(|k| Some((k, ranges.get(k)?.start + from)))
                        .take(CUT_TRIES)
                        .find(|&(_, at)| natural_start(&text, at) || clean(at));
                    if let Some((k, at)) = keep {
                        fresh.extend(ranges.iter().take(k).map(moved));
                        from = at;
                    }
                    step *= 2;
                    reach = j + step;
                }
            }
        };
        let built = fresh.len();
        let mut lines = old.lines;
        let tail = lines.split_off(reused_from);
        lines.truncate(first);
        let lh = frame.style.line_height;
        let mut y = lines.last().map_or(frame.head, |l| l.rel_top + lh);
        for range in fresh {
            let mut line = build_line(0, block, &text, range, &frame, width);
            line.rel_top = y;
            lines.push(line);
            y += lh;
        }
        for mut line in tail {
            line.range = shift(line.range.start)..shift(line.range.end);
            for f in &mut line.frags {
                f.range = shift(f.range.start)..shift(f.range.end);
            }
            line.rel_top = y;
            lines.push(line);
            y += lh;
        }
        y += frame.tail;
        let geom = BlockGeom {
            top: 0.0,
            bottom: 0.0,
            height: y,
            indent: frame.indent,
            style: frame.style,
            rtl: frame.rtl,
            lines: 0..lines.len(),
            text,
            frame,
            spans: keys,
        };
        let mut out = RichLayout {
            width,
            height: 0.0,
            lines,
            blocks: Vec::new(),
        };
        out.height = out.place(geom, 0.0).ceil();
        Some((out, built))
    }

    /// Places the block (already laid out, lines already in `self.lines`) with top at
    /// `top`; returns its end. Same computation for a new and a reused block.
    fn place(&mut self, mut geom: BlockGeom, top: f32) -> f32 {
        geom.top = top;
        geom.bottom = top + geom.height;
        let (lh, size) = (geom.style.line_height, geom.style.size as f32);
        for line in self.lines.get_mut(geom.lines.clone()).unwrap_or_default() {
            line.top = top + line.rel_top;
            line.baseline = line.top + lh * 0.5 + size * 0.35;
        }
        let bottom = geom.bottom;
        self.blocks.push(geom);
        bottom
    }

    /// Blocks that cross `visible` (the clip already cut by the widget in
    /// `rect`), with a slack of [`PAINT_MARGIN`] for the glyph ink.
    /// Empty when nothing of the widget shows. The blocks are in top order.
    pub(crate) fn visible_blocks(&self, rect: LayoutRect, visible: LayoutRect) -> Range<usize> {
        if visible.width <= 0.0 || visible.height <= 0.0 {
            return 0..0;
        }
        let top = visible.y - rect.y - PAINT_MARGIN;
        let bottom = visible.y + visible.height - rect.y + PAINT_MARGIN;
        let start = self.blocks.partition_point(|g| g.bottom < top);
        let end = self.blocks.partition_point(|g| g.top <= bottom);
        start..end.max(start)
    }

    /// Range of `lines` of the blocks `blocks`.
    pub(crate) fn lines_of(&self, blocks: Range<usize>) -> Range<usize> {
        let start = self
            .blocks
            .get(blocks.start)
            .map_or(self.lines.len(), |g| g.lines.start);
        let end = blocks
            .end
            .checked_sub(1)
            .and_then(|last| self.blocks.get(last))
            .map_or(start, |g| g.lines.end);
        start..end.max(start)
    }

    fn piece<'a>(&'a self, line: &Line, frag: &Frag) -> &'a str {
        self.blocks
            .get(line.block)
            .and_then(|b| b.text.get(frag.range.clone()))
            .unwrap_or("")
    }

    /// Logical position under the point (relative to the widget origin).
    pub(crate) fn hit_test(&self, x: f32, y: f32) -> RichPos {
        let Some(line) = self
            .lines
            .iter()
            .find(|l| {
                let lh = self
                    .blocks
                    .get(l.block)
                    .map_or(24.0, |b| b.style.line_height);
                y < l.top + lh
            })
            .or_else(|| self.lines.last())
        else {
            return RichPos::default();
        };
        let block = line.block;
        let Some(frag) = line
            .frags
            .iter()
            .find(|f| x >= f.x && x < f.x + f.width)
            .or_else(|| {
                line.frags.iter().min_by(|a, b| {
                    let da = (a.x - x).abs().min((a.x + a.width - x).abs());
                    let db = (b.x - x).abs().min((b.x + b.width - x).abs());
                    da.total_cmp(&db)
                })
            })
        else {
            return RichPos::new(block, line.range.start);
        };
        let piece = self.piece(line, frag);
        let shaped = &frag.shaped.0;
        let caret = shaped.hit_test_caret(x - frag.x);
        let offset = shaped
            .grapheme_boundaries()
            .get(caret.index)
            .copied()
            .unwrap_or(piece.len());
        RichPos::new(block, frag.range.start + offset)
    }

    /// Line that contains the position (the last one that covers it).
    fn line_of(&self, pos: RichPos) -> Option<&Line> {
        let geom = self.blocks.get(pos.block)?;
        let lines = self.lines.get(geom.lines.clone())?;
        lines
            .iter()
            .find(|l| pos.offset >= l.range.start && pos.offset < l.range.end)
            .or_else(|| lines.iter().rev().find(|l| pos.offset >= l.range.start))
            .or_else(|| lines.first())
    }

    /// Caret: (x, line top, line height).
    pub(crate) fn caret(&self, pos: RichPos) -> Option<(f32, f32, f32)> {
        let line = self.line_of(pos)?;
        let lh = self.blocks.get(pos.block)?.style.line_height;
        let frag = line
            .frags
            .iter()
            .find(|f| pos.offset >= f.range.start && pos.offset <= f.range.end)?;
        let shaped = &frag.shaped.0;
        let local = pos.offset - frag.range.start;
        let index = shaped.grapheme_boundaries().partition_point(|b| *b < local);
        Some((
            frag.x + shaped.caret(index, CaretAffinity::default()).x,
            line.top,
            lh,
        ))
    }

    /// Rectangles `(x, y, w, h)` of the selection between two ordered positions.
    pub(crate) fn selection_rects(&self, start: RichPos, end: RichPos) -> Vec<[f32; 4]> {
        let mut out = Vec::new();
        if start >= end {
            return out;
        }
        for line in &self.lines {
            if line.block < start.block || line.block > end.block {
                continue;
            }
            let from = if line.block == start.block {
                start.offset
            } else {
                0
            };
            let to = if line.block == end.block {
                end.offset
            } else {
                usize::MAX
            };
            let lh = self
                .blocks
                .get(line.block)
                .map_or(24.0, |b| b.style.line_height);
            for frag in &line.frags {
                let (lo, hi) = (from.max(frag.range.start), to.min(frag.range.end));
                if lo >= hi {
                    continue;
                }
                let piece = self.piece(line, frag);
                let shaped = &frag.shaped.0;
                let bounds = shaped.grapheme_boundaries();
                let g0 = bounds.partition_point(|b| *b < lo - frag.range.start);
                let g1 = bounds.partition_point(|b| *b < hi - frag.range.start);
                for (x, w) in shaped.selection_spans(piece, g0..g1) {
                    out.push([frag.x + x, line.top, w, lh]);
                }
            }
            // A selection that crosses the end of a full line of a block
            // before the end: marks the break with a small stretch.
            if line.frags.is_empty() && from == 0 && to > 0 {
                let x = self.blocks.get(line.block).map_or(0.0, |b| b.indent);
                out.push([x, line.top, 6.0, lh]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Block, Span};
    use super::*;

    fn doc() -> RichText {
        RichText::from_blocks([
            Block::heading(1, [Span::new("Title")]),
            Block::paragraph([Span::new("hello "), Span::new("world").bold()]),
            Block::bullet([Span::new("item")]),
        ])
    }

    #[test]
    fn blocks_stack_and_list_is_indented() {
        let l = RichLayout::compute(&doc(), 400.0, &UiMetrics::default(), false);
        assert_eq!(l.blocks.len(), 3);
        assert!(l.blocks[1].top >= l.blocks[0].bottom);
        assert_eq!(
            l.lines[2].frags[0].x,
            md3_design::ComponentMetrics::MATERIAL3.rich_text.indent
        );
        assert!(l.height > 0.0);
    }

    #[test]
    fn hit_test_and_caret_agree() {
        if !TextLayout::has_font() {
            eprintln!("SKIPPED (no font): the hit test and the caret need glyph widths");
            return;
        }
        let l = RichLayout::compute(&doc(), 400.0, &UiMetrics::default(), false);
        let line = &l.lines[1];
        let pos = l.hit_test(line.frags[1].x + 1.0, line.top + 2.0);
        assert_eq!(pos.block, 1);
        assert!(pos.offset >= 6);
        let (x, _, _) = l.caret(RichPos::new(1, 6)).unwrap_or_default();
        assert!((x - line.frags[1].x).abs() < 0.5);
    }

    fn paragraphs(n: usize) -> Vec<Block> {
        (0..n)
            .map(|i| match i % 4 {
                0 => Block::heading(2, [Span::new(format!("Título {i}"))]),
                1 => Block::code(format!("fn f{i}() {{}}\nlinha dois")),
                _ => Block::paragraph([
                    Span::new(format!("parágrafo {i} com texto que quebra ")),
                    Span::new("em mais de uma linha numa largura estreita").bold(),
                ]),
            })
            .collect()
    }

    /// With the previous layout, only the changed blocks in the middle are
    /// laid out; the result equals the layout made from scratch.
    #[test]
    fn reusing_lays_out_only_changed_blocks_and_matches_full_layout() {
        let m = UiMetrics::default();
        let base = paragraphs(40);
        let edited = |f: &dyn Fn(&mut Vec<Block>)| {
            let mut b = base.clone();
            f(&mut b);
            RichText::from_blocks(b)
        };
        let cases: Vec<(&str, RichText, usize)> = vec![
            (
                "a paragraph in the middle",
                edited(&|b| b[22] = Block::paragraph([Span::new("mudou")])),
                1,
            ),
            (
                "the first",
                edited(&|b| b[0] = Block::heading(1, [Span::new("novo")])),
                1,
            ),
            ("the last", edited(&|b| b[39] = Block::code("x")), 1),
            (
                "inserted block",
                edited(&|b| b.insert(10, Block::paragraph([Span::new("novo bloco")]))),
                1,
            ),
            (
                "removed block",
                edited(&|b| {
                    b.remove(30);
                }),
                0,
            ),
            ("equal", edited(&|_| {}), 0),
            (
                "all replaced",
                RichText::from_blocks(
                    (0..3).map(|i| Block::paragraph([Span::new(format!("outro {i}"))])),
                ),
                3,
            ),
        ];
        let old_doc = RichText::from_blocks(base.clone());
        for (name, doc, expected) in cases {
            let old = RichLayout::compute(&old_doc, 300.0, &m, false);
            let (reused, laid_out) =
                RichLayout::compute_reusing(&doc, 300.0, &m, false, old, &old_doc);
            assert_eq!(laid_out, expected, "{name}: blocks laid out");
            assert_eq!(
                reused,
                RichLayout::compute(&doc, 300.0, &m, false),
                "{name}"
            );
        }
        // Another width: nothing of the old layout can be reused.
        let old = RichLayout::compute(&old_doc, 300.0, &m, false);
        let (reused, laid_out) =
            RichLayout::compute_reusing(&old_doc, 500.0, &m, false, old, &old_doc);
        assert_eq!(laid_out, 40);
        assert_eq!(reused, RichLayout::compute(&old_doc, 500.0, &m, false));
    }

    /// Caret, hit test and selection reuse the shaping done by the
    /// layout; the cursor path shapes nothing (a 1 MB fragment cost ~17 ms
    /// per arrow when it was shaped again).
    #[test]
    fn cursor_path_shapes_nothing_on_a_ready_layout() {
        let d = RichText::from_blocks([
            Block::paragraph([Span::new("hello "), Span::new("world").bold()]),
            Block::paragraph([Span::new("aa bb cc dd ee ff gg").italic()]),
        ]);
        let l = RichLayout::compute(&d, 60.0, &UiMetrics::default(), false);
        RUNS_SHAPED.with(|n| n.set(0));
        let _ = l.caret(RichPos::new(0, 7));
        let _ = l.caret(RichPos::new(1, 4));
        let line = &l.lines[0];
        let _ = l.hit_test(line.frags[0].x + 3.0, line.top + 2.0);
        let _ = l.selection_rects(RichPos::new(0, 1), RichPos::new(1, 10));
        assert_eq!(RUNS_SHAPED.with(std::cell::Cell::get), 0);
    }

    #[test]
    fn narrow_width_wraps() {
        if !TextLayout::has_font() {
            eprintln!("SKIPPED (no font): wrapping needs glyph widths");
            return;
        }
        let d = RichText::from_blocks([Block::paragraph([Span::new("aa bb cc dd ee ff gg")])]);
        let l = RichLayout::compute(&d, 30.0, &UiMetrics::default(), false);
        assert!(l.lines.len() > 1);
    }

    #[test]
    fn rtl_blocks_are_right_aligned() {
        if !TextLayout::has_font() {
            eprintln!("SKIPPED (no font): right alignment needs glyph widths");
            return;
        }
        let d = RichText::from_blocks([Block::paragraph([Span::new("שלום")])]);
        let l = RichLayout::compute(&d, 400.0, &UiMetrics::default(), false);
        let f = &l.lines[0].frags[0];
        assert!((f.x + f.width - 400.0).abs() < 0.5);
    }

    /// A cut inside a ligature ("fi" is one glyph in Roboto) changes
    /// the glyphs the wrap reads, so a window cannot start there; between
    /// plain letters it can. A kerned pair ("AV") moves only the glyph
    /// before the cut, so a window can start between them (the cut is not
    /// clean on both sides, which the wrap in pieces still asks for).
    #[test]
    fn clean_start_rejects_ligatures_and_takes_kerned_pairs() {
        let roboto: &[u8] = include_bytes!("../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        assert!(TextLayout::set_primary_font(Arc::from(roboto), 0).is_ok());
        let text = "xyzfiwqAVrst";
        let at = |s: &str| text.find(s).map_or(0, |i| i + 1);
        assert!(!clean_start(text, at("fi"), 16, 400), "inside the ligature");
        assert!(clean_start(text, at("AV"), 16, 400), "kerned pair");
        assert!(
            !iron_engine_core::text::layout::is_clean_cut(text, at("AV"), 16, 400),
            "both sides"
        );
        assert!(clean_start(text, at("xy"), 16, 400));
        assert!(clean_start(text, at("rs"), 16, 400));
        assert!(clean_start(text, 0, 16, 400) && clean_start(text, text.len(), 16, 400));
        assert!(!clean_start("é", 1, 16, 400), "off a char boundary");
    }
}
