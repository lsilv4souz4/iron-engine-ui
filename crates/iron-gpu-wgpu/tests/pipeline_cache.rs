//! The process-wide pipeline cache must not keep a device alive after
//! the host is done with it. It held a clone of the device it was set for
//! (and the cache, which holds the device too), and nothing cleared it when a
//! GPU generation was discarded: after a recovery onto a device without
//! `PIPELINE_CACHE`, the lost device stayed alive for the life of the
//! process. Needs a Vulkan adapter with `PIPELINE_CACHE` (the only backend
//! that has the cache).
#![cfg(not(target_arch = "wasm32"))]

fn devices_alive(instance: &wgpu::Instance) -> usize {
    instance
        .generate_report()
        .map_or(0, |report| report.hub.devices.num_allocated)
}

#[test]
fn clearing_the_pipeline_cache_lets_its_device_go() -> Result<(), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter =
        iron_engine_runtime::conductor::block_on(instance.request_adapter(&Default::default()))
            .map_err(|e| format!("this test needs a Vulkan adapter: {e}"))?;
    if !adapter.features().contains(wgpu::Features::PIPELINE_CACHE) {
        return Err("the Vulkan adapter has no PIPELINE_CACHE: this test needs it".into());
    }
    let (device, queue) =
        iron_engine_runtime::conductor::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: wgpu::Features::PIPELINE_CACHE,
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
    let cache = iron_gpu_cache::create_for(&device, None).ok_or("no pipeline cache")?;
    iron_gpu_wgpu::set_pipeline_cache(&device, Some(cache));
    assert!(iron_gpu_wgpu::pipeline_cache(&device).is_some());
    // What a run compiles is stored, and the next one starts from it.
    let empty = iron_gpu_wgpu::pipeline_cache(&device).and_then(|c| c.get_data());
    let format = wgpu::TextureFormat::Rgba8Unorm;
    drop(iron_gpu_wgpu::pipeline::PrimitiveRenderer::new(
        &device, format,
    ));
    let data = iron_gpu_wgpu::pipeline_cache(&device)
        .and_then(|c| c.get_data())
        .ok_or("no cache data")?;
    assert!(
        data.len() > empty.map_or(0, |e| e.len()),
        "nothing compiled"
    );
    let stored = iron_gpu_cache::encode_for(&device, &data).ok_or("no key")?;
    assert_eq!(
        iron_gpu_cache::stored_state(&device.adapter_info(), Some(&stored)),
        iron_gpu_cache::Stored::Valid(data.len())
    );
    let seeded = iron_gpu_cache::create_for(&device, Some(&stored)).ok_or("not seeded")?;
    let kept = seeded.get_data().ok_or("no seeded data")?;
    assert!(kept.len() >= data.len(), "{} of {}", kept.len(), data.len());
    drop(seeded);
    drop(queue);
    drop(device);
    assert_eq!(devices_alive(&instance), 1, "the cache holds the device");
    iron_gpu_wgpu::clear_pipeline_cache();
    assert_eq!(devices_alive(&instance), 0, "cleared: the device is gone");
    Ok(())
}
