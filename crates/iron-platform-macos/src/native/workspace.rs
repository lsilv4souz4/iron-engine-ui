//! `NSWorkspace`: open a URL in the default application; the alert sound.

use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

/// `false` when the URL does not form an `NSURL` or the system refuses.
pub(crate) fn open_url(url: &str) -> bool {
    NSURL::URLWithString(&NSString::from_str(url))
        .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
}

/// Plays the user's alert sound (`NSBeep`), at the alert volume of the
/// system settings. Returns at once.
pub(crate) fn alert_sound() {
    // SAFETY: `NSBeep` takes no arguments and may be called from any thread.
    #[allow(unused_unsafe)]
    unsafe {
        objc2_app_kit::NSBeep();
    }
}
