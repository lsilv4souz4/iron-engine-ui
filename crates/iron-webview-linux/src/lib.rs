//! # iron-webview-linux
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `iron-webview-core` (web view contracts), `iron-engine-runtime`
//! (main-thread conductor bridge, on Linux).
//!
//! WebKitGTK 6.0 (GTK 4) backend of the Iron Engine UI WebViews on Linux.
//! Outside Linux the crate compiles empty and answers
//! [`WebViewError::Unsupported`]. It is picked by the `iron-webview` facade.
//!
//! ## How it works
//!
//! * **A dedicated GTK thread** (`iron-webkit`), created on the first WebView:
//!   it initializes GTK and runs a `glib::MainLoop` forever. All GTK/WebKit
//!   objects live only on it. When idle, it sleeps in the loop: no timer, no
//!   polling (zero idle work).
//! * The UI side ([`Backend`]) only sends commands to that thread; events come
//!   back through a channel and wake the UI thread with a single job posted to
//!   the host's `UiPoster`.
//! * The policy ([`WebViewPolicy`]) has a copy on the GTK thread, updated by
//!   `apply_policy`, because WebKit decides navigations synchronously.
//!
//! ## Embedded mode
//!
//! * **X11** (`parent = Some(X11 window id)`): the page sits in an X window
//!   that is a child of the app's window, clipped to the widget's visible
//!   rectangle and offset inside it (like WebView2's host window).
//! * **Wayland** (`parent = None`): Wayland does not allow embedding another
//!   client's surface, so the page opens in its **own window**; `place` only
//!   adjusts its size and `set_visible` shows/hides it. Closing that window
//!   through the system merely hides it.
//!
//! ## Runtime dependency
//!
//! Linking this crate makes `libwebkitgtk-6.0-4` (and GTK 4) a **mandatory**
//! runtime dependency of every app built with the `webview` feature of
//! `iron-engine-ui` (off by default).

use iron_webview_core::{Backend, Sink, WebViewError, WebViewPolicy};

#[cfg(target_os = "linux")]
mod webkit;

/// `true` when this build has the engine (Linux only).
pub const SUPPORTED: bool = cfg!(target_os = "linux");

/// Embedded mode: the page inside a widget's rectangle. `parent` is the id of
/// the app's X11 window; `None` (Wayland) opens the page in its own window.
pub fn create_embedded(
    sink: Sink,
    policy: &WebViewPolicy,
    parent: Option<isize>,
) -> Result<Box<dyn Backend>, WebViewError> {
    #[cfg(target_os = "linux")]
    {
        webkit::WebKitBackend::create(sink, policy, webkit::Spec::Embedded { parent })
            .map(|b| Box::new(b) as Box<dyn Backend>)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (sink, policy, parent);
        Err(WebViewError::Unsupported)
    }
}

/// A separate window with only the page.
pub fn create_window(
    sink: Sink,
    policy: &WebViewPolicy,
    title: &str,
    width: u32,
    height: u32,
) -> Result<Box<dyn Backend>, WebViewError> {
    #[cfg(target_os = "linux")]
    {
        webkit::WebKitBackend::create(
            sink,
            policy,
            webkit::Spec::Window {
                title: title.to_owned(),
                width,
                height,
            },
        )
        .map(|b| Box::new(b) as Box<dyn Backend>)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (sink, policy, title, width, height);
        Err(WebViewError::Unsupported)
    }
}
