//! Video frames from the Android decoder shown without any copy.
//!
//! **Depends on:** `iron-gpu-wgpu` (YUV to RGB color matrices, `video_yuv`), `iron-engine-runtime` (the conductor creates the thread that frees the objects of a busy GPU, where Vulkan exists).
//!
//! The decoder hands each frame over as an `AHardwareBuffer` in a YCbCr
//! format only the driver knows. `VideoFrames::import` imports that buffer
//! into Vulkan as is and converts it to RGB on the GPU through a YCbCr
//! sampler, writing a [`wgpu::Texture`] the app shows as an
//! `ExternalTexture`, as it does today with `iron_gpu_wgpu::video_yuv`.
//!
//! wgpu does not expose the YCbCr sampler, so the device must be opened by
//! [`request_device`] (the host does that) and the conversion pass is
//! written in Vulkan directly. The `unsafe` code of the crate is all in its
//! Vulkan module.
//!
//! Where the device lacks the sampler or the import (not Vulkan, an old
//! driver), [`VideoFrames::new`] answers [`VideoError::Unsupported`] and the
//! app keeps the `iron_gpu_wgpu::video_yuv` path. On Windows the Vulkan path is
//! built with the feature `vulkan` (off by default).
//!
//! ```no_run
//! # fn frame(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<(), iron_video::VideoError> {
//! use iron_video::{Nv12, VideoFrames};
//! // The host opened `device` with `request_device` after `set_enabled(true)`.
//! let mut frames = VideoFrames::new(device, queue)?;
//! let (y, uv) = (vec![16u8; 64 * 32], vec![128u8; 64 * 16]);
//! let mut encoder = device.create_command_encoder(&Default::default());
//! let texture = frames.convert_nv12(&mut encoder, &Nv12::new(64, 32, &y, &uv))?.clone();
//! queue.submit([encoder.finish()]);
//! # let _ = texture; Ok(()) }
//! ```

#[cfg(any(
    all(windows, feature = "vulkan"),
    target_os = "linux",
    target_os = "android"
))]
mod spirv;
#[cfg(any(
    all(windows, feature = "vulkan"),
    target_os = "linux",
    target_os = "android"
))]
#[allow(unsafe_code)]
mod vulkan;

pub use iron_gpu_wgpu::video_yuv::Matrix;

/// Colour of the frames: matrix and range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    /// BT.601 or BT.709.
    pub matrix: Matrix,
    /// Full range (0–255) instead of the limited video range (16–235).
    pub full_range: bool,
}

impl Default for Color {
    fn default() -> Self {
        Self {
            matrix: Matrix::Bt709,
            full_range: false,
        }
    }
}

/// An NV12 frame in memory (the desktop and test path): a `width × height`
/// luma plane and a half-size interleaved CbCr plane, rows packed.
#[derive(Debug, Clone, Copy)]
pub struct Nv12<'a> {
    /// Width in pixels (even).
    pub width: u32,
    /// Height in pixels (even).
    pub height: u32,
    /// Luma, `width × height` bytes.
    pub y: &'a [u8],
    /// Cb and Cr interleaved, `width × height / 2` bytes.
    pub uv: &'a [u8],
    /// Colour of the frame.
    pub color: Color,
}

impl<'a> Nv12<'a> {
    /// A BT.709 limited-range frame.
    pub fn new(width: u32, height: u32, y: &'a [u8], uv: &'a [u8]) -> Self {
        Self {
            width,
            height,
            y,
            uv,
            color: Color::default(),
        }
    }

    /// The same frame with `color`.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
}

/// Why a frame was not converted.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum VideoError {
    /// The device was not opened by [`request_device`], is not Vulkan or
    /// has no YCbCr sampler (or no buffer import): use `iron_gpu_wgpu::video_yuv`.
    Unsupported,
    /// The frame's size or planes do not add up.
    BadFrame,
    /// A Vulkan call failed: the step and the `VkResult` code.
    Vulkan(&'static str, i32),
    /// The GPU did not finish earlier frames within the wait limit. Nothing
    /// changed (the previous frame still stands): call again on the next frame.
    Busy,
}

impl std::fmt::Display for VideoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("zero-copy video is not available on this device"),
            Self::BadFrame => f.write_str("the video frame's size or planes do not add up"),
            Self::Vulkan(step, code) => write!(f, "Vulkan failed at {step} ({code})"),
            Self::Busy => f.write_str("the GPU is still busy with earlier video frames"),
        }
    }
}

impl std::error::Error for VideoError {}

static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turns on the device setup of [`request_device`] (off by default, so a
/// host that calls it unconditionally opens its device as before).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, std::sync::atomic::Ordering::Release);
}

