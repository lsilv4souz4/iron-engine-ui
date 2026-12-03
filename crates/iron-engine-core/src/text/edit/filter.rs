//! Input filter: request, verdict and `InputFilter` (mask, characters and number).

use super::*;

// ----------------------------------------------------------------------------
// Filtro de entrada
// ----------------------------------------------------------------------------

/// Request to the filter: the text before, the proposed text and the proposed cursor
/// (flat index in graphemes of `proposed`).
#[derive(Debug, Clone, Copy)]
pub struct FilterRequest<'a> {
    /// Text before the edit.
    pub previous: &'a str,
    /// Text proposed by the edit.
    pub proposed: &'a str,
    /// Proposed cursor position, in graphemes of `proposed`.
    pub caret: usize,
}

/// Filter decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterVerdict {
    /// Accepts the edit as proposed.
    Accept,
    /// Rejects the edit; the text does not change.
    Reject,
    /// Accepts, replacing the text and the cursor (flat index in graphemes).
    Replace {
        /// Text that replaces the proposed one.
        text: String,
        /// Cursor to use after the replacement.
        caret: usize,
    },
}

/// Input filter applied to every text edit (typing, paste,
/// delete, `SetText`). Cloning shares the function.
#[derive(Clone)]
pub struct InputFilter(Rc<dyn Fn(&FilterRequest<'_>) -> FilterVerdict>);

impl std::fmt::Debug for InputFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InputFilter(..)")
    }
}

impl PartialEq for InputFilter {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl InputFilter {
    /// Creates a filter from a function that decides each edit.
    pub fn new(f: impl Fn(&FilterRequest<'_>) -> FilterVerdict + 'static) -> Self {
        Self(Rc::new(f))
    }

    /// Decides on a request.
    pub fn check(&self, request: &FilterRequest<'_>) -> FilterVerdict {
        (self.0)(request)
    }

    /// Only accepts characters for which `allow` is true.
    pub fn chars(allow: impl Fn(char) -> bool + 'static) -> Self {
        Self::new(move |r| {
            if r.proposed.chars().all(|c| c == '\n' || allow(c)) {
                FilterVerdict::Accept
            } else {
                FilterVerdict::Reject
            }
        })
    }

    /// Reformats by the mask: the text becomes `display` and the cursor stays after
    /// the same number of typed characters.
    pub fn mask(mask: crate::locale::Mask) -> Self {
        Self::new(move |r| {
            let masked = mask.apply(r.proposed);
            let prefix: String = r.proposed.graphemes(true).take(r.caret).collect();
            let raw_before = mask.apply(&prefix).raw.chars().count();
            let caret = masked.display_caret(raw_before);
            FilterVerdict::Replace {
                text: masked.display,
                caret,
            }
        })
    }

    /// Only accepts text that can be a number being formed in the given format:
    /// digits, separators, signs and the prefix and suffix characters.
    pub fn number(format: crate::locale::NumberFormat) -> Self {
        Self::new(move |r| {
            let ok = r.proposed.chars().all(|c| {
                c.is_ascii_digit()
                    || c == format.symbols.decimal
                    || Some(c) == format.symbols.group
                    || matches!(c, '-' | '−' | '+' | '(' | ')' | ' ' | '\u{a0}' | '\u{202f}')
                    || format.prefix.contains(c)
                    || format.suffix.contains(c)
            });
            if ok {
                FilterVerdict::Accept
            } else {
                FilterVerdict::Reject
            }
        })
    }
}
