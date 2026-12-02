//! # iron-webview-web
//!
//! **Depends on:** `iron-webview-core` (web view contracts).
//!
//! `<iframe>` backend of the Iron Engine UI WebViews in the browser (wasm32).
//! On any other target the crate compiles empty and answers
//! [`WebViewError::Unsupported`]. It is picked by the `iron-webview` facade.

use iron_webview_core::{Backend, Sink, WebViewError, WebViewPolicy};

#[cfg(target_arch = "wasm32")]
mod iframe;

/// `true` when this build has the engine (wasm32 only).
pub const SUPPORTED: bool = cfg!(target_arch = "wasm32");

/// Embedded mode: an `<iframe>` over the canvas (`parent` is ignored).
pub fn create_embedded(
    sink: Sink,
    policy: &WebViewPolicy,
    parent: Option<isize>,
) -> Result<Box<dyn Backend>, WebViewError> {
    let _ = parent;
    #[cfg(target_arch = "wasm32")]
    {
        iframe::IframeBackend::create(sink, policy).map(|b| Box::new(b) as Box<dyn Backend>)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (sink, policy);
        Err(WebViewError::Unsupported)
    }
}

/// "Own window" in the browser: a new tab.
pub fn create_window(
    sink: Sink,
    policy: &WebViewPolicy,
    title: &str,
    width: u32,
    height: u32,
) -> Result<Box<dyn Backend>, WebViewError> {
    let _ = (title, width, height);
    #[cfg(target_arch = "wasm32")]
    {
        iframe::IframeBackend::create_tab(sink, policy).map(|b| Box::new(b) as Box<dyn Backend>)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (sink, policy);
        Err(WebViewError::Unsupported)
    }
}
