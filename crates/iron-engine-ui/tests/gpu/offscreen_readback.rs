//! Real offscreen GPU readback; a missing adapter is an error, never a silent pass.
use crate::support::gpu::gpu_lock;
use iron_engine_ui::render::{
    instance::GpuPrimitiveInstance,
    pipeline::{PrimitiveRenderer, RenderFrameParams},
    text_pipeline::{GpuGlyphInstance, RenderTextParams, TextRenderer},
};
use std::{
    future::Future,
    task::{Context, Poll, Waker},
    time::Duration,
};

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = Box::pin(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(r) = f.as_mut().poll(&mut cx) {
            return r;
        }
        std::thread::yield_now();
    }
}

fn gpu_pixels(
    scale: f32,
    clip: [f32; 4],
    text: bool,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    eprintln!("GPU: {:?}", adapter.get_info());
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let extent = wgpu::Extent3d {
        width: 128,
        height: 128,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut primitives = PrimitiveRenderer::new(&device, format);
    let rect = GpuPrimitiveInstance {
        bounds: [16.0, 16.0, 16.0, 16.0],
        clip_bounds: clip,
        bg_color: [1.0; 4],
        ..Default::default()
    };
    primitives.render(RenderFrameParams {
        device: &device,
        queue: &queue,
        encoder: &mut encoder,
        view: &view,
        width: 128,
        height: 128,
        scale_factor: scale,
        clear_color: wgpu::Color::BLACK,
        clear: true,
        instances: if text {
            &[]
        } else {
            std::slice::from_ref(&rect)
        },
    });
    // A solid atlas patch isolates shader geometry/clipping from system font variations.
    let mut typography = TextRenderer::new(&device, format);
    typography.atlas.pixels.fill(255);
    typography.atlas.mark_pixels_dirty();
    typography.glyph_instances.push(GpuGlyphInstance {
        bounds: rect.bounds,
        clip_bounds: clip,
        uv_bounds: [0.25, 0.25, 0.5, 0.5],
        color: [1.0; 4],
    });
    if text {
        typography.render(RenderTextParams {
            device: &device,
            queue: &queue,
            encoder: &mut encoder,
            view: &view,
            width: 128,
            height: 128,
            scale_factor: scale,
            is_overlay: false,
        });
    }
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: 128 * 512,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(512),
                rows_per_image: Some(128),
            },
        },
        extent,
    );
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = send.send(r);
    });
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(10)),
    })?;
    receive.recv_timeout(Duration::from_secs(10))??;
    let pixels = buffer.slice(..).get_mapped_range()?.to_vec();
    buffer.unmap();
    Ok(pixels)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn logical_geometry_matches_physical_pixels_for_both_pipelines(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    for text in [false, true] {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let p = gpu_pixels(scale, [0.0, 0.0, 128.0, 128.0], text)?;
            let center = (24.0 * scale) as usize;
            assert!(
                p[(center * 128 + center) * 4] > 240,
                "DPI {scale}, text={text}: logical center must project to its physical location"
            );
            let outside = (34.0 * scale) as usize;
            assert_eq!(p[(outside * 128 + outside) * 4], 0);
        }
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn empty_clip_discards_text_and_primitives() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    for text in [true, false] {
        for clip in [[16.0, 16.0, 0.0, 0.0], [16.0, 16.0, 10.0, 0.0]] {
            let p = gpu_pixels(1.0, clip, text)?;
            assert!(
                p.as_chunks::<4>().0.iter().all(|rgba| rgba[0] == 0),
                "empty clip must be invisible, text={text}"
            );
        }
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn partial_clip_keeps_only_valid_pixels() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    for text in [true, false] {
        let p = gpu_pixels(1.5, [16.0, 16.0, 8.0, 16.0], text)?;
        assert!(p[(30 * 128 + 30) * 4] > 240);
        assert_eq!(p[(30 * 128 + 39) * 4], 0);
    }
    Ok(())
}
