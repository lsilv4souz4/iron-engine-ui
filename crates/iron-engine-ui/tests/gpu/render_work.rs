//! Less render work per frame with identical pixels.
//! One upload per encoding, one pass per draw run,
//! one memory callback per encoding, a digest instead of a copy,
//! cached material bindings and the WorkCounters wake contract.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    prelude::*,
    render::{GpuMemoryTracker, MaterialStyle, OrderedFrame, OrderedRenderer, PaintCommand},
};
use std::time::Duration;

const SIZE: [u32; 2] = [96, 96];
struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    output: wgpu::Texture,
}
impl Gpu {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render work output"),
            size: wgpu::Extent3d {
                width: SIZE[0],
                height: SIZE[1],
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
            device,
            queue,
            output,
        })
    }
    fn renderer(
        &self,
        memory: GpuMemoryTracker,
    ) -> Result<OrderedRenderer, iron_engine_ui::render::RenderError> {
        OrderedRenderer::new_with_memory(
            &self.device,
            wgpu::TextureFormat::Rgba8Unorm,
            SIZE,
            64 * 1024 * 1024,
            memory,
        )
    }
    fn wait(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(15)),
        })?;
        Ok(())
    }
    /// Encode one frame; `submit` false drops the encoder unsubmitted.
    fn encode(
        &self,
        renderer: &mut OrderedRenderer,
        commands: &[PaintCommand],
        submit: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let view = self.output.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        renderer.render(OrderedFrame {
            device: &self.device,
            queue: &self.queue,
            encoder: &mut encoder,
            output: &view,
            size: SIZE,
            scale: 1.0,
            clear: wgpu::Color::BLACK,
            commands,
        })?;
        if submit {
            self.queue.submit([encoder.finish()]);
        }
        Ok(())
    }
    fn draw(
        &self,
        renderer: &mut OrderedRenderer,
        commands: &[PaintCommand],
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        self.encode(renderer, commands, true)?;
        self.read()
    }
    fn read(&self) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let pitch = (SIZE[0] * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render work readback"),
            size: u64::from(pitch) * u64::from(SIZE[1]),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(SIZE[1]),
                },
            },
            self.output.size(),
        );
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.wait()?;
        rx.recv_timeout(Duration::from_secs(15))??;
        let mapped = buffer.slice(..).get_mapped_range()?;
        let pixels = mapped
            .chunks_exact(pitch as usize)
            .flat_map(|row| row[..(SIZE[0] * 4) as usize].iter().copied())
            .collect();
        drop(mapped);
        buffer.unmap();
        Ok(pixels)
    }
}
fn cell(i: usize, color: f32) -> PaintCommand {
    let x = (i % 4) as f32 * 24.0;
    let y = (i / 4) as f32 * 24.0;
    PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds: [x + 2.0, y + 2.0, 20.0, 20.0],
            corner_radii: [4.0; 4],
            bg_color: [color, 0.3, 0.5, 1.0],
            ..Default::default()
        }],
        text: vec![TextDrawCommand::text(
            "A",
            x + 6.0,
            y + 17.0,
            12,
            [1.0; 4],
            [0.0, 0.0, 96.0, 96.0],
        )],
    }
}
fn scoped(i: usize, dy: f32) -> PaintCommand {
    let PaintCommand::Paint { primitives, text } = cell(i, 0.4) else {
        return cell(i, 0.4);
    };
    PaintCommand::ScopedPaint {
        matrix: iron_engine_ui::render::Affine2::translation(0.0, dy),
        clips: vec![],
        primitives,
        text,
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn interleaved_primitive_and_text_draws_share_one_pass_and_one_upload(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    let mut renderer = gpu.renderer(GpuMemoryTracker::default())?;
    let mut reference = gpu.renderer(GpuMemoryTracker::default())?;
    reference.set_damage_cache_enabled(false);
    let scene: Vec<_> = (0..16).map(|i| cell(i, 0.2)).collect();
    let image = gpu.draw(&mut renderer, &scene)?;
    assert_eq!(image, gpu.draw(&mut reference, &scene)?);
    let stats = renderer.last_frame_stats();
    // Before the change: 16 primitive passes + 16 text passes and 2 + 2x16 buffers.
    assert_eq!(stats.primitive_batches, 16);
    assert_eq!(stats.text_batches, 16);
    assert_eq!(stats.draw_passes, 1, "{stats:?}");
    assert_eq!(stats.uniform_slots, 1, "same matrix and clips: one slot");
    // Distinct transforms get their own uniform slot inside the same pass.
    let moved: Vec<_> = (0..16).map(|i| scoped(i, i as f32 * 0.25)).collect();
    let image = gpu.draw(&mut renderer, &moved)?;
    assert_eq!(image, gpu.draw(&mut reference, &moved)?);
    let stats = renderer.last_frame_stats();
    assert_eq!(stats.draw_passes, 1, "{stats:?}");
    assert_eq!(stats.uniform_slots, 16);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn opacity_and_material_barriers_still_split_draw_runs() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    let mut renderer = gpu.renderer(GpuMemoryTracker::default())?;
    renderer.set_damage_cache_enabled(false);
    let scene = vec![
        cell(0, 0.2),
        cell(1, 0.2),
        PaintCommand::Material {
            rect: LayoutRect::new(0.0, 0.0, 48.0, 48.0),
            clip: LayoutRect::new(0.0, 0.0, 96.0, 96.0),
            style: MaterialStyle {
                radius: 4.0,
                ..Default::default()
            },
            union: None,
        },
        cell(2, 0.2),
        PaintCommand::Transform {
            matrix: iron_engine_ui::render::Affine2::IDENTITY,
            clip: LayoutRect::new(0.0, 0.0, 96.0, 96.0),
            opacity: 0.5,
            commands: vec![cell(3, 0.9)],
        },
        cell(4, 0.2),
    ];
    let _ = gpu.draw(&mut renderer, &scene)?;
    let stats = renderer.last_frame_stats();
    // Runs: [0,1] | material | [2] | opacity{[3]} | [4].
    assert_eq!(stats.draw_passes, 4, "{stats:?}");
    assert_eq!(stats.material_applications, 1);
    assert_eq!(stats.opacity_snapshots, 1);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn memory_tracking_registers_one_scope_per_encoding_and_releases_discarded_ones(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    let memory = GpuMemoryTracker::new();
    let mut renderer = gpu.renderer(memory.clone())?;
    renderer.set_damage_cache_enabled(false);
    let scene: Vec<_> = (0..16).map(|i| scoped(i, i as f32)).collect();
    gpu.encode(&mut renderer, &scene, false)?;
    // Dropped unsubmitted: its single scope and every pending reference go.
    let snapshot = memory.snapshot();
    assert_eq!(snapshot.pending_scopes, 0, "{snapshot:?}");
    assert_eq!(snapshot.pending_bytes, 0);
    let view = gpu.output.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.render(OrderedFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        encoder: &mut encoder,
        output: &view,
        size: SIZE,
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands: &scene,
    })?;
    let pending = memory.snapshot();
    assert_eq!(pending.pending_scopes, 1);
    assert!(pending.pending_bytes > 0);
    assert!(pending.pending_bytes <= pending.live_bytes);
    gpu.queue.submit([encoder.finish()]);
    gpu.wait()?;
    let done = memory.snapshot();
    assert_eq!(done.pending_scopes, 0, "{done:?}");
    assert_eq!(done.pending_bytes, 0);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn the_first_emoji_sends_its_rows_and_not_the_whole_page() -> Result<(), Box<dyn std::error::Error>>
{
    const PAGE: u64 = 1024 * 1024 * 4;
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    let mut renderer = gpu.renderer(GpuMemoryTracker::default())?;
    renderer.set_damage_cache_enabled(false);
    let scene = [PaintCommand::Paint {
        primitives: vec![],
        text: vec![TextDrawCommand::text(
            "🎉",
            20.0,
            64.0,
            40,
            [1.0; 4],
            [0.0, 0.0, 96.0, 96.0],
        )],
    }];
    let by_rows = gpu.draw(&mut renderer, &scene)?;
    let first = renderer.last_frame_stats().atlas_upload_bytes;
    // Everything is sent again: the picture made of rows has to be the same.
    renderer.invalidate_cache();
    let whole = gpu.draw(&mut renderer, &scene)?;
    if renderer.last_frame_stats().atlas_upload_bytes < PAGE {
        assert_ne!(std::env::consts::OS, "windows", "it has a color font");
        return Ok(());
    }
    assert!(first > 0 && first < PAGE / 4, "{first} bytes");
    assert!(
        by_rows.chunks(4).any(|p| p[0].abs_diff(p[2]) > 40),
        "the emoji shows in color"
    );
    assert_eq!(by_rows, whole);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn scene_cache_retains_a_digest_not_the_user_payload() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    let mut renderer = gpu.renderer(GpuMemoryTracker::default())?;
    let long = "ab".repeat(64 * 1024);
    let mut scene: Vec<_> = (0..4).map(|i| cell(i, 0.2)).collect();
    scene.push(PaintCommand::Paint {
        primitives: vec![],
        text: vec![TextDrawCommand::text(
            long,
            0.0,
            80.0,
            10,
            [1.0; 4],
            [0.0, 72.0, 96.0, 24.0],
        )],
    });
    let first = gpu.draw(&mut renderer, &scene)?;
    let cached = renderer.last_frame_stats().scene_cache_bytes;
    assert!(cached > 0);
    assert!(
        cached < 4096,
        "retained {cached} bytes for a 128 KiB string"
    );
    assert_eq!(first, gpu.draw(&mut renderer, &scene)?);
    assert!(renderer.last_frame_stats().scene_reused);
    // A one-byte change is still found and repainted locally.
    if let PaintCommand::Paint { primitives, .. } = &mut scene[1] {
        primitives[0].bg_color[0] = 0.9;
    }
    let mut reference = gpu.renderer(GpuMemoryTracker::default())?;
    reference.set_damage_cache_enabled(false);
    assert_eq!(
        gpu.draw(&mut renderer, &scene)?,
        gpu.draw(&mut reference, &scene)?
    );
    let stats = renderer.last_frame_stats();
    assert!(stats.partial_repaint, "{stats:?}");
    assert!(!stats.scene_reused);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn repeated_material_frames_reuse_pass_bindings() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    let mut renderer = gpu.renderer(GpuMemoryTracker::default())?;
    // Without the damage cache every frame recomposes the blur chain.
    renderer.set_damage_cache_enabled(false);
    let scene = vec![
        cell(0, 0.8),
        PaintCommand::Material {
            rect: LayoutRect::new(8.0, 8.0, 64.0, 64.0),
            clip: LayoutRect::new(0.0, 0.0, 96.0, 96.0),
            style: MaterialStyle {
                radius: 6.0,
                ..Default::default()
            },
            union: None,
        },
    ];
    let first = gpu.draw(&mut renderer, &scene)?;
    assert!(renderer.last_frame_stats().material_bind_groups > 0);
    assert_eq!(first, gpu.draw(&mut renderer, &scene)?);
    let warm = renderer.last_frame_stats();
    assert_eq!(warm.material_applications, 1);
    assert_eq!(warm.material_bind_groups, 0, "{warm:?}");
    Ok(())
}

#[test]
fn dynamic_view_forwards_the_host_wake_to_children_it_mounts_later() {
    use iron_engine_ui::core::widget::layout_widget_tree;
    use iron_engine_ui::layout::LayoutEngine;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let key = Signal::new(0u32);
    let label = Signal::new(String::from("page"));
    let source = key;
    let shown = label;
    let mut root: Box<dyn Widget> = Box::new(DynamicView::new(
        move || source.get(),
        move |_| vec![Box::new(Md3Text::from_signal(shown)) as Box<dyn Widget>],
    ));
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    // The host binds once (HOS-02); children appear only during layout.
    root.set_wakeup_notifier(Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
    }));
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(200.0, 100.0);
    layout_widget_tree(&mut root, &mut engine, &ctx, 200.0, 100.0);
    label.set("first".into());
    let first = wakes.load(Ordering::Relaxed);
    assert!(first >= 1, "first mounted child must wake the host");
    key.set(1);
    layout_widget_tree(&mut root, &mut engine, &ctx, 200.0, 100.0);
    label.set("second".into());
    assert!(
        wakes.load(Ordering::Relaxed) > first,
        "remounted child must hold the forwarded wake"
    );
}

fn count_scene(commands: &[PaintCommand], primitives: &mut usize, text: &mut usize) {
    for command in commands {
        match command {
            PaintCommand::Paint {
                primitives: p,
                text: t,
            }
            | PaintCommand::ScopedPaint {
                primitives: p,
                text: t,
                ..
            } => {
                *primitives += p.len();
                *text += t.len();
            }
            PaintCommand::Transform { commands, .. } | PaintCommand::Effects { commands, .. } => {
                count_scene(commands, primitives, text)
            }
            PaintCommand::Material { .. }
            | PaintCommand::ExternalTexture { .. }
            | PaintCommand::Vector { .. } => {}
        }
    }
}

#[test]
fn mdi_window_ordered_paint_neither_duplicates_nor_drops_content() {
    use iron_engine_ui::core::{
        interaction::WidgetHitBox,
        widget::{render_widget_tree, RenderOutput},
    };
    use iron_engine_ui::layout::LayoutEngine;

    let content = FlexContainer::col()
        .with_child(Md3Card::new(CardVariant::Filled).with_child(Md3Text::new("inside")))
        .with_child(Md3Text::new("second"));
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(
        Md3InternalWindow::new("Window", 10.0, 10.0, 320.0, 220.0).with_child(content),
    ));
    let theme = ThemeManager::default();
    let ctx = CssContext::new(640.0, 480.0);
    let mut engine = LayoutEngine::new();
    let mut frame = |root: &mut Box<dyn Widget>, ordered: bool| {
        let (mut p, mut t, mut op, mut ot) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut hits: Vec<WidgetHitBox> = Vec::new();
        let mut boxes = LayoutBoxes::default();
        let (mut scene, mut overlays) = (Vec::new(), Vec::new());
        let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes);
        if ordered {
            out.scene = Some(&mut scene);
            out.overlay_scene = Some(&mut overlays);
        }
        render_widget_tree(root, &mut engine, &ctx, &theme, 640.0, 480.0, &mut out);
        if ordered {
            let (mut primitives, mut text) = (0, 0);
            count_scene(&scene, &mut primitives, &mut text);
            count_scene(&overlays, &mut primitives, &mut text);
            (primitives, text)
        } else {
            (p.len() + op.len(), t.len() + ot.len())
        }
    };
    let flat = frame(&mut root, false);
    assert!(flat.0 > 0 && flat.1 >= 3, "{flat:?}");
    // Twice: the second frame reads the subtree paint cache.
    assert_eq!(frame(&mut root, true), flat);
    assert_eq!(frame(&mut root, true), flat);
}
