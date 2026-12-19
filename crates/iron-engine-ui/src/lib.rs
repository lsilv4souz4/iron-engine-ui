//! Native Rust UI components, adaptive layout, motion and docking.
//! HTML/CSS-inspired modules provide models and validation, not a browser or JS interpreter.
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (widget tree, layout, scene)
//! (theme and tokens), `iron-components` (component library), `iron-host-winit`
//! (native window host), `iron-gpu-wgpu` (GPU renderer), `iron-platform`
//! (platform contracts), `iron-platform-detect` (current platform services),
//! `iron-video` (Android video frames), `md3-icons`
//! (Material Symbols), `md3-charts` (charts, optional: feature `charts`),
//! `iron-scene3d` (3D scenes, optional: feature `scene3d`), `iron-webview` (web
//! views, optional: feature `webview`), `iron-mcp` (MCP server, optional:
//! feature `mcp`).
// The README opens native windows in its examples; built without the
// window host (`native-host`), the crate page says so instead of examples
// that cannot compile.
#![cfg_attr(feature = "window-host", doc = include_str!("../README.md"))]
#![cfg_attr(
    not(feature = "window-host"),
    doc = "Built without the `native-host` feature: no native window host,            GPU renderer nor video. The guide with examples is `README.md`."
)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only; the crate's unit tests
// are all in `declarative`, so without that feature there is nothing to map.
#[cfg(all(test, target_arch = "wasm32", feature = "declarative"))]
#[macro_use]
extern crate iron_wasm_test;

/// Charts: crate `md3-charts`, behind the `charts` feature.
#[cfg(feature = "charts")]
pub use md3_charts as charts;
pub mod catalog;
#[cfg(feature = "window-host")]
pub mod config;
pub mod core;
/// 3D scenes (crate `iron-scene3d`) on the window's GPU, behind the `scene3d` feature.
#[cfg(feature = "scene3d")]
pub mod scene3d;
/// Runtime inspector (`Md3Inspector`) and theme export, behind the `devtools` feature.
#[cfg(feature = "devtools")]
pub use iron_components::devtools;
/// Declarative screens in JSON/TOML (`load`, `Session`), behind the `declarative` feature.
#[cfg(feature = "declarative")]
pub mod declarative;
/// Docking UI (`iron_components::docking`): workspace view, tab groups, split view,
/// native drag and persistence.
#[cfg(feature = "docking")]
pub use iron_components::docking;
/// CRC-32 and the stored ZIP writer (XLSX export).
pub use iron_engine_core::archive;
/// CSS values, flexbox compiler, queries and variables (`iron_engine_core::css`).
pub use iron_engine_core::css;
/// The docking model (workspace tree, atomic commands, history, snapshot):
/// `iron_engine_core::docking`, for apps that build or inspect layouts in code. The
/// widgets are in [`docking`]; the common types are also in the prelude.
#[cfg(feature = "docking")]
pub use iron_engine_core::docking as docking_model;
/// HTML5 form/tag/top-layer models (`iron_engine_core::html5`).
pub use iron_engine_core::html5;
/// Raster images: RGBA, premultiplication and, with the `image-png`
/// feature, the in-house PNG/BMP/JPEG decoders (`iron_engine_core::image`).
pub use iron_engine_core::image;
/// DOM events, observers and storage models (`iron_engine_core::js`).
pub use iron_engine_core::js;
/// Layout engine on `iron-layout` (`iron_engine_core::layout`).
pub use iron_engine_core::layout;
/// Safe static SVG, parsed into a vector scene (`iron_engine_core::svg`).
pub use iron_engine_core::svg;
/// Implements the retained-layout contract of a leaf widget (see `iron_engine_core::core::dirty::Retained`).
pub use iron_engine_core::{delegate_widget, retained_container, retained_leaf, store};
/// The Android entry point of an app (see `iron_host_winit::android_main!`).
#[cfg(feature = "window-host")]
pub use iron_host_winit::android_main;
/// Host diagnostics sink (`iron_host_winit::log`).
#[cfg(feature = "window-host")]
pub use iron_host_winit::log;
/// IronDesign: `DesignConfig`, `DesignTokens`, theme, component
/// metrics and the `color`/`tokens`/`motion`/`icons` submodules.
///
/// Theme from a seed color, with a revision that changes on every adjustment:
///
/// ```
/// use iron_engine_ui::design::ThemeManager;
/// use md3_design::color::{Argb, ContrastLevel};
///
/// let mut tema = ThemeManager::new(Argb(0xFF6750A4), false, ContrastLevel::Standard);
/// let revisao = tema.revision();
/// tema.set_text_scale(1.25)?;
/// assert!(tema.revision() > revisao);
/// # Ok::<(), iron_engine_ui::design::UiMetricsError>(())
/// ```
///
/// Theme from a complete configuration:
///
/// ```
/// use iron_engine_ui::design::{DesignConfig, ThemeManager};
///
/// let tema = ThemeManager::from_config(DesignConfig::default());
/// assert!(tema.is_ok());
/// ```
pub use md3_design as design;
pub mod platform;
pub mod prelude;
#[cfg(feature = "window-host")]
pub mod render;
/// Layout of a mobile shell (`iron_components::mobile_layout`): arrangement by window
/// size, weighted growth along and across a flex line (`Grow::grow_across` for
/// landscape), bottom sheet body heights. The root already keeps clear of the
/// system areas through `WinitApp::set_safe_area`; `apply_safe_area` is for a
/// subtree of its own.
pub use iron_components::mobile_layout;
/// Security policies (`iron_components::security`), behind the `security` feature.
#[cfg(feature = "security")]
pub use iron_components::security;
/// Clipboard, file dialog and open-URL services (`iron_components::services`).
pub use iron_components::services;
/// Material Design 3 widgets (`iron_components::widgets`).
pub use iron_components::widgets;
/// Close notices that climb from a closed component to the dock
/// (`iron_engine_core::core::close`).
pub use iron_engine_core::core::close;
/// Number, mask, plural and date formatting with the P-33 locale table (`iron_engine_core::locale`).
pub use iron_engine_core::locale;
/// CPU text shaping, line breaking and glyph atlas (`iron_engine_core::text`).
pub use iron_engine_core::text;
/// Portable monotonic clock (`iron_engine_core::time`), usable on wasm32.
pub use iron_engine_core::time;
/// Application-wide cleanup guardian (`iron_engine_runtime::guardian`): leases, failure
/// containment, deferred release, memory pressure and leak report.
pub use iron_engine_runtime::guardian;
/// Unified debug and telemetry observer (`iron_engine_runtime::observe`): frames, queues,
/// CPU, GPU, action latency, health checks, JSON and Perfetto export.
pub use iron_engine_runtime::observe;
/// Decoder frames in NV12 or I420 converted to RGB
/// on the GPU (`iron_gpu_wgpu::video_yuv`), planes uploaded as they come (1.5 bytes per
/// pixel instead of 4, no CPU colour conversion). Use the UI's device from
/// `WinitApp::gpu_context` and show the result as an `ExternalTexture`.
#[cfg(feature = "wgpu")]
pub use iron_gpu_wgpu::video_yuv;
/// Decoder frames (`AHardwareBuffer`) shown without any copy, through
/// Vulkan and a YCbCr sampler (`iron_video`). Turn it on with
/// `WinitApp::with_zero_copy_video(true)`; where the device cannot,
/// `VideoFrames::new` answers `Unsupported` and `video_yuv` stays. On Windows
/// it also takes the cargo feature `vulkan`.
#[cfg(feature = "wgpu")]
pub use iron_video as video;
#[cfg(feature = "window-host")]
pub mod window;

