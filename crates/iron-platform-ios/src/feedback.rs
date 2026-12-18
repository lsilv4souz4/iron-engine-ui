//! Haptics through the UIKit feedback generators (selection, impact and
//! notification). They obey the system's haptics setting and do nothing on a
//! device with no Taptic Engine. UIKit only accepts the calls on the main
//! thread; from another thread, a `Failed` error.
//!
//! Interface sounds stay `Unsupported`: the system sounds belong to
//! AudioToolbox, which this crate does not link.

use crate::IosPlatform;
use iron_platform::{Feedback, FeedbackKind, OsFamily, PlatformResult};

/// The UIKit generator that plays a kind, with its raw argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Generator {
    /// `UISelectionFeedbackGenerator.selectionChanged`.
    Selection,
    /// `UIImpactFeedbackGenerator` with a `UIImpactFeedbackStyle`.
    Impact(isize),
    /// `UINotificationFeedbackGenerator` with a `UINotificationFeedbackType`.
    Notification(isize),
}

/// `UIImpactFeedbackStyle.light`.
const IMPACT_LIGHT: isize = 0;
/// `UIImpactFeedbackStyle.medium`.
const IMPACT_MEDIUM: isize = 1;
/// `UINotificationFeedbackType.success`.
const NOTIFICATION_SUCCESS: isize = 0;
/// `UINotificationFeedbackType.warning`.
const NOTIFICATION_WARNING: isize = 1;
/// `UINotificationFeedbackType.error`.
const NOTIFICATION_ERROR: isize = 2;

/// The generator of `kind`. Only styles that exist since iOS 10 are used.
pub(crate) fn generator(kind: FeedbackKind) -> Generator {
    match kind {
        FeedbackKind::Selection => Generator::Selection,
        FeedbackKind::Tap | FeedbackKind::Toggle | FeedbackKind::Drop | FeedbackKind::Limit => {
            Generator::Impact(IMPACT_LIGHT)
        }
        FeedbackKind::LongPress | FeedbackKind::DragStart => Generator::Impact(IMPACT_MEDIUM),
        FeedbackKind::Success => Generator::Notification(NOTIFICATION_SUCCESS),
        FeedbackKind::Warning => Generator::Notification(NOTIFICATION_WARNING),
        FeedbackKind::Error => Generator::Notification(NOTIFICATION_ERROR),
    }
}

impl Feedback for IosPlatform {
    fn feedback_platform(&self) -> &'static str {
        OsFamily::Ios.name()
    }

    fn supports_haptics(&self) -> bool {
        cfg!(target_os = "ios")
    }

    fn haptic(&self, kind: FeedbackKind) -> PlatformResult<()> {
        haptic_native(generator(kind))
    }
}

#[cfg(not(target_os = "ios"))]
fn haptic_native(_generator: Generator) -> PlatformResult<()> {
    Err(crate::off_ios("haptics"))
}

#[cfg(target_os = "ios")]
fn haptic_native(generator: Generator) -> PlatformResult<()> {
    crate::native::uikit::haptic(generator)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcomes_use_the_notification_generator_and_selection_its_own() {
        assert_eq!(generator(FeedbackKind::Success), Generator::Notification(0));
        assert_eq!(generator(FeedbackKind::Warning), Generator::Notification(1));
        assert_eq!(generator(FeedbackKind::Error), Generator::Notification(2));
        assert_eq!(generator(FeedbackKind::Selection), Generator::Selection);
        assert_eq!(generator(FeedbackKind::Tap), Generator::Impact(0));
        assert_eq!(generator(FeedbackKind::LongPress), Generator::Impact(1));
    }

    #[test]
    fn every_raw_value_is_one_uikit_defines() {
        for kind in FeedbackKind::ALL {
            match generator(kind) {
                Generator::Selection => {}
                Generator::Impact(style) => assert!((0..=2).contains(&style), "{kind:?}"),
                Generator::Notification(value) => assert!((0..=2).contains(&value), "{kind:?}"),
            }
        }
    }

    #[test]
    fn sounds_are_an_honest_empty() {
        assert!(!IosPlatform.supports_sounds());
        assert!(IosPlatform
            .sound(FeedbackKind::Tap)
            .is_err_and(|e| e.is_unsupported()));
    }

    #[cfg(not(target_os = "ios"))]
    #[test]
    fn off_ios_haptics_answer_unsupported() {
        assert!(!IosPlatform.is_supported());
        assert!(IosPlatform
            .haptic(FeedbackKind::Tap)
            .is_err_and(|e| e.is_unsupported()));
    }
}
