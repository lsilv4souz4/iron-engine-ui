//! Clipboard through `UIPasteboard.generalPasteboard`, plain text
//! only. From iOS 16 onwards the system may ask the user to allow
//! pasting on the first read; if denied, the reading comes back empty.

use crate::IosPlatform;
use iron_platform::{Clipboard, PlatformResult};

impl Clipboard for IosPlatform {
    fn clipboard_platform(&self) -> &'static str {
        "ios"
    }

    fn get_text(&self) -> PlatformResult<String> {
        get_native()
    }

    fn set_text(&self, text: &str) -> PlatformResult<()> {
        set_native(text)
    }
}

#[cfg(not(target_os = "ios"))]
fn get_native() -> PlatformResult<String> {
    Err(crate::off_ios("clipboard"))
}

#[cfg(not(target_os = "ios"))]
fn set_native(_text: &str) -> PlatformResult<()> {
    Err(crate::off_ios("clipboard"))
}

#[cfg(target_os = "ios")]
fn get_native() -> PlatformResult<String> {
    Ok(crate::native::uikit::pasteboard_text().unwrap_or_default())
}

#[cfg(target_os = "ios")]
fn set_native(text: &str) -> PlatformResult<()> {
    crate::native::uikit::set_pasteboard_text(text);
    Ok(())
}
