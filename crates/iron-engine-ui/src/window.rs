//! # Window module of iron_engine_ui
//!
//! Facade over `iron_host_winit`: the winit event loop, the windows and
//! the GPU binding. The public paths are the same as before
//! (`window::app::WinitApp`, `window::lifecycle`, `window::recovery`…).
//!
//! Opening a window with the application builder:
//!
//! ```rust,no_run
//! use iron_engine_ui::prelude::*;
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let page = Md3Text::new("Pronto");
//!     WinitApp::new("Meu aplicativo", 900, 700)
//!         .with_root(Md3ScrollView::new(page))
//!         .run()
//! }
//! ```

pub use iron_host_winit::{
    app, gestures, lifecycle, pacing, post_cursor_move, recovery, web_bridge, FrameCaptureError,
    FrameImage, GpuCacheStorage, GpuFault, GpuRecovery, GpuRecoveryPolicy, GpuRecoveryPolicyError,
    GpuRecoverySnapshot, GpuRecoveryStatus, GraphicsApi, HostError, HostInstant, InputRecorder,
    PanelDockingError, PresentedFrameReadError, PresentedFrameReader, TouchGestureRouter,
    UserInput, UserTouch, WindowIconError, WinitApp,
};
#[cfg(feature = "wgpu")]
pub use iron_host_winit::{GpuCompletionError, GpuCompletionService};
