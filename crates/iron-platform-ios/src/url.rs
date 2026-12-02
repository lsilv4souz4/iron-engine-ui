//! Opens URLs through `UIApplication.openURL:options:completionHandler:`,
//! for a URL the trait validated. UIKit only accepts the call on the
//! main thread; from another thread, a `Failed` error.

use crate::IosPlatform;
use iron_platform::{PlatformResult, UrlOpener};

impl UrlOpener for IosPlatform {
    fn open_validated(&self, url: &str) -> PlatformResult<()> {
        open_native(url)
    }
}

#[cfg(not(target_os = "ios"))]
fn open_native(_url: &str) -> PlatformResult<()> {
    Err(crate::off_ios("open URL"))
}

#[cfg(target_os = "ios")]
fn open_native(url: &str) -> PlatformResult<()> {
    crate::native::uikit::open_url(url)
}
