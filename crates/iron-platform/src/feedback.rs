//! Feedback contract: haptics and interface sounds.
//!
//! The interface only says *what happened* ([`FeedbackKind`]); each platform
//! decides how that feels and sounds with its own vocabulary (an impact
//! generator on iOS, a haptic constant on Android, a vibration pattern in the
//! browser, the system's alert sound on a desktop). A platform with no
//! actuator answers [`PlatformError::Unsupported`]: nothing fakes success.
//!
//! The two channels are separate ([`Feedback::haptic`] and
//! [`Feedback::sound`]) because the app and the user switch them
//! separately. Where the system has its own setting for touch feedback or
//! touch sounds, the implementation goes through the API that obeys it.

use crate::{PlatformError, PlatformResult};

/// What happened in the interface, in the interface's own terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeedbackKind {
    /// A control was activated (button, link, list item).
    Tap,
    /// The selection moved to another value (picker wheel, slider step,
    /// segmented button, tab).
    Selection,
    /// A two-state control changed (switch, checkbox, toggle button).
    Toggle,
    /// A long press was recognized.
    LongPress,
    /// A task finished well.
    Success,
    /// Something needs attention.
    Warning,
    /// A task failed or an input was refused.
    Error,
    /// A drag picked something up.
    DragStart,
    /// A drag let go over a target that took it.
    Drop,
    /// A value or a scroll reached its limit.
    Limit,
}

impl FeedbackKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 10] = [
        Self::Tap,
        Self::Selection,
        Self::Toggle,
        Self::LongPress,
        Self::Success,
        Self::Warning,
        Self::Error,
        Self::DragStart,
        Self::Drop,
        Self::Limit,
    ];

    /// Stable lowercase name, for logs and messages.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tap => "tap",
            Self::Selection => "selection",
            Self::Toggle => "toggle",
            Self::LongPress => "long_press",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Error => "error",
            Self::DragStart => "drag_start",
            Self::Drop => "drop",
            Self::Limit => "limit",
        }
    }
}

/// Haptics and interface sounds of the system.
pub trait Feedback: Send + Sync {
    /// Platform name written in the `Unsupported` errors of the default
    /// methods of this trait.
    fn feedback_platform(&self) -> &'static str {
        "this platform"
    }

    /// `true` when [`haptic`](Self::haptic) can reach an actuator on this
    /// platform. The device may still have none, or the user may have turned
    /// touch feedback off in the system: then the call succeeds and nothing
    /// is felt.
    fn supports_haptics(&self) -> bool {
        false
    }

    /// `true` when [`sound`](Self::sound) plays something for at least one
    /// kind on this platform.
    fn supports_sounds(&self) -> bool {
        false
    }

    /// `true` when either channel is supported.
    fn is_supported(&self) -> bool {
        self.supports_haptics() || self.supports_sounds()
    }

    /// Plays the haptic of `kind`. Returns at once: it never waits for the
    /// actuator. The default returns [`PlatformError::Unsupported`].
    fn haptic(&self, kind: FeedbackKind) -> PlatformResult<()> {
        let _ = kind;
        Err(PlatformError::unsupported(
            "haptics",
            self.feedback_platform(),
        ))
    }

    /// Plays the system sound of `kind`. Returns at once. A platform that has
    /// a sound for some kinds only answers [`PlatformError::Unsupported`] for
    /// the others, as the default does for all.
    fn sound(&self, kind: FeedbackKind) -> PlatformResult<()> {
        let _ = kind;
        Err(PlatformError::unsupported(
            "interface sounds",
            self.feedback_platform(),
        ))
    }

    /// Both channels for `kind`: `Ok` when at least one played. An
    /// unsupported channel is not an error while the other plays; with
    /// neither, the haptic's error is returned.
    fn perform(&self, kind: FeedbackKind) -> PlatformResult<()> {
        let haptic = self.haptic(kind);
        let sound = self.sound(kind);
        match (haptic, sound) {
            (Ok(()), _) | (_, Ok(())) => Ok(()),
            (Err(error), Err(_)) => Err(error),
        }
    }
}

/// A feedback service with no actuator: every call answers
/// [`PlatformError::Unsupported`] naming `platform`.
#[derive(Debug, Clone, Copy)]
pub struct UnsupportedFeedback {
    platform: &'static str,
}

impl UnsupportedFeedback {
    /// Creates the service for the platform named `platform`.
    pub const fn new(platform: &'static str) -> Self {
        Self { platform }
    }
}

impl Feedback for UnsupportedFeedback {
    fn feedback_platform(&self) -> &'static str {
        self.platform
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn kinds_have_unique_names_and_a_complete_list() {
        let names: HashSet<_> = FeedbackKind::ALL.iter().map(|k| k.name()).collect();
        assert_eq!(names.len(), FeedbackKind::ALL.len());
        assert_eq!(FeedbackKind::LongPress.name(), "long_press");
    }

    #[test]
    fn a_service_with_no_actuator_is_honest() {
        let none = UnsupportedFeedback::new("test");
        assert!(!none.is_supported());
        for kind in FeedbackKind::ALL {
            for result in [none.haptic(kind), none.sound(kind), none.perform(kind)] {
                assert!(
                    matches!(
                        result,
                        Err(PlatformError::Unsupported {
                            platform: "test",
                            ..
                        })
                    ),
                    "{kind:?}"
                );
            }
        }
    }

    #[test]
    fn perform_succeeds_when_one_channel_plays() {
        struct OnlySound;
        impl Feedback for OnlySound {
            fn supports_sounds(&self) -> bool {
                true
            }
            fn sound(&self, kind: FeedbackKind) -> PlatformResult<()> {
                match kind {
                    FeedbackKind::Error => Ok(()),
                    _ => Err(PlatformError::unsupported("interface sounds", "test")),
                }
            }
        }
        assert!(OnlySound.is_supported());
        assert!(OnlySound.perform(FeedbackKind::Error).is_ok());
        assert!(OnlySound
            .perform(FeedbackKind::Tap)
            .is_err_and(|e| e.is_unsupported()));
    }
}
