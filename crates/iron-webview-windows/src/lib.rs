//! # iron-webview-windows
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `iron-webview-core` (web view contracts), `iron-engine-runtime`
//! (reentrancy guard).
//!
//! WebView2 backend of the Iron Engine UI WebViews. It is the only WebView
//! crate on Windows with `unsafe` (FFI with WebView2), isolated in
//! `webview2.rs` and documented block by block.
//!
//! Outside Windows the crate compiles empty and answers
//! [`WebViewError::Unsupported`], so the whole workspace keeps compiling on any
//! machine. It is picked by the `iron-webview` facade.

use iron_webview_core::{Backend, Sink, WebViewError, WebViewPolicy};

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod webview2;

/// `true` when this build has the engine (Windows only).
pub const SUPPORTED: bool = cfg!(target_os = "windows");

/// Embedded mode: the page inside the `parent` window (HWND).
pub fn create_embedded(
    sink: Sink,
    policy: &WebViewPolicy,
    parent: Option<isize>,
) -> Result<Box<dyn Backend>, WebViewError> {
    #[cfg(target_os = "windows")]
    {
        let parent = parent.ok_or(WebViewError::NoParentWindow)?;
        webview2::WebView2Backend::create(sink, policy, webview2::Host::Child(parent))
            .map(|b| Box::new(b) as Box<dyn Backend>)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (sink, policy, parent);
        Err(WebViewError::Unsupported)
    }
}

/// A separate system window with only the page.
pub fn create_window(
    sink: Sink,
    policy: &WebViewPolicy,
    title: &str,
    width: u32,
    height: u32,
) -> Result<Box<dyn Backend>, WebViewError> {
    #[cfg(target_os = "windows")]
    {
        webview2::WebView2Backend::create(
            sink,
            policy,
            webview2::Host::TopLevel {
                title: title.to_owned(),
                width,
                height,
            },
        )
        .map(|b| Box::new(b) as Box<dyn Backend>)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (sink, policy, title, width, height);
        Err(WebViewError::Unsupported)
    }
}
