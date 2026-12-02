//! Row colors: added/removed containers, changed-word tones and the
//! contrast check against the syntax palette.
//! Split out of `diff_view.rs`; every public item keeps its
//! `iron_components::widgets::diff_view` path.

use super::*;

/// Colors of the change rows, from the scheme.
#[derive(Debug, Clone, Copy)]
pub(super) struct DiffColors {
    pub(super) added: Argb,
    pub(super) added_strong: Argb,
    pub(super) on_added: Argb,
    pub(super) removed: Argb,
    pub(super) removed_strong: Argb,
    pub(super) on_removed: Argb,
}

impl DiffColors {
    pub(super) fn of(s: &DynamicScheme) -> Self {
        let chroma = Hct::from_argb(s.tertiary).chroma().max(ADDED_MIN_CHROMA);
        let green = |tone: f64| Hct::from_hct(ADDED_HUE, chroma, tone).argb();
        let error = Hct::from_argb(s.error);
        let red = |tone: f64| Hct::from_hct(error.hue(), error.chroma(), tone).argb();
        if s.is_dark {
            Self {
                added: green(25.0),
                added_strong: green(40.0),
                on_added: green(90.0),
                removed: s.error_container,
                removed_strong: red(40.0),
                on_removed: s.on_error_container,
            }
        } else {
            Self {
                added: green(92.0),
                added_strong: green(80.0),
                on_added: green(10.0),
                removed: s.error_container,
                removed_strong: red(80.0),
                on_removed: s.on_error_container,
            }
        }
    }

    /// Background, word background and readable text of a line kind.
    pub(super) fn of_kind(&self, kind: DiffKind) -> Option<(Argb, Argb, Argb)> {
        match kind {
            DiffKind::Insert => Some((self.added, self.added_strong, self.on_added)),
            DiffKind::Delete => Some((self.removed, self.removed_strong, self.on_removed)),
            DiffKind::Equal => None,
        }
    }
}

/// `preferred` when it reaches [`MIN_CONTRAST`] on `background`, else `fallback`.
pub(super) fn readable(background: Argb, preferred: Argb, fallback: Argb) -> Argb {
    if contrast_ratio(background, preferred).is_some_and(|r| r >= MIN_CONTRAST) {
        preferred
    } else {
        fallback
    }
}
