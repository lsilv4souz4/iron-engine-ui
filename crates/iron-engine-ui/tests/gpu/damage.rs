// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
//! GPU tests of the renderer.
#![allow(clippy::indexing_slicing)]
use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use iron_engine_ui::render::{
    CornerGeometry, GpuPrimitiveInstance, MaterialComposer, MaterialStyle, PrimitiveRenderer,
    RenderFrameParams,
};
use std::time::Duration;
/// The instant the GPU governor takes on this target.
#[cfg(target_arch = "wasm32")]
type HostInstant = iron_engine_ui::time::Instant;
/// The instant the GPU governor takes on this target.
#[cfg(not(target_arch = "wasm32"))]
type HostInstant = std::time::Instant;

// Keep independent test devices sequential: concurrent driver initialization
// can stall on Windows. Native viewports share a device instead.
#[derive(Debug)]
struct DamageHarness {
    adapter_info: wgpu::AdapterInfo,
    device: wgpu::Device,
    queue: wgpu::Queue,
    output: wgpu::Texture,
}
impl DamageHarness {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_sized([64, 64])
    }
    fn new_sized(size: [u32; 2]) -> Result<Self, Box<dyn std::error::Error>> {
        Self::configured(size, false)
    }
    fn configured(size: [u32; 2], profiling: bool) -> Result<Self, Box<dyn std::error::Error>> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&Default::default()))?;
        let features = if profiling {
            adapter.features() & wgpu::Features::TIMESTAMP_QUERY
        } else {
            wgpu::Features::empty()
        };
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: features,
            ..Default::default()
        }))?;
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Damage validation output"),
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
        Ok(Self {
            adapter_info: adapter.get_info(),
            device,
            queue,
            output,
        })
    }
    fn renderer(
        &self,
        budget: u64,
    ) -> Result<iron_engine_ui::render::OrderedRenderer, iron_engine_ui::render::RenderError> {
        iron_engine_ui::render::OrderedRenderer::new(
            &self.device,
            wgpu::TextureFormat::Rgba8Unorm,
            [self.output.width(), self.output.height()],
            budget,
        )
    }
    fn draw(
        &self,
        renderer: &mut iron_engine_ui::render::OrderedRenderer,
        commands: &[iron_engine_ui::render::PaintCommand],
        scale: f32,
        clear: wgpu::Color,
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        renderer.render(iron_engine_ui::render::OrderedFrame {
            device: &self.device,
            queue: &self.queue,
            encoder: &mut encoder,
            output: &self.output.create_view(&Default::default()),
            size: [self.output.width(), self.output.height()],
            scale,
            clear,
            commands,
        })?;
        self.queue.submit([encoder.finish()]);
        pixels(&self.device, &self.queue, &self.output)
    }
}
fn damage_fixture() -> Vec<iron_engine_ui::render::PaintCommand> {
    use iron_engine_ui::{prelude::*, render::PaintCommand};
    vec![
        PaintCommand::Paint {
            primitives: vec![
                GpuPrimitiveInstance {
                    bounds: [0.0, 0.0, 64.0, 64.0],
                    bg_color: [0.1, 0.15, 0.2, 1.0],
                    ..Default::default()
                },
                GpuPrimitiveInstance {
                    bounds: [20.0, 27.0, 3.0, 8.0],
                    bg_color: [1.0; 4],
                    ..Default::default()
                },
            ],
            text: vec![],
        },
        PaintCommand::Material {
            rect: LayoutRect::new(24.0, 24.0, 16.0, 16.0),
            clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
            style: MaterialStyle {
                radius: 1.0,
                corner_radius: 2.0,
                tint: [0.0; 4],
                ..Default::default()
            },
            union: None,
        },
        PaintCommand::Paint {
            primitives: vec![GpuPrimitiveInstance {
                bounds: [28.0, 28.0, 6.0, 6.0],
                bg_color: [0.0, 0.0, 1.0, 1.0],
                ..Default::default()
            }],
            text: vec![TextDrawCommand::text(
                "X",
                25.0,
                37.0,
                12,
                [1.0; 4],
                [24.0, 24.0, 16.0, 16.0],
            )],
        },
        PaintCommand::Paint {
            primitives: vec![GpuPrimitiveInstance {
                bounds: [57.0, 2.0, 5.0, 5.0],
                bg_color: [0.0, 1.0, 0.0, 1.0],
                ..Default::default()
            }],
            text: vec![],
        },
    ]
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn dirty_backdrop_reconstruction_matches_full_replay_after_changes_and_removals(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::{prelude::*, render::PaintCommand};
    let gpu = DamageHarness::new()?;
    let mut cached = gpu.renderer(1_048_576)?;
    let mut reference = gpu.renderer(1_048_576)?;
    reference.set_damage_cache_enabled(false);
    let mut scene = damage_fixture();
    let initial = gpu.draw(&mut cached, &scene, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(
        initial,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    assert_eq!(cached.last_frame_stats().repainted_pixels, 4096);
    let repeated = gpu.draw(&mut cached, &scene, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(initial, repeated);
    let stats = cached.last_frame_stats();
    assert!(stats.scene_reused);
    assert_eq!(stats.repainted_pixels, 0);
    assert_eq!(stats.commands_drawn, 0);
    assert_eq!(stats.primitive_instances, 0);
    assert_eq!(stats.glyph_instances, 0);
    // Only a primitive in the material's read halo changes. It shares a batch
    // with a full-window background: dirty bounds must be per instance.
    if let PaintCommand::Paint { primitives, .. } = &mut scene[0] {
        primitives[1].bg_color = [0.0, 1.0, 0.0, 1.0];
    }
    let changed = gpu.draw(&mut cached, &scene, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(
        changed,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    let stats = cached.last_frame_stats();
    assert!(stats.partial_repaint);
    assert!(stats.repainted_pixels < 4096);
    assert_eq!(stats.material_applications, 1);
    assert!(stats.commands_skipped > 0);
    let halo_pixel = (30 * 64 + 24) * 4;
    assert_ne!(
        &initial[halo_pixel..halo_pixel + 4],
        &changed[halo_pixel..halo_pixel + 4]
    );
    let [x, y, w, h] = stats.damage_rect.ok_or("damage")?;
    for row in 0..64 {
        for col in 0..64 {
            if col < x || row < y || col >= x + w || row >= y + h {
                let p = ((row * 64 + col) * 4) as usize;
                assert_eq!(&changed[p..p + 4], &initial[p..p + 4]);
            }
        }
    }
    // Old pixels must be erased when the source and then the material move.
    if let PaintCommand::Paint { primitives, .. } = &mut scene[0] {
        primitives[1].bounds[0] = 52.0;
    }
    assert_eq!(
        gpu.draw(&mut cached, &scene, 1.0, wgpu::Color::BLACK)?,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    if let PaintCommand::Material { rect, .. } = &mut scene[1] {
        rect.x = 40.0;
    }
    assert_eq!(
        gpu.draw(&mut cached, &scene, 1.0, wgpu::Color::BLACK)?,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    scene.remove(1);
    assert_eq!(
        gpu.draw(&mut cached, &scene, 1.0, wgpu::Color::BLACK)?,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    // Changed group opacity needs the complete group's bounds, not just the
    // marker. Nested clips/transforms preserve the same reference pixels.
    let foreground = scene.remove(1);
    scene.insert(
        1,
        PaintCommand::Transform {
            matrix: Affine2::IDENTITY,
            clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
            opacity: 0.5,
            commands: vec![foreground],
        },
    );
    assert_eq!(
        gpu.draw(&mut cached, &scene, 1.0, wgpu::Color::BLACK)?,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    assert!(cached.last_frame_stats().partial_repaint);
    if let PaintCommand::Transform {
        opacity, commands, ..
    } = &mut scene[1]
    {
        *opacity = 0.25;
        let child = commands.remove(0);
        commands.push(PaintCommand::Transform {
            matrix: Affine2::rotation(0.1).around(32.0, 32.0),
            clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
            opacity: 0.5,
            commands: vec![child],
        });
    }
    assert_eq!(
        gpu.draw(&mut cached, &scene, 1.0, wgpu::Color::BLACK)?,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    assert_eq!(cached.last_frame_stats().opacity_snapshots, 2);
    Ok(())
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn scene_damage_cache_invalidates_on_fonts_dpi_clear_resize_budget_and_explicit_reset(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::prelude::gpu::*;
    use iron_engine_ui::prelude::*;
    let gpu = DamageHarness::new()?;
    let mut cached = gpu.renderer(1_048_576)?;
    let mut reference = gpu.renderer(1_048_576)?;
    reference.set_damage_cache_enabled(false);
    let scene = damage_fixture();
    let compare = |renderer: &mut iron_engine_ui::render::OrderedRenderer,
                   reference: &mut iron_engine_ui::render::OrderedRenderer,
                   scale,
                   color|
     -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            gpu.draw(renderer, &scene, scale, color)?,
            gpu.draw(reference, &scene, scale, color)?
        );
        Ok(())
    };
    compare(&mut cached, &mut reference, 1.0, wgpu::Color::BLACK)?;
    compare(&mut cached, &mut reference, 1.25, wgpu::Color::BLACK)?;
    assert_eq!(cached.last_frame_stats().repainted_pixels, 4096);
    compare(&mut cached, &mut reference, 1.25, wgpu::Color::TRANSPARENT)?;
    assert_eq!(cached.last_frame_stats().repainted_pixels, 4096);
    cached.resize(&gpu.device, [32, 64])?;
    cached.resize(&gpu.device, [64, 64])?;
    compare(&mut cached, &mut reference, 1.25, wgpu::Color::TRANSPARENT)?;
    assert_eq!(cached.last_frame_stats().repainted_pixels, 4096);
    cached.invalidate_cache();
    compare(&mut cached, &mut reference, 1.25, wgpu::Color::TRANSPARENT)?;
    assert_eq!(cached.last_frame_stats().repainted_pixels, 4096);
    let atlas = iron_engine_ui::text::GlyphAtlas::new(1);
    let (data, index) = atlas.primary_font_bytes();
    let revision = iron_engine_ui::text::layout::TextLayout::font_revision();
    iron_engine_ui::text::layout::TextLayout::set_primary_font(data, index)?;
    assert_ne!(
        revision,
        iron_engine_ui::text::layout::TextLayout::font_revision()
    );
    compare(&mut cached, &mut reference, 1.25, wgpu::Color::TRANSPARENT)?;
    assert_eq!(cached.last_frame_stats().repainted_pixels, 4096);
    cached.set_scene_cache_budget_bytes(1);
    for _ in 0..2 {
        compare(&mut cached, &mut reference, 1.25, wgpu::Color::TRANSPARENT)?;
        let stats = cached.last_frame_stats();
        assert!(!stats.scene_reused);
        assert_eq!(stats.scene_cache_bytes, 0);
        assert_eq!(stats.repainted_pixels, 4096);
    }
    cached.set_scene_cache_budget_bytes(8 * 1024 * 1024);
    compare(&mut cached, &mut reference, 1.25, wgpu::Color::TRANSPARENT)?;
    compare(&mut cached, &mut reference, 1.25, wgpu::Color::TRANSPARENT)?;
    assert!(cached.last_frame_stats().scene_reused);
    // Alpha=0 replacement clears stale pixels instead of blending a transparent
    // rectangle over the previous retained scene.
    let mut sparse = vec![iron_engine_ui::render::PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds: [4.0, 4.0, 8.0, 8.0],
            bg_color: [1.0; 4],
            ..Default::default()
        }],
        text: vec![],
    }];
    gpu.draw(&mut cached, &sparse, 1.0, wgpu::Color::TRANSPARENT)?;
    gpu.draw(&mut reference, &sparse, 1.0, wgpu::Color::TRANSPARENT)?;
    sparse.clear();
    let cleared = gpu.draw(&mut cached, &sparse, 1.0, wgpu::Color::TRANSPARENT)?;
    assert!(cached.last_frame_stats().partial_repaint);
    assert_eq!(
        cleared,
        gpu.draw(&mut reference, &sparse, 1.0, wgpu::Color::TRANSPARENT)?
    );
    assert_eq!(
        &cleared[(6 * 64 + 6) * 4..(6 * 64 + 6) * 4 + 4],
        &[0, 0, 0, 0]
    );
    let _ = Affine2::IDENTITY;
    Ok(())
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn ordered_scene_presents_linear_material_to_native_bgra_srgb(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::{
        prelude::*,
        render::{OrderedFrame, OrderedRenderer, PaintCommand},
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let scene = vec![PaintCommand::Material {
        rect: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
        clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
        style: MaterialStyle {
            radius: 0.0,
            corner_radius: 0.0,
            tint: [0.25, 0.0, 0.0, 1.0],
            ..Default::default()
        },
        union: None,
    }];
    let mut renderer = OrderedRenderer::new(&device, format, [64, 64], 1_048_576)?;
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(OrderedFrame {
        device: &device,
        queue: &queue,
        encoder: &mut encoder,
        output: &output.create_view(&Default::default()),
        size: [64, 64],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &scene,
    })?;
    queue.submit([encoder.finish()]);
    let image = pixels(&device, &queue, &output)?;
    assert_eq!(image[0], 0);
    assert_eq!(image[1], 0);
    assert!(image[2].abs_diff(137) <= 2);
    assert_eq!(image[3], 255);
    // If even the scene target cannot fit, native hosts retain painter order,
    // affine geometry and opaque foreground via the direct surface executor.
    assert!(OrderedRenderer::new(&device, format, [64, 64], 1).is_err());
    let mut direct = OrderedRenderer::new_direct(&device, format);
    assert!(direct.is_direct());
    assert_eq!(direct.allocated_material_bytes(), 0);
    let fallback = vec![PaintCommand::Transform {
        matrix: Affine2::translation(8.0, 8.0),
        clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
        opacity: 0.5,
        commands: vec![PaintCommand::Material {
            rect: LayoutRect::new(0.0, 0.0, 16.0, 16.0),
            clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
            style: MaterialStyle {
                corner_radius: 0.0,
                fallback: [0.0, 0.0, 1.0],
                ..Default::default()
            },
            union: None,
        }],
    }];
    let mut encoder = device.create_command_encoder(&Default::default());
    direct.render(OrderedFrame {
        device: &device,
        queue: &queue,
        encoder: &mut encoder,
        output: &output.create_view(&Default::default()),
        size: [64, 64],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &fallback,
    })?;
    queue.submit([encoder.finish()]);
    let image = pixels(&device, &queue, &output)?;
    assert_eq!(
        &image[(10 * 64 + 10) * 4..(10 * 64 + 10) * 4 + 4],
        &[255, 0, 0, 255]
    );
    assert_eq!(&image[..4], &[0, 0, 0, 255]);
    Ok(())
}
pub(super) fn pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let width = texture.width();
    let height = texture.height();
    let pitch = (width * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("damage pixels"),
        size: u64::from(pitch) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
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
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for row in mapped.chunks_exact(pitch as usize) {
        pixels.extend_from_slice(&row[..(width * 4) as usize]);
    }
    drop(mapped);
    buffer.unmap();
    Ok(pixels)
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn automatic_ordered_scene_preserves_multiple_batches_and_material_foreground(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::{
        core::widget::RenderOutput,
        prelude::*,
        render::{OrderedFrame, OrderedRenderer, PaintCommand},
    };
    use std::collections::HashMap;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Ordered output"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let panel = Md3Material::new(
        MaterialStyle {
            radius: 0.0,
            corner_radius: 0.0,
            tint: [0.0, 0.0, 1.0, 1.0],
            ..Default::default()
        },
        Md3Text::new("A").with_color(md3_design::color::Argb::WHITE),
    )
    .with_layout_style(
        FlexDivStyle::col()
            .with_width(CssValue::Px(32.0))
            .with_height(CssValue::Px(32.0)),
    );
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(panel));
    let (mut p, mut t, mut op, mut ot, mut hits, mut boxes, mut scene, mut overlay) = (
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        HashMap::new(),
        vec![],
        vec![],
    );
    let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes);
    out.scene = Some(&mut scene);
    out.overlay_scene = Some(&mut overlay);
    render_widget_tree(
        &mut root,
        &mut iron_engine_ui::layout::LayoutEngine::new(),
        &CssContext::new(64.0, 64.0),
        &ThemeManager::default(),
        64.0,
        64.0,
        &mut out,
    );
    assert!(matches!(scene[0], PaintCommand::Material { .. }));
    assert!(matches!(&scene[1], PaintCommand::Paint { text, .. } if !text.is_empty()));
    // Three independent primitive batches in one submit must retain their own data.
    for (x, color) in [
        (0.0, [1.0, 0.0, 0.0, 1.0]),
        (16.0, [0.0, 1.0, 0.0, 1.0]),
        (32.0, [1.0, 1.0, 0.0, 1.0]),
    ] {
        scene.push(PaintCommand::Paint {
            primitives: vec![GpuPrimitiveInstance {
                bounds: [x, 48.0, 16.0, 16.0],
                bg_color: color,
                ..Default::default()
            }],
            text: vec![],
        });
    }
    // Nested/later material sees the earlier material, not later foreground.
    scene.push(PaintCommand::Material {
        rect: LayoutRect::new(0.0, 0.0, 16.0, 16.0),
        clip: LayoutRect::new(8.0, 0.0, 8.0, 8.0),
        style: MaterialStyle {
            radius: 0.0,
            corner_radius: 0.0,
            tint: [1.0, 0.0, 0.0, 1.0],
            ..Default::default()
        },
        union: None,
    });
    let mut renderer = OrderedRenderer::new(
        &device,
        wgpu::TextureFormat::Rgba8Unorm,
        [64, 64],
        1_048_576,
    )?;
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(OrderedFrame {
        device: &device,
        queue: &queue,
        encoder: &mut encoder,
        output: &output.create_view(&Default::default()),
        size: [64, 64],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &scene,
    })?;
    queue.submit([encoder.finish()]);
    let image = pixels(&device, &queue, &output)?;
    let rgba = |x: usize, y: usize| &image[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
    assert_eq!(rgba(8, 56), [255, 0, 0, 255]);
    assert_eq!(rgba(24, 56), [0, 255, 0, 255]);
    assert_eq!(rgba(40, 56), [255, 255, 0, 255]);
    assert_eq!(rgba(12, 4), [255, 0, 0, 255]);
    assert_eq!(rgba(2, 2), [0, 0, 255, 255]);
    assert_eq!(rgba(60, 4), [0, 0, 0, 255]);
    // Text painted after the blue material must remain sharp and white.
    assert!(image[..32 * 64 * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[0] > 200 && p[1] > 200 && p[2] > 200));
    Ok(())
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn ordered_material_blurs_only_its_region_and_fallback_is_opaque(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    eprintln!("GPU {:?}", adapter.get_info());
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut composer = MaterialComposer::new(&device, format, [64, 64], 1_048_576)?;
    let mut renderer = PrimitiveRenderer::new(&device, format);
    let instances: Vec<_> = (0..8)
        .map(|column| GpuPrimitiveInstance {
            bounds: [column as f32 * 8.0, 0.0, 4.0, 64.0],
            bg_color: [1.0; 4],
            ..Default::default()
        })
        .collect();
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
        instances: &instances,
    });
    composer.apply(
        &device,
        &mut encoder,
        [8.0, 8.0, 48.0, 48.0],
        1.0,
        MaterialStyle {
            radius: 4.0,
            corner_radius: 0.0,
            tint: [0.0; 4],
            ..Default::default()
        },
    )?;
    queue.submit([encoder.finish()]);
    let image = pixels(&device, &queue, composer.scene_texture())?;
    let pixel = |x: usize, y: usize| image[(y * 64 + x) * 4];
    assert_eq!(pixel(1, 2), 255);
    assert_eq!(pixel(6, 2), 0);
    assert!(
        pixel(30, 30) > 20 && pixel(30, 30) < 235,
        "stripes should blur"
    );
    let before = composer.allocated_bytes();
    let mut encoder = device.create_command_encoder(&Default::default());
    composer.apply(
        &device,
        &mut encoder,
        [16.0, 16.0, 32.0, 32.0],
        1.0,
        MaterialStyle {
            reduced_transparency: true,
            fallback: [1.0, 0.0, 0.0],
            corner_radius: 0.0,
            ..Default::default()
        },
    )?;
    queue.submit([encoder.finish()]);
    let image = pixels(&device, &queue, composer.scene_texture())?;
    assert_eq!(
        &image[(30 * 64 + 30) * 4..(30 * 64 + 30) * 4 + 4],
        &[255, 0, 0, 255]
    );
    assert!(before <= 1_048_576 && composer.allocated_bytes() <= 1_048_576);
    let mut encoder = device.create_command_encoder(&Default::default());
    assert!(composer
        .apply(
            &device,
            &mut encoder,
            [0.0, 0.0, 20.0, 20.0],
            1.0,
            MaterialStyle {
                radius: f32::NAN,
                ..Default::default()
            }
        )
        .is_err());
    composer.release_scratch();
    assert_eq!(composer.allocated_bytes(), 64 * 64 * 4);
    let alias = composer.scene_texture().create_view(&Default::default());
    assert!(composer.present(&device, &mut encoder, &alias).is_err());
    assert!(composer.resize(&device, [0, 64]).is_err());
    assert_eq!(composer.allocated_bytes(), 64 * 64 * 4);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn affine_material_and_nested_group_opacity_share_exact_gpu_clipping(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::{
        prelude::*,
        render::{OrderedFrame, OrderedRenderer, PaintCommand},
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let paint = |bounds, color| PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds,
            bg_color: color,
            ..Default::default()
        }],
        text: vec![],
    };
    let matrix = Affine2::rotation(std::f32::consts::FRAC_PI_4).around(32.0, 32.0);
    let scene = vec![
        PaintCommand::Transform {
            matrix,
            clip: LayoutRect::new(16.0, 16.0, 32.0, 32.0),
            opacity: 0.5,
            commands: vec![
                paint([16.0, 16.0, 32.0, 32.0], [1.0, 0.0, 0.0, 1.0]),
                PaintCommand::Material {
                    rect: LayoutRect::new(32.0, 16.0, 16.0, 32.0),
                    clip: LayoutRect::new(16.0, 16.0, 32.0, 32.0),
                    style: MaterialStyle {
                        radius: 0.0,
                        corner_radius: 0.0,
                        tint: [0.0, 1.0, 0.0, 1.0],
                        ..Default::default()
                    },
                    union: None,
                },
                PaintCommand::Transform {
                    matrix: Affine2::IDENTITY,
                    clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
                    opacity: 0.5,
                    commands: vec![paint([24.0, 24.0, 8.0, 8.0], [0.0, 1.0, 0.0, 1.0])],
                },
                paint([36.0, 24.0, 8.0, 8.0], [1.0; 4]),
            ],
        },
        PaintCommand::Transform {
            matrix: Affine2::scale(0.0, 1.0),
            clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
            opacity: 1.0,
            commands: vec![paint([0.0, 0.0, 64.0, 64.0], [1.0; 4])],
        },
    ];
    let mut renderer = OrderedRenderer::new(
        &device,
        wgpu::TextureFormat::Rgba8Unorm,
        [64, 64],
        1_048_576,
    )?;
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(OrderedFrame {
        device: &device,
        queue: &queue,
        encoder: &mut encoder,
        output: &output.create_view(&Default::default()),
        size: [64, 64],
        scale: 1.0,
        clear: wgpu::Color {
            r: 0.0,
            g: 0.0,
            b: 1.0,
            a: 1.0,
        },
        commands: &scene,
    })?;
    queue.submit([encoder.finish()]);
    let image = pixels(&device, &queue, &output)?;
    let rgba = |x: usize, y: usize| &image[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
    let at = |x: f32, y: f32| {
        let p = matrix.point(x, y);
        rgba(p[0].floor() as usize, p[1].floor() as usize)
    };
    let near = |actual: &[u8], expected: [u8; 4]| {
        for (a, e) in actual.iter().zip(expected) {
            assert!(a.abs_diff(e) <= 2, "{actual:?} != {expected:?}");
        }
    };
    near(at(20.0, 32.0), [128, 0, 128, 255]);
    near(at(40.0, 36.0), [0, 128, 128, 255]);
    near(at(28.0, 28.0), [64, 64, 128, 255]);
    near(at(40.0, 28.0), [128, 128, 255, 255]);
    assert_eq!(rgba(32, 12), [0, 0, 255, 255]); // Parent clip remains in parent space.
    assert_eq!(rgba(17, 17), [0, 0, 255, 255]); // AABB corner outside rotated content.
    assert!(renderer.allocated_material_bytes() <= 1_048_576);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn continuous_sdf_is_rasterized_at_fractional_coordinates() -> Result<(), Box<dyn std::error::Error>>
{
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let composer = MaterialComposer::new(
        &device,
        wgpu::TextureFormat::Rgba8Unorm,
        [64, 64],
        1_048_576,
    )?;
    let mut renderer = PrimitiveRenderer::new(&device, wgpu::TextureFormat::Rgba8Unorm);
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let rect = GpuPrimitiveInstance {
            bounds: [4.25, 4.25, 24.0, 24.0],
            corner_radii: [12.0; 4],
            bg_color: [1.0; 4],
            ..Default::default()
        }
        .with_corner_geometry(CornerGeometry::Continuous);
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(RenderFrameParams {
            device: &device,
            queue: &queue,
            encoder: &mut encoder,
            view: composer.scene_view(),
            width: 64,
            height: 64,
            scale_factor: scale,
            clear_color: wgpu::Color::BLACK,
            clear: true,
            instances: &[rect],
        });
        queue.submit([encoder.finish()]);
        let image = pixels(&device, &queue, composer.scene_texture())?;
        let center = (16.0 * scale) as usize;
        assert_eq!(image[(center * 64 + center) * 4], 255);
        assert_eq!(image[0], 0);
        assert!(
            image
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] > 0 && p[0] < 255),
            "fractional edge coverage"
        );
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn opacity_snapshots_use_bounded_regions_and_reuse_capacity(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::{prelude::*, render::PaintCommand};
    let gpu = DamageHarness::new()?;
    let mut renderer = gpu.renderer(20_000)?;
    let make = |x: f32| {
        vec![PaintCommand::Transform {
            matrix: Affine2::translation(x, 0.0),
            clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
            opacity: 0.5,
            commands: vec![PaintCommand::Paint {
                primitives: vec![GpuPrimitiveInstance {
                    bounds: [8.0, 8.0, 8.0, 8.0],
                    bg_color: [1.0, 0.0, 0.0, 1.0],
                    ..Default::default()
                }],
                text: vec![],
            }],
        }]
    };
    let first = gpu.draw(
        &mut renderer,
        &make(0.0),
        1.0,
        wgpu::Color {
            r: 0.0,
            g: 0.0,
            b: 1.0,
            a: 1.0,
        },
    )?;
    for (actual, expected) in first[(12 * 64 + 12) * 4..(12 * 64 + 12) * 4 + 4]
        .iter()
        .zip([128u8, 0, 128, 255])
    {
        assert!(actual.abs_diff(expected) <= 1);
    }
    let cold = renderer.last_frame_stats();
    assert_eq!(cold.opacity_snapshots, 1);
    assert_eq!(cold.opacity_texture_allocations, 2);
    assert!(cold.material_texture_copy_bytes < 4096 * 8);
    assert!(renderer.allocated_material_bytes() <= 20_000);
    let _ = gpu.draw(
        &mut renderer,
        &make(30.0),
        1.0,
        wgpu::Color {
            r: 0.0,
            g: 0.0,
            b: 1.0,
            a: 1.0,
        },
    )?;
    let warm = renderer.last_frame_stats();
    assert_eq!(warm.opacity_snapshots, 1);
    assert_eq!(warm.opacity_texture_allocations, 0);
    eprintln!("opacity cold={cold:?} warm={warm:?}");
    Ok(())
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn ordered_uploads_are_batched_culled_and_atlas_rows_are_incremental(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::{prelude::*, render::PaintCommand};
    let gpu = DamageHarness::new()?;
    let mut renderer = gpu.renderer(1_048_576)?;
    let mut reference = gpu.renderer(1_048_576)?;
    reference.set_damage_cache_enabled(false);
    let mut scene: Vec<_> = (0..16)
        .map(|i| {
            let x = (i % 4) * 16;
            let y = (i / 4) * 16;
            PaintCommand::Paint {
                primitives: vec![GpuPrimitiveInstance {
                    bounds: [x as f32, y as f32, 10.0, 10.0],
                    bg_color: [0.1, 0.2, 0.3, 1.0],
                    ..Default::default()
                }],
                text: vec![TextDrawCommand::text(
                    "A",
                    x as f32,
                    (y + 12) as f32,
                    10,
                    [1.0; 4],
                    [0.0, 0.0, 64.0, 64.0],
                )],
            }
        })
        .collect();
    let first = gpu.draw(&mut renderer, &scene, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(
        first,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    let cold = renderer.last_frame_stats();
    assert_eq!(cold.instance_upload_buffers, 2);
    assert_eq!(cold.atlas_uploads, 1);
    // The rows the 16 glyphs use, not the whole page (4 MiB before).
    assert!(
        cold.atlas_upload_bytes < 64 * 1024,
        "{} bytes for 16 glyphs",
        cold.atlas_upload_bytes
    );
    assert_eq!(cold.primitive_batches, 16);
    assert_eq!(cold.text_batches, 16);
    let _ = gpu.draw(&mut renderer, &scene, 1.0, wgpu::Color::BLACK)?;
    let reused = renderer.last_frame_stats();
    assert!(reused.scene_reused);
    assert_eq!(reused.material_uniform_upload_bytes, 0);
    assert_eq!(reused.material_bind_groups, 0);
    assert_eq!(reused.instance_upload_buffers, 0);
    assert_eq!(reused.atlas_upload_bytes, 0);
    if let PaintCommand::Paint { primitives, .. } = &mut scene[0] {
        primitives[0].bg_color = [1.0, 0.0, 0.0, 1.0];
    }
    let partial = gpu.draw(&mut renderer, &scene, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(
        partial,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    let warm = renderer.last_frame_stats();
    assert!(warm.partial_repaint);
    assert!(warm.primitive_upload_bytes < cold.primitive_upload_bytes);
    assert!(warm.glyph_upload_bytes < cold.glyph_upload_bytes);
    assert_eq!(warm.atlas_uploads, 0);
    assert_eq!(warm.material_uniform_upload_bytes, 0);
    if let PaintCommand::Paint { text, .. } = &mut scene[0] {
        text[0].text = "B".into();
    }
    let new_glyph = gpu.draw(&mut renderer, &scene, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(
        new_glyph,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    let rows = renderer.last_frame_stats();
    assert_eq!(rows.atlas_uploads, 1);
    // The new glyph's rows only (the cold frame sent only its rows too).
    assert!(rows.atlas_upload_bytes > 0 && rows.atlas_upload_bytes < 64 * 1024);
    eprintln!("uploads cold={cold:?} unchanged={reused:?} partial={warm:?} new-glyph={rows:?}");
    Ok(())
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn atlas_recycling_and_discarded_encoders_preserve_ordered_frames(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::{
        prelude::*,
        render::{OrderedFrame, PaintCommand},
    };
    let gpu = DamageHarness::new()?;
    let mut renderer = gpu.renderer(1_048_576)?;
    let mut reference = gpu.renderer(1_048_576)?;
    reference.set_damage_cache_enabled(false);
    let make = |letter: &str, path: &'static str| {
        vec![PaintCommand::Paint {
            primitives: vec![],
            text: vec![
                TextDrawCommand::text(letter, 4.0, 32.0, 28, [1.0; 4], [0.0, 0.0, 64.0, 64.0]),
                // Deliberately exhaust the atlas (even grown to its maximum, a new
                // icon per frame evicts the previous one) while keeping it outside
                // output. Both frames must retain their own immutable upload snapshot.
                TextDrawCommand::icon(path, 70.0, 0.0, 2900, [1.0; 4], [0.0, 0.0, 64.0, 64.0]),
            ],
        }]
    };
    let a = make("A", "M0 0H24V24H0Z");
    let b = make("B", "M0 0H24V20H0Z");
    let saved = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("First encoded frame snapshot"),
        size: gpu.output.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = gpu.output.create_view(&Default::default());
    let mut buffers = Vec::new();
    for (index, scene) in [&a, &b].into_iter().enumerate() {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        renderer.render(OrderedFrame {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            output: &view,
            size: [64, 64],
            scale: 1.0,
            clear: wgpu::Color::BLACK,
            commands: scene,
        })?;
        if index == 0 {
            encoder.copy_texture_to_texture(
                gpu.output.as_image_copy(),
                saved.as_image_copy(),
                gpu.output.size(),
            );
        }
        buffers.push(encoder.finish());
    }
    gpu.queue.submit(buffers);
    let first = pixels(&gpu.device, &gpu.queue, &saved)?;
    let second = pixels(&gpu.device, &gpu.queue, &gpu.output)?;
    assert_eq!(
        first,
        gpu.draw(&mut reference, &a, 1.0, wgpu::Color::BLACK)?
    );
    assert_eq!(
        second,
        gpu.draw(&mut reference, &b, 1.0, wgpu::Color::BLACK)?
    );
    let c = make("C", "M0 0H20V24H0Z");
    let mut discarded = gpu.device.create_command_encoder(&Default::default());
    renderer.render(OrderedFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        encoder: &mut discarded,
        output: &view,
        size: [64, 64],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &c,
    })?;
    drop(discarded);
    renderer.invalidate_cache();
    assert_eq!(
        gpu.draw(&mut renderer, &c, 1.0, wgpu::Color::BLACK)?,
        gpu.draw(&mut reference, &c, 1.0, wgpu::Color::BLACK)?
    );
    assert!(renderer.last_frame_stats().atlas_upload_bytes > 0);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn compatible_primitive_batches_merge_without_crossing_opacity_barriers(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::{prelude::*, render::PaintCommand};
    let gpu = DamageHarness::new()?;
    let mut renderer = gpu.renderer(1_048_576)?;
    let paint = |color, bounds| PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds,
            bg_color: color,
            ..Default::default()
        }],
        text: vec![],
    };
    let mut scene = vec![
        paint([1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 64.0, 64.0]),
        paint([0.0, 0.0, 1.0, 1.0], [8.0, 8.0, 24.0, 24.0]),
        PaintCommand::Transform {
            matrix: Affine2::IDENTITY,
            clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
            opacity: 0.5,
            commands: vec![paint([0.0, 1.0, 0.0, 1.0], [10.0, 10.0, 4.0, 4.0])],
        },
        paint([1.0; 4], [48.0, 48.0, 4.0, 4.0]),
    ];
    let image = gpu.draw(&mut renderer, &scene, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(renderer.last_frame_stats().primitive_batches, 3);
    assert_eq!(renderer.last_frame_stats().primitive_instances, 4);
    assert_eq!(
        &image[(20 * 64 + 20) * 4..(20 * 64 + 20) * 4 + 4],
        &[0, 0, 255, 255]
    );
    // First member of a merged run lies outside damage; later member still draws.
    if let PaintCommand::Paint { primitives, .. } = &mut scene[1] {
        primitives[0].bg_color = [1.0, 1.0, 0.0, 1.0];
    }
    let changed = gpu.draw(&mut renderer, &scene, 1.0, wgpu::Color::BLACK)?;
    let mut full = gpu.renderer(1_048_576)?;
    full.set_damage_cache_enabled(false);
    assert_eq!(
        changed,
        gpu.draw(&mut full, &scene, 1.0, wgpu::Color::BLACK)?
    );
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn damage_cache_matches_full_resolution_at_1080p_and_4k() -> Result<(), Box<dyn std::error::Error>>
{
    let _gpu = gpu_lock();
    use iron_engine_ui::render::PaintCommand;
    for size in [[1920, 1080], [3840, 2160]] {
        let gpu = DamageHarness::new_sized(size)?;
        let mut renderer = gpu.renderer(256 * 1024 * 1024)?;
        let mut reference = gpu.renderer(256 * 1024 * 1024)?;
        reference.set_damage_cache_enabled(false);
        let mut scene = damage_fixture();
        if let PaintCommand::Paint { primitives, .. } = &mut scene[0] {
            primitives[0].bounds = [0.0, 0.0, size[0] as f32, size[1] as f32];
        }
        assert_eq!(
            gpu.draw(&mut renderer, &scene, 1.0, wgpu::Color::BLACK)?,
            gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
        );
        if let PaintCommand::Paint { primitives, .. } = &mut scene[0] {
            primitives[1].bg_color = [1.0, 0.0, 0.0, 1.0];
        }
        assert_eq!(
            gpu.draw(&mut renderer, &scene, 1.0, wgpu::Color::BLACK)?,
            gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
        );
        let partial = renderer.last_frame_stats();
        let full = reference.last_frame_stats();
        assert!(partial.partial_repaint);
        assert!(partial.repainted_pixels < full.repainted_pixels / 100);
        assert_eq!(
            full.repainted_pixels,
            u64::from(size[0]) * u64::from(size[1])
        );
        eprintln!("resolution {size:?} partial={partial:?} full={full:?}");
    }
    Ok(())
}

fn alternating_blur_scene(color: [f32; 4]) -> Vec<iron_engine_ui::render::PaintCommand> {
    use iron_engine_ui::{prelude::*, render::PaintCommand};
    vec![
        PaintCommand::Paint {
            primitives: vec![
                GpuPrimitiveInstance {
                    bounds: [0.0, 0.0, 256.0, 192.0],
                    bg_color: color,
                    ..Default::default()
                },
                GpuPrimitiveInstance {
                    bounds: [25.0, 20.0, 110.0, 90.0],
                    bg_color: [0.2, 0.3, 0.9, 1.0],
                    ..Default::default()
                },
            ],
            text: vec![],
        },
        PaintCommand::Material {
            rect: LayoutRect::new(20.0, 20.0, 40.0, 24.0),
            clip: LayoutRect::new(0.0, 0.0, 256.0, 192.0),
            style: MaterialStyle {
                radius: 1.0,
                tint: [0.4, 0.2, 0.8, 0.3],
                ..Default::default()
            },
            union: None,
        },
        PaintCommand::Material {
            rect: LayoutRect::new(100.0, 50.0, 52.0, 38.0),
            clip: LayoutRect::new(0.0, 0.0, 256.0, 192.0),
            style: MaterialStyle {
                radius: 3.0,
                tint: [0.1, 0.7, 0.5, 0.2],
                ..Default::default()
            },
            union: None,
        },
    ]
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn blur_pool_reuses_alternating_sizes_without_reusing_backdrop_pixels(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new_sized([256, 192])?;
    let mut pooled = gpu.renderer(4 * 1024 * 1024)?;
    let mut single = gpu.renderer(4 * 1024 * 1024)?;
    single.set_blur_pool_capacity(1)?;
    single.set_damage_cache_enabled(false);
    let first = alternating_blur_scene([0.1, 0.1, 0.1, 1.0]);
    let before = gpu.draw(&mut pooled, &first, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(
        before,
        gpu.draw(&mut single, &first, 1.0, wgpu::Color::BLACK)?
    );
    assert_eq!(pooled.last_frame_stats().blur_pool_misses, 2);
    assert_eq!(pooled.last_frame_stats().blur_pool_entries, 2);
    for color in [
        [0.9, 0.5, 0.2, 1.0],
        [0.2, 0.8, 0.4, 1.0],
        [0.8, 0.1, 0.2, 1.0],
    ] {
        let scene = alternating_blur_scene(color);
        let image = gpu.draw(&mut pooled, &scene, 1.0, wgpu::Color::BLACK)?;
        assert_ne!(image, before);
        assert_eq!(
            image,
            gpu.draw(&mut single, &scene, 1.0, wgpu::Color::BLACK)?
        );
        let stats = pooled.last_frame_stats();
        let reference = single.last_frame_stats();
        assert_eq!(stats.blur_pool_hits, 2);
        assert_eq!(stats.blur_pool_misses, 0);
        assert_eq!(stats.blur_texture_allocations, 0);
        assert!(reference.blur_texture_allocations > 0);
        eprintln!("blur-pool warm={stats:?} single={reference:?}");
    }
    assert!(pooled.set_blur_pool_capacity(0).is_err());
    assert!(pooled.set_blur_pool_capacity(17).is_err());
    pooled.set_blur_pool_capacity(1)?;
    let changed = alternating_blur_scene([0.5, 0.3, 0.2, 1.0]);
    assert_eq!(
        gpu.draw(&mut pooled, &changed, 1.0, wgpu::Color::BLACK)?,
        gpu.draw(&mut single, &changed, 1.0, wgpu::Color::BLACK)?
    );
    assert_eq!(pooled.last_frame_stats().blur_pool_entries, 1);
    assert!(pooled.last_frame_stats().blur_pool_evictions > 0);
    pooled.resize(&gpu.device, [128, 128])?;
    // Half-float intermediates are charged 8 bytes per pixel.
    assert_eq!(
        pooled.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba16Float)
    );
    assert_eq!(pooled.allocated_material_bytes(), 128 * 128 * 8);
    Ok(())
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn blur_pool_evicts_under_budget_and_for_opacity_without_changing_quality(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::{prelude::*, render::PaintCommand};
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new_sized([256, 192])?;
    let budget = 255_000;
    let mut bounded = gpu.renderer(budget)?;
    // Large enough to never evict, small enough to keep the same 8-bit
    // intermediates as `bounded` (half-float needs 6 x 393 216 bytes here), so
    // the comparison isolates eviction from storage precision.
    let mut reference = gpu.renderer(1_500_000)?;
    reference.set_damage_cache_enabled(false);
    assert_eq!(
        bounded.intermediate_format(),
        reference.intermediate_format()
    );
    assert_eq!(
        bounded.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba8UnormSrgb)
    );
    let mut scene = alternating_blur_scene([0.3, 0.2, 0.1, 1.0]);
    assert_eq!(
        gpu.draw(&mut bounded, &scene, 1.0, wgpu::Color::BLACK)?,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    assert!(bounded.last_frame_stats().blur_pool_evictions > 0);
    assert!(bounded.allocated_material_bytes() <= budget);
    scene.push(PaintCommand::Transform {
        matrix: Affine2::IDENTITY,
        clip: LayoutRect::new(0.0, 0.0, 256.0, 192.0),
        opacity: 0.5,
        commands: vec![PaintCommand::Paint {
            primitives: vec![GpuPrimitiveInstance {
                bounds: [160.0, 120.0, 20.0, 20.0],
                bg_color: [1.0; 4],
                ..Default::default()
            }],
            text: vec![],
        }],
    });
    assert_eq!(
        gpu.draw(&mut bounded, &scene, 1.0, wgpu::Color::BLACK)?,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    let stats = bounded.last_frame_stats();
    assert_eq!(stats.material_applications, 2);
    assert_eq!(stats.opacity_snapshots, 1);
    assert_eq!(stats.blur_pool_entries, 0);
    assert!(stats.blur_pool_evictions >= 2);
    assert!(bounded.allocated_material_bytes() <= budget);
    eprintln!("blur-pool bounded={stats:?}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_timing_is_optional_bounded_and_releases_discarded_encoders(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::GpuProfiler;
    let _gpu = gpu_lock();
    let plain = DamageHarness::new()?;
    let unsupported = GpuProfiler::new(&plain.device, &plain.queue, 1)?;
    assert!(!unsupported.is_supported());
    assert_eq!(unsupported.retained_buffer_bytes(), 0);
    let mut encoder = plain.device.create_command_encoder(&Default::default());
    assert_eq!(unsupported.measure(&mut encoder, 1, |_| 42), 42);
    assert!(unsupported.drain_samples().is_empty());
    assert!(GpuProfiler::new(&plain.device, &plain.queue, 0).is_err());
    let gpu = DamageHarness::configured([64, 64], true)?;
    let profiler = GpuProfiler::new(&gpu.device, &gpu.queue, 1)?;
    if !profiler.is_supported() {
        eprintln!("GPU timestamp feature unavailable on this adapter");
        return Ok(());
    }
    assert_eq!(profiler.retained_buffer_bytes(), 272);
    let mut abandoned = gpu.device.create_command_encoder(&Default::default());
    profiler.measure(&mut abandoned, 2, |_| ());
    assert_eq!(profiler.pending_slots(), 1);
    profiler.measure(&mut abandoned, 3, |_| ());
    assert_eq!(profiler.counters().capacity_dropped, 1);
    drop(abandoned);
    assert_eq!(profiler.pending_slots(), 0);
    let mut abandoned_finished = gpu.device.create_command_encoder(&Default::default());
    profiler.measure(&mut abandoned_finished, 4, |_| ());
    drop(abandoned_finished.finish());
    assert_eq!(profiler.pending_slots(), 0);
    for tag in 0..260 {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        profiler.measure(&mut encoder, tag, |_| ());
        let _ = gpu.device.poll(wgpu::PollType::Poll)?;
        assert!(profiler.pending_slots() > 0);
        gpu.queue.submit([encoder.finish()]);
        gpu.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(15)),
        })?;
        assert_eq!(profiler.pending_slots(), 0);
    }
    let samples = profiler.drain_samples();
    assert_eq!(samples.len(), 256);
    assert_eq!(samples[0].tag, 4);
    assert_eq!(samples[255].tag, 259);
    assert!(samples
        .iter()
        .all(|s| s.elapsed_ns.is_finite() && s.elapsed_ns >= 0.0));
    assert_eq!(profiler.counters().readback_errors, 0);
    assert_eq!(profiler.counters().history_dropped, 4);
    assert!(profiler.drain_samples().is_empty());
    Ok(())
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn ordered_gpu_timestamps_keep_frame_identity_before_a_shared_submit(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::OrderedFrame;
    let _gpu = gpu_lock();
    let gpu = DamageHarness::configured([64, 64], true)?;
    let mut renderer = gpu.renderer(1_048_576)?;
    renderer.enable_gpu_profiling(&gpu.device, &gpu.queue, 2)?;
    let supported = renderer.gpu_profiling_supported() == Some(true);
    let scene = damage_fixture();
    let mut buffers = Vec::new();
    let mut tags = Vec::new();
    let view = gpu.output.create_view(&Default::default());
    for _ in 0..2 {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        renderer.render(OrderedFrame {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            output: &view,
            size: [64, 64],
            scale: 1.0,
            clear: wgpu::Color::BLACK,
            commands: &scene,
        })?;
        tags.push(renderer.last_frame_stats().gpu_profile_tag);
        buffers.push(encoder.finish());
    }
    gpu.queue.submit(buffers);
    gpu.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(15)),
    })?;
    let mut samples = renderer.drain_gpu_samples();
    samples.sort_by_key(|sample| sample.tag);
    if supported {
        assert_eq!(samples.len(), 2);
        assert_ne!(tags[0], tags[1]);
        for (sample, tag) in samples.iter().zip(tags) {
            assert_eq!(Some(sample.tag), tag);
            assert!(sample.elapsed_ns >= 0.0);
        }
    } else {
        assert!(samples.is_empty());
    }
    let image = pixels(&gpu.device, &gpu.queue, &gpu.output)?;
    let mut reference = gpu.renderer(1_048_576)?;
    assert_eq!(
        image,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    eprintln!("GPU timestamps supported={supported} samples={samples:?}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_memory_tracks_unique_retired_regions_until_completion_or_discard(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::{GpuMemoryTracker, OrderedFrame, OrderedRenderer};
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new_sized([256, 192])?;
    let memory = GpuMemoryTracker::new();
    let mut renderer = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [256, 192],
        4 * 1024 * 1024,
        memory.clone(),
    )?;
    renderer.set_blur_pool_capacity(1)?;
    let view = gpu.output.create_view(&Default::default());
    let mut buffers = Vec::new();
    for color in [
        [0.2, 0.1, 0.2, 1.0],
        [0.5, 0.4, 0.3, 1.0],
        [0.1, 0.6, 0.4, 1.0],
    ] {
        let scene = alternating_blur_scene(color);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        renderer.render(OrderedFrame {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            output: &view,
            size: [256, 192],
            scale: 1.0,
            clear: wgpu::Color::BLACK,
            commands: &scene,
        })?;
        buffers.push(encoder.finish());
    }
    let pending = memory.snapshot();
    assert_eq!(pending.pending_scopes, 3);
    assert!(pending.retired_pending_bytes > 0);
    assert_eq!(
        pending.live_bytes,
        pending.retained_bytes + pending.retired_pending_bytes
    );
    assert!(pending.pending_bytes <= pending.live_bytes);
    assert!(pending.live_bytes > renderer.allocated_material_bytes());
    drop(renderer);
    assert_eq!(memory.snapshot().retained_bytes, 0);
    gpu.queue.submit(buffers);
    gpu.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(15)),
    })?;
    let completed = memory.snapshot();
    assert_eq!(completed.live_bytes, 0);
    assert_eq!(completed.pending_scopes, 0);
    assert!(completed.peak_retired_pending_bytes > 0);
    let mut renderer = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [256, 192],
        4 * 1024 * 1024,
        memory.clone(),
    )?;
    let scene = alternating_blur_scene([0.2; 4]);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.render(OrderedFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        encoder: &mut encoder,
        output: &view,
        size: [256, 192],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &scene,
    })?;
    drop(renderer);
    drop(encoder.finish());
    assert_eq!(memory.snapshot().live_bytes, 0);
    assert_eq!(memory.snapshot().pending_scopes, 0);
    memory.reset_peaks();
    assert_eq!(memory.snapshot().peak_live_bytes, 0);
    eprintln!("GPU memory pending={pending:?} completed={completed:?}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_memory_covers_atlas_buffers_profiling_and_shared_renderers_without_pixel_changes(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::{GpuMemoryKind, GpuMemoryTracker, OrderedRenderer};
    let _gpu = gpu_lock();
    let gpu = DamageHarness::configured([64, 64], true)?;
    let memory = GpuMemoryTracker::new();
    let mut tracked = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [64, 64],
        1_048_576,
        memory.clone(),
    )?;
    tracked.enable_gpu_profiling(&gpu.device, &gpu.queue, 2)?;
    let initial = memory.snapshot();
    assert_eq!(
        initial.live_bytes_by_kind[GpuMemoryKind::GlyphAtlas as usize],
        1024 * 1024
    );
    let mut reference = gpu.renderer(1_048_576)?;
    let scene = damage_fixture();
    let image = gpu.draw(&mut tracked, &scene, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(
        image,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    let complete = memory.snapshot();
    assert_eq!(complete.pending_bytes, 0);
    assert_eq!(complete.retired_pending_bytes, 0);
    assert!(complete.live_bytes_by_kind[GpuMemoryKind::UniformBuffer as usize] > 0);
    assert!(complete.live_bytes_by_kind[GpuMemoryKind::VertexBuffer as usize] > 0);
    // The atlas staging is now the rows the glyphs use, not a 4 MiB page.
    assert!(complete.peak_retired_pending_bytes > 0);
    let other = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [64, 64],
        1_048_576,
        memory.clone(),
    )?;
    assert_eq!(
        memory.snapshot().live_bytes_by_kind[GpuMemoryKind::GlyphAtlas as usize],
        2 * 1024 * 1024
    );
    drop(other);
    assert_eq!(memory.snapshot().retained_bytes, complete.retained_bytes);
    drop(tracked);
    assert_eq!(memory.snapshot().live_bytes, 0);
    eprintln!("GPU memory buffers initial={initial:?} completed={complete:?}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_memory_probe_preserves_unavailable_values_and_observed_peaks(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::GpuMemoryProbe;
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new()?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let mut probe = GpuMemoryProbe::new(&adapter.get_info());
    let first = probe.sample(&gpu.device);
    let second = probe.sample(&gpu.device);
    assert_eq!(second.samples, 2);
    assert!(second.peak_backend_reserved_bytes >= first.peak_backend_reserved_bytes);
    assert!(second.peak_os_local_usage_bytes >= first.peak_os_local_usage_bytes);
    if let (Some(used), Some(reserved)) = (
        second.backend_allocated_bytes,
        second.backend_reserved_bytes,
    ) {
        assert!(reserved >= used);
    }
    let mut unknown = adapter.get_info();
    unknown.vendor = 0;
    unknown.device = 0;
    let mut unavailable = GpuMemoryProbe::new(&unknown);
    // macOS: wgpu reports vendor/device 0 on Metal, so "0/0" is the
    // adapter's own identity and the Metal budget answers.
    if iron_engine_ui::platform::detect_family() != iron_engine_ui::platform::OsFamily::MacOs {
        assert!(unavailable.os_unavailable_reason().is_some());
        let missing = unavailable.sample(&gpu.device);
        assert_eq!(missing.os_local_usage_bytes, None);
        assert_eq!(missing.peak_os_local_usage_bytes, None);
    }
    probe.reset_peaks();
    assert_eq!(probe.sample(&gpu.device).samples, 1);
    eprintln!(
        "GPU OS/backend memory first={first:?} second={second:?} reason={:?}",
        probe.os_unavailable_reason()
    );
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn trimming_pending_scratch_defers_release_and_preserves_cached_pixels(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::{GpuMemoryTracker, OrderedFrame, OrderedRenderer};
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new_sized([256, 192])?;
    let memory = GpuMemoryTracker::new();
    let mut renderer = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [256, 192],
        4 * 1024 * 1024,
        memory.clone(),
    )?;
    let scene = alternating_blur_scene([0.2, 0.4, 0.6, 1.0]);
    let view = gpu.output.create_view(&Default::default());
    let mut buffers = Vec::new();
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.render(OrderedFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        encoder: &mut encoder,
        output: &view,
        size: [256, 192],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &scene,
    })?;
    buffers.push(encoder.finish());
    let before = memory.snapshot();
    let released = renderer.release_material_scratch();
    let trimmed = memory.snapshot();
    assert!(released > 0);
    assert_eq!(before.live_bytes, trimmed.live_bytes);
    assert_eq!(before.retained_bytes - trimmed.retained_bytes, released);
    assert_eq!(
        trimmed.retired_pending_bytes - before.retired_pending_bytes,
        released
    );
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.render(OrderedFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        encoder: &mut encoder,
        output: &view,
        size: [256, 192],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &scene,
    })?;
    assert!(renderer.last_frame_stats().scene_reused);
    assert_eq!(renderer.last_frame_stats().blur_pool_entries, 0);
    buffers.push(encoder.finish());
    gpu.queue.submit(buffers);
    gpu.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(15)),
    })?;
    let image = pixels(&gpu.device, &gpu.queue, &gpu.output)?;
    let mut reference = gpu.renderer(4 * 1024 * 1024)?;
    assert_eq!(
        image,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    assert_eq!(memory.snapshot().retired_pending_bytes, 0);
    assert_eq!(memory.snapshot().pending_bytes, 0);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn frame_admission_counts_submissions_not_render_scopes_and_cancels_discard(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::{
        GpuFrameGovernor, GpuFramePolicy, GpuMemoryTracker, OrderedFrame, OrderedRenderer,
    };
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new_sized([256, 192])?;
    let governor = GpuFrameGovernor::new(GpuFramePolicy::default())?;
    let memory = GpuMemoryTracker::new();
    let mut a = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [256, 192],
        4 * 1024 * 1024,
        memory.clone(),
    )?;
    let mut b = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [256, 192],
        4 * 1024 * 1024,
        memory.clone(),
    )?;
    let p = governor
        .try_acquire(1, memory.snapshot().live_bytes, 1024)
        .ok_or("missing frame permit")?;
    let q = governor
        .try_acquire(2, memory.snapshot().live_bytes, 1024)
        .ok_or("missing frame permit")?;
    assert!(governor
        .try_acquire(3, memory.snapshot().live_bytes, 1024)
        .is_none());
    let view = gpu.output.create_view(&Default::default());
    let scene = alternating_blur_scene([0.2, 0.4, 0.6, 1.0]);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    for renderer in [&mut a, &mut b] {
        renderer.render(OrderedFrame {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            output: &view,
            size: [256, 192],
            scale: 1.0,
            clear: wgpu::Color::BLACK,
            commands: &scene,
        })?;
    }
    assert_eq!(memory.snapshot().pending_scopes, 2);
    assert_eq!(governor.stats().frames_in_flight, 2);
    let mut cancelled = gpu.device.create_command_encoder(&Default::default());
    q.attach(&mut cancelled);
    drop(cancelled.finish());
    assert_eq!(governor.stats().frames_in_flight, 1);
    p.attach(&mut encoder);
    let index = gpu.queue.submit([encoder.finish()]);
    gpu.device.poll(wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: Some(Duration::from_secs(15)),
    })?;
    assert_eq!(governor.stats().frames_in_flight, 0);
    assert_eq!(governor.stats().reserved_bytes, 0);
    assert_eq!(governor.stats().peak_frames_in_flight, 2);
    assert_eq!(memory.snapshot().pending_scopes, 0);
    let actual = pixels(&gpu.device, &gpu.queue, &gpu.output)?;
    let mut reference = gpu.renderer(4 * 1024 * 1024)?;
    assert_eq!(
        actual,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    drop(governor.try_acquire(3, memory.snapshot().live_bytes, 1024));
    assert_eq!(governor.next_waiter(), None);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn completion_worker_releases_frames_and_memory_without_ui_poll(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::{
        render::{
            GpuFrameGovernor, GpuFramePolicy, GpuMemoryTracker, OrderedFrame, OrderedRenderer,
        },
        window::GpuCompletionService,
    };
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new_sized([256, 192])?;
    let (tx, rx) = std::sync::mpsc::channel();
    let service = GpuCompletionService::new(gpu.device.clone(), move || {
        let _ = tx.send(());
    })?;
    let governor = GpuFrameGovernor::new(GpuFramePolicy {
        max_frames_in_flight: 1,
        ..Default::default()
    })?;
    let memory = GpuMemoryTracker::new();
    let mut renderer = OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [256, 192],
        4 * 1024 * 1024,
        memory.clone(),
    )?;
    let scene = alternating_blur_scene([0.3, 0.1, 0.5, 1.0]);
    let view = gpu.output.create_view(&Default::default());
    let p = governor
        .try_acquire(1, 0, 1024)
        .ok_or("missing frame permit")?;
    assert!(governor.try_acquire(2, 0, 1024).is_none());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.render(OrderedFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        encoder: &mut encoder,
        output: &view,
        size: [256, 192],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &scene,
    })?;
    drop(renderer);
    assert!(memory.snapshot().retired_pending_bytes > 0);
    service.submit(p, &gpu.queue, encoder)?;
    // No Device::poll on this thread until the worker signals completion.
    rx.recv_timeout(Duration::from_secs(15))?;
    assert_eq!(governor.stats().frames_in_flight, 0);
    assert_eq!(memory.snapshot().pending_scopes, 0);
    assert_eq!(memory.snapshot().live_bytes, 0);
    assert!(!service.is_failed());
    let actual = pixels(&gpu.device, &gpu.queue, &gpu.output)?;
    let mut reference = gpu.renderer(4 * 1024 * 1024)?;
    assert_eq!(
        actual,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    drop(governor.try_acquire(2, 0, 1024));
    assert_eq!(governor.next_waiter(), None);
    // No submit is scheduled by receiving the wakeup or by idling the service.
    assert_eq!(governor.stats().admitted, 2);
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn memory_pressure_serializes_viewports_without_changing_pixels(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::{GpuFrameGovernor, GpuFramePolicy};
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new_sized([256, 192])?;
    let governor = GpuFrameGovernor::new(GpuFramePolicy {
        max_frames_in_flight: 2,
        memory_high_bytes: 100,
        memory_low_bytes: 50,
    })?;
    let p = governor
        .try_acquire(1, 1000, 1000)
        .ok_or("missing frame permit")?;
    assert!(governor.try_acquire(2, 1000, 1000).is_none());
    drop(p); // A lost surface cancels without submitting or reserving forever.
    let q = governor
        .try_acquire(2, 1000, 1000)
        .ok_or("missing frame permit")?;
    let mut renderer = gpu.renderer(4 * 1024 * 1024)?;
    let scene = alternating_blur_scene([0.1, 0.2, 0.7, 1.0]);
    let view = gpu.output.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.render(iron_engine_ui::render::OrderedFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        encoder: &mut encoder,
        output: &view,
        size: [256, 192],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &scene,
    })?;
    q.attach(&mut encoder);
    let index = gpu.queue.submit([encoder.finish()]);
    gpu.device.poll(wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: Some(Duration::from_secs(15)),
    })?;
    assert_eq!(governor.stats().peak_frames_in_flight, 1);
    assert_eq!(governor.stats().pressure_frames, 2);
    let actual = pixels(&gpu.device, &gpu.queue, &gpu.output)?;
    renderer.release_material_scratch();
    assert_eq!(
        actual,
        gpu.draw(&mut renderer, &scene, 1.0, wgpu::Color::BLACK)?
    );
    assert!(renderer.last_frame_stats().scene_reused);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn coalesced_completion_mailbox_does_not_strand_bursts_of_frames(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::{render::GpuFrameGovernor, window::GpuCompletionService};
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new()?;
    let (tx, rx) = std::sync::mpsc::channel();
    let service = GpuCompletionService::new(gpu.device.clone(), move || {
        let _ = tx.send(());
    })?;
    let governor = GpuFrameGovernor::default();
    // No UI-side poll, busy wait, or unbounded GPU submission queue.
    for frame in 0..40 {
        let client = frame % 2;
        let permit = loop {
            if let Some(p) = governor.try_acquire(client, 0, 1024) {
                break p;
            }
            rx.recv_timeout(Duration::from_secs(15))?;
        };
        let encoder = gpu.device.create_command_encoder(&Default::default());
        service.submit(permit, &gpu.queue, encoder)?;
    }
    while governor.stats().frames_in_flight != 0 {
        rx.recv_timeout(Duration::from_secs(15))?;
    }
    let stats = governor.stats();
    assert_eq!(stats.admitted, 40);
    assert!(stats.peak_frames_in_flight <= 2);
    assert_eq!(stats.reserved_bytes, 0);
    assert_eq!(stats.waiting_clients, 0);
    assert!(!service.is_failed());
    Ok(())
}

/// A frame submitted while the worker finishes the one before it still wakes
/// the host: its request was taken with the wake of the earlier frame, and
/// the last frame of a burst completed in silence.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn the_last_frame_of_every_burst_wakes_the_host() -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::{render::GpuFrameGovernor, window::GpuCompletionService};
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new()?;
    let (tx, rx) = std::sync::mpsc::channel();
    let service = GpuCompletionService::new(gpu.device.clone(), move || {
        let _ = tx.send(());
    })?;
    let governor = GpuFrameGovernor::default();
    for burst in 0..3000_u32 {
        for client in 0..2 {
            let permit = governor
                .try_acquire(client, 0, 1024)
                .ok_or("two frames fit")?;
            let encoder = gpu.device.create_command_encoder(&Default::default());
            service.submit(permit, &gpu.queue, encoder)?;
            // The second submission lands at a different point of the first.
            for _ in 0..(burst * 7) % 2000 {
                std::hint::spin_loop();
            }
        }
        while governor.stats().frames_in_flight != 0 {
            rx.recv_timeout(Duration::from_secs(5))
                .map_err(|e| format!("burst {burst}: {e}"))?;
        }
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn windows_budget_changes_drive_shared_admission_without_pixel_changes(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::{GpuFrameGovernor, GpuMemoryObservation, OsMemoryBudgetPolicy};
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new_sized([256, 192])?;
    let governor = GpuFrameGovernor::default();
    governor.configure_os_memory_budget(Some(OsMemoryBudgetPolicy {
        minimum_headroom_bytes: 0,
        ..Default::default()
    }))?;
    let sample = |budget| GpuMemoryObservation {
        os_local_usage_bytes: Some(700),
        os_local_budget_bytes: Some(budget),
        os_adapter_luid: Some(7),
        ..Default::default()
    };
    governor.update_os_memory_budget(sample(1000), HostInstant::now());
    // A large logical live payload is already covered by OS usage; it must not
    // be added again to the OS side of the decision.
    let p = governor
        .try_acquire(1, 100_000_000, 100)
        .ok_or("first frame")?;
    governor.update_os_memory_budget(sample(800), HostInstant::now());
    assert!(governor.try_acquire(2, 100_000_000, 100).is_none());
    assert_eq!(governor.stats().frames_in_flight, 1); // limit is two, OS pressure blocks the second.
    assert_eq!(governor.stats().os_budget.local_limit_bytes, Some(720));
    let mut renderer = gpu.renderer(4 * 1024 * 1024)?;
    let scene = alternating_blur_scene([0.2, 0.4, 0.6, 1.0]);
    let view = gpu.output.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.render(iron_engine_ui::render::OrderedFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        encoder: &mut encoder,
        output: &view,
        size: [256, 192],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &scene,
    })?;
    p.attach(&mut encoder);
    let index = gpu.queue.submit([encoder.finish()]);
    gpu.device.poll(wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: Some(Duration::from_secs(15)),
    })?;
    let q = governor
        .try_acquire(2, 100_000_000, 100)
        .ok_or("oversize progress")?;
    let actual = pixels(&gpu.device, &gpu.queue, &gpu.output)?;
    renderer.release_material_scratch();
    assert_eq!(
        actual,
        gpu.draw(&mut renderer, &scene, 1.0, wgpu::Color::BLACK)?
    );
    drop(q);
    governor.update_os_memory_budget(sample(4000), HostInstant::now());
    let a = governor
        .try_acquire(1, 100_000_000, 100)
        .ok_or("recovered first")?;
    let b = governor
        .try_acquire(2, 100_000_000, 100)
        .ok_or("recovered second")?;
    assert!(!governor.stats().under_pressure);
    assert_eq!(governor.stats().peak_frames_in_flight, 2);
    drop((a, b));
    assert_eq!(governor.stats().reserved_bytes, 0);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn native_os_budget_sampler_refreshes_without_allocator_reports_or_idle_redraws(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::{
        render::{GpuFrameGovernor, OsBudgetStatus, OsMemoryBudgetPolicy},
        window::GpuCompletionService,
    };
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new()?;
    let governor = GpuFrameGovernor::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let service = GpuCompletionService::new_with_os_memory_budget(
        gpu.device.clone(),
        gpu.adapter_info.clone(),
        governor.clone(),
        OsMemoryBudgetPolicy::default(),
        move || {
            let _ = tx.send(());
        },
    )?;
    rx.recv_timeout(Duration::from_secs(15))?;
    let first = governor.stats().os_budget;
    assert_eq!(first.updates, 1);
    assert!(matches!(
        first.status,
        OsBudgetStatus::Available | OsBudgetStatus::Unavailable
    ));
    assert_eq!(first.observation.backend_reserved_bytes, None);
    assert_eq!(first.observation.backend_allocated_bytes, None);
    if first.status == OsBudgetStatus::Available {
        assert!(first.local_limit_bytes.is_some());
        assert!(first.observation.os_adapter_luid.is_some());
    }
    assert!(service.refresh_memory_budget());
    rx.recv_timeout(Duration::from_secs(15))?;
    let refreshed = governor.stats().os_budget;
    assert!(refreshed.updates >= 2);
    assert_eq!(governor.stats().admitted, 0);
    assert!(!service.is_failed());
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    assert_eq!(governor.stats().os_budget.updates, refreshed.updates);
    eprintln!("Windows async budget initial={first:?} refreshed={refreshed:?}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn unavailable_windows_adapter_budget_preserves_logical_fallback_and_reason(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::{
        render::{GpuFrameGovernor, OsBudgetStatus, OsMemoryBudgetPolicy},
        window::GpuCompletionService,
    };
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new()?;
    let mut identity = gpu.adapter_info.clone();
    identity.vendor = 0;
    identity.device = 0;
    let governor = GpuFrameGovernor::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let service = GpuCompletionService::new_with_os_memory_budget(
        gpu.device.clone(),
        identity,
        governor.clone(),
        OsMemoryBudgetPolicy::default(),
        move || {
            let _ = tx.send(());
        },
    )?;
    rx.recv_timeout(Duration::from_secs(15))?;
    let status = governor.stats().os_budget;
    // macOS: Metal has a single device and wgpu reports vendor/device 0;
    // "0/0" is the adapter itself and the budget is available.
    if iron_engine_ui::platform::detect_family() == iron_engine_ui::platform::OsFamily::MacOs {
        assert_eq!(status.status, OsBudgetStatus::Available);
        drop(service);
        return Ok(());
    }
    assert_eq!(status.status, OsBudgetStatus::Unavailable);
    assert_eq!(status.observation.os_local_budget_bytes, None);
    assert_eq!(status.local_limit_bytes, None);
    assert!(service.memory_budget_unavailable_reason().is_some());
    let a = governor.try_acquire(1, 0, 1024).ok_or("fallback first")?;
    let b = governor.try_acquire(2, 0, 1024).ok_or("fallback second")?;
    assert_eq!(governor.stats().frames_in_flight, 2);
    assert!(!governor.stats().under_pressure);
    drop((a, b));
    assert_eq!(governor.stats().frames_in_flight, 0);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn replacement_gpu_generation_rebuilds_materials_fonts_and_identical_pixels(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::window::{GpuFault, GpuRecovery};
    let _gpu = gpu_lock();
    let recovery = GpuRecovery::default();
    let first = recovery
        .begin_attempt(iron_engine_ui::time::Instant::now())
        .ok_or("first generation")?;
    let gpu = DamageHarness::new()?;
    let mut renderer = gpu.renderer(1_048_576)?;
    assert!(recovery.mark_ready(first, iron_engine_ui::time::Instant::now()));
    let reference = gpu.draw(&mut renderer, &damage_fixture(), 1.25, wgpu::Color::BLACK)?;
    assert!(recovery.report_fault(
        first,
        GpuFault::DeviceLost,
        iron_engine_ui::time::Instant::now()
    ));
    // Controlled API destruction, not an induced Windows driver crash.
    drop(renderer);
    gpu.device.destroy();
    let second = recovery
        .begin_attempt(iron_engine_ui::time::Instant::now())
        .ok_or("replacement generation")?;
    let replacement = DamageHarness::new()?;
    let mut renderer = replacement.renderer(1_048_576)?;
    assert!(recovery.mark_ready(second, iron_engine_ui::time::Instant::now()));
    assert!(!recovery.report_fault(
        first,
        GpuFault::OutOfMemory,
        iron_engine_ui::time::Instant::now()
    ));
    let actual = replacement.draw(&mut renderer, &damage_fixture(), 1.25, wgpu::Color::BLACK)?;
    assert_eq!(reference, actual);
    assert!(!renderer.last_frame_stats().scene_reused);
    assert_eq!(recovery.snapshot().generation, second);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn global_text_zoom_is_independent_of_physical_dpi_and_matches_explicit_type_size(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::{
        core::widget::RenderOutput, layout::LayoutEngine, prelude::*, render::PaintCommand,
    };
    use std::collections::HashMap;
    fn commands(theme: &ThemeManager, size: u32, line: f32) -> Vec<PaintCommand> {
        let mut root: Box<dyn Widget> = Box::new(
            Md3Text::new("Texto café e\u{301} 200%")
                .with_font_size(size, line)
                .with_color(md3_design::color::Argb::WHITE),
        );
        let (mut p, mut t, mut o, mut ot, mut hits, mut boxes, mut scene) = (
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            HashMap::new(),
            vec![],
        );
        let mut out = RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes);
        out.scene = Some(&mut scene);
        render_widget_tree(
            &mut root,
            &mut LayoutEngine::new(),
            &CssContext::new(320., 120.),
            theme,
            320.,
            120.,
            &mut out,
        );
        assert!(t.iter().all(|c| c.size_pt == 28));
        scene
    }
    let mut enlarged = ThemeManager::default();
    enlarged.set_text_scale(2.)?;
    let scaled = commands(&enlarged, 14, 20.);
    let explicit = commands(&ThemeManager::default(), 28, 40.);
    let gpu = DamageHarness::new_sized([640, 240])?;
    let mut renderer = gpu.renderer(8 * 1024 * 1024)?;
    let mut reference = gpu.renderer(8 * 1024 * 1024)?;
    for dpi in [1., 1.25, 1.5, 1.75, 2.] {
        let pixels = gpu.draw(&mut renderer, &scaled, dpi, wgpu::Color::BLACK)?;
        assert!(pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 100 && p[1] > 100 && p[2] > 100));
        assert_eq!(
            pixels,
            gpu.draw(&mut reference, &explicit, dpi, wgpu::Color::BLACK)?,
            "DPI {dpi}"
        );
    }
    eprintln!(
        "Text zoom 200%, DPI 1/1.25/1.5/1.75/2: {:?}",
        gpu.adapter_info
    );
    Ok(())
}

/// Decision 6 scene: a list (optionally scrolled), a blinking caret at the
/// top left, a hover row, a translucent overlay crossing two rows, optional
/// extra rows and an optional opacity group.
#[derive(Clone, Copy, Default)]
struct TiledFrame {
    caret: bool,
    hover: Option<usize>,
    scroll: f32,
    overlay_y: f32,
    extra_rows: usize,
    group: bool,
}
fn tiled_scene(f: TiledFrame) -> Vec<iron_engine_ui::render::PaintCommand> {
    use iron_engine_ui::{
        prelude::*,
        render::{Affine2, PaintCommand, TransformClip},
    };
    let clip = [0.0, 0.0, 320.0, 240.0];
    let mut out = vec![PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds: [0.0, 0.0, 320.0, 240.0],
            clip_bounds: clip,
            bg_color: [0.08, 0.09, 0.1, 1.0],
            ..Default::default()
        }],
        text: vec![TextDrawCommand::text(
            "Title", 8.0, 18.0, 14, [1.0; 4], clip,
        )],
    }];
    for i in 0..10 + f.extra_rows {
        let y = 24.0 + i as f32 * 22.0;
        let shade = if f.hover == Some(i) { 0.35 } else { 0.18 };
        let primitives = vec![GpuPrimitiveInstance {
            bounds: [8.0, y, 300.0, 18.0],
            clip_bounds: clip,
            corner_radii: [6.0; 4],
            bg_color: [shade, 0.2, 0.26, 1.0],
            ..Default::default()
        }];
        let text = vec![TextDrawCommand::text(
            format!("Row {i}"),
            16.0,
            y + 13.0,
            12,
            [0.9; 4],
            clip,
        )];
        out.push(PaintCommand::ScopedPaint {
            matrix: Affine2::translation(0.0, -f.scroll),
            clips: vec![TransformClip {
                rect: LayoutRect::new(0.0, 24.0, 320.0, 216.0),
                transform: Affine2::IDENTITY,
            }],
            primitives,
            text,
        });
    }
    // Translucent overlay over two rows (blending with what is under it).
    out.push(PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds: [200.0, f.overlay_y, 90.0, 40.0],
            clip_bounds: clip,
            corner_radii: [4.0; 4],
            bg_color: [0.9, 0.3, 0.1, 0.45],
            ..Default::default()
        }],
        text: vec![],
    });
    if f.group {
        out.push(PaintCommand::Transform {
            matrix: Affine2::IDENTITY,
            clip: LayoutRect::new(0.0, 0.0, 320.0, 240.0),
            opacity: 0.5,
            commands: vec![PaintCommand::Paint {
                primitives: vec![GpuPrimitiveInstance {
                    bounds: [240.0, 200.0, 60.0, 30.0],
                    clip_bounds: clip,
                    bg_color: [0.2, 0.9, 0.4, 1.0],
                    ..Default::default()
                }],
                text: vec![],
            }],
        });
    }
    // Caret at the top left (the far corner from the hover rows below).
    if f.caret {
        out.push(PaintCommand::Paint {
            primitives: vec![GpuPrimitiveInstance {
                bounds: [52.0, 6.0, 2.0, 14.0],
                clip_bounds: clip,
                bg_color: [1.0; 4],
                ..Default::default()
            }],
            text: vec![],
        });
    }
    out
}

