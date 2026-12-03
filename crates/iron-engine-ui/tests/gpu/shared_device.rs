//! F7: the app renders with its own wgpu code on the UI's device into its
//! own texture, and the UI draws that texture with zero copies (no upload,
//! no allocation, no CPU pixels). `touch` bumps the generation and wakes the
//! widgets showing it once.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use iron_engine_core::scene::texture::texture_store_stats;
use iron_engine_core::scene::TextureError;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    app_texture_count, GpuMemoryKind, GpuMemoryTracker, OrderedFrame, OrderedRenderer,
    PaintCommand, TextureFilter, TextureHandle, WgpuTextureExt,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const SIZE: u32 = 32;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    output: wgpu::Texture,
}

fn gpu() -> Result<Gpu, Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("F7 UI output"),
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    Ok(Gpu {
        device,
        queue,
        output,
    })
}

/// The app's own texture and render: a clear to `color` (linear,
/// premultiplied), submitted on the shared queue before the UI frame.
struct AppRender {
    texture: wgpu::Texture,
}

impl AppRender {
    fn new(device: &wgpu::Device) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("F7 app texture"),
            size: wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self { texture }
    }
    fn render(&self, gpu: &Gpu, color: wgpu::Color) {
        let view = self.texture.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("F7 app pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(color),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
        gpu.queue.submit([encoder.finish()]);
    }
}

impl Gpu {
    fn draw(
        &self,
        renderer: &mut OrderedRenderer,
        commands: &[PaintCommand],
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        renderer.render(OrderedFrame {
            device: &self.device,
            queue: &self.queue,
            encoder: &mut encoder,
            output: &self.output.create_view(&Default::default()),
            size: [SIZE, SIZE],
            scale: 1.0,
            clear: wgpu::Color::BLACK,
            commands,
        })?;
        self.queue.submit([encoder.finish()]);
        self.pixels()
    }

