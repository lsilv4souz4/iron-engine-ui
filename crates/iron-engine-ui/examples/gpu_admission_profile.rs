//! Public API consumer: bounded two-viewport encoding under normal/forced pressure.
//! GPU waits and readbacks are confined to this offline reproducibility CLI.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    prelude::*,
    render::{
        GpuFrameGovernor, GpuFramePolicy, GpuMemoryProbe, GpuMemoryTracker, OrderedFrame,
        OrderedRenderer, PaintCommand,
    },
};
use std::{
    future::Future,
    task::{Context, Poll, Waker},
    time::Duration,
};
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = Box::pin(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = future.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}
fn scene(size: [u32; 2], index: usize) -> Vec<PaintCommand> {
    let [w, h] = size.map(|v| v as f32);
    let clip = LayoutRect::new(0.0, 0.0, w, h);
    vec![
        PaintCommand::Paint {
            primitives: vec![
                GpuPrimitiveInstance {
                    bounds: clip.to_array(),
                    bg_color: [0.1 + index as f32 * 0.05, 0.2, 0.3, 1.0],
                    ..Default::default()
                },
                GpuPrimitiveInstance {
                    bounds: [w * 0.25, h * 0.25, 160.0, 200.0],
                    bg_color: [0.8, 0.5, 0.1, 1.0],
                    ..Default::default()
                },
            ],
            text: vec![],
        },
        PaintCommand::Material {
            rect: LayoutRect::new(w * 0.2, h * 0.2, w * 0.3, h * 0.3),
            clip,
            style: MaterialStyle {
                radius: 24.0,
                ..Default::default()
            },
            union: None,
        },
        PaintCommand::Material {
            rect: LayoutRect::new(w * 0.4, h * 0.35, w * 0.32, h * 0.35),
            clip,
            style: MaterialStyle {
                radius: 40.0,
                ..Default::default()
            },
            union: None,
        },
        PaintCommand::Paint {
            primitives: vec![],
            text: vec![TextDrawCommand::text(
                "Rust GPU memory — foreground",
                w * 0.42,
                h * 0.45,
                24,
                [1.0; 4],
                clip.to_array(),
            )],
        },
    ]
}
fn pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    output: &wgpu::Texture,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let w = output.width();
    let h = output.height();
    let pitch = (w * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Memory probe pixels"),
        size: u64::from(pitch) * u64::from(h),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut e = device.create_command_encoder(&Default::default());
    e.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(h),
            },
        },
        output.size(),
    );
    queue.submit([e.finish()]);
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
    let result = mapped
        .chunks_exact(pitch as usize)
        .flat_map(|r| r[..(w * 4) as usize].iter().copied())
        .collect();
    drop(mapped);
    buffer.unmap();
    Ok(result)
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let destination = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "gpu-admission.csv".into());
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let info = adapter.get_info();
    println!("adapter={info:?}");
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let mut probe = GpuMemoryProbe::new(&info);
    let mut csv = String::from("width,height,frame_limit,forced_pressure,admitted,deferred,peak_frames,pressure_frames,peak_live_bytes,peak_pending_bytes,peak_reserved_estimate,peak_backend_reserved,peak_os_local_usage,pixels_equal\n");
    for size in [[1920, 1080], [3840, 2160]] {
        for limit in [1, 2, 3] {
            for forced in [false, true] {
                probe.reset_peaks();
                let memory = GpuMemoryTracker::new();
                let governor = GpuFrameGovernor::new(GpuFramePolicy {
                    max_frames_in_flight: limit,
                    memory_high_bytes: if forced { 1 } else { 512 * 1024 * 1024 },
                    memory_low_bytes: if forced { 1 } else { 384 * 1024 * 1024 },
                })?;
                let outputs: Vec<_> = (0..2)
                    .map(|_| {
                        device.create_texture(&wgpu::TextureDescriptor {
                            label: Some("External admission output"),
                            size: wgpu::Extent3d {
                                width: size[0],
                                height: size[1],
                                depth_or_array_layers: 1,
                            },
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: wgpu::TextureFormat::Rgba8Unorm,
                            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                                | wgpu::TextureUsages::COPY_SRC,
                            view_formats: &[],
                        })
                    })
                    .collect();
                let mut renderers = (0..2)
                    .map(|_| {
                        OrderedRenderer::new_with_memory(
                            &device,
                            wgpu::TextureFormat::Rgba8Unorm,
                            size,
                            256 * 1024 * 1024,
                            memory.clone(),
                        )
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                for r in &mut renderers {
                    r.set_blur_pool_capacity(1)?;
                }
                let mut pending = Vec::new();
                let mut frame = 0;
                let reserve = u64::from(size[0]) * u64::from(size[1]) * 16 + 1024 * 1024;
                while frame < 8 {
                    let index = frame % 2;
                    if governor.memory_pressure(memory.snapshot().live_bytes, reserve) {
                        for r in &mut renderers {
                            r.release_material_scratch();
                        }
                    }
                    if let Some(p) =
                        governor.try_acquire(index as u64, memory.snapshot().live_bytes, reserve)
                    {
                        let mut e = device.create_command_encoder(&Default::default());
                        let view = outputs[index].create_view(&Default::default());
                        renderers[index].render(OrderedFrame {
                            device: &device,
                            queue: &queue,
                            encoder: &mut e,
                            output: &view,
                            size,
                            scale: 1.0,
                            clear: wgpu::Color::BLACK,
                            commands: &scene(size, index),
                        })?;
                        p.attach(&mut e);
                        pending.push(e.finish());
                        probe.sample(&device);
                        frame += 1;
                    } else {
                        // Hold encoded frames until saturation to reproduce the worst
                        // pending lifetime deterministically. Native hosts submit immediately.
                        let mut last = None;
                        for buffer in pending.drain(..) {
                            last = Some(queue.submit([buffer]));
                        }
                        device.poll(wgpu::PollType::Wait {
                            submission_index: last,
                            timeout: Some(Duration::from_secs(15)),
                        })?;
                        probe.sample(&device);
                    }
                }
                let mut last = None;
                for buffer in pending {
                    last = Some(queue.submit([buffer]));
                }
                device.poll(wgpu::PollType::Wait {
                    submission_index: last,
                    timeout: Some(Duration::from_secs(15)),
                })?;
                let stats = governor.stats();
                assert_eq!(stats.frames_in_flight, 0);
                assert_eq!(stats.reserved_bytes, 0);
                assert!(stats.peak_frames_in_flight <= limit);
                if forced {
                    assert_eq!(stats.peak_frames_in_flight, 1);
                }
                let logical = memory.snapshot();
                let observation = probe.sample(&device);
                let images = outputs
                    .iter()
                    .map(|o| pixels(&device, &queue, o))
                    .collect::<Result<Vec<_>, _>>()?;
                drop(renderers);
                assert_eq!(memory.snapshot().live_bytes, 0);
                for index in 0..2 {
                    let mut reference = OrderedRenderer::new(
                        &device,
                        wgpu::TextureFormat::Rgba8Unorm,
                        size,
                        256 * 1024 * 1024,
                    )?;
                    let mut e = device.create_command_encoder(&Default::default());
                    let view = outputs[index].create_view(&Default::default());
                    reference.render(OrderedFrame {
                        device: &device,
                        queue: &queue,
                        encoder: &mut e,
                        output: &view,
                        size,
                        scale: 1.0,
                        clear: wgpu::Color::BLACK,
                        commands: &scene(size, index),
                    })?;
                    queue.submit([e.finish()]);
                    assert_eq!(images[index], pixels(&device, &queue, &outputs[index])?);
                }
                let v = |n: Option<u64>| n.map(|n| n.to_string()).unwrap_or_default();
                csv.push_str(&format!(
                    "{},{},{limit},{forced},{},{},{},{},{},{},{},{},{},true\n",
                    size[0],
                    size[1],
                    stats.admitted,
                    stats.deferred,
                    stats.peak_frames_in_flight,
                    stats.pressure_frames,
                    logical.peak_live_bytes,
                    logical.peak_pending_bytes,
                    stats.peak_reserved_bytes,
                    v(observation.peak_backend_reserved_bytes),
                    v(observation.peak_os_local_usage_bytes)
                ));
                println!(
                    "size={size:?} limit={limit} forced={forced} stats={stats:?} logical_peak={}",
                    logical.peak_live_bytes
                );
            }
        }
    }
    std::fs::write(&destination, csv)?;
    println!("CSV={destination}");
    Ok(())
}
