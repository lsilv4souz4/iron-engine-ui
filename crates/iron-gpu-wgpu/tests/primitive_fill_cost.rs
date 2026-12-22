//! What the primitive shader costs the GPU for each pixel it fills: 150
//! boxes over a 2048 px target, plain and with an elevation shadow. A change
//! to the shader that makes it compile faster can make every frame slower,
//! and no pixel test shows it (the image is the same): this measure does.
//! `cargo test -p iron-gpu-wgpu --release --test primitive_fill_cost -- --ignored --nocapture`
#![cfg(windows)]
// Test code: an out-of-range index fails the measure, and it times with the
// system clock on purpose.
#![allow(clippy::indexing_slicing, clippy::disallowed_types)]
use iron_gpu_wgpu::{encode_flat_frame, FlatFrame, GpuPrimitiveInstance, PrimitiveRenderer};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SIDE: u32 = 2048;

fn frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    primitives: &mut PrimitiveRenderer,
    view: &wgpu::TextureView,
    instances: &[GpuPrimitiveInstance],
) -> f64 {
    let started = std::time::Instant::now();
    let mut encoder = device.create_command_encoder(&Default::default());
    encode_flat_frame(
        FlatFrame {
            device,
            queue,
            encoder: &mut encoder,
            view,
            width: SIDE,
            height: SIDE,
            scale_factor: 1.0,
            clear_color: wgpu::Color::WHITE,
            instances,
            text: &[],
            overlay_instances: &[],
            overlay_text: &[],
        },
        primitives,
        None,
        None,
    );
    let index = queue.submit([encoder.finish()]);
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: None,
    });
    started.elapsed().as_secs_f64() * 1e3
}

#[test]
#[ignore = "a measure: prints the time the GPU takes to fill"]
fn the_gpu_time_to_fill_plain_and_raised_boxes() -> Result<(), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::DX12,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = iron_engine_runtime::conductor::block_on(instance.request_adapter(
        &wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        },
    ))
    .map_err(|e| e.to_string())?;
    println!("adapter: {}", adapter.get_info().name);
    let (device, queue) =
        iron_engine_runtime::conductor::block_on(adapter.request_device(&Default::default()))
            .map_err(|e| e.to_string())?;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let mut primitives = PrimitiveRenderer::new(&device, FORMAT);
    let side = SIDE as f32;
    let base = GpuPrimitiveInstance {
        bounds: [100.0, 100.0, side - 200.0, side - 200.0],
        clip_bounds: [-1e5, -1e5, 2e5, 2e5],
        notch_data: [0.0, 0.0, 0.0, -1.0],
        bg_color: [0.2, 0.4, 0.8, 0.05],
        corner_radii: [40.0; 4],
        ..Default::default()
    };
    let plain = vec![base; 150];
    let raised = vec![base.with_elevation(md3_design::tokens::Elevation::Level4); 150];
    for (name, set) in [("plain", &plain), ("elevation", &raised)] {
        for _ in 0..5 {
            frame(&device, &queue, &mut primitives, &view, set);
        }
        let mut times: Vec<f64> = (0..25)
            .map(|_| frame(&device, &queue, &mut primitives, &view, set))
            .collect();
        times.sort_by(f64::total_cmp);
        println!("{name}: median {:.2} ms, min {:.2} ms", times[12], times[0]);
    }
    Ok(())
}
