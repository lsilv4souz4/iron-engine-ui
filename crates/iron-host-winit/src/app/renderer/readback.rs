//! A frame copied back from the GPU, for test drivers.

use super::*;
use crate::app::frame_capture::{FrameCaptureError, FrameImage as Pixels};

/// A frame being read back.
pub(crate) enum Readback {
    Wgpu(Copying),
    /// Direct3D 11 reads the pixels at once.
    Direct3d11(Option<Pixels>),
}

impl Readback {
    /// Copies `image` after the frame's own commands; an error when it cannot
    /// be copied.
    pub(crate) fn record(
        gpu: &RenderDevice,
        commands: &mut FrameCommands,
        image: &FrameImage,
    ) -> Result<Self, FrameCaptureError> {
        match (gpu, commands, image) {
            (RenderDevice::Direct3d11(gpu), _, FrameImage::Direct3d11(target)) => {
                Ok(Self::Direct3d11(gpu.read(target)))
            }
            (RenderDevice::Wgpu(gpu), FrameCommands::Wgpu(encoder), image) => {
                Copying::record(gpu, encoder, image).map(Self::Wgpu)
            }
            _ => Err(FrameCaptureError::NotReadable),
        }
    }

    /// After the frame was submitted: asks the GPU to map the copy.
    pub(crate) fn map(&self) {
        if let Self::Wgpu(copying) = self {
            copying.map();
        }
    }

    /// Whether the GPU answered, and how.
    pub(crate) fn poll(&self) -> Option<Result<(), FrameCaptureError>> {
        match self {
            Self::Wgpu(copying) => copying.poll(),
            Self::Direct3d11(_) => Some(Ok(())),
        }
    }

    /// The copy as tightly packed RGBA8.
    pub(crate) fn into_pixels(self) -> Result<Pixels, FrameCaptureError> {
        match self {
            Self::Wgpu(copying) => copying.into_pixels(),
            Self::Direct3d11(pixels) => pixels.ok_or(FrameCaptureError::NotReadable),
        }
    }
}
