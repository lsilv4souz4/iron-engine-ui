//! Text selection in the shown rows: panes, positions, the selection range
//! and the word around a point (long press).
//! Split out of `diff_view.rs`; every public item keeps its
//! `iron_components::widgets::diff_view` path.

/// Which text of a row a selection reads: the only one (inline), or the old
/// or the new version (side by side).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pane {
    Inline,
    Old,
    New,
}

/// A point in the shown text: a row and a byte offset in its line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TextPos {
    pub(super) row: usize,
    pub(super) byte: usize,
}

/// Text selected by the user, inside one pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Selection {
    pub(super) pane: Pane,
    pub(super) anchor: TextPos,
    pub(super) focus: TextPos,
}

impl Selection {
    pub(super) fn ordered(&self) -> (TextPos, TextPos) {
        (self.anchor.min(self.focus), self.anchor.max(self.focus))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }
}

/// The word (or the single other character) around `byte` in `text`.
pub(super) fn word_at(text: &str, byte: usize) -> std::ops::Range<usize> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let byte = byte.min(text.len());
    let at = text
        .get(byte..)
        .and_then(|t| t.chars().next())
        .map(|c| (byte, c))
        .or_else(|| text.get(..byte).and_then(|h| h.char_indices().next_back()));
    let Some((start, c)) = at else {
        return byte..byte;
    };
    if !is_word(c) {
        return start..start + c.len_utf8();
    }
    let from = text
        .get(..start)
        .unwrap_or_default()
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(start, |(i, _)| i);
    let to = text
        .get(start..)
        .unwrap_or_default()
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(text.len(), |(i, _)| start + i);
    from..to
}
