//! When the semantic tree published last is still the tree.
//!
//! One rule for every window (it was once in the main window only, and the
//! secondary windows kept rebuilding and publishing the whole tree on every
//! frame while an assistive technology listened): a frame the paint cache
//! skipped changed nothing the tree is built from (no mark, layout reused,
//! same boxes), so with the same focus and nothing else new the tree is
//! neither rebuilt nor published again.

use iron_engine_core::core::widget::WidgetId;

/// Per window: the focus of the tree published last (`None` while nothing
/// listened, or before the first publication).
#[derive(Debug, Default)]
pub(crate) struct SemanticsReuse {
    published_focus: Option<Option<WidgetId>>,
}

/// What one frame of a window knows about its semantic tree.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SemanticsFrame {
    /// Someone listens (assistive technology, MCP, page host).
    pub listening: bool,
    /// The paint cache skipped this whole frame.
    pub frame_skipped: bool,
    /// Something the tree shows changed without a mark (an announcement,
    /// the inspector).
    pub other_change: bool,
    /// The focused widget now.
    pub focus: Option<WidgetId>,
}

impl SemanticsReuse {
    /// `true` when the tree published last is still the tree: skip the
    /// rebuild and the publication. Records the frame either way.
    pub(crate) fn unchanged(&mut self, frame: SemanticsFrame) -> bool {
        let unchanged = frame.listening
            && frame.frame_skipped
            && !frame.other_change
            && self.published_focus == Some(frame.focus);
        self.published_focus = frame.listening.then_some(frame.focus);
        unchanged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(listening: bool, frame_skipped: bool, focus: Option<WidgetId>) -> SemanticsFrame {
        SemanticsFrame {
            listening,
            frame_skipped,
            other_change: false,
            focus,
        }
    }

    #[test]
    fn a_skipped_frame_reuses_the_tree_only_after_a_publication_with_the_same_focus() {
        let mut reuse = SemanticsReuse::default();
        let a = Some(WidgetId::next());
        assert!(
            !reuse.unchanged(frame(true, true, a)),
            "nothing published yet"
        );
        assert!(reuse.unchanged(frame(true, true, a)));
        assert!(!reuse.unchanged(frame(true, false, a)), "a painted frame");
        assert!(reuse.unchanged(frame(true, true, a)));
        assert!(!reuse.unchanged(frame(true, true, None)), "focus moved");
        assert!(reuse.unchanged(frame(true, true, None)));
        assert!(
            !reuse.unchanged(SemanticsFrame {
                other_change: true,
                ..frame(true, true, None)
            }),
            "an announcement"
        );
        assert!(!reuse.unchanged(frame(false, true, None)), "nobody listens");
        assert!(
            !reuse.unchanged(frame(true, true, None)),
            "listening again: publish first"
        );
    }
}