/// Tiled damage repaints fewer pixels than the single rectangle for two
/// distant changes, and every frame is identical to a full repaint, through
/// blinking, hover, scrolling, a moving translucent overlay, added and
/// removed rows, an opacity group (falls back) and a scale change.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn tiled_damage_matches_full_repaint_and_repaints_less() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = DamageHarness::new_sized([320, 240])?;
    let mut tiled = gpu.renderer(1_048_576)?;
    tiled.set_tiled_damage(true);
    assert!(tiled.tiled_damage());
    let mut single = gpu.renderer(1_048_576)?;
    let mut reference = gpu.renderer(1_048_576)?;
    reference.set_damage_cache_enabled(false);
    let base = TiledFrame {
        overlay_y: 60.0,
        ..Default::default()
    };
    let mut frames = Vec::new();
    // Caret blink + hover far apart (bottom rows).
    for i in 0..6 {
        frames.push((
            TiledFrame {
                caret: i % 2 == 0,
                hover: Some(8 + i % 2),
                ..base
            },
            1.0,
        ));
    }
    // Scrolling, with the caret still blinking.
    for i in 0..4 {
        frames.push((
            TiledFrame {
                caret: i % 2 == 1,
                scroll: 3.0 * i as f32,
                ..base
            },
            1.0,
        ));
    }
    // Moving translucent overlay; rows added and removed.
    for (i, rows) in [0usize, 3, 1, 0].into_iter().enumerate() {
        frames.push((
            TiledFrame {
                overlay_y: 60.0 + 17.0 * i as f32,
                extra_rows: rows,
                caret: true,
                ..base
            },
            1.0,
        ));
    }
    // Opacity group present: falls back to the single rectangle.
    for i in 0..3 {
        frames.push((
            TiledFrame {
                caret: i % 2 == 0,
                hover: Some(9),
                group: true,
                ..base
            },
            1.0,
        ));
    }
    // DPI change (full repaint), then blinking at the new scale.
    for i in 0..3 {
        frames.push((
            TiledFrame {
                caret: i % 2 == 0,
                hover: Some(8 + i % 2),
                ..base
            },
            1.25,
        ));
    }
    let clear = wgpu::Color::BLACK;
    let mut fewer = 0;
    for (index, (frame, scale)) in frames.iter().enumerate() {
        let scene = tiled_scene(*frame);
        let expected = gpu.draw(&mut reference, &scene, *scale, clear)?;
        let partial = gpu.draw(&mut single, &scene, *scale, clear)?;
        let got = gpu.draw(&mut tiled, &scene, *scale, clear)?;
        let (t, s) = (tiled.last_frame_stats(), single.last_frame_stats());
        assert!(
            got == expected,
            "frame {index}: tiled differs from full repaint"
        );
        assert!(partial == expected, "frame {index}: single rect differs");
        assert!(
            t.repainted_pixels <= s.repainted_pixels,
            "frame {index}: {t:?}"
        );
        if frame.group {
            assert!(t.damage_regions <= 1, "frame {index}: groups fall back");
        }
        if t.damage_regions >= 2 && t.repainted_pixels < s.repainted_pixels {
            fewer += 1;
        }
    }
    assert!(fewer >= 4, "tiled damage never repainted less ({fewer})");
    Ok(())
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn idle_release_drops_scratch_the_last_frame_did_not_use() -> Result<(), Box<dyn std::error::Error>>
{
    let _gpu = gpu_lock();
    use iron_engine_ui::{prelude::*, render::PaintCommand};
    let gpu = DamageHarness::new_sized([256, 192])?;
    let mut renderer = gpu.renderer(4 * 1024 * 1024)?;
    let scene_bytes = renderer.allocated_material_bytes();
    // A modal: blur regions plus a faded layer over the content.
    let mut modal = alternating_blur_scene([0.1, 0.1, 0.1, 1.0]);
    modal.push(PaintCommand::Transform {
        matrix: Affine2::translation(0.0, 0.0),
        clip: LayoutRect::new(0.0, 0.0, 256.0, 192.0),
        opacity: 0.5,
        commands: vec![PaintCommand::Paint {
            primitives: vec![GpuPrimitiveInstance {
                bounds: [8.0, 8.0, 200.0, 150.0],
                bg_color: [1.0, 0.0, 0.0, 1.0],
                ..Default::default()
            }],
            text: vec![],
        }],
    });
    let plain = vec![PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds: [0.0, 0.0, 256.0, 192.0],
            bg_color: [0.3, 0.3, 0.3, 1.0],
            ..Default::default()
        }],
        text: vec![],
    }];
    gpu.draw(&mut renderer, &modal, 1.0, wgpu::Color::BLACK)?;
    let open = renderer.allocated_material_bytes();
    assert!(open > scene_bytes);
    // Still open when the app rests: nothing is given back.
    assert_eq!(renderer.release_idle_scratch(), 0);
    assert_eq!(renderer.allocated_material_bytes(), open);
    // Closed: the next rest gives the modal's targets back, once.
    gpu.draw(&mut renderer, &plain, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(renderer.release_idle_scratch(), open - scene_bytes);
    assert_eq!(renderer.allocated_material_bytes(), scene_bytes);
    assert_eq!(renderer.release_idle_scratch(), 0);
    // Reopening allocates again and draws the same pixels.
    let again = gpu.draw(&mut renderer, &modal, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(renderer.allocated_material_bytes(), open);
    let mut fresh = gpu.renderer(4 * 1024 * 1024)?;
    assert_eq!(
        again,
        gpu.draw(&mut fresh, &modal, 1.0, wgpu::Color::BLACK)?
    );
    Ok(())
}

/// Two materials that fall back to their opaque surface in one frame
/// (the direct executor, or a composed one over budget) each draw their own
/// surface. Each fallback wrote the same persistent instance buffer, and
/// every queue write lands before the submit, so every fallback pass drew the
/// last one: two panels showed as two copies of the second.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn every_material_fallback_of_a_frame_draws_its_own_surface(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::{
        prelude::*,
        render::{OrderedFrame, OrderedRenderer, PaintCommand},
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let panel = |x: f32, fallback: [f32; 3]| PaintCommand::Material {
        rect: LayoutRect::new(x, 8.0, 16.0, 16.0),
        clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
        style: MaterialStyle {
            corner_radius: 0.0,
            fallback,
            ..Default::default()
        },
        union: None,
    };
    let scene = vec![panel(4.0, [1.0, 0.0, 0.0]), panel(40.0, [0.0, 0.0, 1.0])];
    let mut direct = OrderedRenderer::new_direct(&device, format);
    let mut encoder = device.create_command_encoder(&Default::default());
    direct.render(OrderedFrame {
        device: &device,
        queue: &queue,
        encoder: &mut encoder,
        output: &output.create_view(&Default::default()),
        size: [64, 64],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &scene,
    })?;
    queue.submit([encoder.finish()]);
    let image = pixels(&device, &queue, &output)?;
    let at = |x: usize, y: usize| image[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4].to_vec();
    assert_eq!(at(12, 16), vec![255, 0, 0, 255], "first panel");
    assert_eq!(at(48, 16), vec![0, 0, 255, 255], "second panel");
    assert_eq!(at(30, 16), vec![0, 0, 0, 255], "nothing between them");
    Ok(())
}

