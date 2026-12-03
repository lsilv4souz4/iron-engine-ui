//! A static SVG parsed by `iron_engine_core::svg` and drawn by the GPU
//! vector pipeline (`PaintCommand::Vector`) on a real wgpu device. The
//! pixels are read back and checked at known spots (solid rect, circle,
//! linear gradient, clip path, group opacity), and the bulk is compared
//! with the CPU reference (`Canvas2D::replay`) of the same scene.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support::gpu::{block_on, gpu_lock, pixel};
use iron_engine_core::svg::{parse_svg, SvgLimits};
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{Canvas2D, GpuMemoryTracker, OrderedFrame, OrderedRenderer};
use std::time::Duration;

type Res<T = ()> = Result<T, Box<dyn std::error::Error>>;

const W: u32 = 80;
const H: u32 = 80;

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
  <defs>
    <linearGradient id="g" x1="0" x2="1">
      <stop offset="0" stop-color="#000"/><stop offset="1" stop-color="#fff"/>
    </linearGradient>
    <clipPath id="c"><rect x="20" y="20" width="10" height="20"/></clipPath>
  </defs>
  <rect width="20" height="20" fill="red"/>
  <circle cx="30" cy="10" r="8" fill="blue"/>
  <rect y="20" width="20" height="10" fill="url(#g)"/>
  <g opacity="0.5"><rect y="30" width="20" height="10" fill="white"/></g>
  <rect x="20" y="20" width="20" height="20" fill="lime" clip-path="url(#c)"/>
</svg>"##;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    output: wgpu::Texture,
}

fn gpu() -> Res<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("svg output"),
        size: wgpu::Extent3d {
            width: W,
            height: H,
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
    fn renderer(&self) -> Res<OrderedRenderer> {
        Ok(OrderedRenderer::new_with_memory(
            &self.device,
            wgpu::TextureFormat::Rgba8Unorm,
            [W, H],
            64 * 1024 * 1024,
            GpuMemoryTracker::new(),
        )?)
    }

    fn draw(
        &self,
        renderer: &mut OrderedRenderer,
        commands: &[iron_engine_ui::render::PaintCommand],
    ) -> Res<Vec<u8>> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        renderer.render(OrderedFrame {
            device: &self.device,
            queue: &self.queue,
            encoder: &mut encoder,
            output: &self.output.create_view(&Default::default()),
            size: [W, H],
            scale: 1.0,
            clear: wgpu::Color::BLACK,
            commands,
        })?;
        self.queue.submit([encoder.finish()]);
        self.pixels()
    }

    fn pixels(&self) -> Res<Vec<u8>> {
        let pitch = (W * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("svg pixels"),
            size: u64::from(pitch) * u64::from(H),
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
                    rows_per_image: Some(H),
                },
            },
            wgpu::Extent3d {
                width: W,
                height: H,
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
        let mut pixels = Vec::with_capacity((W * H * 4) as usize);
        for row in mapped.chunks(pitch as usize) {
            pixels.extend_from_slice(&row[..(W * 4) as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(pixels)
    }
}

fn close(got: [u8; 4], want: [u8; 3], tol: u8, what: &str) -> Res {
    let off = (0..3).any(|k| got[k].abs_diff(want[k]) > tol);
    if off {
        return Err(format!("{what}: got {got:?}, want {want:?} (±{tol})").into());
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn svg_scene_draws_expected_pixels_on_gpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu()?;
    let doc = parse_svg(SVG, &SvgLimits::default())?;
    let scene = doc.to_scene(W as f32, H as f32);
    if scene.draws().is_empty() {
        return Err("the SVG produced no draws".into());
    }
    let rect = LayoutRect::new(0.0, 0.0, W as f32, H as f32);
    let handle = scene.clone().into_handle();
    let cmd = handle
        .paint_command(rect, rect)
        .ok_or("no vector command")?;
    let mut r = g.renderer()?;
    let px = g.draw(&mut r, std::slice::from_ref(&cmd))?;
    let stats = r.last_frame_stats();
    if stats.vector_commands != 1 {
        return Err(format!("vector stats: {stats:?}").into());
    }
    let at = |x: u32, y: u32| pixel(&px, W, x, y);
    // The SVG is 40×40 in an 80×80 target: 2 px per unit.
    close(at(20, 20), [255, 0, 0], 2, "red rect")?;
    close(at(60, 20), [0, 0, 255], 2, "blue circle center")?;
    close(at(79, 0), [0, 0, 0], 2, "outside the circle")?;
    let (dark, light) = (at(3, 50), at(36, 50));
    let mid = at(20, 50);
    if !(dark[0] < 40 && light[0] > 180 && dark[0] < mid[0] && mid[0] < light[0]) {
        return Err(format!("gradient: dark {dark:?}, mid {mid:?}, light {light:?}").into());
    }
    // Group opacity 0.5 (a layer): partially covered, neither black nor
    // white. The exact value depends on the target's blending space (this
    // `Rgba8Unorm` target composites layers in linear light), so it is
    // checked against the CPU reference below.
    let half = at(20, 70);
    if !(20..=235).contains(&half[0]) || half[0] != half[1] || half[1] != half[2] {
        return Err(format!("group opacity 0.5: {half:?}").into());
    }
    close(at(50, 60), [0, 255, 0], 2, "inside the clip")?;
    close(at(70, 60), [0, 0, 0], 2, "clipped away")?;
    let painted = px
        .chunks(4)
        .filter(|p| p[..3].iter().any(|v| *v > 8))
        .count();
    if painted < 3000 {
        return Err(format!("too few painted pixels: {painted}").into());
    }

    // Bulk agreement with the CPU reference of the same scene.
    let mut cpu = Canvas2D::new(W as f32, H as f32, 1.0);
    cpu.replay(&scene);
    let texture = cpu.upload(&mut None)?;
    let tex = Canvas2D::paint_command(texture, rect, rect).ok_or("no texture command")?;
    let mut r = g.renderer()?;
    let cpu_px = g.draw(&mut r, std::slice::from_ref(&tex))?;
    texture.release();
    let cpu_at = |x: u32, y: u32| pixel(&cpu_px, W, x, y);
    for (x, y, what) in [(20, 70, "group opacity"), (20, 50, "gradient middle")] {
        let (a, b) = (at(x, y), cpu_at(x, y));
        if (0..3).any(|k| a[k].abs_diff(b[k]) > 24) {
            return Err(format!("{what}: GPU {a:?} vs CPU {b:?}").into());
        }
    }
    let far = px
        .chunks(4)
        .zip(cpu_px.chunks(4))
        .filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > 48))
        .count();
    if far > painted / 50 + 32 {
        return Err(format!("GPU and CPU differ on {far} pixels").into());
    }
    Ok(())
}
