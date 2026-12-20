//! Stands in for `device.rs` and `surface.rs` in a build without the `wgpu`
//! feature: the same names over types that cannot exist, so the dispatch in
//! `backend.rs` reads the same and compiles to Direct3D 11 alone.

use super::frame_turn::FrameTurn;
use super::shown_frame::ShownFrame;
use super::*;
use crate::app::acquire_gate::AcquireGate;
use crate::app::frame_capture::FrameCaptureError;
use iron_engine_core::core::telemetry::{RenderPath, TelemetryGpu, TelemetrySurface};
use iron_gpu_wgpu::{
    CompositionStats, GpuFrameGovernor, GpuFramePermit, GpuMemoryTracker, GpuProfileCounters,
    GpuTimingSample, OsMemoryBudgetPolicy, PipelineTiming,
};
use std::convert::Infallible;
use std::time::Duration;

/// Direct3D 11 is the only renderer left, so the system must have it.
const _: () = assert!(
    iron_gpu_d3d11::AVAILABLE,
    "iron-host-winit needs the `wgpu` feature on this system"
);

pub(crate) type SwapchainImage = Infallible;
pub(crate) type OwnTexture = Infallible;

pub(crate) fn forget_device() {}

/// Types without a value, and their methods, which nobody can call.
macro_rules! absent {
    ($($name:ident { $($method:ident($($arg:ty),*) $(-> $out:ty)?;)* })*) => {$(
        #[derive(Debug)]
        pub(crate) struct $name(Infallible);
        impl $name {
            $(pub(super) fn $method(&self $(, _: $arg)*) $(-> $out)? { match self.0 {} })*
        }
    )*};
}

absent! {
    Encoder {}
    WgpuSeed {}
    WgpuOpened {
        profile() -> iron_platform::GpuProfile;
        describe(String) -> TelemetryGpu;
        install(
            &WgpuSurface,
            &GpuMemoryTracker,
            bool,
            impl FnOnce(),
            Option<(GpuFrameGovernor, OsMemoryBudgetPolicy)>,
            impl Fn() + Send + 'static
        ) -> Result<WgpuDevice, String>;
    }
    WgpuDevice {
        adapter_id() -> crate::platform::GpuAdapterId;
        is_failed() -> bool;
        refresh_memory_budget();
        submit(GpuFramePermit, Encoder);
        follow_frames(bool) -> bool;
        present(FrameImage);
        offscreen_image([u32; 2]) -> FrameImage;
        drew_all_text() -> bool;
        release_idle_capacity();
        collect_freed();
        pipeline_cache() -> Option<(String, Vec<u8>)>;
        creation_timings() -> [PipelineTiming; 2];
        timing_support() -> TimingSupport;
        drain_gpu_samples() -> Vec<GpuTimingSample>;
        gpu_profile_counters() -> Option<GpuProfileCounters>;
    }
    Copying {
        map();
        poll() -> Option<Result<(), FrameCaptureError>>;
    }
}

impl WgpuSeed {
    pub(crate) fn new(_: Arc<Window>, _see_through: bool) -> Result<Self, String> {
        Err("this app was built without the `wgpu` feature".into())
    }

    pub(super) async fn open(self, _: DeviceOptions) -> Result<OpenedDevice, String> {
        match self.0 {}
    }
}

impl Copying {
    pub(super) fn record(
        gpu: &WgpuDevice,
        _: &mut Encoder,
        _: &FrameImage,
    ) -> Result<Self, FrameCaptureError> {
        match gpu.0 {}
    }

    pub(super) fn into_pixels(
        self,
    ) -> Result<crate::app::frame_capture::FrameImage, FrameCaptureError> {
        match self.0 {}
    }
}

/// The surface has fields the dispatch reads.
pub(crate) struct WgpuSurface {
    pub(super) turn: FrameTurn,
    pub(super) shown: ShownFrame,
    never: Infallible,
}

macro_rules! absent_surface {
    ($($method:ident($($arg:ty),*) $(-> $out:ty)?;)*) => {
        impl WgpuSurface {
            $(pub(super) fn $method(&self $(, _: $arg)*) $(-> $out)? { match self.never {} })*
        }
    };
}

absent_surface! {
    is_open() -> bool;
    size() -> Option<[u32; 2]>;
    bytes_per_pixel() -> u32;
    is_see_through() -> bool;
    copies_frames() -> bool;
    adopt(&mut WgpuOpened, &SurfaceRequest) -> bool;
    open(&WgpuDevice, Arc<Window>, &SurfaceRequest) -> Result<(), Box<dyn std::error::Error>>;
    follow(&WgpuDevice);
    resize(&WgpuDevice, u32, u32) -> bool;
    reopen(&WgpuDevice, &Arc<Window>) -> Result<bool, String>;
    reconfigure(&WgpuDevice);
    close();
    release_device();
    park(Option<&WgpuDevice>);
    release_scratch(bool);
    effect_bytes() -> u64;
    kept_frame_bytes() -> u64;
    partial_repaint() -> bool;
    set_show_damage(bool);
    shows_damage() -> bool;
    set_partial_repaint(bool, Option<&WgpuDevice>);
    invalidate_kept_frame();
    holds_image() -> bool;
    hold_next(&mut AcquireGate) -> Option<Duration>;
    frame_signal() -> Option<isize>;
    acquire(&WgpuDevice, &mut AcquireGate, &str) -> (FrameStart, Duration);
    has_executor() -> bool;
    take_creation_timings() -> Vec<PipelineTiming>;
    drain_gpu_samples() -> Vec<GpuTimingSample>;
    gpu_profile_counters() -> Option<GpuProfileCounters>;
    describe(&WgpuDevice, u32) -> Option<TelemetrySurface>;
    record(&WgpuDevice, &GpuMemoryTracker, &FrameImage, &FrameScene<'_>, bool)
        -> (FrameCommands, RenderPath, CompositionStats);
}
