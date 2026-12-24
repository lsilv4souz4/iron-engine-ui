//! # iron-webview-core
//!
//! **Depends on:** no other workspace crate. (The policy of a security
//! profile is built in `iron-security`, feature `webview`.)
//!
//! Common contract of the Iron Engine UI WebViews, with no system code at
//! all: navigation policy ([`WebViewPolicy`]), URL and origin parsing
//! ([`url`]), events ([`WebViewEvent`]), errors and the [`Backend`] trait that
//! each platform implements.
//!
//! | Crate | Engine |
//! |---|---|
//! | `iron-webview-windows` | WebView2 |
//! | `iron-webview-web` | `<iframe>` |
//! | `iron-webview-linux` | WebKitGTK 6 |
//! | `iron-webview-macos` | WKWebView |
//!
//! The `iron-webview` facade picks the target's crate; each build only
//! compiles the one for its platform. A backend never calls back into the
//! `WebView` synchronously: it reports everything through the [`Sink`].

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

pub mod policy;
mod types;
pub mod url;
pub mod webkit_bridge;

pub use policy::{
    BlockReason, FrameContent, NavigationDecision, PermissionKind, WebViewPolicy, STRICT_CSP,
};
pub use types::{Backend, PhysicalRect, Placement, WebViewError, WebViewEvent};

use std::rc::Rc;

/// The `WebView` side that receives what the backend reports. Implemented by
/// the facade; backends only see it through [`Sink`].
pub trait SinkTarget {
    /// Queues an event for the UI thread.
    fn emit(&self, event: WebViewEvent);
    /// The policy's decision for a URL about to load.
    fn decide(&self, url: &str) -> NavigationDecision;
    /// Runs `f` with the current policy; `false` if the `WebView` is already
    /// dead.
    fn visit_policy(&self, f: &mut dyn FnMut(&WebViewPolicy)) -> bool;
}

/// Event channel from a backend to its `WebView`. Cloning is cheap; it never
/// borrows the backend, so the engine's callbacks can arrive while the backend
/// is busy.
#[derive(Clone)]
pub struct Sink(Rc<dyn SinkTarget>);

impl std::fmt::Debug for Sink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sink")
    }
}

impl Sink {
    /// Wraps the receiving side.
    pub fn new(target: Rc<dyn SinkTarget>) -> Self {
        Self(target)
    }

    /// Reports an event.
    pub fn emit(&self, event: WebViewEvent) {
        self.0.emit(event);
    }

    /// Navigation decision for a URL the engine is about to load.
    pub fn decide(&self, url: &str) -> NavigationDecision {
        self.0.decide(url)
    }

    /// Reads the current policy; `None` if the `WebView` has already been
    /// dropped.
    pub fn with_policy<R>(&self, f: impl FnOnce(&WebViewPolicy) -> R) -> Option<R> {
        let mut f = Some(f);
        let mut out = None;
        self.0.visit_policy(&mut |policy| {
            if let Some(f) = f.take() {
                out = Some(f(policy));
            }
        });
        out
    }
}

/// Compiles and runs the README's Rust blocks of the crate as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