/// A card entering at the front of an ordered list (here under a
/// material, which keeps the frame on the ordered executor) repaints its own
/// place, and the frame equals a full replay. The positional plan repainted
/// every card after it.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_card_entering_at_the_front_repaints_only_its_place() -> Result<(), Box<dyn std::error::Error>>
{
    let _gpu = gpu_lock();
    use iron_engine_ui::{prelude::*, render::PaintCommand};
    let gpu = DamageHarness::new()?;
    let mut cached = gpu.renderer(1_048_576)?;
    let mut reference = gpu.renderer(1_048_576)?;
    reference.set_damage_cache_enabled(false);
    let card = |x: f32, y: f32| PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds: [x, y, 6.0, 6.0],
            clip_bounds: [0.0, 0.0, 64.0, 64.0],
            bg_color: [0.9, 0.5, 0.2, 1.0],
            ..Default::default()
        }],
        text: Vec::new(),
    };
    let material = PaintCommand::Material {
        rect: LayoutRect::new(48.0, 48.0, 12.0, 12.0),
        clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
        style: MaterialStyle {
            radius: 2.0,
            corner_radius: 0.0,
            tint: [0.0, 0.0, 0.0, 0.3],
            ..Default::default()
        },
        union: None,
    };
    let mut scene: Vec<PaintCommand> = (0..5)
        .flat_map(|row| (0..5).map(move |col| (row, col)))
        .map(|(row, col)| card(2.0 + col as f32 * 9.0, 2.0 + row as f32 * 9.0))
        .collect();
    scene.push(material);
    let _ = gpu.draw(&mut cached, &scene, 1.0, wgpu::Color::BLACK)?;
    scene.insert(0, card(54.0, 2.0));
    let partial = gpu.draw(&mut cached, &scene, 1.0, wgpu::Color::BLACK)?;
    assert_eq!(
        partial,
        gpu.draw(&mut reference, &scene, 1.0, wgpu::Color::BLACK)?
    );
    let stats = cached.last_frame_stats();
    assert!(stats.partial_repaint, "{stats:?}");
    assert!(
        stats.repainted_pixels <= 16 * 16,
        "only the new card and its padding: {} pixels",
        stats.repainted_pixels
    );
    Ok(())
}

