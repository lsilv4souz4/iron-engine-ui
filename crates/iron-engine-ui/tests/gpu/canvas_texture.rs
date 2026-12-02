//! The 2D canvas reaches the screen through the external-texture path
//! on a real wgpu device; the web host runs the same renderer. A
//! polyline of 10 000 segments, a filled path and a clipped rectangle land on
//! the expected pixels, and redrawing the canvas rewrites the SAME texture.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use crate::support::gpu::pixel;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    Canvas2D, CanvasColor, GpuMemoryTracker, OrderedFrame, OrderedRenderer, PaintCommand, Path2D,
};
use std::time::Duration;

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
        label: Some("canvas texture output"),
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
            label: Some("canvas texture pixels"),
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

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn canvas_strokes_fills_and_clips_reach_the_gpu() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = gpu([64, 64])?;
    let mut renderer = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [64, 64],
        64 * 1024 * 1024,
        GpuMemoryTracker::new(),
    )?;
    let red = CanvasColor::rgba(255, 0, 0, 255);
    let blue = CanvasColor::rgba(0, 0, 255, 255);
    let mut canvas = Canvas2D::new(64.0, 64.0, 1.0);
    // 10 000 segments zig-zagging over the top band (y 4..12).
    let pts: Vec<(f32, f32)> = (0..=10_000)
        .map(|i| (i as f32 * 0.0064, if i % 2 == 0 { 4.0 } else { 12.0 }))
        .collect();
    canvas.stroke_polyline(&pts, 1.0, red);
    if canvas.stats().segments != 10_000 {
        return Err("10 000 segmentos".into());
    }
    // Filled triangle in the bottom-left corner.
    let mut tri = Path2D::new();
    tri.move_to(0.0, 40.0)
        .line_to(24.0, 64.0)
        .line_to(0.0, 64.0);
    canvas.fill_path(&tri, blue);
    // A rectangle clipped to the right half.
    canvas.save();
    canvas.clip_rect(LayoutRect::new(32.0, 0.0, 32.0, 64.0));
    canvas.fill_rect(LayoutRect::new(16.0, 24.0, 48.0, 8.0), blue);
    canvas.restore();

    let mut slot = None;
    let texture = canvas.upload(&mut slot)?;
    let rect = LayoutRect::new(0.0, 0.0, 64.0, 64.0);
    let command = Canvas2D::paint_command(texture, rect, rect).ok_or("no command")?;
    let out = gpu.draw(&mut renderer, std::slice::from_ref(&command))?;
    let checks = [
        ((30, 8), [255, 0, 0, 255], "zig-zag band"),
        ((2, 62), [0, 0, 255, 255], "triangle"),
        ((40, 28), [0, 0, 255, 255], "clipped rect inside"),
        ((20, 28), [0, 0, 0, 255], "clipped rect outside"),
    ];
    for ((x, y), want, what) in checks {
        let got = pixel(&out, 64, x, y);
        if got != want {
            return Err(format!("{what}: {got:?} != {want:?}").into());
        }
    }
    if renderer.last_frame_stats().texture_allocations != 1 {
        return Err("one allocation".into());
    }

    // Redraw: same texture, new generation, one upload and no allocation.
    canvas.clear(CanvasColor::TRANSPARENT);
    canvas.fill_rect(rect, red);
    let again = canvas.upload(&mut slot)?;
    if again != texture {
        return Err("same texture".into());
    }
    let command = Canvas2D::paint_command(again, rect, rect).ok_or("no command")?;
    let out = gpu.draw(&mut renderer, std::slice::from_ref(&command))?;
    if pixel(&out, 64, 20, 28) != [255, 0, 0, 255] {
        return Err("redrawn".into());
    }
    let stats = renderer.last_frame_stats();
    if (stats.texture_uploads, stats.texture_allocations) != (1, 0) {
        return Err(format!("reuse: {stats:?}").into());
    }
    texture.release();
    Ok(())
}
