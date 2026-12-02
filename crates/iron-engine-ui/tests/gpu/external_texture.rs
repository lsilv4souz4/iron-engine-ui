//! External textures on a real wgpu device (native; the web host runs
//! the same renderer over WebGPU). A 1920x1080 texture updated 30 times keeps
//! ONE GPU texture; color is premultiplied and sRGB-correct; textures outside
//! the damage region or the viewport are never uploaded; released textures
//! leave the renderer and the memory tracker.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use crate::support::gpu::pixel;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    GpuMemoryKind, GpuMemoryTracker, OrderedFrame, OrderedRenderer, PaintCommand, TextureFilter,
    TextureHandle,
};
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    output: wgpu::Texture,
}

fn gpu(size: [u32; 2]) -> Result<Gpu, Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("external texture output"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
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
            size: [self.output.width(), self.output.height()],
            scale: 1.0,
            clear: wgpu::Color::BLACK,
            commands,
        })?;
        self.queue.submit([encoder.finish()]);
        self.pixels()
    }

    fn pixels(&self) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let (width, height) = (self.output.width(), self.output.height());
        let pitch = (width * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("external texture pixels"),
            size: u64::from(pitch) * u64::from(height),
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
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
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
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in mapped.chunks(pitch as usize) {
            pixels.extend_from_slice(&row[..(width * 4) as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(pixels)
    }
}

fn draw_texture(texture: TextureHandle, rect: LayoutRect, radius: f32) -> PaintCommand {
    PaintCommand::ExternalTexture {
        texture,
        generation: texture.generation().unwrap_or(0),
        rect,
        uv: [0.0, 0.0, 1.0, 1.0],
        shape: rect,
        radii: [radius; 4],
        clip: LayoutRect::new(0.0, 0.0, 10_000.0, 10_000.0),
        opacity: 1.0,
        filter: TextureFilter::Linear,
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_1080p_texture_updated_30_times_reuses_one_gpu_texture(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = gpu([64, 64])?;
    let memory = GpuMemoryTracker::new();
    let mut renderer = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [64, 64],
        64 * 1024 * 1024,
        memory.clone(),
    )?;
    let (w, h) = (1920u32, 1080u32);
    let frame_bytes = (w * h * 4) as usize;
    let texture = TextureHandle::create(w, h, vec![255; frame_bytes])?;
    let rect = LayoutRect::new(0.0, 0.0, 64.0, 64.0);
    let first = gpu.draw(&mut renderer, &[draw_texture(texture, rect, 0.0)])?;
    assert_eq!(pixel(&first, 64, 32, 32), [255, 255, 255, 255]);
    let stats = renderer.last_frame_stats();
    assert_eq!(
        (
            stats.texture_draws,
            stats.texture_uploads,
            stats.texture_allocations
        ),
        (1, 1, 1)
    );
    let mut allocations = stats.texture_allocations;
    let mut uploads = stats.texture_uploads;
    for i in 0..30u8 {
        // In place: same size, new contents (a gray level per update).
        texture.write(|px| {
            for p in px.as_chunks_mut::<4>().0 {
                *p = [i * 8, i * 8, i * 8, 255];
            }
        })?;
        let out = gpu.draw(&mut renderer, &[draw_texture(texture, rect, 0.0)])?;
        // sRGB texture → linear output target.
        let c = f32::from(i * 8) / 255.0;
        let linear = if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        };
        let expected = (linear * 255.0).round() as i32;
        let got = i32::from(pixel(&out, 64, 10, 10)[0]);
        assert!(
            (got - expected).abs() <= 1,
            "update {i}: {got} vs {expected}"
        );
        let s = renderer.last_frame_stats();
        allocations += s.texture_allocations;
        uploads += s.texture_uploads;
    }
    assert_eq!(
        allocations, 1,
        "30 same-size updates must reuse the texture"
    );
    assert_eq!(uploads, 31);
    let stats = renderer.last_frame_stats();
    assert_eq!(stats.texture_live, 1);
    assert_eq!(stats.texture_bytes, frame_bytes as u64);
    assert_eq!(
        memory.snapshot().live_bytes_by_kind[GpuMemoryKind::ImageTexture as usize],
        frame_bytes as u64
    );
    // An unchanged frame is a cached scene: nothing is uploaded again.
    gpu.draw(&mut renderer, &[draw_texture(texture, rect, 0.0)])?;
    assert_eq!(renderer.last_frame_stats().texture_uploads, 0);
    // A new size replaces the texture once.
    texture.update(32, 32, vec![255; 32 * 32 * 4])?;
    gpu.draw(&mut renderer, &[draw_texture(texture, rect, 0.0)])?;
    assert_eq!(renderer.last_frame_stats().texture_allocations, 1);
    // Released: the renderer drops its copy on the next frame.
    texture.release();
    gpu.draw(&mut renderer, &[])?;
    let other = TextureHandle::create(1, 1, vec![0, 0, 0, 255])?;
    gpu.draw(&mut renderer, &[draw_texture(other, rect, 0.0)])?;
    assert_eq!(renderer.last_frame_stats().texture_live, 1);
    gpu.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(15)),
    })?;
    assert_eq!(
        memory.snapshot().live_bytes_by_kind[GpuMemoryKind::ImageTexture as usize],
        4
    );
    other.release();
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn texture_color_is_premultiplied_srgb_and_clipped_to_the_rounded_shape(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = gpu([64, 64])?;
    let mut renderer = OrderedRenderer::new(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [64, 64],
        1 << 26,
    )?;
    // linear 0.5 encoded as sRGB = 188 (what `image::premultiply_srgb_in_place` gives).
    let half = vec![188u8, 188, 188, 128];
    let texture = TextureHandle::create(1, 1, half)?;
    let rect = LayoutRect::new(0.0, 0.0, 64.0, 64.0);
    let out = gpu.draw(&mut renderer, &[draw_texture(texture, rect, 24.0)])?;
    // Linear output: 0.5 over black → 128 (±2 for rounding).
    let center = pixel(&out, 64, 32, 32);
    assert!((126..=130).contains(&center[0]), "{center:?}");
    // The corner is outside the 24-px rounded shape.
    assert_eq!(pixel(&out, 64, 1, 1), [0, 0, 0, 255]);
    texture.release();
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn textures_outside_the_viewport_or_the_damage_are_not_uploaded(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = gpu([64, 64])?;
    let mut renderer = OrderedRenderer::new(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [64, 64],
        1 << 26,
    )?;
    let texture = TextureHandle::create(4, 4, vec![255; 64])?;
    let offscreen = LayoutRect::new(200.0, 200.0, 32.0, 32.0);
    gpu.draw(&mut renderer, &[draw_texture(texture, offscreen, 0.0)])?;
    let s = renderer.last_frame_stats();
    assert_eq!(
        (s.texture_uploads, s.texture_draws, s.texture_live),
        (0, 0, 0)
    );
    texture.release();
    Ok(())
}

/// The fullscreen scene the host builds (scrim, then the presented
/// subtree inside a `Transform`) shows the texture, not the black scrim.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn fullscreen_scene_from_the_host_shows_the_texture() -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::widgets::{FullscreenController, FullscreenView, ImageSource, Md3Image};
    let _gpu = gpu_lock();
    let gpu = gpu([200, 120])?;
    let mut renderer = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [200, 120],
        64 * 1024 * 1024,
        GpuMemoryTracker::new(),
    )?;
    let texture = TextureHandle::create(16, 9, vec![255; 16 * 9 * 4])?;
    let controller = FullscreenController::new();
    let root = FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0)),
    )
    .with_child(
        FullscreenView::new(
            Md3Image::new(ImageSource::Texture(texture)).with_size(160.0, 90.0),
            controller.clone(),
        )
        .with_animated_reveal(false),
    );
    controller.enter();
    let mut app = WinitApp::new("external texture gpu", 200, 120).with_root(root);
    app.step_frame_with_now(Instant::now());
    assert!(app.build_main_scene(200, 120));
    let out = gpu.draw(&mut renderer, app.scene_commands())?;
    let center = pixel(&out, 200, 80, 45);
    texture.release();
    assert_eq!(center, [255, 255, 255, 255], "{:#?}", app.scene_commands());
    Ok(())
}
