use super::*;
use iron_engine_core::core::widget::FlexContainer;
#[test]
fn discard_preserves_widget_identity_and_isolates_inflight_generations() -> Result<(), &'static str>
{
    let mut app = WinitApp::new("Recovery", 800, 600).with_root(FlexContainer::col());
    let id = app.root_widget.as_ref().ok_or("root")?.id();
    let old = app.gpu_governor.clone();
    let old_permit = old.try_acquire(1, 0, 100).ok_or("old permit")?;
    app.discard_gpu_generation();
    assert_eq!(app.root_widget.as_ref().ok_or("root")?.id(), id);
    let current = app
        .gpu_governor
        .try_acquire(1, 0, 100)
        .ok_or("new permit")?;
    drop(old_permit);
    assert_eq!(old.stats().frames_in_flight, 0);
    assert_eq!(app.gpu_governor.stats().frames_in_flight, 1);
    assert!(app.gpu_memory.snapshot().tracking_enabled);
    assert_eq!(app.gpu_memory.snapshot().live_bytes, 0);
    drop(current);
    Ok(())
}

#[cfg(feature = "wgpu")]
/// A discarded GPU generation leaves nothing of the old device
/// behind. The persistent frame of partial repaint (on by default on
/// Windows) is a texture of the old device; it was kept, and rebuilt only
/// when the size or format changed, so after a device-lost recovery at the
/// same size the new device was handed the old texture.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_discarded_generation_drops_the_persistent_frame() -> Result<(), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) =
        iron_engine_runtime::conductor::block_on(instance.request_adapter(&Default::default()))
    else {
        eprintln!("SKIPPED (no GPU adapter): there is no device to replace");
        return Ok(());
    };
    let (device, queue) =
        iron_engine_runtime::conductor::block_on(adapter.request_device(&Default::default()))
            .map_err(|e| e.to_string())?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("output"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = output.create_view(&Default::default());
    let mut primitives = iron_gpu_wgpu::PrimitiveRenderer::new(&device, format);
    let mut damage = iron_gpu_wgpu::FlatDamage::new();
    let card = [GpuPrimitiveInstance {
        bounds: [4.0, 4.0, 20.0, 20.0],
        bg_color: [1.0, 0.0, 0.0, 1.0],
        ..Default::default()
    }];
    for _ in 0..2 {
        let mut encoder = device.create_command_encoder(&Default::default());
        let frame = iron_gpu_wgpu::FlatFrame {
            device: &device,
            queue: &queue,
            encoder: &mut encoder,
            view: &view,
            width: 64,
            height: 64,
            scale_factor: 1.0,
            clear_color: wgpu::Color::WHITE,
            instances: &card,
            text: &[],
            overlay_instances: &[],
            overlay_text: &[],
        };
        iron_gpu_wgpu::encode_flat_frame_damaged(
            frame,
            &output,
            &mut damage,
            &mut primitives,
            None,
            None,
        );
        queue.submit([encoder.finish()]);
    }
    assert!(damage.retained_bytes() > 0, "the persistent frame exists");
    let mut app = WinitApp::new("Recovery", 800, 600).with_root(FlexContainer::col());
    app.surface = WindowSurface::with_kept_frame(damage);
    assert!(app.surface.kept_frame_bytes() > 0);
    app.discard_gpu_generation();
    assert_eq!(
        app.surface.kept_frame_bytes(),
        0,
        "the old device's texture is not kept"
    );
    Ok(())
}