/// GPU objects created per frame while an opacity fade and a glass
/// panel animate (new parameters every frame), and the CPU time of the frame
/// (asserted only when `IRON_TIME_BUDGETS` is set, the battery's serial step).
/// `cargo test --release -p iron-engine-ui --test gpu animating_parameters_cost -- --nocapture`.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn animating_parameters_cost() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    use iron_engine_ui::{prelude::*, render::PaintCommand};
    let gpu = DamageHarness::new_sized([256, 256])?;
    let mut renderer = gpu.renderer(64 << 20)?;
    let scene = |t: f32| {
        vec![
            PaintCommand::Paint {
                primitives: (0..16)
                    .map(|i| GpuPrimitiveInstance {
                        bounds: [(i % 4) as f32 * 64.0, (i / 4) as f32 * 64.0, 60.0, 60.0],
                        clip_bounds: [0.0, 0.0, 256.0, 256.0],
                        bg_color: [0.2 + 0.05 * i as f32, 0.4, 0.7, 1.0],
                        ..Default::default()
                    })
                    .collect(),
                text: vec![],
            },
            PaintCommand::Transform {
                matrix: Affine2::IDENTITY,
                clip: LayoutRect::new(0.0, 0.0, 256.0, 256.0),
                opacity: 0.2 + 0.6 * t,
                commands: vec![PaintCommand::Paint {
                    primitives: vec![GpuPrimitiveInstance {
                        bounds: [20.0, 20.0, 80.0, 80.0],
                        clip_bounds: [0.0, 0.0, 256.0, 256.0],
                        bg_color: [1.0, 0.2, 0.2, 1.0],
                        ..Default::default()
                    }],
                    text: vec![],
                }],
            },
            PaintCommand::Material {
                rect: LayoutRect::new(100.0 + 60.0 * t, 120.0, 100.0, 80.0),
                clip: LayoutRect::new(0.0, 0.0, 256.0, 256.0),
                style: MaterialStyle {
                    radius: 12.0,
                    corner_radius: 16.0,
                    tint: [1.0, 1.0, 1.0, 0.2],
                    ..Default::default()
                },
                union: None,
            },
        ]
    };
    for f in 0..20 {
        gpu.draw(
            &mut renderer,
            &scene(f as f32 / 120.0),
            1.0,
            wgpu::Color::BLACK,
        )?;
    }
    let mut bind_groups = 0;
    let mut uniform_bytes = 0;
    let mut times = Vec::new();
    for f in 20..80 {
        let commands = scene(f as f32 / 120.0);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let started = std::time::Instant::now();
        renderer.render(iron_engine_ui::render::OrderedFrame {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            output: &gpu.output.create_view(&Default::default()),
            size: [256, 256],
            scale: 1.0,
            clear: wgpu::Color::BLACK,
            commands: &commands,
        })?;
        times.push(started.elapsed().as_secs_f64() * 1e6);
        gpu.queue.submit([encoder.finish()]);
        let stats = renderer.last_frame_stats();
        bind_groups += stats.material_bind_groups;
        uniform_bytes += stats.material_uniform_upload_bytes;
        // Completion callbacks run as the host's device worker runs them.
        let _ = gpu.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(5)),
        });
    }
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    println!(
        "animating fade + glass, 60 frames: {} bind groups, {} uniform bytes, median {:.1} us",
        bind_groups, uniform_bytes, median
    );
    if crate::support::time_budgets() {
        // About 58 us a frame in release; the limit leaves room
        // for a slower run.
        assert!(median < 150.0, "{median:.1} us a frame");
    }
    Ok(())
}

