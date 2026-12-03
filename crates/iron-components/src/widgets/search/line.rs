//! Layout of one line of the search field (`SearchLayout`).

use super::*;

pub(super) struct SearchLayout {
    pub(super) style: TypeStyle,
}

impl SearchLayout {
    pub(super) fn widths(&self, line: &str) -> Vec<f32> {
        iron_engine_core::text::grapheme_clusters(line)
            .into_iter()
            .map(|c| styled_text_width(c, &self.style))
            .collect()
    }
}

impl LineLayout for SearchLayout {
    fn caret(&self, line: &str, col: usize, affinity: CaretAffinity) -> TextCaret {
        let widths = self.widths(line);
        let index = col.min(widths.len());
        TextCaret {
            index,
            affinity,
            x: widths.iter().take(index).sum(),
        }
    }

    fn hit_test(&self, line: &str, x: f32) -> TextCaret {
        let widths = self.widths(line);
        let mut acc = 0.0;
        let mut index = widths.len();
        for (i, w) in widths.iter().enumerate() {
            if x < acc + w * 0.5 {
                index = i;
                break;
            }
            acc += w;
        }
        self.caret(line, index, CaretAffinity::Leading)
    }

    fn visual_neighbor(&self, line: &str, caret: TextCaret, right: bool) -> TextCaret {
        let col = if right {
            caret.index + 1
        } else {
            caret.index.saturating_sub(1)
        };
        self.caret(line, col, CaretAffinity::Leading)
    }
}
