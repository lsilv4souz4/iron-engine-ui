//! the lines of an [`Md3Text`] that uses the CSS Text options
//! (justification, line clamp, hyphenation, balanced lines, italic,
//! OpenType features and variation axes, decorations, shadows) or contains
//! soft hyphens.
//!
//! The drawn lines (display text, source bytes, offset and word spacing) are
//! computed once per text, width and type style and kept in the widget, so a
//! steady frame clones `Arc<str>`s and pushes commands without allocating.
//! Texts that use none of the options keep the plain path of `text.rs`.

use super::*;
use iron_engine_core::core::widget::TextEffects;
use iron_engine_core::scene::box_style::Gradient;
use iron_engine_core::text::effects::{TextDecoration, TextInk, TextShadow, TextStroke};
use iron_engine_core::text::hyphenation::Hyphens;
use iron_engine_core::text::layout::{
    display_line, ellipsize_end, is_word_separator, paragraph_is_rtl, wrap_lines_with, WrapOptions,
};
use iron_engine_core::text::opentype::{FontFeatures, FontOptions, FontVariations};
use std::ops::Range;

/// The CSS Text options of an [`Md3Text`] (all off by default).
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct TextOptions {
    pub(super) max_lines: Option<usize>,
    pub(super) hyphens: Hyphens,
    pub(super) balance: bool,
    pub(super) italic: bool,
    pub(super) features: FontFeatures,
    pub(super) variations: FontVariations,
    pub(super) decoration: Option<TextDecoration>,
    pub(super) shadows: Option<Arc<[TextShadow]>>,
    pub(super) stroke: Option<TextStroke>,
    pub(super) gradient: Option<Arc<Gradient>>,
}

impl TextOptions {
    /// True when any option differs from the plain text.
    pub(super) fn any(&self) -> bool {
        self.max_lines.is_some()
            || self.hyphens != Hyphens::Manual
            || self.balance
            || self.italic
            || !self.features.is_empty()
            || !self.variations.is_empty()
            || self.decoration.is_some()
            || self.shadows.is_some()
            || self.has_ink()
    }
    fn has_ink(&self) -> bool {
        self.stroke.is_some() || self.gradient.is_some()
    }
    pub(super) fn wrap_options(&self) -> WrapOptions {
        WrapOptions {
            italic: self.italic,
            features: self.features,
            variations: self.variations,
            hyphens: self.hyphens,
            balance: self.balance,
        }
    }
    /// The shaping options: italic, features and variations.
    pub(super) fn font(&self) -> FontOptions {
        FontOptions {
            italic: self.italic,
            features: self.features,
            variations: self.variations,
        }
    }
    fn effects(&self, spacing: f32) -> TextEffects {
        TextEffects {
            italic: self.italic,
            features: self.features,
            variations: self.variations,
            word_spacing: spacing,
            decoration: self.decoration,
            shadows: self.shadows.clone(),
            ink: None,
        }
    }
    /// How far the ink may reach past the text box (shadows, italic overhang).
    fn ink_margin(&self, size: u32) -> f32 {
        let shadows = self
            .shadows
            .iter()
            .flat_map(|s| s.iter())
            .map(TextShadow::reach)
            .fold(0.0f32, f32::max);
        let slant = if self.italic { size as f32 * 0.3 } else { 0.0 };
        let stroke = self.stroke.map_or(0.0, |s| s.width);
        (shadows.max(stroke) + slant).ceil()
    }
}

/// One drawn line: what is shown, which source bytes it shows, where it
/// starts (from the left of the text box) and its word spacing.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DrawnLine {
    pub(super) text: Arc<str>,
    pub(super) source: Range<usize>,
    pub(super) x: f32,
    pub(super) spacing: f32,
}

/// Width bits, size, weight, line height bits, font revision, RTL layout.
type MemoKey = (u32, u32, u16, u32, u64, bool);

/// Drawn lines kept for the last text, width and style.
#[derive(Debug, Default)]
pub(super) struct LinesMemo {
    key: Option<MemoKey>,
    source: String,
    lines: Vec<DrawnLine>,
}

