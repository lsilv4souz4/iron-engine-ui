//! Search highlight shared by the widgets that draw a searched text:
//! `Md3Text`, and the labels drawn by `Md3Select`, `Md3TextField` and
//! `Md3List` when the settings page searches.
//!
//! The matches of the (trimmed, case-insensitive) query are found on the
//! whole source text with [`match_ranges`]; every drawn line then takes the
//! part of the matches that falls in its visible bytes. A line cut by an
//! ellipsis is visible up to the ellipsis, so a match cut by it is marked up
//! to the ellipsis. A mark is a `tertiary_container` box behind the run
//! (`render`) and the run drawn in `on_tertiary_container` (`render_text`),
//! with the weight and line breaks of the plain text, so a change of query
//! only repaints.

use std::ops::Range;

use iron_engine_core::core::dirty::{Dirty, DirtyFlags};
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::metrics::TypeStyle;
use iron_engine_core::core::reactive::DisposableSubscription;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::layout::TextLayout;

use super::autocomplete::for_each_match;

/// The search text a widget marks, with the subscription that repaints it.
#[derive(Debug, Default)]
pub(crate) struct SearchHighlight {
    query: Option<Signal<String>>,
    _subscription: Option<DisposableSubscription>,
}

impl SearchHighlight {
    /// Marks the matches of `query`; a change of it marks `flags` for
    /// repaint (text and paint, never layout).
    pub(crate) fn new(query: Signal<String>, flags: &DirtyFlags) -> Self {
        let flags = flags.clone();
        Self {
            _subscription: Some(query.subscribe_disposable(move || {
                flags.mark(Dirty::TEXT | Dirty::PAINT);
            })),
            query: Some(query),
        }
    }

    /// True when a query is attached (empty or not).
    pub(crate) fn is_set(&self) -> bool {
        self.query.is_some()
    }

    /// Byte ranges of `text` matching the query, in order (empty without a
    /// query or for a blank one).
    pub(crate) fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        query_ranges(self.query, text)
    }
}

/// [`match_ranges`] for the current value of an optional query signal: for
/// the controls that paint every frame (no repaint mark needed).
pub(crate) fn query_ranges(query: Option<Signal<String>>, text: &str) -> Vec<Range<usize>> {
    match query.and_then(|q| q.try_get_untracked()) {
        Some(query) => match_ranges(text, &query),
        None => Vec::new(),
    }
}

/// Every case-insensitive occurrence of the trimmed `query` in `text`, on
/// char boundaries of `text`. Both are lowercased once, whatever the number
/// of matches.
pub(crate) fn match_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for_each_match(text, query, |range| {
        out.push(range);
        true
    });
    out
}

/// Bytes of `source` shown by `drawn`: all of them, or the part before the
/// ellipsis when `drawn` is `source` cut with "…".
pub(crate) fn visible_len(source: &str, drawn: &str) -> usize {
    if drawn == source {
        return source.len();
    }
    drawn
        .strip_suffix('…')
        .map_or(drawn.len(), str::len)
        .min(source.len())
}

/// The part of `marks` (ranges of the source text) inside the visible
/// bytes `line` of one drawn line, relative to `line.start`.
pub(crate) fn line_marks(marks: &[Range<usize>], line: Range<usize>) -> Vec<Range<usize>> {
    marks
        .iter()
        .filter_map(|m| {
            let (lo, hi) = (m.start.max(line.start), m.end.min(line.end));
            (lo < hi).then(|| lo - line.start..hi - line.start)
        })
        .collect()
}

/// Colors of a mark: background and text.
pub(crate) fn mark_colors(theme: &ThemeManager) -> ([f32; 4], [f32; 4]) {
    let s = theme.scheme();
    (
        s.tertiary_container.to_linear_f32_rgba(),
        s.on_tertiary_container.to_linear_f32_rgba(),
    )
}

