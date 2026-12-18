//! Canvas: reads GPU pixels as [`ImageData`] (the GPU path of
//! `getImageData`). Copies the texture to a mappable buffer and waits for the GPU
//! (blocking on native; on the web the mapping only finishes on the next turn of the
//! event loop, so there the reading is [`read_texture_rgba_async`], awaited
//! outside the frame).
use iron_engine_core::scene::bitmap::ImageData;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

/// Why a texture could not be read back as pixels.
#[derive(Debug)]
#[non_exhaustive]
pub enum TextureReadbackError {
    /// The rectangle is empty or reaches outside the texture.
    RectOutsideTexture {
        /// The requested `[x, y, w, h]`.
        rect: [u32; 4],
        /// Width of the texture.
        width: u32,
        /// Height of the texture.
        height: u32,
    },
    /// A browser cannot block on the GPU: [`read_texture_rgba_async`] reads there.
    BlockingUnsupported,
    /// Waiting for the GPU failed (timeout or lost device).
    Poll(wgpu::PollError),
    /// The GPU refused to map the readback buffer.
    Map(wgpu::BufferAsyncError),
    /// The GPU finished without running the map callback.
    NotMapped,
    /// The mapped buffer could not be viewed.
    MappedRange(wgpu::MapRangeError),
    /// The pixels do not fit an image of this size.
    ImageSize {
        /// Width of the rectangle.
        width: u32,
        /// Height of the rectangle.
        height: u32,
    },
}

impl std::fmt::Display for TextureReadbackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RectOutsideTexture {
                rect,
                width,
                height,
            } => write!(
                f,
                "readback rect outside the texture ({rect:?} in {width}x{height})"
            ),
            Self::BlockingUnsupported => {
                f.write_str("a browser cannot block on the GPU: use read_texture_rgba_async")
            }
            Self::Poll(error) => error.fmt(f),
            Self::Map(error) => error.fmt(f),
            Self::NotMapped => f.write_str("the GPU did not map the readback buffer"),
            Self::MappedRange(error) => error.fmt(f),
            Self::ImageSize { width, height } => write!(f, "bad size ({width}x{height})"),
        }
    }
}

impl std::error::Error for TextureReadbackError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Poll(error) => Some(error),
            Self::Map(error) => Some(error),
            Self::MappedRange(error) => Some(error),
            _ => None,
        }
    }
}

/// A copy of a texture rectangle on its way to a mapped buffer.
struct Pending {
    buffer: wgpu::Buffer,
    mapped: Arc<Mutex<Mapping>>,
    w: u32,
    h: u32,
    pitch: u32,
    bgra: bool,
    premultiplied: bool,
}

/// What the map callback left, and who waits for it.
#[derive(Default)]
struct Mapping {
    result: Option<Result<(), wgpu::BufferAsyncError>>,
    waker: Option<Waker>,
}

/// Resolves when the map callback ran.
struct Mapped(Arc<Mutex<Mapping>>);

impl Future for Mapped {
    type Output = Result<(), wgpu::BufferAsyncError>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut m = self.0.lock().unwrap_or_else(|p| p.into_inner());
        match m.result.take() {
            Some(result) => Poll::Ready(result),
            None => {
                m.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// Reads the rectangle `[x, y, w, h]` of `texture` (RGBA8 or BGRA8 format, with
/// `COPY_SRC`) as non-premultiplied RGBA pixels. `premultiplied` says
/// whether the texture stores premultiplied alpha (the renderer's target does).
///
/// Blocks until the GPU answers, which a browser never lets happen: on
/// wasm32 it returns an error; use [`read_texture_rgba_async`] there.
pub fn read_texture_rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    rect: [u32; 4],
    premultiplied: bool,
) -> Result<ImageData, TextureReadbackError> {
    let pending = start(device, queue, texture, rect, premultiplied)?;
    wait(device)?;
    let done = pending
        .mapped
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .result
        .take();
    done.ok_or(TextureReadbackError::NotMapped)?
        .map_err(TextureReadbackError::Map)?;
    finish(&pending)
}

/// [`read_texture_rgba`] without blocking: the same pixels, awaited. It is
/// the reading that works in a browser (and works on native too).
pub async fn read_texture_rgba_async(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    rect: [u32; 4],
    premultiplied: bool,
) -> Result<ImageData, TextureReadbackError> {
    let pending = start(device, queue, texture, rect, premultiplied)?;
    // Native: the callback only runs inside a poll. Browser: it runs by
    // itself on a later turn of the event loop.
    #[cfg(not(target_arch = "wasm32"))]
    wait(device)?;
    Mapped(Arc::clone(&pending.mapped))
        .await
        .map_err(TextureReadbackError::Map)?;
    finish(&pending)
}

/// Blocks until the submitted work (and the mapping) finished.
fn wait(device: &wgpu::Device) -> Result<(), TextureReadbackError> {
    if cfg!(target_arch = "wasm32") {
        return Err(TextureReadbackError::BlockingUnsupported);
    }
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(15)),
        })
        .map(|_| ())
        .map_err(TextureReadbackError::Poll)
}

