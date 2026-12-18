//! # Feedback requests of the components
//!
//! A component only announces what the user just did; the host decides how
//! the platform renders it (see
//! [`iron_engine_core::core::feedback`]). This module is the one table of
//! which interface event is which
//! [`FeedbackKind`](iron_engine_core::core::feedback::FeedbackKind), so every
//! component of a family answers the same way:
//!
//! | What the user did | Helper | Kind |
//! |---|---|---|
//! | Activated a push control: button, icon button, FAB, split button, action chip, list item, menu item, accordion header | [`tap`] | `Tap` |
//! | Flipped a two-state control: switch, checkbox, toggle button, radio button, filter chip, selectable tile | [`toggle`] | `Toggle` |
//! | Moved a choice to another value: slider step, rating, segmented button, select option, tab, date or time wheel step, stepper step, number field step | [`selection`] | `Selection` |
//! | Asked for more than the control allows: a slider or number field already at its end, a text field already at its maximum length | [`limit`] | `Limit` |
//! | Left or submitted a field whose value just became invalid | [`error`] | `Error` |
//! | Held a press until it became a long press | [`long_press`] | `LongPress` |
//! | Was shown a status message: snackbar, notification, inline alert | [`status`] | `Success`, `Warning` or `Error` by severity; nothing for a neutral message |
//!
//! `DragStart` and `Drop` belong to the drag-and-drop gestures, not to this
//! table.
//!
//! Rules every caller keeps:
//!
//! - one request per user action: the call sits where the component runs its
//!   own activation, after the pointer and keyboard paths have met, never in
//!   both;
//! - nothing from a programmatic `set_*`, a builder or a bound source:
//!   those are not the user's hand;
//! - nothing while the component is disabled, read-only or loading (it does
//!   not activate then);
//! - nothing when the value did not change (a continuous slider drag asks
//!   once per step crossed, not per pixel).
//!
//! A request costs one push to a bounded queue; a component at rest asks for
//! nothing.

use iron_engine_core::core::feedback::{request_feedback, FeedbackKind};

/// A push control was activated.
#[inline]
pub fn tap() {
    request_feedback(FeedbackKind::Tap);
}

/// A two-state control was flipped by the user.
#[inline]
pub fn toggle() {
    request_feedback(FeedbackKind::Toggle);
}

/// The user moved a choice to another value.
#[inline]
pub fn selection() {
    request_feedback(FeedbackKind::Selection);
}

/// The user asked for more than the control allows.
#[inline]
pub fn limit() {
    request_feedback(FeedbackKind::Limit);
}

/// A value the user left or submitted just became invalid.
#[inline]
pub fn error() {
    request_feedback(FeedbackKind::Error);
}

/// A press was held until it became a long press.
#[inline]
pub fn long_press() {
    request_feedback(FeedbackKind::LongPress);
}

/// The weight of a status message, in the terms of this table. A component
/// maps its own severity type to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatusTone {
    /// Information with no outcome: asks for nothing.
    Neutral,
    /// A task finished well.
    Success,
    /// Something needs attention.
    Warning,
    /// A task failed.
    Error,
}

impl StatusTone {
    /// The feedback of a message with this tone; `None` for a neutral one.
    pub const fn kind(self) -> Option<FeedbackKind> {
        match self {
            Self::Neutral => None,
            Self::Success => Some(FeedbackKind::Success),
            Self::Warning => Some(FeedbackKind::Warning),
            Self::Error => Some(FeedbackKind::Error),
        }
    }
}

/// A status message with `tone` was shown to the user.
#[inline]
pub fn status(tone: StatusTone) {
    if let Some(kind) = tone.kind() {
        request_feedback(kind);
    }
}

/// A stepped value the user moved: [`selection`] when it changed, [`limit`]
/// when the user pushed against an end and it could not. `at_limit` is
/// whether the value sat at the end the user pushed towards.
#[inline]
pub fn stepped(changed: bool, at_limit: bool) {
    if changed {
        selection();
    } else if at_limit {
        limit();
    }
}

/// The result of a validation the user triggered by leaving or submitting a
/// field: [`error`] when the value turned invalid with it.
#[inline]
pub fn validated(was_invalid: bool, is_invalid: bool) {
    if is_invalid && !was_invalid {
        error();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::feedback::take_feedback_requests;

    #[test]
    fn each_helper_asks_for_its_kind_once() {
        let _ = take_feedback_requests();
        tap();
        toggle();
        selection();
        limit();
        error();
        long_press();
        assert_eq!(
            take_feedback_requests(),
            vec![
                FeedbackKind::Tap,
                FeedbackKind::Toggle,
                FeedbackKind::Selection,
                FeedbackKind::Limit,
                FeedbackKind::Error,
                FeedbackKind::LongPress,
            ]
        );
    }

    #[test]
    fn a_neutral_status_asks_for_nothing() {
        let _ = take_feedback_requests();
        status(StatusTone::Neutral);
        assert!(take_feedback_requests().is_empty());
        status(StatusTone::Success);
        status(StatusTone::Warning);
        status(StatusTone::Error);
        assert_eq!(
            take_feedback_requests(),
            vec![
                FeedbackKind::Success,
                FeedbackKind::Warning,
                FeedbackKind::Error
            ]
        );
    }

    #[test]
    fn a_step_is_a_selection_and_a_refused_one_a_limit() {
        let _ = take_feedback_requests();
        stepped(true, true);
        stepped(false, true);
        stepped(false, false);
        assert_eq!(
            take_feedback_requests(),
            vec![FeedbackKind::Selection, FeedbackKind::Limit]
        );
    }

    #[test]
    fn only_turning_invalid_is_an_error() {
        let _ = take_feedback_requests();
        validated(false, false);
        validated(true, true);
        validated(true, false);
        assert!(take_feedback_requests().is_empty());
        validated(false, true);
        assert_eq!(take_feedback_requests(), vec![FeedbackKind::Error]);
    }
}