/// Opens the device for `adapter`. When turned on ([`set_enabled`]) and the
/// adapter has them, with what [`VideoFrames`] needs: the YCbCr sampler and,
/// on Android, the `AHardwareBuffer` import. Otherwise (or off Vulkan) it is
/// `adapter.request_device(desc)`.
pub async fn request_device(
    adapter: &wgpu::Adapter,
    desc: &wgpu::DeviceDescriptor<'_>,
) -> Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError> {
    #[cfg(any(
        all(windows, feature = "vulkan"),
        target_os = "linux",
        target_os = "android"
    ))]
    {
        // Forget the last reason first: a failed open below keeps the new one.
        vulkan::forget_refusal();
        if ENABLED.load(std::sync::atomic::Ordering::Acquire) {
            if let Some(pair) = vulkan::open_device(adapter, desc) {
                return Ok(pair);
            }
        }
        // An ordinary device has no sampler path, even if the handle of a
        // dropped device that had it comes back.
        let pair = adapter.request_device(desc).await?;
        vulkan::forget_capability(&pair.0);
        Ok(pair)
    }
    #[cfg(not(any(
        all(windows, feature = "vulkan"),
        target_os = "linux",
        target_os = "android"
    )))]
    adapter.request_device(desc).await
}

/// Why the device last opened by [`request_device`] lacks the YCbCr path
/// (or, on Android, the hardware buffer import): the reason is kept, not
/// dropped. `None` when `VideoFrames` has what it needs, or where the Vulkan
/// path is not built (Apple, the web, Windows without the feature `vulkan`).
pub fn device_refusal() -> Option<String> {
    #[cfg(any(
        all(windows, feature = "vulkan"),
        target_os = "linux",
        target_os = "android"
    ))]
    {
        vulkan::refusal()
    }
    #[cfg(not(any(
        all(windows, feature = "vulkan"),
        target_os = "linux",
        target_os = "android"
    )))]
    {
        None
    }
}

/// Whether `device` imports decoder buffers without copy
/// (`VideoFrames::import`). The answer belongs to that device: it is `false`
/// for a device not opened by [`request_device`] with the sampler path.
pub fn zero_copy_available(device: &wgpu::Device) -> bool {
    #[cfg(any(
        all(windows, feature = "vulkan"),
        target_os = "linux",
        target_os = "android"
    ))]
    {
        vulkan::hardware_buffer_enabled(device)
    }
    #[cfg(not(any(
        all(windows, feature = "vulkan"),
        target_os = "linux",
        target_os = "android"
    )))]
    {
        let _ = device;
        false
    }
}

/// Converts video frames to one RGBA texture (`Rgba8Unorm`, sampled only),
/// recreated when the frame size changes.
///
/// Each conversion is recorded into the caller's encoder; submit it before
/// the next call. The texture may only be sampled (an `ExternalTexture`),
/// never copied or drawn into.
pub struct VideoFrames {
    #[cfg(any(
        all(windows, feature = "vulkan"),
        target_os = "linux",
        target_os = "android"
    ))]
    engine: vulkan::Engine,
}

impl std::fmt::Debug for VideoFrames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoFrames")
            .field("texture", &self.texture().map(|t| t.size()))
            .finish()
    }
}

impl VideoFrames {
    /// Frames for `device` (opened by [`request_device`]).
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Self, VideoError> {
        #[cfg(any(
            all(windows, feature = "vulkan"),
            target_os = "linux",
            target_os = "android"
        ))]
        {
            Ok(Self {
                engine: vulkan::Engine::new(device, queue)?,
            })
        }
        #[cfg(not(any(
            all(windows, feature = "vulkan"),
            target_os = "linux",
            target_os = "android"
        )))]
        {
            let _ = (device, queue);
            Err(VideoError::Unsupported)
        }
    }

    /// The RGBA texture of the last converted frame.
    pub fn texture(&self) -> Option<&wgpu::Texture> {
        #[cfg(any(
            all(windows, feature = "vulkan"),
            target_os = "linux",
            target_os = "android"
        ))]
        {
            self.engine.texture()
        }
        #[cfg(not(any(
            all(windows, feature = "vulkan"),
            target_os = "linux",
            target_os = "android"
        )))]
        {
            None
        }
    }

    /// Uploads an NV12 frame and converts it with the same pass the decoder
    /// buffers go through (desktop and tests).
    pub fn convert_nv12(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Nv12<'_>,
    ) -> Result<&wgpu::Texture, VideoError> {
        #[cfg(any(
            all(windows, feature = "vulkan"),
            target_os = "linux",
            target_os = "android"
        ))]
        {
            self.engine.convert_nv12(encoder, frame)
        }
        #[cfg(not(any(
            all(windows, feature = "vulkan"),
            target_os = "linux",
            target_os = "android"
        )))]
        {
            let _ = (encoder, frame);
            Err(VideoError::Unsupported)
        }
    }

    /// Imports a decoder buffer (`AImage_getHardwareBuffer`) without copy
    /// and converts it. `color` overrides what the driver suggests (from
    /// the `MediaFormat` of the track). Wait for the image's fence before
    /// the call; the buffer is kept until the GPU is done with it.
    ///
    /// The conversion is recorded as raw Vulkan commands, and wgpu refuses
    /// its own passes in an encoder that holds them: give this call an
    /// encoder of its own and submit it before the passes that sample the
    /// texture. The same holds for [`convert_nv12`](Self::convert_nv12).
    #[cfg(target_os = "android")]
    pub fn import(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        buffer: &ndk::hardware_buffer::HardwareBuffer,
        color: Option<Color>,
    ) -> Result<&wgpu::Texture, VideoError> {
        self.engine.import(encoder, buffer, color)
    }
}
