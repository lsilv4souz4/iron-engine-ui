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
    result: Option<Result<(), String>>,
    waker: Option<Waker>,
}

/// Resolves when the map callback ran.
struct Mapped(Arc<Mutex<Mapping>>);

impl Future for Mapped {
    type Output = Result<(), String>;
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
) -> Result<ImageData, String> {
    let pending = start(device, queue, texture, rect, premultiplied)?;
    wait(device)?;
    let done = pending
        .mapped
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .result
        .take();
    done.ok_or_else(|| String::from("the GPU did not map the readback buffer"))??;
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
) -> Result<ImageData, String> {
    let pending = start(device, queue, texture, rect, premultiplied)?;
    // Native: the callback only runs inside a poll. Browser: it runs by
    // itself on a later turn of the event loop.
    #[cfg(not(target_arch = "wasm32"))]
    wait(device)?;
    Mapped(Arc::clone(&pending.mapped)).await?;
    finish(&pending)
}

/// Blocks until the submitted work (and the mapping) finished.
fn wait(device: &wgpu::Device) -> Result<(), String> {
    if cfg!(target_arch = "wasm32") {
        return Err("a browser cannot block on the GPU: use read_texture_rgba_async".into());
    }
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(15)),
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Copies the rectangle to a buffer and asks for its mapping.
fn start(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    rect: [u32; 4],
    premultiplied: bool,
) -> Result<Pending, String> {
    let [x, y, w, h] = rect;
    if w == 0 || h == 0 || x + w > texture.width() || y + h > texture.height() {
        return Err("readback rect outside the texture".into());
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
            m.result = Some(r.map_err(|e| e.to_string()));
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
fn finish(pending: &Pending) -> Result<ImageData, String> {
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
        .map_err(|e| e.to_string())?;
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
        ImageData::from_premultiplied(w, h, &pixels).ok_or_else(|| "bad size".into())
    } else {
        ImageData::from_rgba(w, h, pixels).ok_or_else(|| "bad size".into())
    }
}
