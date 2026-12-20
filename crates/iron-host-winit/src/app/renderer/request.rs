//! What the host asks of either renderer and what it is answered.

use super::*;

/// What the opening of a device needs.
pub(crate) struct DeviceRequest {
    pub seed: DeviceSeed,
    pub options: DeviceOptions,
}

/// How the device is opened, whatever the API.
pub(crate) struct DeviceOptions {
    /// Ask for timestamp queries where the adapter has them.
    pub profiling: bool,
    #[cfg(feature = "wgpu")]
    pub memory_hints: wgpu::MemoryHints,
    pub binding_limit: u32,
    pub recovery: crate::GpuRecovery,
    pub generation: u64,
    pub wake: MainHandle,
    pub token: CancellationToken,
    pub telemetry: Option<iron_engine_core::core::telemetry::TelemetryRecorder>,
}

impl DeviceRequest {
    /// GPU initialization without threads or waiting: every await is a point where
    /// the host event loop keeps running. On the web it is driven
    /// by `iron_engine_runtime::conductor::spawn_local`; natively a worker thread runs it to
    /// completion (`block_on` parks instead of spinning).
    pub(crate) async fn open(self) -> Result<OpenedDevice, String> {
        let Self { seed, options } = self;
        match seed {
            DeviceSeed::Wgpu(seed) => seed.open(options).await,
            DeviceSeed::Direct3d11 => direct3d11::open(&options.token, options.telemetry.as_ref())
                .map(|device| OpenedDevice::Direct3d11(Box::new(device))),
        }
    }
}

/// Textures and buffers that can be bound to live bind groups at once. D3D12
/// reserves the whole table when the device opens, 32 bytes each: wgpu's
/// default of one million took 30 MB of video memory in every app.
pub(crate) const DEFAULT_BINDING_LIMIT: u32 = 65_536;

/// The timestamp support of the device, as the telemetry reports it.
pub(crate) struct TimingSupport {
    pub supported: bool,
    /// Why GPU time cannot be measured.
    pub reason: Option<String>,
}

/// How a window's surface is first configured.
pub(crate) struct SurfaceRequest {
    /// Window size in physical pixels.
    pub size: [u32; 2],
    /// The app asked for extended dynamic range.
    pub extended_range: bool,
    /// The window has a system material behind it: frames carry alpha.
    pub see_through: bool,
    /// Frames may be copied for a test driver.
    pub copy_frames: bool,
    pub frames_in_flight: u32,
    /// `false` while the window cannot be drawn: configured when it can.
    pub configure: bool,
}

/// What came of asking for the window's next image.
pub(super) enum FrameStart {
    Ready(FrameImage),
    /// The surface was configured again; with `redraw` the frame starts over.
    Reconfigured {
        reason: &'static str,
        redraw: bool,
    },
    Unavailable,
}
