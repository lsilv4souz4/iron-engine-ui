//! Text measurement: `LineLayout` and the `ShapedLines` and `FixedAdvance` implementations.

use super::*;

// ----------------------------------------------------------------------------
// Measurement
// ----------------------------------------------------------------------------

/// What the core needs to know about the geometry of a logical line (without `\n`).
/// Columns are in graphemes of the line; x in dp from the start of the
/// visual line.
pub trait LineLayout {
    /// Caret at column `col` of the line.
    fn caret(&self, line: &str, col: usize, affinity: CaretAffinity) -> TextCaret;
    /// Caret closest to `x`.
    fn hit_test(&self, line: &str, x: f32) -> TextCaret;
    /// Visual neighbour of the caret (`right` = to the right), on the same line.
    fn visual_neighbor(&self, line: &str, caret: TextCaret, right: bool) -> TextCaret;
    /// Byte ranges of the visual lines of the logical line (automatic wrapping).
    /// Default: a single visual line.
    fn wrap_ranges(&self, line: &str) -> Arc<[Range<usize>]> {
        whole_line(line.len())
    }
}

/// Measurement by the library's shaper ([`TextLayout`]), with automatic wrapping
/// by [`wrap_line_ranges`] when `wrap_width` is `Some`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapedLines {
    /// Font size in dp.
    pub size_dp: u32,
    /// Width for line wrapping, in dp; `None` disables wrapping.
    pub wrap_width: Option<f32>,
}

impl ShapedLines {
    /// Creates the layout without line wrapping for the given size.
    pub fn new(size_dp: u32) -> Self {
        Self {
            size_dp,
            wrap_width: None,
        }
    }
    /// Creates the layout with line wrapping at the given width.
    pub fn wrapped(size_dp: u32, width: f32) -> Self {
        Self {
            size_dp,
            wrap_width: Some(width),
        }
    }
}

impl LineLayout for ShapedLines {
    fn caret(&self, line: &str, col: usize, affinity: CaretAffinity) -> TextCaret {
        TextLayout::shape(line, self.size_dp).caret(col, affinity)
    }
    fn hit_test(&self, line: &str, x: f32) -> TextCaret {
        TextLayout::shape(line, self.size_dp).hit_test_caret(x)
    }
    fn visual_neighbor(&self, line: &str, caret: TextCaret, right: bool) -> TextCaret {
        let layout = TextLayout::shape(line, self.size_dp);
        layout.visual_caret_neighbor(layout.caret(caret.index, caret.affinity), right)
    }
    fn wrap_ranges(&self, line: &str) -> Arc<[Range<usize>]> {
        match self.wrap_width {
            Some(width) if width > 0.0 && !line.is_empty() => {
                let ranges = wrap_line_ranges(line, self.size_dp, width);
                if ranges.is_empty() {
                    whole_line(line.len())
                } else {
                    ranges
                }
            }
            _ => whole_line(line.len()),
        }
    }
}

/// Monospaced metric without fonts: each grapheme measures `advance`, visual
/// order = logical order; with `wrap_columns` it wraps every so many graphemes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FixedAdvance {
    /// Fixed advance of each grapheme, in dp.
    pub advance: f32,
    /// Number of graphemes per visual line, or `None` for no wrapping.
    pub wrap_columns: Option<usize>,
}

impl FixedAdvance {
    /// Creates a fixed-advance layout without line wrapping.
    pub fn new(advance: f32) -> Self {
        Self {
            advance,
            wrap_columns: None,
        }
    }
    /// Creates a fixed-advance layout that wraps every `columns` graphemes.
    pub fn wrapping(advance: f32, columns: usize) -> Self {
        Self {
            advance,
            wrap_columns: Some(columns.max(1)),
        }
    }
}

impl LineLayout for FixedAdvance {
    fn caret(&self, line: &str, col: usize, affinity: CaretAffinity) -> TextCaret {
        let col = col.min(grapheme_len(line));
        TextCaret {
            index: col,
            affinity,
            x: col as f32 * self.advance,
        }
    }
    fn hit_test(&self, line: &str, x: f32) -> TextCaret {
        let count = grapheme_len(line);
        let col = if self.advance > 0.0 {
            ((x / self.advance).round().max(0.0) as usize).min(count)
        } else {
            0
        };
        self.caret(line, col, CaretAffinity::Leading)
    }
    fn visual_neighbor(&self, line: &str, caret: TextCaret, right: bool) -> TextCaret {
        let count = grapheme_len(line);
        let col = if right {
            (caret.index + 1).min(count)
        } else {
            caret.index.saturating_sub(1)
        };
        self.caret(line, col, CaretAffinity::Leading)
    }
    fn wrap_ranges(&self, line: &str) -> Arc<[Range<usize>]> {
        let Some(columns) = self.wrap_columns else {
            return whole_line(line.len());
        };
        let starts: Vec<usize> = line
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .step_by(columns)
            .collect();
        if starts.is_empty() {
            return whole_line(0);
        }
        let ranges: Vec<Range<usize>> = starts
            .iter()
            .enumerate()
            .map(|(k, &s)| s..starts.get(k + 1).copied().unwrap_or(line.len()))
            .collect();
        Arc::from(ranges)
    }
}