/// Copies the rectangle to a buffer and asks for its mapping.
fn start(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    rect: [u32; 4],
    premultiplied: bool,
) -> Result<Pending, TextureReadbackError> {
    let [x, y, w, h] = rect;
    let inside = |start: u32, len: u32, end: u32| start.checked_add(len).is_some_and(|e| e <= end);
    if w == 0 || h == 0 || !inside(x, w, texture.width()) || !inside(y, h, texture.height()) {
        return Err(TextureReadbackError::RectOutsideTexture {
            rect,
            width: texture.width(),
            height: texture.height(),
        });
    }
    let bgra = matches!(
        texture.format(),
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );
    let pitch = (w * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("canvas readback"),
        size: u64::from(pitch) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let mapped = Arc::new(Mutex::new(Mapping::default()));
    let slot = Arc::clone(&mapped);
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let waker = {
            let mut m = slot.lock().unwrap_or_else(|p| p.into_inner());
            m.result = Some(r);
            m.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    });
    Ok(Pending {
        buffer,
        mapped,
        w,
        h,
        pitch,
        bgra,
        premultiplied,
    })
}

/// Reads the mapped buffer as an image.
fn finish(pending: &Pending) -> Result<ImageData, TextureReadbackError> {
    let Pending {
        buffer,
        w,
        h,
        pitch,
        bgra,
        premultiplied,
        ..
    } = pending;
    let (w, h, pitch) = (*w, *h, *pitch);
    let mapped = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(TextureReadbackError::MappedRange)?;
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for row in mapped.chunks(pitch as usize) {
        pixels.extend(row.iter().take((w * 4) as usize));
    }
    drop(mapped);
    buffer.unmap();
    if *bgra {
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
    }
    if *premultiplied {
        ImageData::from_premultiplied(w, h, &pixels)
    } else {
        ImageData::from_rgba(w, h, pixels)
    }
    .ok_or(TextureReadbackError::ImageSize {
        width: w,
        height: h,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readback_errors_keep_their_data_and_text() {
        let err = TextureReadbackError::RectOutsideTexture {
            rect: [0, 0, 9, 1],
            width: 8,
            height: 8,
        };
        assert!(matches!(
            err,
            TextureReadbackError::RectOutsideTexture { width: 8, .. }
        ));
        assert_eq!(
            err.to_string(),
            "readback rect outside the texture ([0, 0, 9, 1] in 8x8)"
        );
        assert_eq!(
            TextureReadbackError::BlockingUnsupported.to_string(),
            "a browser cannot block on the GPU: use read_texture_rgba_async"
        );
        assert_eq!(
            TextureReadbackError::NotMapped.to_string(),
            "the GPU did not map the readback buffer"
        );
        let map = TextureReadbackError::Map(wgpu::BufferAsyncError);
        assert_eq!(map.to_string(), wgpu::BufferAsyncError.to_string());
        assert!(std::error::Error::source(&map).is_some());
        assert_eq!(
            TextureReadbackError::ImageSize {
                width: 2,
                height: 3
            }
            .to_string(),
            "bad size (2x3)"
        );
    }
}
