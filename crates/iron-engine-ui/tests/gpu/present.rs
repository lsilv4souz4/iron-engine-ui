//! The present is a per-pixel copy of the composed scene (no filtered
//! sample through the material shader). Same pixels; past the scene edge the
//! last pixel repeats, as the clamped sample did.

use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use iron_engine_ui::render::{
    GpuPrimitiveInstance, MaterialComposer, PrimitiveRenderer, RenderFrameParams,
};

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn present_copies_every_scene_pixel_and_clamps_past_the_edge(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let composer = MaterialComposer::new(&device, format, [64, 64], 1_048_576)?;
    let mut renderer = PrimitiveRenderer::new(&device, format);
    // A gradient of thin columns: any filtering or offset would show.
    let columns: Vec<_> = (0..64)
        .map(|x| GpuPrimitiveInstance {
            bounds: [x as f32, 0.0, 1.0, 64.0],
            bg_color: [x as f32 / 63.0, 1.0 - x as f32 / 63.0, (x % 2) as f32, 1.0],
            ..Default::default()
        })
        .collect();
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("present output"),
        size: wgpu::Extent3d {
            width: 80,
            height: 80,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = output.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(RenderFrameParams {
        device: &device,
        queue: &queue,
        encoder: &mut encoder,
        view: composer.scene_view(),
        width: 64,
        height: 64,
        scale_factor: 1.0,
        clear_color: wgpu::Color::BLACK,
        clear: true,
        instances: &columns,
    });
    composer.present(&device, &mut encoder, &view)?;
    queue.submit([encoder.finish()]);
    let scene = super::damage::pixels(&device, &queue, composer.scene_texture())?;
    let shown = super::damage::pixels(&device, &queue, &output)?;
    let at = |image: &[u8], width: usize, x: usize, y: usize| {
        let i = (y * width + x) * 4;
        image.get(i..i + 4).map(<[u8]>::to_vec)
    };
    for y in [0, 31, 63] {
        for x in 0..64 {
            assert_eq!(at(&shown, 80, x, y), at(&scene, 64, x, y), "({x}, {y})");
        }
    }
    // Past the scene edge: the last column and row repeat.
    assert_eq!(at(&shown, 80, 75, 10), at(&scene, 64, 63, 10));
    assert_eq!(at(&shown, 80, 10, 75), at(&scene, 64, 10, 63));
    Ok(())
}