/// Measurement only, no limit. The ordered
/// path merges damage into at most 8 regions (64 px tiles); for `k`
/// scattered changes it prints the pixels repainted against the pixels that
/// changed, and the bytes of the material targets kept for a partial frame
/// with one small glass panel, at 1080p.
#[test]
#[ignore = "measurement only; run with --release -- --ignored"]
fn e12_ordered_damage_overdraw_and_material_targets_are_measured(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::{prelude::*, render::PaintCommand};
    let _gpu = gpu_lock();
    let (w, h) = (1920u32, 1080u32);
    let gpu = DamageHarness::configured([w, h], false)?;
    let mut renderer = gpu.renderer(64 << 20)?;
    let card = |i: usize, lit: bool| GpuPrimitiveInstance {
        bounds: [
            (i % 12) as f32 * 150.0 + 20.0,
            (i / 12) as f32 * 130.0 + 20.0,
            24.0,
            24.0,
        ],
        bg_color: if lit {
            [0.9, 0.2, 0.2, 1.0]
        } else {
            [0.2, 0.3, 0.4, 1.0]
        },
        ..Default::default()
    };
    let scene = |lit: &[usize], glass: bool| {
        let mut out = vec![PaintCommand::Paint {
            primitives: (0..96).map(|i| card(i, lit.contains(&i))).collect(),
            text: vec![],
        }];
        if glass {
            out.push(PaintCommand::Material {
                rect: LayoutRect::new(800.0, 400.0, 40.0, 40.0),
                clip: LayoutRect::new(0.0, 0.0, w as f32, h as f32),
                style: MaterialStyle {
                    radius: 8.0,
                    corner_radius: 8.0,
                    ..Default::default()
                },
                union: None,
            });
        }
        out
    };
    for k in [1usize, 2, 4, 8, 16, 32] {
        let _ = gpu.draw(&mut renderer, &scene(&[], false), 1.0, wgpu::Color::BLACK)?;
        let lit: Vec<usize> = (0..k).map(|j| (j * 37) % 96).collect();
        let _ = gpu.draw(&mut renderer, &scene(&lit, false), 1.0, wgpu::Color::BLACK)?;
        let s = renderer.last_frame_stats();
        let changed = k as u64 * 24 * 24;
        eprintln!(
            "ordered: {k} changes, {changed} px changed, {} px repainted ({:.1}x), {} regions",
            s.repainted_pixels,
            s.repainted_pixels as f64 / changed as f64,
            s.damage_regions
        );
    }
    let _ = gpu.draw(&mut renderer, &scene(&[], true), 1.0, wgpu::Color::BLACK)?;
    let _ = gpu.draw(&mut renderer, &scene(&[3], true), 1.0, wgpu::Color::BLACK)?;
    let s = renderer.last_frame_stats();
    eprintln!(
        "ordered 1080p: partial frame repainted {} px, material targets {} bytes ({:.1} MB), partial={}",
        s.repainted_pixels,
        s.material_target_bytes,
        s.material_target_bytes as f64 / 1e6,
        s.partial_repaint
    );
    Ok(())
}
