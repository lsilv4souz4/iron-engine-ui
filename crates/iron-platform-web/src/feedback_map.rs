//! How each [`FeedbackKind`] becomes a `navigator.vibrate` pattern. Pure
//! data, compiled on every target so the table is tested on the desktop.

use iron_platform::FeedbackKind;

/// The vibration pattern of `kind`, in milliseconds: vibrate, pause,
/// vibrate... as `navigator.vibrate` takes it. Short on purpose: a phone's
/// motor only approximates a tick, and a long buzz reads as an alert.
pub fn vibration_pattern(kind: FeedbackKind) -> &'static [u32] {
    match kind {
        FeedbackKind::Selection => &[5],
        FeedbackKind::Limit => &[8],
        FeedbackKind::Tap => &[10],
        FeedbackKind::Toggle => &[12],
        FeedbackKind::DragStart => &[15],
        FeedbackKind::Drop => &[18],
        FeedbackKind::LongPress => &[20],
        FeedbackKind::Success => &[10, 60, 20],
        FeedbackKind::Warning => &[20, 80, 20],
        FeedbackKind::Error => &[30, 60, 30, 60, 30],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_starts_and_ends_vibrating_and_stays_short() {
        for kind in FeedbackKind::ALL {
            let pattern = vibration_pattern(kind);
            assert_eq!(pattern.len() % 2, 1, "{kind:?} ends on a pause");
            assert!(pattern.iter().all(|ms| (1..=100).contains(ms)), "{kind:?}");
            assert!(pattern.iter().sum::<u32>() <= 250, "{kind:?} is too long");
        }
    }

    #[test]
    fn outcomes_are_told_apart_by_their_rhythm() {
        let pulses = |kind| vibration_pattern(kind).len().div_ceil(2);
        assert_eq!(pulses(FeedbackKind::Tap), 1);
        assert_eq!(pulses(FeedbackKind::Success), 2);
        assert_eq!(pulses(FeedbackKind::Warning), 2);
        assert_eq!(pulses(FeedbackKind::Error), 3);
        assert_ne!(
            vibration_pattern(FeedbackKind::Success),
            vibration_pattern(FeedbackKind::Warning)
        );
    }
}
