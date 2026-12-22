//! Direct3D 12 keeps no compiled pipelines between runs (wgpu has no cache
//! to fill there): every run compiles every shader again, and the first
//! vector scene waited for it on the frame that drew it. Compiling ahead on
//! another thread (`warm_shaders`) leaves the device with the shaders ready.
//! Needs a Direct3D 12 adapter.
#![cfg(windows)]

use iron_gpu_wgpu::{
    GpuMemoryTracker, MaterialComposer, PrimitiveRenderer, TextRenderer, VectorRenderer,
};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;

fn device() -> Result<(wgpu::Device, wgpu::Queue), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::DX12,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter =
        iron_engine_runtime::conductor::block_on(instance.request_adapter(&Default::default()))
            .map_err(|e| format!("this test needs a Direct3D 12 adapter: {e}"))?;
    iron_engine_runtime::conductor::block_on(adapter.request_device(&Default::default()))
        .map_err(|e| e.to_string())
}

fn vector_ms(device: &wgpu::Device) -> f64 {
    let timing = VectorRenderer::new_with_memory(device, FORMAT, GpuMemoryTracker::default())
        .creation_timing();
    timing.shader_ms + timing.pipeline_ms
}

#[test]
fn shaders_compiled_ahead_leave_little_for_the_first_vector_scene() -> Result<(), String> {
    // A device of its own for each measure: the compiled shaders are kept
    // per device.
    let (cold_device, _cold_queue) = device()?;
    let cold = vector_ms(&cold_device);

    let (device, _queue) = device()?;
    let used = iron_gpu_wgpu::lazy_renderers_used();
    let names = [
        "vector",
        "external_texture",
        "material_blur",
        "not a renderer",
    ];
    iron_gpu_wgpu::warm_shaders(&device, &names);
    assert_eq!(
        iron_gpu_wgpu::lazy_renderers_used(),
        used,
        "compiling ahead is not the app needing the renderer: the list a host \
         keeps for the next run would never shrink back to what the app draws"
    );
    let warm = vector_ms(&device);
    assert!(
        iron_gpu_wgpu::lazy_renderer_names(iron_gpu_wgpu::lazy_renderers_used())
            .contains(&"vector"),
        "the app created a vector renderer"
    );
    println!("vector renderer: {cold:.1} ms cold, {warm:.1} ms with the shaders compiled ahead");
    assert!(
        warm * 4.0 < cold,
        "with the shaders compiled ahead the renderer took {warm:.1} ms; cold it took {cold:.1} ms"
    );
    Ok(())
}

#[test]
#[ignore = "a measure: prints the creation times on Direct3D 12"]
fn creation_times_on_direct3d_12() -> Result<(), String> {
    for round in 0..3 {
        let (device, _queue) = device()?;
        let memory = GpuMemoryTracker::default();
        let p =
            PrimitiveRenderer::new_with_memory(&device, FORMAT, memory.clone()).creation_timing();
        let t = TextRenderer::new_with_memory(&device, FORMAT, memory).creation_timing();
        println!(
            "round {round}: sdf {:.1} ms, text {:.1} ms, vector {:.1} ms",
            p.shader_ms + p.pipeline_ms,
            t.shader_ms + t.pipeline_ms,
            vector_ms(&device)
        );
        let glass = MaterialComposer::new(&device, FORMAT, [1, 1], u64::MAX)
            .map_err(|e| format!("{e:?}"))?;
        for t in glass.creation_timings() {
            println!("  {}: {:.1} ms", t.name, t.shader_ms + t.pipeline_ms);
        }
    }
    Ok(())
}
