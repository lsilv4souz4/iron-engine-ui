//! # iron-webview-macos
//!
//! **Depends on:** `iron-webview-core` (web view contracts).
//!
//! WKWebView backend of the Iron Engine UI WebViews on macOS. Outside macOS the
//! crate compiles empty and answers [`WebViewError::Unsupported`]. It is picked
//! by the `iron-webview` facade.
//!
//! ## How it works
//!
//! * **Everything on the main thread** (an AppKit requirement; it is the UI
//!   thread). WebKit's delegates arrive through the loop that winit already
//!   runs: no thread, timer or polling (zero work at rest). Callbacks only
//!   call [`Sink::emit`], which enqueues.
//! * **Embedded mode** (`parent` = the content NSView of the winit window): a
//!   container NSView (clipping at the edges) is a subview of `parent` and the
//!   WKWebView sits inside it. `place` puts the container on the widget's
//!   visible rectangle and offsets the page inside it, like WebView2's host
//!   window, so scrolling clips the page.
//! * **Own window**: an `NSWindow` with the WKWebView as its content; closing
//!   emits [`WebViewEvent::Closed`](iron_webview_core::WebViewEvent::Closed).
//! * **Policy** decided synchronously in the delegates: navigation in the main
//!   frame and in sub-frames (like the Linux backend), pop-ups, downloads (the
//!   user picks the destination in a save panel) and camera and microphone
//!   permissions.
//! * **JS↔Rust bridge** with the WebView2 contract: the
//!   `WKScriptMessageHandler` lives in an isolated `WKContentWorld` and each
//!   message's origin comes from `frameInfo.securityOrigin`.
//!
//! The `unsafe` (FFI with AppKit and WebKit via `objc2`) stays only in
//! `src/wk/`.

use iron_webview_core::{Backend, Sink, WebViewError, WebViewPolicy};

#[cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]
mod bridge;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod geometry;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod wk;

/// `true` when this build has the engine (macOS only).
pub const SUPPORTED: bool = cfg!(target_os = "macos");

/// Embedded mode: the page inside a widget's rectangle. `parent` is the
/// content NSView of the app's window (the `ns_view` of
/// `RawWindowHandle::AppKit`).
pub fn create_embedded(
    sink: Sink,
    policy: &WebViewPolicy,
    parent: Option<isize>,
) -> Result<Box<dyn Backend>, WebViewError> {
    #[cfg(target_os = "macos")]
    {
        let parent = parent.ok_or(WebViewError::NoParentWindow)?;
        wk::WkBackend::create(sink, policy, wk::Spec::Embedded { parent })
            .map(|b| Box::new(b) as Box<dyn Backend>)
    }
    #[cfg(not(target_os = "macos"))]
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
    #[cfg(target_os = "macos")]
    {
        wk::WkBackend::create(
            sink,
            policy,
            wk::Spec::Window {
                title: title.to_owned(),
                width,
                height,
            },
        )
        .map(|b| Box::new(b) as Box<dyn Backend>)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (sink, policy, title, width, height);
        Err(WebViewError::Unsupported)
    }
}

/// Hooks for the live test (`tests/live.rs`), not part of the API.
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub mod live_test {
    use iron_webview_core::{Backend, Sink, WebViewError, WebViewPolicy};

    /// An own-window backend that can also run page scripts.
    pub struct TestWindow(crate::wk::WkBackend);

    impl std::fmt::Debug for TestWindow {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("TestWindow")
        }
    }

    impl TestWindow {
        /// Creates the window (main thread only).
        pub fn create(sink: Sink, policy: &WebViewPolicy) -> Result<Self, WebViewError> {
            crate::wk::WkBackend::create(
                sink,
                policy,
                crate::wk::Spec::Window {
                    title: "iron-webview-macos live test".to_owned(),
                    width: 640,
                    height: 480,
                },
            )
            .map(Self)
        }

        /// Runs `script` in the page world.
        pub fn eval(&self, script: &str) {
            self.0.eval(script);
        }

        /// Pop-ups opened in their own window.
        pub fn popup_count(&self) -> usize {
            self.0.popup_count()
        }

        /// The backend, as the facade sees it.
        pub fn backend(&mut self) -> &mut dyn Backend {
            &mut self.0
        }
    }

    /// Runs the main run loop for `millis`.
    pub fn pump(millis: u64) {
        crate::wk::pump(millis);
    }
}
