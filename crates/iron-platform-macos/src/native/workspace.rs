//! `NSWorkspace`: open a URL in the default application.

use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

/// `false` when the URL does not form an `NSURL` or the system refuses.
pub(crate) fn open_url(url: &str) -> bool {
    NSURL::URLWithString(&NSString::from_str(url))
        .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
}
