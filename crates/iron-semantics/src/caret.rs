//! Caret affinity. The core re-exports it.

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
/// Which side of a grapheme boundary a caret sits on.
pub enum CaretAffinity {
    #[default]
    /// Caret on the leading edge of the grapheme.
    Leading,
    /// Caret on the trailing edge of the grapheme.
    Trailing,
}
