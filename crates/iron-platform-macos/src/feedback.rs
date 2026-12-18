//! Interface sounds through `NSBeep`, the user's alert sound, for the kinds
//! that ask for attention. Haptics stay `Unsupported`: a Mac has no general
//! actuator.

use crate::MacPlatform;
use iron_platform::{Feedback, FeedbackKind, OsFamily, PlatformError, PlatformResult};

/// Whether `kind` plays the alert sound: only a warning and an error do.
pub(crate) fn plays_alert(kind: FeedbackKind) -> bool {
    matches!(kind, FeedbackKind::Warning | FeedbackKind::Error)
}

impl Feedback for MacPlatform {
    fn feedback_platform(&self) -> &'static str {
        OsFamily::MacOs.name()
    }

    fn supports_sounds(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn sound(&self, kind: FeedbackKind) -> PlatformResult<()> {
        if !plays_alert(kind) {
            return Err(PlatformError::unsupported(
                "interface sound for this kind",
                OsFamily::MacOs.name(),
            ));
        }
        #[cfg(target_os = "macos")]
        {
            crate::native::workspace::alert_sound();
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(PlatformError::unsupported(
                "interface sounds",
                OsFamily::MacOs.name(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_warnings_and_errors_play_the_alert_sound() {
        for kind in FeedbackKind::ALL {
            assert_eq!(
                plays_alert(kind),
                matches!(kind, FeedbackKind::Warning | FeedbackKind::Error),
                "{kind:?}"
            );
        }
        assert!(MacPlatform
            .sound(FeedbackKind::Tap)
            .is_err_and(|e| e.is_unsupported()));
    }

    #[test]
    fn haptics_are_an_honest_empty() {
        assert!(!MacPlatform.supports_haptics());
        assert!(MacPlatform
            .haptic(FeedbackKind::Tap)
            .is_err_and(|e| e.is_unsupported()));
        assert_eq!(MacPlatform.supports_sounds(), cfg!(target_os = "macos"));
    }
}
