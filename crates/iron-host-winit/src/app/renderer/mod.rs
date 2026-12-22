//! The renderer boundary: everything the host knows about the graphics API.
//!
//! The host lays a window out and turns its tree into paint commands; from
//! there on it talks to two objects only:
//!
//! * [`RenderDevice`], one for the whole app: the open device, its pipelines
//!   and the service that follows its submissions;
//! * [`WindowSurface`], one per window: the swapchain, the kept frame of
//!   partial repaint and the executor of scenes with effects.
//!
//! [`WindowFrame`] is the order of one frame (acquire, record, submit,
//! present), written once for the main window and the secondary ones.
//!
//! Both are one of two renderers (`backend.rs`): wgpu (`device.rs`,
//! `surface.rs`) or Direct3D 11 (`direct3d11.rs`). Only the one the app chose
//! ([`GraphicsApi`]) is opened.
//!
//! No type of the graphics API crosses this boundary: the host passes the
//! opaque [`FrameImage`] and [`FrameCommands`] along. What an app asks of the
//! device itself (`WinitApp::gpu_context`, its textures, 3D) comes from
//! [`RenderDevice::context`]. The test `tests/renderer_boundary.rs` keeps the
//! rest of the host free of API types, so that another renderer only has to
//! be written here.

use super::*;

mod backend;
#[cfg(feature = "wgpu")]
mod copying;
#[cfg(feature = "wgpu")]
mod device;
mod direct3d11;
mod frame;
mod frame_turn;
mod readback;
#[cfg(feature = "wgpu")]
mod record;
mod request;
mod shown_frame;
#[cfg(feature = "wgpu")]
mod surface;
#[cfg(feature = "wgpu")]
mod surface_config;
#[cfg(not(feature = "wgpu"))]
mod without_wgpu;

#[cfg(feature = "wgpu")]
use copying::Copying;
#[cfg(feature = "wgpu")]
use device::{Encoder, OwnTexture, SwapchainImage, WgpuDevice, WgpuOpened, WgpuSeed};
use request::{FrameStart, TimingSupport};
#[cfg(feature = "wgpu")]
use surface::WgpuSurface;
#[cfg(not(feature = "wgpu"))]
use without_wgpu::{
    Copying, Encoder, OwnTexture, SwapchainImage, WgpuDevice, WgpuOpened, WgpuSeed, WgpuSurface,
};

pub(crate) use backend::{DeviceSeed, OpenedDevice, RenderDevice, WindowSurface};
#[cfg(feature = "wgpu")]
pub(crate) use device::forget_device;
pub(crate) use frame::{FrameScene, WindowFrame};
pub(crate) use frame_turn::TurnState;
pub(crate) use readback::Readback;
pub(crate) use request::{DeviceOptions, DeviceRequest, SurfaceRequest, DEFAULT_BINDING_LIMIT};
#[cfg(not(feature = "wgpu"))]
pub(crate) use without_wgpu::forget_device;

#[cfg(all(test, feature = "wgpu"))]
pub(crate) use {frame::uses_ordered_executor, record::render_ordered_scene};

/// The names of what a backend declares it may refuse to draw, for the
/// telemetry.
pub(crate) fn refusal_names(
    offer: &iron_engine_core::scene::backend_contract::BackendCapabilities,
) -> Vec<String> {
    offer.refusals().map(|r| r.as_str().to_owned()).collect()
}

/// The image a frame is drawn into.
pub(crate) enum FrameImage {
    /// The window's next swapchain image.
    Screen(SwapchainImage),
    /// A texture of the window's size, never presented.
    Offscreen(OwnTexture),
    /// Either of them with Direct3D 11.
    Direct3d11(Box<iron_gpu_d3d11::Target>),
}

/// The commands of one frame.
pub(crate) enum FrameCommands {
    /// Recorded and not submitted yet.
    Wgpu(Encoder),
    /// Direct3D 11 takes each command as it is drawn.
    Done,
}

/// What the backend of `api` declares.
pub(super) fn capabilities_of(
    api: super::GraphicsApi,
) -> iron_engine_core::scene::backend_contract::BackendCapabilities {
    match api {
        super::GraphicsApi::Wgpu => iron_gpu_wgpu::CAPABILITIES,
        super::GraphicsApi::Direct3d11 => iron_gpu_d3d11::CAPABILITIES,
    }
}
