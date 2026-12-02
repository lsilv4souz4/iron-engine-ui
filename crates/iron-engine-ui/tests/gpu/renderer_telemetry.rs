//! A real offscreen frame on the flat path reports its renderer
//! work to the telemetry and, when the adapter has timestamp queries, a GPU
//! time that arrives after the submit and lands on the right frame.
//! A missing adapter is an error, never a silent pass. Under heavy load the
//! driver initialization can stall: rerun this file alone.
use crate::support::gpu::gpu_lock;
use iron_engine_ui::core::telemetry::{RenderPath, TelemetryRecorder};
use iron_engine_ui::core::widget::TextDrawCommand;
use iron_engine_ui::render::{
    encode_flat_frame, FlatFrame, GpuMemoryTracker, GpuPrimitiveInstance, GpuProfiler,
    PrimitiveRenderer, TextRenderer,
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

fn rect(x: f32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: [x, 8.0, 24.0, 24.0],
        clip_bounds: [0.0, 0.0, 128.0, 128.0],
        bg_color: [1.0, 0.5, 0.25, 1.0],
        ..Default::default()
    }
}

fn label(text: &str) -> TextDrawCommand {
    TextDrawCommand {
        text: text.into(),
        x: 4.0,
        baseline_y: 80.0,
        size_pt: 14,
        color: [0.0, 0.0, 0.0, 1.0],
        clip_bounds: [0.0, 0.0, 128.0, 128.0],
        icon_path: None,
        owned_icon_path: None,
        material_symbol: None,
        weight: 0,
        effects: iron_engine_ui::core::widget::TextEffects::NONE,
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_flat_frame_reports_work_and_its_gpu_time_to_the_telemetry(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    let features = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: features,
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("renderer telemetry offscreen"),
        size: wgpu::Extent3d {
            width: 128,
            height: 128,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let memory = GpuMemoryTracker::new();
    let mut primitives = PrimitiveRenderer::new_with_memory(&device, format, memory.clone());
    let mut text = TextRenderer::new_with_memory(&device, format, memory.clone());
    let profiler = GpuProfiler::new_with_memory(&device, &queue, 4, memory.clone())?;
    let supported = profiler.is_supported();
    // Pipeline creation was timed.
    assert_eq!(primitives.creation_timing().name, "sdf");
    assert!(primitives.creation_timing().pipeline_ms >= 0.0);
    assert_eq!(text.creation_timing().name, "text");

    let telemetry = TelemetryRecorder::new("gpu-test", "0");
    telemetry.set_gpu_timing(supported, "timestamp_query", None);
    telemetry.record_navigation("gpu");
    let instances = [rect(8.0), rect(40.0)];
    let overlay = [rect(72.0)];
    let base_text = [label("Ferro")];
    let mut tags = Vec::new();
    for _ in 0..2 {
        let mut encoder = device.create_command_encoder(&Default::default());
        telemetry.frame_begin(None);
        let stats = encode_flat_frame(
            FlatFrame {
                device: &device,
                queue: &queue,
                encoder: &mut encoder,
                view: &view,
                width: 128,
                height: 128,
                scale_factor: 1.0,
                clear_color: wgpu::Color::WHITE,
                instances: &instances,
                text: &base_text,
                overlay_instances: &overlay,
                overlay_text: &[],
            },
            &mut primitives,
            Some(&mut text),
            Some(&profiler),
        );
        assert!(stats.draw_passes >= 2, "{stats:?}");
        assert_eq!(stats.primitive_instances, 3);
        assert_eq!(stats.primitive_batches, 2);
        assert!(stats.primitive_upload_bytes > 0);
        assert!(stats.glyph_instances > 0, "{stats:?}");
        assert_eq!(stats.repainted_pixels, 128 * 128);
        assert_eq!(stats.gpu_profile_tag.is_some(), supported);
        tags.push(stats.gpu_profile_tag);
        telemetry.frame_render(RenderPath::Flat, &stats, stats.gpu_profile_tag);
        telemetry.frame_end(None);
        queue.submit([encoder.finish()]);
    }
    // The readback completes after the submit; the test may wait, a host
    // never does (its completion worker polls).
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(15)),
    })?;
    let samples = profiler.drain_samples();
    telemetry.gpu_timings(samples.iter().map(|s| (s.tag, s.elapsed_ns / 1.0e6)));
    let json = telemetry.to_json();
    assert!(json.contains("\"frames_rendered\": 2"), "{json}");
    assert!(!json.contains("\"draw_passes\": 0,"), "{json}");
    let (rendered, with_gpu) = telemetry.gpu_coverage();
    assert_eq!(rendered, 2);
    if supported {
        assert_eq!(samples.len(), 2);
        assert_ne!(tags[0], tags[1]);
        assert_eq!(with_gpu, 2, "{json}");
        assert!(samples
            .iter()
            .all(|s| s.elapsed_ns.is_finite() && s.elapsed_ns >= 0.0));
    } else {
        assert!(samples.is_empty());
        assert_eq!(with_gpu, 0);
    }
    eprintln!(
        "GPU timestamps supported={supported} samples_ms={:?}",
        samples
            .iter()
            .map(|s| s.elapsed_ns / 1.0e6)
            .collect::<Vec<_>>()
    );
    Ok(())
}
