//! Offline, bounded profiling consumer. GPU waits/readbacks are confined to this
//! CLI probe, outside CPU encoding measurements; never run by the native host.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    prelude::*,
    render::{
        GpuProfiler, MaterialComposer, OrderedFrame, OrderedRenderer, PaintCommand,
        PrimitiveRenderer, RenderFrameParams,
    },
};
use std::{
    future::Future,
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};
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
fn scene(size: [u32; 2]) -> Vec<PaintCommand> {
    let [w, h] = size.map(|v| v as f32);
    let clip = [0.0, 0.0, w, h];
    let mut primitives = vec![GpuPrimitiveInstance {
        bounds: clip,
        bg_color: [0.04, 0.06, 0.09, 1.0],
        ..Default::default()
    }];
    // Index 1 is the small moving backdrop source shared by both glass panels.
    primitives.push(GpuPrimitiveInstance {
        bounds: [w * 0.5 - 200.0, h * 0.5 - 100.0, 80.0, 100.0],
        bg_color: [0.9, 0.2, 0.1, 1.0],
        ..Default::default()
    });
    for index in 0..200 {
        let x = (index % 20) as f32 * w / 20.0;
        let y = (index / 20) as f32 * h / 10.0;
        primitives.push(GpuPrimitiveInstance {
            bounds: [x + 6.0, y + 6.0, w / 24.0, h / 15.0],
            corner_radii: [12.0; 4],
            bg_color: [
                (index % 5) as f32 * 0.12,
                0.18,
                (index % 7) as f32 * 0.08,
                0.65,
            ],
            ..Default::default()
        });
    }
    let rect = |x, y, width, height| LayoutRect::new(w * 0.5 + x, h * 0.5 + y, width, height);
    vec![
        PaintCommand::Paint {
            primitives,
            text: vec![],
        },
        PaintCommand::Material {
            rect: rect(-260.0, -160.0, 360.0, 200.0),
            clip: LayoutRect::new(0.0, 0.0, w, h),
            style: MaterialStyle {
                radius: 14.0,
                tint: [0.6, 0.65, 0.9, 0.15],
                ..Default::default()
            },
            union: None,
        },
        PaintCommand::Paint {
            primitives: vec![],
            text: vec![TextDrawCommand::text(
                "Material A — Rust UI",
                w * 0.5 - 240.0,
                h * 0.5 - 110.0,
                24,
                [1.0; 4],
                clip,
            )],
        },
        PaintCommand::Material {
            rect: rect(-60.0, -40.0, 420.0, 240.0),
            clip: LayoutRect::new(0.0, 0.0, w, h),
            style: MaterialStyle {
                radius: 22.0,
                tint: [0.3, 0.5, 0.4, 0.2],
                ..Default::default()
            },
            union: None,
        },
        PaintCommand::Paint {
            primitives: vec![],
            text: vec![TextDrawCommand::text(
                "Material B — foreground",
                w * 0.5 - 40.0,
                h * 0.5 + 10.0,
                24,
                [1.0; 4],
                clip,
            )],
        },
    ]
}
fn read_pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let w = texture.width();
    let h = texture.height();
    let pitch = (w * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Profile correctness readback"),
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
    let pixels = mapped
        .chunks_exact(pitch as usize)
        .flat_map(|row| row[..(w * 4) as usize].iter().copied())
        .collect();
    drop(mapped);
    buffer.unmap();
    Ok(pixels)
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    let destination = args
        .get(1)
        .map_or("composition-profile.csv", String::as_str);
    let count = args
        .get(2)
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or(64);
    if !(8..=1024).contains(&count) {
        return Err("Sample count must be 8..=1024".into());
    }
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
        "adapter={:?} timestamps={} period_ns={} samples={} warmup=8 repeats=2",
        adapter.get_info(),
        device.features().contains(wgpu::Features::TIMESTAMP_QUERY),
        queue.get_timestamp_period(),
        count
    );
    let mut csv=String::from("width,height,scenario,repeat,pool,cache,phase,frame,cpu_encode_ns,gpu_ns,repainted_pixels,blur_hits,blur_misses,blur_allocations,blur_evictions,retained_texture_bytes,profile_dropped\n");
    for size in [[1920, 1080], [3840, 2160]] {
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Profile output"),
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
        let view = output.create_view(&Default::default());
        isolated_blur(&device, &queue, &output, size, count, &mut csv)?;
        for moving in [false, true] {
            let mut baseline = None;
            for repeat in 0..2 {
                let mut variants = [(1, false), (4, true), (4, false), (1, true)];
                if repeat == 1 {
                    variants.reverse();
                }
                for (pool, cache) in variants {
                    let mut renderer = OrderedRenderer::new(
                        &device,
                        wgpu::TextureFormat::Rgba8Unorm,
                        size,
                        256 * 1024 * 1024,
                    )?;
                    renderer.set_blur_pool_capacity(pool)?;
                    renderer.set_damage_cache_enabled(cache);
                    renderer.enable_gpu_profiling(&device, &queue, 3)?;
                    let mut commands = scene(size);
                    for index in 0..count + 8 {
                        if moving {
                            if let PaintCommand::Paint { primitives, .. } = &mut commands[0] {
                                primitives[1].bg_color =
                                    [0.2 + (index % 8) as f32 * 0.08, 0.2, 0.8, 1.0];
                            }
                        }
                        let mut encoder = device.create_command_encoder(&Default::default());
                        let started = Instant::now();
                        renderer.render(OrderedFrame {
                            device: &device,
                            queue: &queue,
                            encoder: &mut encoder,
                            output: &view,
                            size,
                            scale: 1.0,
                            clear: wgpu::Color::BLACK,
                            commands: &commands,
                        })?;
                        let cpu = started.elapsed().as_nanos();
                        queue.submit([encoder.finish()]);
                        device.poll(wgpu::PollType::Wait {
                            submission_index: None,
                            timeout: Some(Duration::from_secs(15)),
                        })?;
                        let stats = renderer.last_frame_stats();
                        let samples = renderer.drain_gpu_samples();
                        let gpu = samples
                            .iter()
                            .find(|s| Some(s.tag) == stats.gpu_profile_tag)
                            .map(|s| format!("{:.3}", s.elapsed_ns))
                            .unwrap_or_default();
                        let dropped = renderer
                            .gpu_profile_counters()
                            .map_or(0, |s| s.capacity_dropped);
                        let scenario = if moving { "local_backdrop" } else { "static" };
                        let phase = if index == 0 {
                            "cold"
                        } else if index < 8 {
                            "warmup"
                        } else {
                            "measure"
                        };
                        csv.push_str(&format!("{},{},{scenario},{repeat},{pool},{cache},{phase},{index},{cpu},{gpu},{},{},{},{},{},{},{dropped}\n",size[0],size[1],stats.repainted_pixels,stats.blur_pool_hits,stats.blur_pool_misses,stats.blur_texture_allocations,stats.blur_pool_evictions,stats.material_target_bytes));
                    }
                    let image = read_pixels(&device, &queue, &output)?;
                    if let Some(reference) = &baseline {
                        if *reference != image {
                            return Err(
                                "Pool/cache policies produced different final pixels".into()
                            );
                        }
                    } else {
                        baseline = Some(image);
                    }
                    println!("size={size:?} moving={moving} repeat={repeat} pool={pool} cache={cache} pixels=equal");
                }
            }
        }
    }
    std::fs::write(destination, csv)?;
    println!("CSV: {destination}");
    Ok(())
}

