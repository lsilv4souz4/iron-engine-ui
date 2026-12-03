//! Constants, layout cache and helper functions of the document editor.

use super::*;

pub(super) type Wake = Arc<dyn Fn() + Send + Sync>;
pub(super) type ChangeHandler = Box<dyn FnMut(&DocumentModel)>;

/// Inner margin of the content.
pub(super) const PAD: f32 = 12.0;
/// Space after each paragraph.
pub(super) const GAP: f32 = 4.0;
/// Width of the scrollbar.
pub(super) const SCROLLBAR: f32 = 8.0;
/// Layout width without line wrapping.
pub(super) const NOWRAP_WIDTH: f32 = 100_000.0;
/// Maximum number of layouts kept before discarding the distant ones.
pub(super) const MAX_LIVE_LAYOUTS: usize = 2048;

#[derive(Default)]
pub(super) struct Cache {
    pub(super) width: f32,
    pub(super) metrics: UiMetrics,
    pub(super) rtl: bool,
    pub(super) layouts: Vec<Option<Rc<RichLayout>>>,
    pub(super) heights: HeightIndex,
    pub(super) live: usize,
    /// Paragraphs laid out since creation (virtual scrolling metric).
    pub(super) laid_out: u64,
    /// The layout a paragraph had before its last edits (index and
    /// layout), so the next layout of it rebuilds only the lines near the
    /// edit instead of the whole paragraph.
    pub(super) edited: Option<(usize, Rc<RichLayout>)>,
}

pub(super) fn rect(bounds: [f32; 4], clip: LayoutRect, color: [f32; 4]) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds,
        clip_bounds: clip.to_array(),
        bg_color: color,
        ..Default::default()
    }
}

pub(super) fn order(a: RichPos, b: RichPos) -> (RichPos, RichPos) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

pub(super) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether a grapheme cluster belongs to a word. A combining mark (such as
/// U+0301) has no word class of its own: it follows the grapheme's first
/// character, so a word step never stops between a letter and its accent.
pub(super) fn is_word_grapheme(grapheme: &str) -> bool {
    grapheme.chars().next().is_some_and(is_word)
}

/// Byte range of the word around `offset` in `text`, by grapheme clusters, so
/// a double click never splits a letter from its combining accent.
pub(super) fn word_range(text: &str, offset: usize) -> (usize, usize) {
    let mut start = 0;
    let mut spans = Vec::new();
    for g in iron_engine_core::text::grapheme_clusters(text) {
        spans.push((start, start + g.len(), is_word_grapheme(g)));
        start += g.len();
    }
    let (mut s, mut e) = (offset, offset);
    for &(gs, _, word) in spans.iter().rev().filter(|g| g.1 <= offset) {
        if !word {
            break;
        }
        s = gs;
    }
    for &(_, ge, word) in spans.iter().filter(|g| g.0 >= offset) {
        if !word {
            break;
        }
        e = ge;
    }
    (s, e)
}
