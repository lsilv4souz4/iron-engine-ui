//! CPU encoding cost of ordinary (effect-free and scrolled) scenes.
//! Offline probe: waits for the GPU only between frames, outside the timed
//! region, and prints a hash of the final pixels so a later build can prove
//! it draws exactly the same image.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    prelude::*,
    render::{
        Affine2, GpuProfiler, OrderedFrame, OrderedRenderer, PaintCommand, PrimitiveRenderer,
        RenderFrameParams, RenderTextParams, TextRenderer, TransformClip,
    },
};
use std::{
    future::Future,
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};
const SIZE: [u32; 2] = [1280, 800];
const ROWS: usize = 120;
const FRAMES: usize = 128;
const WARMUP: usize = 8;
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = Box::pin(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::yield_now();
    }
}
fn row(index: usize, hover: Option<usize>) -> (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>) {
    let y = index as f32 * 40.0;
    let clip = [0.0, 0.0, SIZE[0] as f32, SIZE[1] as f32];
    let shade = if hover == Some(index) { 0.32 } else { 0.18 };
    let primitives = vec![
        GpuPrimitiveInstance {
            bounds: [8.0, y + 4.0, 600.0, 32.0],
            clip_bounds: clip,
            corner_radii: [8.0; 4],
            bg_color: [shade, 0.2, 0.26, 1.0],
            ..Default::default()
        },
        GpuPrimitiveInstance {
            bounds: [16.0, y + 12.0, 16.0, 16.0],
            clip_bounds: clip,
            corner_radii: [8.0; 4],
            bg_color: [0.8, (index % 7) as f32 * 0.1, 0.3, 1.0],
            ..Default::default()
        },
    ];
    let text = vec![
        TextDrawCommand::text(format!("Item {index}"), 44.0, y + 26.0, 14, [0.95; 4], clip),
        TextDrawCommand::text(
            format!("{} KB", index * 17),
            520.0,
            y + 26.0,
            12,
            [0.7; 4],
            clip,
        ),
    ];
    (primitives, text)
}
/// Flat screen with a blinking text caret in the first row, optionally a
/// hover moving over rows near the bottom (two distant changes per frame).
fn caret_scene(caret: bool, hover: Option<usize>) -> Vec<PaintCommand> {
    let mut scene = flat_scene(hover);
    let clip = [0.0, 0.0, SIZE[0] as f32, SIZE[1] as f32];
    scene.push(PaintCommand::Paint {
        primitives: if caret {
            vec![GpuPrimitiveInstance {
                bounds: [100.0, 10.0, 2.0, 20.0],
                clip_bounds: clip,
                bg_color: [1.0; 4],
                ..Default::default()
            }]
        } else {
            Vec::new()
        },
        text: Vec::new(),
    });
    scene
}
/// Effect-free screen: one Paint per row, the case the host draws without
/// the ordered executor.
fn flat_scene(hover: Option<usize>) -> Vec<PaintCommand> {
    (0..ROWS)
        .map(|i| {
            let (primitives, text) = row(i, hover);
            PaintCommand::Paint { primitives, text }
        })
        .collect()
}
/// Scrolled list: every row is a ScopedPaint with its own translation.
fn scrolled_scene(scroll: f32, hover: Option<usize>) -> Vec<PaintCommand> {
    let viewport = LayoutRect::new(0.0, 0.0, SIZE[0] as f32, SIZE[1] as f32);
    (0..ROWS)
        .map(|i| {
            let (primitives, text) = row(i, hover);
            PaintCommand::ScopedPaint {
                matrix: Affine2::translation(0.0, -scroll),
                clips: vec![TransformClip {
                    rect: viewport,
                    transform: Affine2::IDENTITY,
                }],
                primitives,
                text,
            }
        })
        .collect()
}
fn read_hash(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Result<u64, Box<dyn std::error::Error>> {
    let (w, h) = (texture.width(), texture.height());
    let pitch = (w * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Ordinary profile readback"),
        size: u64::from(pitch) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(h),
            },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(15)),
    })?;
    rx.recv_timeout(Duration::from_secs(15))??;
    let mapped = buffer.slice(..).get_mapped_range()?;
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for row in mapped.chunks_exact(pitch as usize) {
        for byte in &row[..(w * 4) as usize] {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    drop(mapped);
    buffer.unmap();
    Ok(hash)
}
fn summary(samples: &mut [u128]) -> (f64, f64) {
    samples.sort_unstable();
    let at = |p: usize| samples[(samples.len() * p).div_ceil(100).saturating_sub(1)] as f64 / 1e3;
    (at(50), at(95))
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    // `IRON_PROFILE_SOFTWARE=1`: the software adapter (WARP on Windows), a
    // stand-in for a weak integrated GPU.
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        force_fallback_adapter: std::env::var_os("IRON_PROFILE_SOFTWARE").is_some(),
        ..Default::default()
    }))?;
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
        ..Default::default()
    }))?;
    println!(
        "adapter={} backend={:?}",
        adapter.get_info().name,
        adapter.get_info().backend
    );
    println!("path,scenario,frames,cpu_p50_us,cpu_p95_us,commands_drawn,primitive_batches,text_batches,instance_upload_buffers,repainted_pixels,scene_reused,pixel_hash,gpu_p50_us");
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Ordinary profile output"),
        size: wgpu::Extent3d {
            width: SIZE[0],
            height: SIZE[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = output.create_view(&Default::default());
    let clear = wgpu::Color {
        r: 0.02,
        g: 0.02,
        b: 0.03,
        a: 1.0,
    };
    let wait = || {
        device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(15)),
        })
    };
    type SceneFn = fn(usize) -> Vec<PaintCommand>;
    let scenarios: [(&str, SceneFn); 7] = [
        ("flat_static", |_| flat_scene(None)),
        ("flat_hover", |i| flat_scene(Some(i % 16))),
        ("scrolled_static", |_| scrolled_scene(12.0, None)),
        ("scrolled_hover", |i| scrolled_scene(12.0, Some(i % 16))),
        ("scrolling", |i| scrolled_scene(i as f32, None)),
        ("caret_blink", |i| caret_scene(i % 2 == 0, None)),
        ("caret_hover", |i| caret_scene(i % 2 == 0, Some(16 + i % 3))),
    ];
    for (name, build) in scenarios {
        let mut renderer = OrderedRenderer::new(&device, format, SIZE, 256 * 1024 * 1024)?;
        renderer.enable_gpu_profiling(&device, &queue, 3)?;
        // Decision 6: `IRON_PROFILE_TILED=1` repaints only the damaged tiles.
        renderer.set_tiled_damage(std::env::var_os("IRON_PROFILE_TILED").is_some());
        let mut samples = Vec::with_capacity(FRAMES);
        let mut gpu = Vec::with_capacity(FRAMES);
        let mut last = Default::default();
        for index in 0..FRAMES + WARMUP {
            let commands = build(index);
            let mut encoder = device.create_command_encoder(&Default::default());
            let started = Instant::now();
            renderer.render(OrderedFrame {
                device: &device,
                queue: &queue,
                encoder: &mut encoder,
                output: &view,
                size: SIZE,
                scale: 1.0,
                clear,
                commands: &commands,
            })?;
            let cpu = started.elapsed().as_nanos();
            queue.submit([encoder.finish()]);
            wait()?;
            last = renderer.last_frame_stats();
            if index >= WARMUP {
                samples.push(cpu);
                let tag = last.gpu_profile_tag;
                if let Some(s) = renderer
                    .drain_gpu_samples()
                    .iter()
                    .find(|s| Some(s.tag) == tag)
                {
                    gpu.push(s.elapsed_ns as u128);
                }
            }
        }
        let hash = read_hash(&device, &queue, &output)?;
        let (p50, p95) = summary(&mut samples);
        let gpu = if gpu.is_empty() {
            String::new()
        } else {
            format!("{:.1}", summary(&mut gpu).0)
        };
        println!(
            "ordered,{name},{FRAMES},{p50:.1},{p95:.1},{},{},{},{},{},{},{hash:016x},{gpu}",
            last.commands_drawn,
            last.primitive_batches,
            last.text_batches,
            last.instance_upload_buffers,
            last.repainted_pixels,
            last.scene_reused
        );
    }
    // The legacy effect-free host path: all primitives, then all text.
    for (name, hover) in [("flat_static", false), ("flat_hover", true)] {
        let mut primitives = PrimitiveRenderer::new(&device, format);
        let mut text = TextRenderer::new(&device, format);
        let profiler = GpuProfiler::new(&device, &queue, 3)?;
        let mut samples = Vec::with_capacity(FRAMES);
        let mut gpu = Vec::with_capacity(FRAMES);
        for index in 0..FRAMES + WARMUP {
            let mut instances = Vec::new();
            let mut runs = Vec::new();
            for i in 0..ROWS {
                let (p, t) = row(i, hover.then_some(index % 16));
                instances.extend(p);
                runs.extend(t);
            }
            let mut encoder = device.create_command_encoder(&Default::default());
            let started = Instant::now();
            let tag = index as u64 + 1;
            profiler.measure(&mut encoder, tag, |encoder| {
                primitives.render(RenderFrameParams {
                    device: &device,
                    queue: &queue,
                    encoder,
                    view: &view,
                    width: SIZE[0],
                    height: SIZE[1],
                    scale_factor: 1.0,
                    clear_color: clear,
                    clear: true,
                    instances: &instances,
                });
                text.begin_scene_at_scale(1.0);
                text.queue_commands(&runs);
                text.render(RenderTextParams {
                    device: &device,
                    queue: &queue,
                    encoder,
                    view: &view,
                    width: SIZE[0],
                    height: SIZE[1],
                    scale_factor: 1.0,
                    is_overlay: false,
                });
            });
            let cpu = started.elapsed().as_nanos();
            queue.submit([encoder.finish()]);
            wait()?;
            if index >= WARMUP {
                samples.push(cpu);
                if let Some(s) = profiler.drain_samples().iter().find(|s| s.tag == tag) {
                    gpu.push(s.elapsed_ns as u128);
                }
            }
        }
        let hash = read_hash(&device, &queue, &output)?;
        let (p50, p95) = summary(&mut samples);
        let gpu = if gpu.is_empty() {
            String::new()
        } else {
            format!("{:.1}", summary(&mut gpu).0)
        };
        println!("legacy,{name},{FRAMES},{p50:.1},{p95:.1},,2,1,,,false,{hash:016x},{gpu}");
    }
    Ok(())
}