fn isolated_blur(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    output: &wgpu::Texture,
    size: [u32; 2],
    count: usize,
    csv: &mut String,
) -> Result<(), Box<dyn std::error::Error>> {
    let commands = scene(size);
    let mut baseline = None;
    let PaintCommand::Paint { primitives, .. } = &commands[0] else {
        return Err("Missing backdrop fixture".into());
    };
    for repeat in 0..2 {
        let policies = if repeat == 0 { [1, 4] } else { [4, 1] };
        for pool in policies {
            let mut composer = MaterialComposer::new(
                device,
                wgpu::TextureFormat::Rgba8Unorm,
                size,
                256 * 1024 * 1024,
            )?;
            composer.set_blur_pool_capacity(pool)?;
            let mut primitive_renderer =
                PrimitiveRenderer::new(device, wgpu::TextureFormat::Rgba8Unorm);
            let profiler = GpuProfiler::new(device, queue, 3)?;
            for index in 0..count + 8 {
                composer.begin_frame();
                let mut encoder = device.create_command_encoder(&Default::default());
                primitive_renderer.render(RenderFrameParams {
                    device,
                    queue,
                    encoder: &mut encoder,
                    view: composer.scene_view(),
                    width: size[0],
                    height: size[1],
                    scale_factor: 1.0,
                    clear_color: wgpu::Color::BLACK,
                    clear: true,
                    instances: primitives,
                });
                let started = Instant::now();
                profiler.measure(
                    &mut encoder,
                    index as u64,
                    |encoder| -> Result<(), iron_engine_ui::render::RenderError> {
                        for command in &commands {
                            if let PaintCommand::Material {
                                rect, clip, style, ..
                            } = command
                            {
                                composer.apply_clipped(
                                    device,
                                    encoder,
                                    rect.to_array(),
                                    clip.to_array(),
                                    1.0,
                                    *style,
                                )?;
                            }
                        }
                        Ok(())
                    },
                )?;
                let cpu = started.elapsed().as_nanos();
                composer.present(
                    device,
                    &mut encoder,
                    &output.create_view(&Default::default()),
                )?;
                queue.submit([encoder.finish()]);
                device.poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(15)),
                })?;
                let gpu = profiler
                    .drain_samples()
                    .first()
                    .map(|s| format!("{:.3}", s.elapsed_ns))
                    .unwrap_or_default();
                let stats = composer.blur_pool_stats();
                let phase = if index == 0 {
                    "cold"
                } else if index < 8 {
                    "warmup"
                } else {
                    "measure"
                };
                csv.push_str(
                    &[
                        size[0].to_string(),
                        size[1].to_string(),
                        "blur_pair".into(),
                        repeat.to_string(),
                        pool.to_string(),
                        "false".into(),
                        phase.into(),
                        index.to_string(),
                        cpu.to_string(),
                        gpu,
                        String::new(),
                        stats.hits.to_string(),
                        stats.misses.to_string(),
                        stats.texture_allocations.to_string(),
                        stats.evictions.to_string(),
                        composer.allocated_bytes().to_string(),
                        profiler.counters().capacity_dropped.to_string(),
                    ]
                    .join(","),
                );
                csv.push('\n');
            }
            let image = read_pixels(device, queue, output)?;
            if let Some(reference) = &baseline {
                if *reference != image {
                    return Err("Isolated blur pool policies produced different pixels".into());
                }
            } else {
                baseline = Some(image);
            }
            println!("isolated blur size={size:?} repeat={repeat} pool={pool} pixels=equal");
        }
    }
    Ok(())
}