    /// Test-side check of the UI output (the UI itself never reads back).
    fn pixels(&self) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let pitch = (SIZE * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("F7 check"),
            size: u64::from(pitch) * u64::from(SIZE),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(SIZE),
                },
            },
            wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(15)),
        })?;
        rx.recv_timeout(Duration::from_secs(15))??;
        let mapped = buffer.slice(..).get_mapped_range()?;
        let mut pixels = Vec::new();
        for row in mapped.chunks(pitch as usize) {
            pixels.extend_from_slice(&row[..(SIZE * 4) as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(pixels)
    }
}

fn draw_texture(texture: TextureHandle) -> PaintCommand {
    let rect = LayoutRect::new(0.0, 0.0, SIZE as f32, SIZE as f32);
    PaintCommand::ExternalTexture {
        texture,
        generation: texture.generation().unwrap_or(0),
        rect,
        uv: [0.0, 0.0, 1.0, 1.0],
        shape: rect,
        radii: [0.0; 4],
        clip: LayoutRect::new(0.0, 0.0, 10_000.0, 10_000.0),
        opacity: 1.0,
        filter: TextureFilter::Linear,
    }
}

fn center(p: &[u8]) -> [u8; 4] {
    let at = (((SIZE / 2) * SIZE + SIZE / 2) * 4) as usize;
    [p[at], p[at + 1], p[at + 2], p[at + 3]]
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn app_texture_on_the_shared_device_is_drawn_without_upload(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = gpu()?;
    let memory = GpuMemoryTracker::new();
    let mut renderer = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [SIZE, SIZE],
        1 << 26,
        memory.clone(),
    )?;
    let app = AppRender::new(&gpu.device);
    let store_before = texture_store_stats();
    let handle = TextureHandle::from_wgpu(
        app.texture.create_view(&Default::default()),
        [16, 16],
        wgpu::TextureFormat::Rgba8UnormSrgb,
    )?;
    assert!(handle.is_gpu_backed());
    assert!(handle.frame().is_none(), "no CPU pixels");
    assert_eq!(texture_store_stats().bytes, store_before.bytes);

    // The app renders red on the shared queue, then the UI frame.
    app.render(&gpu, wgpu::Color::RED);
    let out = gpu.draw(&mut renderer, &[draw_texture(handle)])?;
    assert_eq!(
        center(&out),
        [255, 0, 0, 255],
        "the UI shows the app render"
    );
    let stats = renderer.last_frame_stats();
    assert_eq!(stats.texture_draws, 1);
    assert_eq!(stats.texture_app_draws, 1);
    assert_eq!(stats.texture_uploads, 0, "no upload");
    assert_eq!(stats.texture_upload_bytes, 0);
    assert_eq!(stats.texture_allocations, 0, "no UI-side texture");
    assert_eq!(stats.texture_bytes, 0, "the memory belongs to the app");
    assert_eq!(
        memory.snapshot().live_bytes_by_kind[GpuMemoryKind::ImageTexture as usize],
        0,
        "no UI image texture behind the app texture"
    );
    let report = memory.ui_report();
    assert!(report.tracking_enabled);
    assert_eq!(report.app_textures, 1);
    assert_eq!(
        report.total_bytes,
        report.texture_bytes + report.buffer_bytes
    );

    // Generation bump: the widget waker fires once per touch.
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    });
    handle.watch(&waker);
    app.render(&gpu, wgpu::Color::BLUE);
    let generation = handle.generation();
    handle.touch()?;
    assert_eq!(wakes.load(Ordering::Relaxed), 1, "one repaint per touch");
    assert_ne!(handle.generation(), generation);
    let out = gpu.draw(&mut renderer, &[draw_texture(handle)])?;
    assert_eq!(center(&out), [0, 0, 255, 255]);
    let stats = renderer.last_frame_stats();
    assert_eq!((stats.texture_uploads, stats.texture_allocations), (0, 0));
    assert_eq!(wakes.load(Ordering::Relaxed), 1, "drawing wakes nothing");

    // Released: the UI drops its reference to the app view.
    handle.release();
    gpu.draw(&mut renderer, &[])?;
    assert_eq!(app_texture_count(), 0);
    assert_eq!(renderer.last_frame_stats().texture_live, 0);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn replace_wgpu_swaps_the_view_and_size() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = gpu()?;
    let mut renderer = OrderedRenderer::new(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [SIZE, SIZE],
        1 << 26,
    )?;
    let first = AppRender::new(&gpu.device);
    let second = AppRender::new(&gpu.device);
    let handle = TextureHandle::from_wgpu(
        first.texture.create_view(&Default::default()),
        [16, 16],
        wgpu::TextureFormat::Rgba8UnormSrgb,
    )?;
    first.render(&gpu, wgpu::Color::RED);
    second.render(&gpu, wgpu::Color::GREEN);
    let out = gpu.draw(&mut renderer, &[draw_texture(handle)])?;
    assert_eq!(center(&out), [255, 0, 0, 255]);
    handle.replace_wgpu(
        second.texture.create_view(&Default::default()),
        [8, 8],
        wgpu::TextureFormat::Rgba8UnormSrgb,
    )?;
    assert_eq!(handle.size(), Some((8, 8)));
    let out = gpu.draw(&mut renderer, &[draw_texture(handle)])?;
    assert_eq!(center(&out), [0, 255, 0, 255]);
    assert_eq!(renderer.last_frame_stats().texture_uploads, 0);
    handle.release();
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn unsupported_formats_and_cpu_calls_are_rejected() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = gpu()?;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("F7 uint"),
        size: wgpu::Extent3d {
            width: 4,
            height: 4,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    assert_eq!(
        TextureHandle::from_wgpu(view, [4, 4], wgpu::TextureFormat::R32Uint),
        Err(TextureError::UnsupportedFormat)
    );
    let app = AppRender::new(&gpu.device);
    let handle = TextureHandle::from_wgpu(
        app.texture.create_view(&Default::default()),
        [16, 16],
        wgpu::TextureFormat::Rgba8UnormSrgb,
    )?;
    assert_eq!(handle.write(|_| {}), Err(TextureError::GpuBacked));
    let cpu = TextureHandle::create(1, 1, vec![0; 4])?;
    assert_eq!(cpu.resize_gpu_backed(2, 2), Err(TextureError::NotGpuBacked));
    cpu.release();
    handle.release();
    Ok(())
}
