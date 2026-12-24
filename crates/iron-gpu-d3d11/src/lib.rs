//! # iron-gpu-d3d11
//!
//! **Depends on:** `iron-engine-core` (paint commands, glyph atlas and quads).
//!
//! Draws the paint commands of `iron-engine-core` with Direct3D 11, the light
//! alternative to `iron-gpu-wgpu` on Windows. [`Gpu`] is the device with what
//! every window shares, [`Target`] the swapchain of one window, [`Frame`] what
//! to draw. The system library is opened by [`Gpu::new`], so a program that
//! never calls it never loads Direct3D 11. Elsewhere [`AVAILABLE`] is `false`
//! and the same API only returns [`Error::Unsupported`].

use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::paint::PaintCommand;

#[cfg(target_os = "windows")]
mod compose;
#[cfg(target_os = "windows")]
mod debug_layer;
#[cfg(target_os = "windows")]
mod device;
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod display;
#[cfg(target_os = "windows")]
mod plan;
#[cfg(not(target_os = "windows"))]
mod unsupported;

#[cfg(target_os = "windows")]
pub use device::{wait_signal, Gpu, Target};
#[cfg(target_os = "windows")]
pub use display::extended_white;
#[cfg(not(target_os = "windows"))]
pub use unsupported::{extended_white, wait_signal, Gpu, Target};

/// The signal of a wgpu surface drawn with Direct3D 12, for [`wait_signal`],
/// when its instance left the wait to the app
/// (`Dx12UseFrameLatencyWaitableObject::DontWait`). It is made again by each
/// `configure`: ask for it whenever it is needed. `None` with another API.
#[cfg(feature = "wgpu")]
#[cfg_attr(not(target_os = "windows"), allow(unused_variables))]
pub fn wgpu_frame_signal(surface: &wgpu::Surface<'_>) -> Option<isize> {
    #[cfg(target_os = "windows")]
    #[allow(unsafe_code)]
    // SAFETY: the surface is only read, and the handle is not closed.
    unsafe {
        let surface = surface.as_hal::<wgpu::hal::api::Dx12>()?;
        surface.waitable_handle().map(|handle| handle.0 as isize)
    }
    #[cfg(not(target_os = "windows"))]
    None
}

/// Whether this system has Direct3D 11.
pub const AVAILABLE: bool = cfg!(target_os = "windows");

/// What this backend offers, under the contract of
/// [`backend_contract`](iron_engine_core::scene::backend_contract): it draws
/// every kind of command and extended range, and refuses vector scenes with
/// layers and app textures that live on the GPU (counted in
/// [`Stats::skipped`]). It lends no device to the app, shows no video
/// without a copy, repaints whole frames and does not time its passes.
/// `tests/contract.rs` checks the declaration against what it draws.
pub const CAPABILITIES: iron_engine_core::scene::backend_contract::BackendCapabilities =
    iron_engine_core::scene::backend_contract::BackendCapabilities {
        name: "direct3d11",
        vector_layers: false,
        gpu_textures: false,
        device_access: false,
        zero_copy_video: false,
        partial_repaint: false,
        extended_range: true,
        gpu_timing: false,
    };

/// Why something was not made or drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// This system has no Direct3D 11.
    Unsupported,
    /// The system answered without what was asked for.
    Missing(&'static str),
    /// A call failed; the system's message.
    System(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("Direct3D 11 is only available on Windows"),
            Self::Missing(what) => write!(f, "Direct3D 11: {what}"),
            Self::System(message) => write!(f, "Direct3D 11: {message}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<&'static str> for Error {
    fn from(what: &'static str) -> Self {
        Self::Missing(what)
    }
}

/// The graphics card in use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Adapter {
    /// Its name, as the system shows it.
    pub name: String,
    /// PCI vendor.
    pub vendor: u32,
    /// PCI device.
    pub device: u32,
    /// Has memory of its own (not an integrated card).
    pub discrete: bool,
    /// Draws on the CPU, without a card.
    pub software: bool,
}

/// How serious a [`DebugMessage`] is, the worst last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum DebugSeverity {
    /// Something that happened.
    Info,
    /// Allowed, and probably not what was meant.
    Warning,
    /// A call that does nothing, or not what was asked.
    Error,
    /// Memory was damaged; what follows is not reliable.
    Corruption,
}

/// What the debug layer of Direct3D 11 says about a call
/// (see [`Gpu::with_debug_layer`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DebugMessage {
    /// How serious it is.
    pub severity: DebugSeverity,
    /// The number of this kind of message (`D3D11_MESSAGE_ID`).
    pub id: i32,
    /// The system's text.
    pub text: String,
}

impl std::fmt::Display for DebugMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Direct3D 11 {:?} #{}: {}",
            self.severity, self.id, self.text
        )
    }
}

/// Shapes and, over them, text.
#[derive(Debug, Clone, Copy)]
pub struct Layer<'a> {
    /// The shapes.
    pub primitives: &'a [GpuPrimitiveInstance],
    /// The text.
    pub text: &'a [TextDrawCommand],
}

/// What a frame shows.
#[derive(Debug, Clone, Copy)]
pub enum Content<'a> {
    /// Paint commands in painter order.
    Commands(&'a [PaintCommand]),
    /// A scene without effects: the widgets and, over them, the overlays.
    Layers([Layer<'a>; 2]),
}

/// One frame to draw.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    /// What to draw.
    pub content: Content<'a>,
    /// Linear color behind everything, not premultiplied. An alpha below 1
    /// lets the desktop through a [`Gpu::see_through_target`].
    pub clear: [f32; 4],
    /// Physical pixels per logical pixel.
    pub scale: f32,
    /// Compose in the half-float scene texture even when nothing needs it.
    pub composed: bool,
}

/// What a frame drew.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    /// Shapes.
    pub primitives: usize,
    /// Glyph quads.
    pub glyphs: usize,
    /// Vector scenes.
    pub vectors: usize,
    /// App textures.
    pub textures: usize,
    /// Materials.
    pub materials: usize,
    /// Opacity and effect groups.
    pub groups: usize,
    /// Commands this renderer does not draw: vector scenes with canvas layers
    /// and textures that live in a wgpu device.
    pub skipped: usize,
}
