//! Instance buffers give back the room a past peak left unused. With no
//! adapter available, the test passes without doing anything.
#![cfg(not(target_arch = "wasm32"))]

use iron_gpu_wgpu::{GpuMemoryTracker, GpuPrimitiveInstance, PrimitiveRenderer, RenderFrameParams};

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter =
        iron_engine_runtime::conductor::block_on(instance.request_adapter(&Default::default()))
            .ok()?;
    iron_engine_runtime::conductor::block_on(adapter.request_device(&Default::default())).ok()
}

fn draw(
    renderer: &mut PrimitiveRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    view: &wgpu::TextureView,
    count: usize,
) {
    let instances = vec![<GpuPrimitiveInstance as bytemuck::Zeroable>::zeroed(); count];
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(RenderFrameParams {
        device,
        queue,
        encoder: &mut encoder,
        view,
        width: 16,
        height: 16,
        scale_factor: 1.0,
        clear_color: wgpu::Color::TRANSPARENT,
        clear: true,
        instances: &instances,
    });
    queue.submit([encoder.finish()]);
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
}

/// A frame with 5000 primitives grows the buffer to 8192 instances. Once the
/// scene is small again, the idle release shrinks it to the starting 256 and
/// reports what it gave back; it does nothing a second time, and the
/// renderer still draws small and large frames afterwards.
#[test]
fn an_instance_buffer_shrinks_after_a_peak() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 16,
            height: 16,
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
    let mut renderer = PrimitiveRenderer::new_with_memory(&device, format, memory.clone());
    let size = std::mem::size_of::<GpuPrimitiveInstance>() as u64;

    draw(&mut renderer, &device, &queue, &view, 10);
    assert_eq!(
        renderer.release_idle_capacity(&device),
        0,
        "nothing to give back yet"
    );
    let small = memory.snapshot().live_bytes;

    draw(&mut renderer, &device, &queue, &view, 5000);
    assert_eq!(memory.snapshot().live_bytes, small + (8192 - 256) * size);
    // Still large on the last frame: the buffer stays.
    assert_eq!(renderer.release_idle_capacity(&device), 0);

    draw(&mut renderer, &device, &queue, &view, 10);
    assert_eq!(renderer.release_idle_capacity(&device), (8192 - 256) * size);
    assert_eq!(
        renderer.release_idle_capacity(&device),
        0,
        "a second call finds nothing"
    );
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    assert_eq!(memory.snapshot().live_bytes, small);

    draw(&mut renderer, &device, &queue, &view, 10);
    draw(&mut renderer, &device, &queue, &view, 700);
}