/// Byte offset in `source` after the characters `shown` displays of it (soft
/// hyphens are not displayed; a trailing hyphen or ellipsis maps to the end).
fn source_offset(source: &str, display_byte: usize) -> usize {
    let mut consumed = 0;
    for (i, ch) in source.char_indices() {
        if consumed >= display_byte {
            return i;
        }
        if ch != '\u{ad}' {
            consumed += ch.len_utf8();
        }
    }
    source.len()
}

/// Display byte of the source byte `source_byte` (inverse of [`source_offset`]).
fn display_offset(source: &str, source_byte: usize) -> usize {
    source
        .get(..source_byte.min(source.len()))
        .unwrap_or_default()
        .chars()
        .filter(|c| *c != '\u{ad}')
        .map(char::len_utf8)
        .sum()
}

fn without_soft_hyphens(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('\u{ad}') {
        std::borrow::Cow::Owned(text.chars().filter(|c| *c != '\u{ad}').collect())
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// Visual right edges of the word separators of `shaped`, in order.
fn separator_edges<'a>(shaped: &'a TextLayout, text: &'a str) -> impl Iterator<Item = f32> + 'a {
    let mut pen = 0.0f32;
    shaped.glyphs.iter().filter_map(move |g| {
        pen += g.advance;
        text.get(g.cluster as usize..g.cluster_end as usize)
            .is_some_and(|c| !c.is_empty() && c.chars().all(is_word_separator))
            .then_some(pen)
    })
}

/// Unjustified x of a shaped line -> its justified x.
fn justified(shaped: &TextLayout, text: &str, spacing: f32, x: f32) -> f32 {
    if spacing == 0.0 {
        return x;
    }
    let before = separator_edges(shaped, text)
        .filter(|edge| *edge <= x + 0.01)
        .count();
    x + spacing * before as f32
}

/// Justified x of a shaped line -> its unjustified x.
fn unjustified(shaped: &TextLayout, text: &str, spacing: f32, x: f32) -> f32 {
    if spacing == 0.0 {
        return x;
    }
    let mut k = 0usize;
    for edge in separator_edges(shaped, text) {
        if x >= edge + spacing * (k + 1) as f32 {
            k += 1;
        } else {
            break;
        }
    }
    x - spacing * k as f32
}

/// Bytes `start..end` of the paragraph (between mandatory breaks) holding `at`.
fn paragraph_around(text: &str, range: &Range<usize>) -> Range<usize> {
    let start = text
        .get(..range.start)
        .and_then(|t| t.rfind(['\n', '\r']))
        .map_or(0, |i| i + 1);
    let end = text
        .get(range.end..)
        .and_then(|t| t.find(['\n', '\r']))
        .map_or(text.len(), |i| range.end + i);
    start..end
}

impl Md3Text {
    /// True when the text takes the CSS Text path (see the module docs).
    pub(super) fn is_extended(&self, text: &str) -> bool {
        self.align == TextAlign::Justify || self.options.any() || text.contains('\u{ad}')
    }

    /// Measure options of the CSS Text path for the layout engine.
    pub(super) fn measure_wrap(
        &self,
        text: &str,
    ) -> iron_engine_core::layout::engine::TextMeasureWrap {
        if !self.is_extended(text) || self.overflow != TextOverflow::Wrap {
            return iron_engine_core::layout::engine::TextMeasureWrap::PLAIN;
        }
        iron_engine_core::layout::engine::TextMeasureWrap {
            options: Some(self.options.wrap_options()),
            max_lines: self.options.max_lines,
        }
    }

    /// Runs `f` with the drawn lines of `text` at `width`, computing them
    /// only when the text, width, style or fonts changed.
    pub(super) fn with_drawn_lines<R>(
        &self,
        text: &str,
        width: f32,
        f: impl FnOnce(&[DrawnLine]) -> R,
    ) -> R {
        let style = self.type_style();
        let key = (
            width.to_bits(),
            style.size,
            style.weight,
            style.line_height.to_bits(),
            TextLayout::font_revision(),
            self.rtl,
        );
        {
            let memo = self.lines_memo.borrow();
            if memo.key == Some(key) && memo.source == text {
                return f(&memo.lines);
            }
        }
        let lines = self.compute_lines(text, width);
        let mut memo = self.lines_memo.borrow_mut();
        memo.key = Some(key);
        memo.source.clear();
        memo.source.push_str(text);
        memo.lines = lines;
        f(&memo.lines)
    }

    fn compute_lines(&self, text: &str, width: f32) -> Vec<DrawnLine> {
        let style = self.type_style();
        let (size, weight, font) = (style.size, style.weight, self.options.font());
        let mut out = Vec::new();
        let mut push = |shown: String, source: Range<usize>, paragraph_end: bool, rtl: bool| {
            let w = TextLayout::shape_with(&shown, size, weight, &font).width;
            let room = (width - w).max(0.0);
            let separators = shown.chars().filter(|c| is_word_separator(*c)).count();
            // `Start` and `End` follow the layout direction, as in the
            // plain path (`Md3Text::align_offset`); the unjustified lines of a
            // justified paragraph start at its own start (or the layout's).
            let (x, spacing) = match self.align {
                TextAlign::Start => (if self.rtl { room } else { 0.0 }, 0.0),
                TextAlign::Center => (room * 0.5, 0.0),
                TextAlign::End => (if self.rtl { 0.0 } else { room }, 0.0),
                TextAlign::Justify if paragraph_end || separators == 0 || room <= 0.0 => {
                    (if rtl || self.rtl { room } else { 0.0 }, 0.0)
                }
                TextAlign::Justify => (0.0, room / separators as f32),
            };
            out.push(DrawnLine {
                text: Arc::from(shown),
                source,
                x,
                spacing,
            });
        };
        if self.overflow != TextOverflow::Wrap {
            let first = 0..text.find(['\n', '\r']).unwrap_or(text.len());
            let piece = text.get(first.clone()).unwrap_or_default();
            let plain = without_soft_hyphens(piece);
            let fits = TextLayout::shape_with(&plain, size, weight, &font).width <= width;
            let rtl = paragraph_is_rtl(piece);
            if self.overflow == TextOverflow::Clip || fits {
                push(plain.trim_end().to_owned(), first, true, rtl);
            } else {
                let shown = ellipsize_end(&plain, size, weight, &font, width);
                let visible = source_offset(piece, shown.len().saturating_sub('…'.len_utf8()));
                push(shown, 0..visible, true, rtl);
            }
            return out;
        }
        let lines = wrap_lines_with(text, size, weight, width, self.options.wrap_options());
        let max = self.options.max_lines.unwrap_or(usize::MAX).max(1);
        let clamped = lines.len() > max;
        for (i, line) in lines.iter().take(max).enumerate() {
            let piece = text.get(line.range.clone()).unwrap_or_default();
            let paragraph = paragraph_around(text, &line.range);
            let rtl = paragraph_is_rtl(text.get(paragraph.clone()).unwrap_or_default());
            if clamped && i + 1 == max {
                // CSS line-clamp: the last visible line ends with "…".
                let plain = without_soft_hyphens(piece);
                let shown = ellipsize_end(&plain, size, weight, &font, width);
                let visible = source_offset(piece, shown.len().saturating_sub('…'.len_utf8()));
                let start = line.range.start;
                push(shown, start..start + visible, true, rtl);
                continue;
            }
            let shown = display_line(text, line).trim_end().to_owned();
            let paragraph_end = line.range.end >= paragraph.end;
            push(shown, line.range.clone(), paragraph_end, rtl);
        }
        out
    }

    fn styled_clip(&self, r: LayoutRect, clip: LayoutRect) -> [f32; 4] {
        let margin = self.options.ink_margin(self.type_style().size);
        clip.intersect(r.inset(-margin, -margin)).to_array()
    }

    /// Draws the lines of the CSS Text path.
    pub(super) fn render_text_styled(
        &self,
        text: &str,
        r: LayoutRect,
        clip: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let style = self.type_style();
        let color = self
            .color
            .or_else(|| self.color_role.map(|role| role.color(t.scheme())))
            .unwrap_or(t.scheme().on_surface)
            .to_linear_f32_rgba();
        let clip = self.styled_clip(r, clip);
        self.with_drawn_lines(text, r.width, |lines| {
            // The gradient crosses the letters of all the lines, not the box,
            // which may be much wider than they are.
            let (left, right) = if self.options.gradient.is_some() {
                let (size, weight, font) = (style.size, style.weight, self.options.font());
                lines
                    .iter()
                    .fold((f32::MAX, 0.0f32), |(left, right), line| {
                        let width = TextLayout::shape_with(&line.text, size, weight, &font).width;
                        let gaps = line.text.chars().filter(|c| is_word_separator(*c)).count();
                        let end = line.x + width + line.spacing * gaps as f32;
                        (left.min(line.x), right.max(end))
                    })
            } else {
                (0.0, 0.0)
            };
            let height = lines.len() as f32 * self.resolved_line_height();
            let ink = |line: &DrawnLine, baseline: f32| TextInk {
                stroke: self.options.stroke,
                gradient: self.options.gradient.clone(),
                area: [
                    left - line.x,
                    r.y - baseline,
                    (right - left).max(0.0),
                    height,
                ],
            };
            for (i, line) in lines.iter().enumerate() {
                if line.text.is_empty() {
                    continue;
                }
                let baseline = self.baseline(r, i);
                let mut effects = self.options.effects(line.spacing);
                if self.options.has_ink() {
                    effects.ink = Some(Arc::new(ink(line, baseline)));
                }
                out.push(
                    TextDrawCommand::styled(
                        &line.text,
                        r.x + line.x,
                        baseline,
                        &style,
                        color,
                        clip,
                    )
                    .with_effects(effects),
                );
            }
        });
    }

    /// Selection boxes of the CSS Text path (word spacing included).
    pub(super) fn styled_range_boxes(
        &self,
        text: &str,
        r: LayoutRect,
        span: &Range<usize>,
    ) -> Vec<[f32; 4]> {
        let style = self.type_style();
        let lh = self.resolved_line_height();
        let font = self.options.font();
        self.with_drawn_lines(text, r.width, |lines| {
            let mut out = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                let (lo, hi) = (
                    span.start.max(line.source.start),
                    span.end.min(line.source.end),
                );
                if lo >= hi {
                    continue;
                }
                let piece = text.get(line.source.clone()).unwrap_or_default();
                let d0 = display_offset(piece, lo - line.source.start);
                let d1 = display_offset(piece, hi - line.source.start);
                let shaped = TextLayout::shape_with(&line.text, style.size, style.weight, &font);
                let bounds = shaped.grapheme_boundaries();
                let g0 = bounds.partition_point(|b| *b < d0);
                let g1 = bounds.partition_point(|b| *b < d1);
                for (x, w) in shaped.selection_spans(&line.text, g0..g1) {
                    let x0 = justified(&shaped, &line.text, line.spacing, x);
                    let x1 = justified(&shaped, &line.text, line.spacing, x + w);
                    out.push([r.x + line.x + x0, r.y + i as f32 * lh, x1 - x0, lh]);
                }
            }
            out
        })
    }

    /// Source byte under the point on the CSS Text path.
    pub(super) fn styled_hit(&self, text: &str, r: LayoutRect, x: f32, y: f32) -> usize {
        let style = self.type_style();
        let lh = self.resolved_line_height();
        let font = self.options.font();
        self.with_drawn_lines(text, r.width, |lines| {
            let index = (((y - r.y) / lh).max(0.0) as usize).min(lines.len().saturating_sub(1));
            let Some(line) = lines.get(index) else {
                return 0;
            };
            let shaped = TextLayout::shape_with(&line.text, style.size, style.weight, &font);
            let local = unjustified(&shaped, &line.text, line.spacing, x - r.x - line.x);
            let caret = shaped.hit_test_caret(local);
            let display = shaped
                .grapheme_boundaries()
                .get(caret.index)
                .copied()
                .unwrap_or(line.text.len());
            let piece = text.get(line.source.clone()).unwrap_or_default();
            (line.source.start + source_offset(piece, display)).min(line.source.end)
        })
    }

    /// Width of `before` (a prefix of a drawn line) with its word spacing.
    fn styled_prefix_width(&self, line: &DrawnLine, before: &str) -> f32 {
        let style = self.type_style();
        let font = self.options.font();
        let w = TextLayout::shape_with(before, style.size, style.weight, &font).width;
        let separators = before.chars().filter(|c| is_word_separator(*c)).count();
        w + line.spacing * separators as f32
    }

    /// Search marks of the CSS Text path, as display byte ranges per line.
    fn styled_marks(text: &str, line: &DrawnLine, marks: &[Range<usize>]) -> Vec<Range<usize>> {
        let piece = text.get(line.source.clone()).unwrap_or_default();
        search_highlight::line_marks(marks, line.source.clone())
            .into_iter()
            .map(|m| display_offset(piece, m.start)..display_offset(piece, m.end))
            .filter(|m| m.start < m.end)
            .collect()
    }

    /// Boxes behind the search marks on the CSS Text path.
    pub(super) fn styled_highlight_boxes(
        &self,
        text: &str,
        marks: &[Range<usize>],
        r: LayoutRect,
        clip: [f32; 4],
        t: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let lh = self.resolved_line_height();
        let (background, _) = search_highlight::mark_colors(t);
        self.with_drawn_lines(text, r.width, |lines| {
            for (i, line) in lines.iter().enumerate() {
                for mark in Self::styled_marks(text, line, marks) {
                    let at = |b: usize| {
                        self.styled_prefix_width(line, line.text.get(..b).unwrap_or(&line.text))
                    };
                    let (x0, x1) = (at(mark.start), at(mark.end));
                    out.push(GpuPrimitiveInstance {
                        bounds: [r.x + line.x + x0, r.y + i as f32 * lh, x1 - x0, lh],
                        clip_bounds: clip,
                        corner_radii: [2.0; 4], // geometry: text highlight
                        bg_color: background,
                        ..Default::default()
                    });
                }
            }
        });
    }

    /// Draws the lines of the CSS Text path with the search marks as runs of
    /// their own in `on_tertiary_container`.
    pub(super) fn render_marked_styled(
        &self,
        text: &str,
        marks: &[Range<usize>],
        r: LayoutRect,
        clip: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let style = self.type_style();
        let plain = self
            .color
            .or_else(|| self.color_role.map(|role| role.color(t.scheme())))
            .unwrap_or(t.scheme().on_surface)
            .to_linear_f32_rgba();
        let (_, marked) = search_highlight::mark_colors(t);
        let clip = self.styled_clip(r, clip);
        self.with_drawn_lines(text, r.width, |lines| {
            for (i, line) in lines.iter().enumerate() {
                let rel = Self::styled_marks(text, line, marks);
                let mut cuts = vec![0, line.text.len()];
                for m in &rel {
                    cuts.extend(
                        [m.start, m.end]
                            .into_iter()
                            .filter(|e| *e < line.text.len()),
                    );
                }
                cuts.sort_unstable();
                cuts.dedup();
                for pair in cuts.windows(2) {
                    let &[a, b] = pair else {
                        continue;
                    };
                    let Some(run) = line.text.get(a..b).filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    let dx = self.styled_prefix_width(line, line.text.get(..a).unwrap_or_default());
                    let inside = rel.iter().any(|m| m.start <= a && b <= m.end);
                    out.push(
                        TextDrawCommand::styled(
                            run,
                            r.x + line.x + dx,
                            self.baseline(r, i),
                            &style,
                            if inside { marked } else { plain },
                            clip,
                        )
                        .with_effects(self.options.effects(line.spacing)),
                    );
                }
            }
        });
    }
}
