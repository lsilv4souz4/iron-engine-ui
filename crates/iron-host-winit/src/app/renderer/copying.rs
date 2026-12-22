//! The copy of a frame from a wgpu device to memory.

use super::*;
use crate::app::frame_capture::{FrameCaptureError, FrameImage as Pixels};
use std::sync::{Arc, Mutex};

/// A frame on its way from a wgpu device.
pub(crate) struct Copying {
    device: wgpu::Device,
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    padded_row: u32,
    format: wgpu::TextureFormat,
    mapped: Arc<Mutex<MapState>>,
}

/// Where the mapping of the copy stands. Asked once: a second request on a
/// buffer whose first one is pending fails, and its error could reach the
/// capture in place of the first one's answer (frames submitted faster than
/// the GPU answers made captures fail now and then).
#[derive(Debug, Default)]
enum MapState {
    #[default]
    Unasked,
    Pending,
    Answered(Result<(), wgpu::BufferAsyncError>),
}

impl MapState {
    /// Marks the map as asked; `false` when it already was.
    fn ask(&mut self) -> bool {
        if !matches!(self, Self::Unasked) {
            return false;
        }
        *self = Self::Pending;
        true
    }

    /// The answer, once; the state stays asked.
    fn take_answer(&mut self) -> Option<Result<(), wgpu::BufferAsyncError>> {
        match std::mem::replace(self, Self::Pending) {
            Self::Answered(answer) => Some(answer),
            other => {
                *self = other;
                None
            }
        }
    }
}

/// Bytes per row of a copy: a multiple of 256.
fn padded_row(width: u32) -> u32 {
    (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT
}

impl Copying {
    /// Records the copy of `image` after the frame's own commands; an error
    /// when the image cannot be copied.
    pub(super) fn record(
        gpu: &WgpuDevice,
        encoder: &mut Encoder,
        image: &FrameImage,
    ) -> Result<Self, FrameCaptureError> {
        let texture = match image {
            FrameImage::Screen(image) => &image.texture,
            FrameImage::Offscreen(texture) => texture,
            FrameImage::Direct3d11(_) => return Err(FrameCaptureError::NotReadable),
        };
        let format = texture.format();
        let readable = matches!(
            format,
            wgpu::TextureFormat::Rgba8Unorm
                | wgpu::TextureFormat::Rgba8UnormSrgb
                | wgpu::TextureFormat::Bgra8Unorm
                | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let usage = texture.usage();
        if !usage.contains(wgpu::TextureUsages::COPY_SRC) || !readable {
            return Err(FrameCaptureError::NotCopyable { format, usage });
        }
        let (width, height) = (texture.width(), texture.height());
        let padded_row = padded_row(width);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("iron frame capture"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        Ok(Self {
            device: gpu.device.clone(),
            buffer,
            width,
            height,
            padded_row,
            format,
            mapped: Arc::default(),
        })
    }

    /// After the frame was submitted: asks the GPU to map the copy.
    /// Every frame submitted while the copy waits calls this; only the first
    /// asks.
    pub(super) fn map(&self) {
        let Ok(mut mapped) = self.mapped.lock() else {
            return;
        };
        if !mapped.ask() {
            return;
        }
        drop(mapped);
        let slot = self.mapped.clone();
        self.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                if let Ok(mut slot) = slot.lock() {
                    *slot = MapState::Answered(result);
                }
            });
    }

    /// Whether the GPU answered, and how. Native: lets the device run the map
    /// callback. The web resolves it.
    pub(super) fn poll(&self) -> Option<Result<(), FrameCaptureError>> {
        let _ = self.device.poll(wgpu::PollType::Poll);
        let answer = self.mapped.lock().ok()?.take_answer()?;
        Some(answer.map_err(FrameCaptureError::Map))
    }

    /// The mapped copy as tightly packed RGBA8.
    pub(super) fn into_pixels(self) -> Result<Pixels, FrameCaptureError> {
        let bgra = matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let row = (self.width * 4) as usize;
        let mut rgba = Vec::with_capacity(row * self.height as usize);
        {
            let Ok(mapped) = self.buffer.slice(..).get_mapped_range() else {
                return Err(FrameCaptureError::NotReadable);
            };
            for line in mapped.chunks(self.padded_row as usize) {
                let Some(line) = line.get(..row) else {
                    continue;
                };
                if bgra {
                    for [b, g, r, a] in line.as_chunks::<4>().0 {
                        rgba.extend_from_slice(&[*r, *g, *b, *a]);
                    }
                } else {
                    rgba.extend_from_slice(line);
                }
            }
        }
        self.buffer.unmap();
        Ok((self.width, self.height, rgba))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
mod tests {
    use super::MapState;

    #[test]
    fn the_map_is_asked_once_and_answered_once() {
        let mut state = MapState::default();
        assert!(state.ask());
        // The frames submitted while the GPU has not answered ask nothing.
        assert!(!state.ask());
        assert!(state.take_answer().is_none());
        state = MapState::Answered(Ok(()));
        assert!(!state.ask(), "an answered map is not asked again");
        assert!(matches!(state.take_answer(), Some(Ok(()))));
        assert!(state.take_answer().is_none());
        assert!(!state.ask());
    }
}
