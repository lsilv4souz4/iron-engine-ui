//! # iron-host-winit
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (widget tree, scene, events), `iron-components`
//! (component library), `iron-gpu-wgpu` (GPU renderer), `iron-gpu-d3d11`
//! (light renderer on Windows), `iron-gpu-cache`
//! (pipeline cache on disk), `iron-video` (zero-copy video frames), `iron-docking`
//! (multi-window docking model), `iron-platform` (platform contracts),
//! `iron-platform-detect` (current platform services and the system
//! accessibility adapter), `iron-platform-android` (Android services and the
//! TalkBack bridge, on Android), `iron-engine-winit` (winit 0.30.13 as this
//! project builds it; the library is still named `winit`).
//!
//! Desktop host (and the event loop that the browser reuses) of Iron
//! Engine UI: `WinitApp` creates the windows with winit, connects the
//! `iron-gpu-wgpu` renderer, receives the input, builds the scene from the tree of
//! `iron-components` widgets and exposes the native accessibility contract.
//! The window-less states (lifecycle, pacing, gestures, GPU recovery)
//! live in `iron-engine-core` and are re-exported here.
//!
//! `iron-host-web` remains the crate of the browser bindings; it
//! uses the page hooks (`web_bridge`, `WinitApp::inject_*`) from here.
#![forbid(unsafe_code)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

pub mod log;
#[cfg(feature = "native-accessibility")]
pub mod native_accessibility;
#[cfg(native_adapter)]
mod system_adapter;

/// Platform contracts and the choice of the system implementation (the
/// same ones that `iron_engine_ui::platform` exposes).
pub(crate) mod platform {
    pub use iron_platform::*;
    pub use iron_platform_detect::{
        has_insets_bridge, notify_system_changed, shared, take_insets_notice,
    };

    /// `true` on iOS and iPadOS, where the window is the screen and
    /// winit's `inner_size` is only the safe area. A datum from `detect()`,
    /// not a `cfg`.
    pub(crate) fn is_ios() -> bool {
        shared().family == OsFamily::Ios
    }
}

/// Monotonic instant used by the host frame path, the one
/// [`WinitApp::step_frame_with_now`] takes: `std::time::Instant` on
/// native targets (public signatures unchanged) and its page counterpart on
/// wasm32, where `std` would panic; it is also the type winit waits on.
///
/// Always real time: it paces frames, so it must not be the portable
/// [`iron_engine_core::time::Instant`], which stops when automation freezes
/// the clock. With it, the next frame of a page was never due and whoever
/// waited for that frame hung.
#[cfg(not(target_arch = "wasm32"))]
pub type HostInstant = std::time::Instant;
/// See the native alias above.
#[cfg(target_arch = "wasm32")]
pub type HostInstant = web_time::Instant;

pub mod app;
pub mod dev;
// Host-neutral bridge types live in the core; old paths kept.
pub use iron_engine_core::core::host_bridge as web_bridge;
pub use iron_engine_core::core::render_diagnostics;
// Native: a conductor worker polls the device. Web: no thread, the browser
// delivers completions.
#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
mod gpu_completion;
#[cfg(all(feature = "wgpu", target_arch = "wasm32"))]
#[path = "gpu_completion_web.rs"]
mod gpu_completion;
pub use gestures::TouchGestureRouter;
#[cfg(feature = "wgpu")]
pub use gpu_completion::GpuCompletionService;
#[cfg(feature = "wgpu")]
mod gpu_completion_error;
#[cfg(feature = "wgpu")]
pub use gpu_completion_error::GpuCompletionError;
pub use iron_engine_core::gestures;
pub use iron_engine_core::lifecycle;
pub use iron_engine_core::pacing;
pub use iron_engine_core::recovery;
pub use recovery::{
    GpuFault, GpuRecovery, GpuRecoveryPolicy, GpuRecoveryPolicyError, GpuRecoverySnapshot,
    GpuRecoveryStatus,
};
mod native_queries;

pub use app::{
    is_headless, post_cursor_move, FlatDamageTally, FrameCaptureError, FrameImage, GpuCacheStorage,
    GraphicsApi, IncomingUrlStats, InputRecorder, KeyValueStateStore, MainCloseOutcome,
    PanelDockingError, PresentedFrameReadError, PresentedFrameReader, UserInput, UserTouch,
    WindowIconError, WinitApp, HEADLESS_VARIABLE, SAVED_STATE_KEY,
};
// The inspector lives in the core, so the MCP needs no winit.
#[cfg(feature = "inspector")]
pub use app::{InspectorOverlay, InspectorPanel};
// A link to the core's page; inlined here, its module docs lost the
// scope of their links (rustdoc reported them broken).
#[cfg(feature = "inspector")]
#[doc(no_inline)]
pub use iron_engine_core::inspector;
mod error;
pub use error::HostError;

/// The app handle a `NativeActivity` hands to `android_main`, for
/// [`WinitApp::with_android_app`](app::WinitApp::with_android_app).
#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;

/// The Android entry point of an app, without naming the system or
/// writing `unsafe` in the app's own crate.
///
/// A `NativeActivity` (no Java) loads the app's library and looks up the
/// symbol `android_main` by name. Exporting a name needs `#[no_mangle]`, which
/// the workspace counts as `unsafe`, and the entry exists only on Android,
/// which only the platform crates and this host may name (the
/// `single_cfg_point` guard). Both live here: the items given to the macro
/// are compiled only for Android, in a module of their own with `AndroidApp`
/// in scope, and one of them must be `fn main(app: AndroidApp)`; on every other system the macro
/// expands to nothing.
///
/// ```ignore
/// iron_host_winit::android_main! {
///     fn main(app: AndroidApp) {
///         let window = WinitApp::new("App", 400, 800).with_android_app(app);
///         // ...
///     }
/// }
/// ```
#[macro_export]
macro_rules! android_main {
    ($($item:item)*) => {
        #[cfg(target_os = "android")]
        mod iron_android_entry {
            #[allow(unused_imports)]
            use $crate::AndroidApp;
            $($item)*

            /// Called by the `NativeActivity` glue on a thread of its own.
            #[allow(unsafe_code)]
            #[no_mangle]
            pub fn android_main(app: $crate::AndroidApp) {
                main(app)
            }
        }
    };
}
