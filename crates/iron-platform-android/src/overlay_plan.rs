//! The pure half of the overlay: what to do with the results
//! of `AHardwareBuffer_lock` and `ASurfaceTransaction_create`. It has no NDK
//! call, so it runs in the host tests; `overlay.rs` only obeys it.

/// What the overlay does after one NDK step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Go on to the next step.
    Continue,
    /// Give up: return `Err(reason)`, release the buffer (and the control, if
    /// this call created it) and never show the buffer.
    Abort {
        reason: &'static str,
        /// The buffer is locked and must be unlocked before it is released.
        unlock: bool,
    },
}

/// The decision after `AHardwareBuffer_lock` (`status` 0 is success).
pub(crate) fn after_lock(status: i32, address_null: bool) -> Step {
    if status != 0 {
        return Step::Abort {
            reason: "present_pixels: AHardwareBuffer_lock",
            unlock: false,
        };
    }
    if address_null {
        return Step::Abort {
            reason: "present_pixels: AHardwareBuffer_lock gave no address",
            unlock: true,
        };
    }
    Step::Continue
}

/// The decision after `ASurfaceTransaction_create`.
pub(crate) fn after_transaction(transaction_null: bool) -> Step {
    if transaction_null {
        return Step::Abort {
            reason: "present_pixels: ASurfaceTransaction_create",
            unlock: false,
        };
    }
    Step::Continue
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_lock_never_shows_the_buffer() {
        assert_eq!(
            after_lock(-22, false),
            Step::Abort {
                reason: "present_pixels: AHardwareBuffer_lock",
                unlock: false
            }
        );
        // A failed lock with a stale address is still a failure.
        assert!(matches!(
            after_lock(1, true),
            Step::Abort { unlock: false, .. }
        ));
    }

    #[test]
    fn a_null_address_aborts_and_unlocks() {
        assert_eq!(
            after_lock(0, true),
            Step::Abort {
                reason: "present_pixels: AHardwareBuffer_lock gave no address",
                unlock: true
            }
        );
    }

    #[test]
    fn a_good_lock_goes_on() {
        assert_eq!(after_lock(0, false), Step::Continue);
    }

    #[test]
    fn a_null_transaction_aborts_without_unlock() {
        assert_eq!(
            after_transaction(true),
            Step::Abort {
                reason: "present_pixels: ASurfaceTransaction_create",
                unlock: false
            }
        );
        assert_eq!(after_transaction(false), Step::Continue);
    }
}