/// Hot reload with state. Under `iron-dev`, debug builds restore
/// the state snapshot at start-up and save it before every restart on their
/// own; [`persist_state`](dev::persist_state) saves it on demand. See
/// Release and browser builds compile it out.
pub mod dev {
    pub use iron_engine_core::core::hot_state::{
        capture_state, register_slot, restore_state, StateCodec, StateSnapshot,
    };
    #[cfg(feature = "window-host")]
    pub use iron_host_winit::dev::persist_state;
}

// No glob re-exports at the crate root. The supported surface is
// `prelude` plus the documented module paths (`iron_engine_ui::widgets::…`,
// `iron_engine_ui::core::…`); globs used to publish 241 names by accident.
// Nor in the facade modules (`core`, `core::diagnostics`, `platform`,
// `render`, `scene3d`, `webview`): each lists what it exports. A new public
// item of a lower crate reaches the facade only when added to that list.

/// Model Context Protocol server (crate `iron-mcp`), behind the `mcp`
/// feature; starts only when the security profile allows it.
#[cfg(feature = "mcp")]
pub use iron_mcp as mcp;

/// Web pages in their own window or embedded (`Md3WebView`), crate
/// `iron-webview`, behind the `webview` feature.
#[cfg(feature = "webview")]
pub mod webview {
    // Explicit list: the same names `iron_webview::*` exposed.
    pub use iron_webview::{
        after_frame, is_supported, policy, pump_all, url, BlockReason, FrameInfo, Md3WebView,
        NavigationDecision, PermissionKind, PhysicalRect, Placement, WebView, WebViewError,
        WebViewEvent, WebViewPolicy, STRICT_CSP,
    };

    /// Frame observer for [`WinitApp::with_frame_observer`](crate::window::WinitApp::with_frame_observer)
    /// that places the embedded pages after each frame of the main window.
    pub fn frame_observer() -> iron_engine_core::core::host_bridge::FrameObserver {
        Box::new(|info| {
            iron_webview::after_frame(iron_webview::FrameInfo {
                parent_window: info.native_window,
                scale_factor: info.scale_factor,
                overlay_open: info.overlay_open,
            })
        })
    }
}