/// Boxes `[x, y, w, h]` behind the marks `rel` (byte ranges of `drawn`) of
/// a line drawn from `x`, with its line box from `top` of height `height`.
pub(crate) fn mark_boxes(
    drawn: &str,
    rel: &[Range<usize>],
    x: f32,
    top: f32,
    height: f32,
    style: &TypeStyle,
) -> Vec<[f32; 4]> {
    if rel.is_empty() {
        return Vec::new();
    }
    let shaped = TextLayout::shape_weighted(drawn, style.size, style.weight);
    let bounds = shaped.grapheme_boundaries();
    let mut out: Vec<[f32; 4]> = Vec::new();
    for mark in rel {
        let g0 = bounds.partition_point(|b| *b < mark.start);
        let g1 = bounds.partition_point(|b| *b < mark.end);
        let first = out.len();
        for (dx, w) in shaped.selection_spans(drawn, g0..g1) {
            // Spans that touch (one per glyph run) become one rounded box.
            if out.len() > first {
                if let Some(last) = out.last_mut() {
                    if (x + dx - (last[0] + last[2])).abs() < 0.5 {
                        last[2] = x + dx + w - last[0];
                        continue;
                    }
                }
            }
            out.push([x + dx, top, w, height]);
        }
    }
    out
}

/// Pushes the boxes of [`mark_boxes`] as instances.
#[allow(clippy::too_many_arguments)]
pub(crate) fn push_mark_boxes(
    out: &mut Vec<GpuPrimitiveInstance>,
    drawn: &str,
    rel: &[Range<usize>],
    x: f32,
    top: f32,
    height: f32,
    style: &TypeStyle,
    clip: [f32; 4],
    color: [f32; 4],
) {
    for bounds in mark_boxes(drawn, rel, x, top, height, style) {
        out.push(GpuPrimitiveInstance {
            bounds,
            clip_bounds: clip,
            corner_radii: [2.0; 4], // geometry: search highlight
            bg_color: color,
            ..Default::default()
        });
    }
}

