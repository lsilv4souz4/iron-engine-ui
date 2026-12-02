//! Picks the backend crate of the build target. Each target compiles only
//! its own crate (see `Cargo.toml`); this module holds no `unsafe`.

use iron_webview_core::{Backend, Sink, WebViewError, WebViewPolicy};

#[cfg(target_os = "windows")]
use iron_webview_windows as platform;

#[cfg(target_arch = "wasm32")]
use iron_webview_web as platform;

#[cfg(target_os = "linux")]
use iron_webview_linux as platform;

#[cfg(target_os = "macos")]
use iron_webview_macos as platform;

#[cfg(any(
    target_os = "windows",
    target_arch = "wasm32",
    target_os = "linux",
    target_os = "macos"
))]
pub(crate) const SUPPORTED: bool = platform::SUPPORTED;
#[cfg(not(any(
    target_os = "windows",
    target_arch = "wasm32",
    target_os = "linux",
    target_os = "macos"
)))]
pub(crate) const SUPPORTED: bool = false;

/// Mode 2: a page inside `parent` (HWND on Windows, X11 window id on X11,
/// content NSView on macOS; ignored on the web).
pub(crate) fn create_embedded(
    sink: Sink,
    policy: &WebViewPolicy,
    parent: Option<isize>,
) -> Result<Box<dyn Backend>, WebViewError> {
    #[cfg(any(
        target_os = "windows",
        target_arch = "wasm32",
        target_os = "linux",
        target_os = "macos"
    ))]
    {
        platform::create_embedded(sink, policy, parent)
    }
    #[cfg(not(any(
        target_os = "windows",
        target_arch = "wasm32",
        target_os = "linux",
        target_os = "macos"
    )))]
    {
        let _ = (sink, policy, parent);
        Err(WebViewError::Unsupported)
    }
}

/// Mode 1: an OS window with only the page.
pub(crate) fn create_window(
    sink: Sink,
    policy: &WebViewPolicy,
    title: &str,
    width: u32,
    height: u32,
) -> Result<Box<dyn Backend>, WebViewError> {
    #[cfg(any(
        target_os = "windows",
        target_arch = "wasm32",
        target_os = "linux",
        target_os = "macos"
    ))]
    {
        platform::create_window(sink, policy, title, width, height)
    }
    #[cfg(not(any(
        target_os = "windows",
        target_arch = "wasm32",
        target_os = "linux",
        target_os = "macos"
    )))]
    {
        let _ = (sink, policy, title, width, height);
        Err(WebViewError::Unsupported)
    }
}
