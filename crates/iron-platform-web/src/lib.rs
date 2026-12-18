//! # iron-platform-web
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-platform` (the contracts it implements), `iron-semantics`
//! (accessibility tree, text rasterizer).
//!
//! Platform services for the browser. On `wasm32` the
//! [`iron_platform`] contracts talk to the browser through `web-sys`; on any
//! other target the crate compiles and returns honest stubs (`Unsupported`),
//! so the whole workspace keeps compiling and testing on the desktop.
//!
//! ## What is bound (wasm32)
//!
//! | Contract | Browser API | Notes |
//! |---|---|---|
//! | `SystemPreferencesProvider::read` | `matchMedia` (`prefers-color-scheme`, `prefers-reduced-motion`, `forced-colors`, `prefers-contrast`, `prefers-reduced-transparency`) and `getComputedStyle(documentElement).fontSize / 16` | accent color stays `None` |
//! | `SystemPreferencesProvider::subscribe` | `MediaQueryList` `change` | a single closure per subscription; dropping removes the listeners |
//! | `StorageProvider` / `KeyValueStorage` | `localStorage`, keys `iron:<app>:<key>` | readable UTF-8 text, binary as base64; quota of ~5 MB per origin |
//! | `Clipboard::set_text` | `navigator.clipboard.writeText` | asynchronous: the promise is not awaited |
//! | `Clipboard::get_text` | cache of the app's last copy or of the last `paste` event | the browser has no synchronous read; see `install_paste_listener` |
//! | `UrlOpener` | `window.open(url, '_blank', 'noopener,noreferrer')` | the trait validates the URL first |
//! | `Feedback::haptic` (`BrowserFeedback`) | `navigator.vibrate` | absent (Safari, desktop Firefox) = `Unsupported`; no interface sounds |
//! | `SpeechRecognizer` (`BrowserSpeechRecognizer`) | `SpeechRecognition` / `webkitSpeechRecognition` | Chrome and Edge; absent (Firefox) = `Unsupported`; no microphone level |
//! | `BrowserHistory` (`WebBrowserHistory`) | `history.pushState` / `replaceState` / `go`, `history.state`, `popstate`, `document.title`, `performance.timeOrigin` | `window.open(address, '_blank', 'noopener')` for new tabs |
//! | `ClusterRasterizer` (`CanvasClusterRasterizer`) | Canvas 2D `measureText` / `fillText` / `getImageData` | emoji (color) and scripts without an embedded face (CJK, ...) drawn with the browser's own fonts |
//!
//! ## What stays `Unsupported` (on purpose)
//!
//! * `NativeDialogs`: the browser returns handles, not paths; it needs a
//!   "chosen file" type in the contract.
//! * `OsMemoryBudget`: the browser does not expose video memory; the `Web`
//!   class of `GpuProfile` is used instead.
//! * `NativeWindowQueries` (empty capabilities: no secondary windows and no
//!   native drag, so docking falls back to the internal MDI) and
//!   `ProcessMetrics` (`performance.now()` measures wall-clock time, not CPU).
//!
//! The clock (`performance.now()`), `Date.now()`, the console and the frame
//! loop live in `iron-host-web`, which also depends on `iron-engine-core`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

// Emoji/CJK drawn by the browser's Canvas 2D text (geometry tested on the desktop).
mod canvas_text;
#[cfg(target_arch = "wasm32")]
pub use canvas_text::CanvasClusterRasterizer;
mod encoding;
pub mod feedback_map;
mod pending_copy;
pub mod semantics_plan;
pub use encoding::{decode_value, encode_value};

#[cfg(target_arch = "wasm32")]
mod dom_input;
#[cfg(target_arch = "wasm32")]
pub use dom_input::{clone_keyboard_event, find_canvas, forward_keyboard_event, OWNED_ATTRIBUTE};
#[cfg(target_arch = "wasm32")]
mod dom_semantics;
#[cfg(target_arch = "wasm32")]
pub use dom_semantics::{DomSemantics, SemanticsStats};

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
pub use browser::{
    install_paste_listener, store_clipboard_text, take_pending_copy, BrowserClipboard,
    BrowserDialogs, BrowserFeedback, BrowserPreferences, BrowserUrlOpener, LocalStorageProvider,
};

// The session history (History API, `popstate`).
#[cfg(target_arch = "wasm32")]
mod history;
#[cfg(target_arch = "wasm32")]
pub use history::WebBrowserHistory;

// The dictation event mapping is pure and tested on the desktop.
#[cfg(target_arch = "wasm32")]
mod speech;
pub mod speech_map;
#[cfg(target_arch = "wasm32")]
mod speech_meter;
#[cfg(target_arch = "wasm32")]
pub use speech::BrowserSpeechRecognizer;
// Browser tests only: waiting for a condition across the browser's event loop.
#[cfg(all(test, target_arch = "wasm32"))]
mod wait;

// Secure random bytes for the MCP session token.
#[cfg(target_arch = "wasm32")]
mod random;
#[cfg(target_arch = "wasm32")]
pub use random::secure_random;

use iron_platform::stubs::stub_services;
use iron_platform::{OsFamily, PlatformServices};

/// Platform name in `Unsupported` errors.
pub const PLATFORM_NAME: &str = "web";

/// Browser services. Outside `wasm32` (desktop tests) they are all stubs.
pub fn services() -> PlatformServices {
    #[allow(unused_mut)]
    let mut services = stub_services(OsFamily::Web);
    #[cfg(target_arch = "wasm32")]
    {
        use std::sync::Arc;
        services.preferences = Arc::new(BrowserPreferences);
        services.clipboard = Arc::new(BrowserClipboard);
        services.url = Arc::new(BrowserUrlOpener);
        services.dialogs = Arc::new(BrowserDialogs);
        services.storage = Arc::new(LocalStorageProvider);
        services.feedback = Arc::new(BrowserFeedback);
    }
    services
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use iron_platform::PlatformError;

    #[test]
    fn outside_the_browser_the_services_are_honestly_unsupported() {
        let services = services();
        assert_eq!(services.family, OsFamily::Web);
        assert_eq!(PLATFORM_NAME, services.family.name());
        assert!(services
            .clipboard
            .get_text()
            .is_err_and(|e| e.is_unsupported()));
        assert!(services
            .storage
            .open("app")
            .is_err_and(|e| e.is_unsupported()));
        assert!(!services.memory.supports_gpu_budget());
        assert!(matches!(
            services.url.open_url("javascript:alert(1)"),
            Err(PlatformError::InvalidInput(_))
        ));
        assert!(services
            .url
            .open_url("https://example.com")
            .is_err_and(|e| e.is_unsupported()));
    }
}