/// Draws `drawn` at `x`/`baseline` as runs: the marks `rel` (byte ranges
/// of `drawn`) in `marked`, the rest in `plain`. Each run starts at the
/// width of the text before it; with no marks it is one command.
#[allow(clippy::too_many_arguments)]
pub(crate) fn push_marked_runs(
    out: &mut Vec<TextDrawCommand>,
    drawn: &str,
    rel: &[Range<usize>],
    x: f32,
    baseline: f32,
    style: &TypeStyle,
    plain: [f32; 4],
    marked: [f32; 4],
    clip: [f32; 4],
) {
    if rel.is_empty() {
        out.push(TextDrawCommand::styled(
            drawn, x, baseline, style, plain, clip,
        ));
        return;
    }
    let mut cuts = vec![0, drawn.len()];
    for mark in rel {
        for edge in [mark.start, mark.end] {
            if edge > 0 && edge < drawn.len() {
                cuts.push(edge);
            }
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    for pair in cuts.windows(2) {
        let &[a, b] = pair else {
            continue;
        };
        let Some(run) = drawn.get(a..b).filter(|s| !s.is_empty()) else {
            continue;
        };
        let before = drawn.get(..a).unwrap_or("");
        let dx = TextLayout::shape_weighted(before, style.size, style.weight).width;
        let inside = rel.iter().any(|m| m.start <= a && b <= m.end);
        out.push(TextDrawCommand::styled(
            run,
            x + dx,
            baseline,
            style,
            if inside { marked } else { plain },
            clip,
        ));
    }
}

/// One line of text as a control draws it (`TextDrawCommand::styled` at a
/// baseline), with the bytes of its source text it shows.
#[derive(Debug, Clone)]
pub(crate) struct DrawnLine {
    /// Drawn text (may end with an ellipsis).
    pub text: String,
    /// Bytes of the source text it shows (before any ellipsis).
    pub range: Range<usize>,
    pub x: f32,
    pub baseline: f32,
    pub style: TypeStyle,
    pub color: [f32; 4],
    pub clip: [f32; 4],
}

impl DrawnLine {
    /// The marks of `marks` (ranges of the source text) on this line,
    /// relative to its text.
    fn rel(&self, marks: &[Range<usize>]) -> Vec<Range<usize>> {
        line_marks(marks, self.range.clone())
    }

    /// Pushes the line, the marks in `marked`.
    pub(crate) fn push_text(
        &self,
        out: &mut Vec<TextDrawCommand>,
        marks: &[Range<usize>],
        marked: [f32; 4],
    ) {
        push_marked_runs(
            out,
            &self.text,
            &self.rel(marks),
            self.x,
            self.baseline,
            &self.style,
            self.color,
            marked,
            self.clip,
        );
    }

    /// Pushes the boxes behind the marks: from the ascent above the
    /// baseline to the descent below it.
    pub(crate) fn push_boxes(
        &self,
        out: &mut Vec<GpuPrimitiveInstance>,
        marks: &[Range<usize>],
        color: [f32; 4],
    ) {
        let size = self.style.size as f32;
        push_mark_boxes(
            out,
            &self.text,
            &self.rel(marks),
            self.x,
            self.baseline - size * 0.95,
            size * 1.25,
            &self.style,
            self.clip,
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_every_occurrence_case_insensitively() {
        assert_eq!(match_ranges("Net and NET", " net "), vec![0..3, 8..11]);
        assert!(match_ranges("abc", "  ").is_empty());
    }

    #[test]
    fn a_match_cut_by_the_ellipsis_is_marked_up_to_it() {
        let source = "Connect to networks";
        let drawn = "Connect to ne…";
        let visible = visible_len(source, drawn);
        assert_eq!(visible, "Connect to ne".len());
        let marks = match_ranges(source, "net");
        assert_eq!(line_marks(&marks, 0..visible), vec![11..13]);
        assert_eq!(visible_len(source, source), source.len());
    }

    fn fold(s: &str) -> String {
        s.chars().flat_map(char::to_lowercase).collect()
    }

    /// "ẞİ" (5 bytes) lowercases to "ßi\u{307}" (5 bytes), so equal
    /// lengths do not mean equal offsets; the match of "i" must not start
    /// inside the "ẞ".
    #[test]
    fn a_match_lies_on_char_boundaries_when_lowercasing_keeps_the_length() {
        let label = "ẞİ";
        assert_eq!(label.len(), fold(label).len());
        let range = crate::autocomplete::match_range(label, "i");
        assert_eq!(range, Some(3..5), "the whole İ, after the 3-byte ẞ");
        assert_eq!(range.and_then(|r| label.get(r)), Some("İ"));
    }

    /// Every range of many mixed-script strings lies on char boundaries of
    /// the text, covers a match of the query, and does not overlap the
    /// previous one; a text whose lowercase form contains the query has at
    /// least one range.
    #[test]
    fn every_range_of_non_ascii_text_lies_on_char_boundaries() {
        const POOL: &[char] = &[
            'a', 'i', 'I', 'k', 's', 'ß', 'ẞ', 'İ', 'ı', 'K', 'Σ', 'σ', 'ς', 'Ω', 'Ω', 'É', 'é',
            'ǅ', 'ﬃ', 'Ⅻ', 'ⅻ', '日', '🙂', 'Å', 'Å', 'ꭰ', 'Ꭰ', ' ',
        ];
        let mut seed: u64 = 0x5eed_0052;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        for _ in 0..4_000 {
            let len = next(12);
            let text: String = (0..len).map(|_| POOL[next(POOL.len())]).collect();
            let qlen = 1 + next(3);
            let query: String = (0..qlen).map(|_| POOL[next(POOL.len())]).collect();
            let q = fold(query.trim());
            let ranges = match_ranges(&text, &query);
            let mut last_end = 0;
            for r in &ranges {
                assert!(
                    text.is_char_boundary(r.start) && text.is_char_boundary(r.end),
                    "{text:?} / {query:?}: {r:?} off a char boundary"
                );
                assert!(
                    r.start >= last_end && r.start < r.end,
                    "{text:?}: {ranges:?}"
                );
                last_end = r.end;
                let covered = fold(&text[r.clone()]);
                assert!(covered.contains(&q), "{text:?}[{r:?}] does not cover {q:?}");
            }
            if !q.is_empty() && fold(&text).contains(&q) {
                assert!(!ranges.is_empty(), "{text:?} contains {q:?}");
            }
            assert_eq!(
                crate::autocomplete::match_range(&text, &query),
                ranges.first().cloned()
            );
        }
    }

    /// One lowercase pass whatever the number of matches (it was one
    /// pass over the rest of the text per match).
    #[test]
    fn many_matches_lowercase_the_text_once() {
        // No clock here: wasm32 has none in tests (the timing was printed,
        // never asserted).
        let text = "a".repeat(10_000);
        assert_eq!(match_ranges(&text, "a").len(), 10_000);
        let wide = "é".repeat(10_000);
        assert_eq!(match_ranges(&wide, "É").len(), 10_000);
    }
}
