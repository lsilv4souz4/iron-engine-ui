//! Offline memory stress consumer: waits/readbacks exist only in this CLI.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    prelude::*,
    render::{GpuMemoryProbe, GpuMemoryTracker, OrderedFrame, OrderedRenderer, PaintCommand},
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
        .unwrap_or_else(|| "gpu-memory.csv".into());
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let info = adapter.get_info();
    println!("adapter={info:?}");
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let mut probe = GpuMemoryProbe::new(&info);
    println!("OS query unavailable={:?}", probe.os_unavailable_reason());
    let mut csv=String::from("width,height,pool,depth,phase,live_bytes,retained_bytes,pending_bytes,retired_pending_bytes,peak_live_bytes,peak_pending_bytes,pending_scopes,backend_allocated,backend_reserved,peak_backend_reserved,os_local_usage,peak_os_local_usage,os_local_budget,os_nonlocal_usage\n");
    for size in [[1920, 1080], [3840, 2160]] {
        for pool in [1, 4] {
            for depth in [1, 3] {
                probe.reset_peaks();
                let memory = GpuMemoryTracker::new();
                let mut record = |phase: &str| {
                    let m = memory.snapshot();
                    let o = probe.sample(&device);
                    let v = |n: Option<u64>| n.map(|n| n.to_string()).unwrap_or_default();
                    csv.push_str(&format!(
                        "{},{},{pool},{depth},{phase},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                        size[0],
                        size[1],
                        m.live_bytes,
                        m.retained_bytes,
                        m.pending_bytes,
                        m.retired_pending_bytes,
                        m.peak_live_bytes,
                        m.peak_pending_bytes,
                        m.pending_scopes,
                        v(o.backend_allocated_bytes),
                        v(o.backend_reserved_bytes),
                        v(o.peak_backend_reserved_bytes),
                        v(o.os_local_usage_bytes),
                        v(o.peak_os_local_usage_bytes),
                        v(o.os_local_budget_bytes),
                        v(o.os_non_local_usage_bytes)
                    ));
                };
                record("baseline");
                let output = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("External host output, outside logical tracker"),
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
                let mut renderer = OrderedRenderer::new_with_memory(
                    &device,
                    wgpu::TextureFormat::Rgba8Unorm,
                    size,
                    256 * 1024 * 1024,
                    memory.clone(),
                )?;
                renderer.set_blur_pool_capacity(pool)?;
                let mut buffers = Vec::new();
                for index in 0..depth {
                    let mut encoder = device.create_command_encoder(&Default::default());
                    let commands = scene(size, index);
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
                    buffers.push(encoder.finish());
                    record("encoded");
                }
                renderer.resize(&device, [size[0] / 2, size[1] / 2])?;
                record("resized_with_pending_work");
                drop(renderer);
                record("renderer_dropped");
                assert_eq!(memory.snapshot().retained_bytes, 0);
                queue.submit(buffers);
                record("submitted");
                device.poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(15)),
                })?;
                record("completed");
                assert_eq!(memory.snapshot().live_bytes, 0);
                assert_eq!(memory.snapshot().pending_scopes, 0);
                let rendered = pixels(&device, &queue, &output)?;
                let commands = scene(size, depth - 1);
                let mut reference = OrderedRenderer::new(
                    &device,
                    wgpu::TextureFormat::Rgba8Unorm,
                    size,
                    256 * 1024 * 1024,
                )?;
                let mut encoder = device.create_command_encoder(&Default::default());
                reference.render(OrderedFrame {
                    device: &device,
                    queue: &queue,
                    encoder: &mut encoder,
                    output: &view,
                    size,
                    scale: 1.0,
                    clear: wgpu::Color::BLACK,
                    commands: &commands,
                })?;
                queue.submit([encoder.finish()]);
                if rendered != pixels(&device, &queue, &output)? {
                    return Err("Memory tracking/lifetime changes altered pixels".into());
                }
                println!(
                    "size={size:?} pool={pool} depth={depth} pixels=equal memory={:?}",
                    memory.snapshot()
                );
            }
        }
    }
    std::fs::write(destination, csv)?;
    Ok(())
}
