//! Partial repaint of the flat frame. A host drawing only the
//! changed region into a persistent texture must show, pixel for pixel, the
//! frame a host drawing everything shows, across color changes, a shadowed
//! card that moves, a ripple, changed text, a shorter list, an overlay that
//! appears and a frame with no change. Real GPU readback; a missing adapter
//! is an error, never a silent pass.
#![allow(clippy::indexing_slicing)]
use crate::support::gpu::{block_on, gpu_lock};
use iron_engine_ui::core::widget::TextDrawCommand;
use iron_engine_ui::render::{
    encode_flat_frame, encode_flat_frame_damaged, CompositionStats, FlatDamage, FlatDamageState,
    FlatFrame, FlatWholeReason, GpuPrimitiveInstance, PrimitiveRenderer, TextRenderer,
};

const SIZE: u32 = 160;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

fn card(x: f32, y: f32, color: [f32; 4]) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: [x, y, 40.0, 30.0],
        clip_bounds: [0.0, 0.0, SIZE as f32, SIZE as f32],
        corner_radii: [6.0; 4],
        bg_color: color,
        ..Default::default()
    }
}

fn shadowed(x: f32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        shadow_data: [3.0, 8.0, 1.0, 0.3],
        shadow_key: [1.0, 3.0, 0.0, 0.2],
        ..card(x, 90.0, [0.9, 0.9, 1.0, 1.0])
    }
}

fn label(text: &str, x: f32, y: f32) -> TextDrawCommand {
    TextDrawCommand {
        text: text.into(),
        x,
        baseline_y: y,
        size_pt: 12,
        color: [0.0, 0.0, 0.0, 1.0],
        // The widget clip, as the paint traversal gives it.
        clip_bounds: [x, y - 14.0, 70.0, 18.0],
        icon_path: None,
        owned_icon_path: None,
        material_symbol: None,
        weight: 0,
        effects: iron_engine_ui::core::widget::TextEffects::NONE,
    }
}

#[derive(Clone)]
struct Scene {
    instances: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    overlay: Vec<GpuPrimitiveInstance>,
}

struct Path {
    output: wgpu::Texture,
    primitives: PrimitiveRenderer,
    text: TextRenderer,
}

impl Path {
    fn new(device: &wgpu::Device) -> Self {
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("flat damage output"),
            size: wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self {
            output,
            primitives: PrimitiveRenderer::new(device, FORMAT),
            text: TextRenderer::new(device, FORMAT),
        }
    }
}

fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    path: &mut Path,
    scene: &Scene,
    scale: f32,
    damage: Option<&mut FlatDamage>,
) -> CompositionStats {
    let view = path.output.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    let frame = FlatFrame {
        device,
        queue,
        encoder: &mut encoder,
        view: &view,
        width: SIZE,
        height: SIZE,
        scale_factor: scale,
        clear_color: wgpu::Color {
            r: 0.95,
            g: 0.93,
            b: 0.9,
            a: 1.0,
        },
        instances: &scene.instances,
        text: &scene.text,
        overlay_instances: &scene.overlay,
        overlay_text: &[],
    };
    let stats = match damage {
        Some(damage) => encode_flat_frame_damaged(
            frame,
            &path.output,
            damage,
            &mut path.primitives,
            Some(&mut path.text),
            None,
        ),
        None => encode_flat_frame(frame, &mut path.primitives, Some(&mut path.text), None),
    };
    queue.submit([encoder.finish()]);
    stats
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let base = Scene {
        instances: vec![
            card(10.0, 10.0, [0.2, 0.4, 0.8, 1.0]),
            card(60.0, 10.0, [0.8, 0.3, 0.2, 1.0]),
            card(110.0, 10.0, [0.3, 0.7, 0.3, 1.0]),
            shadowed(20.0),
        ],
        text: vec![label("Time 0:00", 10.0, 60.0), label("Card", 60.0, 75.0)],
        overlay: vec![],
    };
    let mut out = vec![("mount", base.clone())];
    let mut s = base;
    s.instances[1].bg_color = [0.1, 0.1, 0.1, 1.0];
    out.push(("one color", s.clone()));
    s.instances[3] = shadowed(70.0);
    out.push(("shadowed card moved", s.clone()));
    s.text[0] = label("Tempo 0:01", 10.0, 60.0);
    out.push(("clock text", s.clone()));
    s.instances[0].ripple_data = [20.0, 20.0, 18.0, 0.4];
    out.push(("ripple", s.clone()));
    s.instances.remove(2);
    out.push(("shorter list", s.clone()));
    s.overlay.push(card(80.0, 120.0, [0.5, 0.5, 0.9, 0.8]));
    out.push(("overlay", s.clone()));
    out.push(("no change", s.clone()));
    s.overlay.clear();
    out.push(("overlay gone", s.clone()));
    // An item entering at the front shifts every later item in the
    // list, but none of them moves on screen.
    s.instances
        .insert(0, card(120.0, 125.0, [0.6, 0.2, 0.6, 1.0]));
    out.push(("inserted first", s.clone()));
    // Two overlapping cards swap paint order.
    s.instances.push(card(25.0, 20.0, [0.9, 0.8, 0.1, 1.0]));
    out.push(("overlapping card", s.clone()));
    let last = s.instances.len() - 1;
    s.instances.swap(1, last);
    out.push(("order swapped", s));
    out
}

fn compare(scale: f32) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let mut full = Path::new(&device);
    let mut partial = Path::new(&device);
    let mut damage = FlatDamage::new();
    for (index, (label, scene)) in scenes().into_iter().enumerate() {
        draw(&device, &queue, &mut full, &scene, scale, None);
        let stats = draw(
            &device,
            &queue,
            &mut partial,
            &scene,
            scale,
            Some(&mut damage),
        );
        let a = super::damage::pixels(&device, &queue, &full.output)?;
        let b = super::damage::pixels(&device, &queue, &partial.output)?;
        let differing = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
        assert_eq!(
            differing, 0,
            "{label} (scale {scale}): {differing} pixels differ"
        );
        let whole = u64::from(SIZE) * u64::from(SIZE);
        if index == 0 {
            assert_eq!(stats.repainted_pixels, whole, "first frame is whole");
        } else if label == "no change" {
            assert_eq!(stats.repainted_pixels, 0, "{stats:?}");
            assert!(stats.scene_reused);
        } else {
            assert!(stats.partial_repaint, "{label}: {stats:?}");
            assert!(stats.repainted_pixels < whole, "{label}: {stats:?}");
            if label == "inserted first" {
                // Only the new card (a quarter of the screen at most), not
                // the cards after it in the list.
                assert!(stats.repainted_pixels <= whole / 4, "{stats:?}");
            }
            if label == "one color" {
                // The text did not change: no glyph goes up again.
                assert_eq!(stats.glyph_upload_bytes, 0, "{stats:?}");
            }
            if label == "clock text" {
                // Only the text changed: of the instances, just the region
                // fills go up again, not the scene.
                let fills = 4 * std::mem::size_of::<GpuPrimitiveInstance>() as u64;
                assert!(stats.primitive_upload_bytes <= fills, "{stats:?}");
            }
        }
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn partial_flat_frames_match_whole_frames_pixel_for_pixel() -> Result<(), Box<dyn std::error::Error>>
{
    compare(1.0)?;
    compare(1.5)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_whole_frame_comes_back_every_n_frames_and_after_invalidate(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let mut path = Path::new(&device);
    let mut damage = FlatDamage::new().with_full_every(3);
    let scene = scenes().remove(0).1;
    let whole = u64::from(SIZE) * u64::from(SIZE);
    let frames: Vec<CompositionStats> = (0..6)
        .map(|_| draw(&device, &queue, &mut path, &scene, 1.0, Some(&mut damage)))
        .collect();
    let repainted: Vec<u64> = frames.iter().map(|s| s.repainted_pixels).collect();
    assert_eq!(repainted, vec![whole, 0, 0, whole, 0, 0]);
    // Each frame says what partial repaint did.
    let states: Vec<FlatDamageState> = frames.iter().map(|s| s.flat_damage).collect();
    assert_eq!(
        states,
        vec![
            FlatDamageState::Whole(FlatWholeReason::NewTarget),
            FlatDamageState::Partial,
            FlatDamageState::Partial,
            FlatDamageState::Whole(FlatWholeReason::Periodic),
            FlatDamageState::Partial,
            FlatDamageState::Partial,
        ]
    );
    damage.invalidate();
    let stats = draw(&device, &queue, &mut path, &scene, 1.0, Some(&mut damage));
    assert_eq!(stats.repainted_pixels, whole);
    Ok(())
}

/// A change covering most of the window goes straight to it (no
/// persistent frame, no copy); the next small change redraws the persistent
/// frame whole, and then partial frames resume. Pixels always match.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_large_change_goes_straight_to_the_window() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let mut full = Path::new(&device);
    let mut partial = Path::new(&device);
    let mut damage = FlatDamage::new();
    let big = |color| GpuPrimitiveInstance {
        bounds: [5.0, 5.0, 150.0, 150.0],
        ..card(0.0, 0.0, color)
    };
    let mut scene = Scene {
        instances: vec![
            big([0.2, 0.3, 0.4, 1.0]),
            card(10.0, 10.0, [0.9, 0.1, 0.1, 1.0]),
        ],
        text: vec![],
        overlay: vec![],
    };
    let mut steps = Vec::new();
    steps.push(scene.clone());
    scene.instances[0] = big([0.3, 0.3, 0.4, 1.0]);
    steps.push(scene.clone());
    scene.instances[0] = big([0.4, 0.3, 0.4, 1.0]);
    steps.push(scene.clone());
    scene.instances[1].bg_color = [0.1, 0.9, 0.1, 1.0];
    steps.push(scene.clone());
    scene.instances[1].bg_color = [0.1, 0.1, 0.9, 1.0];
    steps.push(scene);
    let mut states = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        draw(&device, &queue, &mut full, step, 1.0, None);
        let stats = draw(&device, &queue, &mut partial, step, 1.0, Some(&mut damage));
        let a = super::damage::pixels(&device, &queue, &full.output)?;
        let b = super::damage::pixels(&device, &queue, &partial.output)?;
        let differing = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
        assert_eq!(differing, 0, "step {i}: {differing} pixels differ");
        let direct = stats.flat_damage == FlatDamageState::Whole(FlatWholeReason::Large);
        assert_eq!(direct, stats.window_copy_bytes == 0, "step {i}: {stats:?}");
        states.push(stats.flat_damage);
    }
    assert_eq!(
        states,
        vec![
            FlatDamageState::Whole(FlatWholeReason::NewTarget),
            FlatDamageState::Whole(FlatWholeReason::Large),
            FlatDamageState::Whole(FlatWholeReason::Large),
            FlatDamageState::Whole(FlatWholeReason::AfterDirect),
            FlatDamageState::Partial,
        ]
    );
    Ok(())
}

/// With light frames direct, a scene that paints little goes straight to the
/// window, without a persistent frame nor a copy; one that paints the window
/// several times over is repainted in part, and the other way back. Pixels
/// always match.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_light_frame_goes_straight_to_the_window() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let mut full = Path::new(&device);
    let mut partial = Path::new(&device);
    let mut damage = FlatDamage::new().with_light_frames_direct(true);
    // `layers` sheets that cover the window under a card that changes.
    let scene = |layers: usize, green: f32| {
        let sheet = GpuPrimitiveInstance {
            bounds: [0.0, 0.0, SIZE as f32, SIZE as f32],
            ..card(0.0, 0.0, [0.2, 0.3, 0.4, 0.5])
        };
        let mut instances = vec![sheet; layers];
        instances.push(card(10.0, 10.0, [0.9, green, 0.1, 1.0]));
        Scene {
            instances,
            text: vec![label("12:00", 60.0, 60.0)],
            overlay: vec![],
        }
    };
    let light = FlatDamageState::Whole(FlatWholeReason::Light);
    let steps = [
        (0, 0.1, light),
        (0, 0.5, light),
        (3, 0.5, FlatDamageState::Whole(FlatWholeReason::NewTarget)),
        (3, 0.9, FlatDamageState::Partial),
        (0, 0.9, FlatDamageState::Whole(FlatWholeReason::Large)),
        (0, 0.1, light),
    ];
    for (i, (layers, green, expected)) in steps.into_iter().enumerate() {
        let step = scene(layers, green);
        draw(&device, &queue, &mut full, &step, 1.0, None);
        let stats = draw(&device, &queue, &mut partial, &step, 1.0, Some(&mut damage));
        let a = super::damage::pixels(&device, &queue, &full.output)?;
        let b = super::damage::pixels(&device, &queue, &partial.output)?;
        let differing = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
        assert_eq!(differing, 0, "step {i}: {differing} pixels differ");
        assert_eq!(stats.flat_damage, expected, "step {i}: {stats:?}");
        assert_eq!(layers == 0, stats.window_copy_bytes == 0, "step {i}");
        assert_eq!(damage.retained_bytes() == 0, i < 2, "step {i}");
    }
    Ok(())
}

/// Two windows drawn by one renderer (as the host draws secondary
/// windows), each with its own partial repaint, interleaved: a change in one
/// window repaints only its region, and both match whole frames.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn two_windows_sharing_a_renderer_keep_their_own_damage() -> Result<(), Box<dyn std::error::Error>>
{
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let mut shared = Path::new(&device);
    let second = Path::new(&device).output;
    let mut reference = Path::new(&device);
    let mut damages = [FlatDamage::new(), FlatDamage::new()];
    let main_scene = scenes().remove(0).1;
    let mut side_scene = Scene {
        instances: vec![card(30.0, 40.0, [0.1, 0.5, 0.5, 1.0])],
        text: vec![label("Painel", 20.0, 100.0)],
        overlay: vec![],
    };
    // Window 0 owns `shared.output`; window 1 draws into `second`.
    let frame = |window: usize, scene: &Scene, shared: &mut Path, damages: &mut [FlatDamage; 2]| {
        let target = if window == 0 {
            shared.output.clone()
        } else {
            second.clone()
        };
        let view = target.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        let flat = FlatFrame {
            device: &device,
            queue: &queue,
            encoder: &mut encoder,
            view: &view,
            width: SIZE,
            height: SIZE,
            scale_factor: 1.0,
            clear_color: wgpu::Color::WHITE,
            instances: &scene.instances,
            text: &scene.text,
            overlay_instances: &scene.overlay,
            overlay_text: &[],
        };
        let stats = encode_flat_frame_damaged(
            flat,
            &target,
            &mut damages[window],
            &mut shared.primitives,
            Some(&mut shared.text),
            None,
        );
        queue.submit([encoder.finish()]);
        (stats, target)
    };
    let mut check = |scene: &Scene,
                     target: &wgpu::Texture,
                     what: &str|
     -> Result<(), Box<dyn std::error::Error>> {
        let view = reference.output.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        let flat = FlatFrame {
            device: &device,
            queue: &queue,
            encoder: &mut encoder,
            view: &view,
            width: SIZE,
            height: SIZE,
            scale_factor: 1.0,
            clear_color: wgpu::Color::WHITE,
            instances: &scene.instances,
            text: &scene.text,
            overlay_instances: &scene.overlay,
            overlay_text: &[],
        };
        encode_flat_frame(
            flat,
            &mut reference.primitives,
            Some(&mut reference.text),
            None,
        );
        queue.submit([encoder.finish()]);
        let a = super::damage::pixels(&device, &queue, &reference.output)?;
        let b = super::damage::pixels(&device, &queue, target)?;
        let differing = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
        assert_eq!(differing, 0, "{what}: {differing} pixels differ");
        Ok(())
    };
    let whole = u64::from(SIZE) * u64::from(SIZE);
    for round in 0..3 {
        let (main_stats, main_target) = frame(0, &main_scene, &mut shared, &mut damages);
        check(&main_scene, &main_target, "main window")?;
        let (side_stats, side_target) = frame(1, &side_scene, &mut shared, &mut damages);
        check(&side_scene, &side_target, "secondary window")?;
        if round > 0 {
            assert_eq!(
                main_stats.repainted_pixels, 0,
                "the main window did not change"
            );
            assert!(side_stats.repainted_pixels < whole / 4, "{side_stats:?}");
        }
        side_scene.instances[0].bg_color[0] += 0.3;
    }
    Ok(())
}

/// A window surface that does not take copies draws whole frames
/// straight into it, and the report says so.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_surface_without_copies_reports_why_partial_repaint_is_off(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let mut path = Path::new(&device);
    path.output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("output without copies"),
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mut damage = FlatDamage::new();
    let scene = scenes().remove(0).1;
    for _ in 0..2 {
        let stats = draw(&device, &queue, &mut path, &scene, 1.0, Some(&mut damage));
        assert_eq!(stats.flat_damage, FlatDamageState::NoCopySurface);
        assert!(!stats.flat_damage.is_active());
        assert_eq!(stats.repainted_pixels, u64::from(SIZE) * u64::from(SIZE));
    }
    assert_eq!(damage.retained_bytes(), 0, "no persistent frame is kept");
    Ok(())
}

/// Decision 6: the frame counters carry the glyph atlas growth, so a host
/// (and the gallery performance page) can show it without the renderer.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn flat_frame_stats_report_glyph_atlas_growth() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    if !iron_engine_ui::text::layout::TextLayout::has_font() {
        eprintln!("SKIPPED (no font): the atlas growth test needs glyphs");
        return Ok(());
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    const SIDE: u32 = 1024;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("atlas stats output"),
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
    let view = output.create_view(&Default::default());
    let mut primitives = PrimitiveRenderer::new(&device, FORMAT);
    let mut text = TextRenderer::new(&device, FORMAT);
    let mut last = CompositionStats::default();
    for k in 0..12u32 {
        let lines: Vec<TextDrawCommand> = (0..18u32)
            .map(|line| {
                let run: String = (0..20u32)
                    .filter_map(|i| char::from_u32(0x4E00 + k * 360 + line * 20 + i))
                    .collect();
                TextDrawCommand::text(
                    &run,
                    0.0,
                    50.0 + line as f32 * 55.0,
                    48,
                    [1.0; 4],
                    [0.0, 0.0, SIDE as f32, SIDE as f32],
                )
            })
            .collect();
        let mut encoder = device.create_command_encoder(&Default::default());
        let frame = FlatFrame {
            device: &device,
            queue: &queue,
            encoder: &mut encoder,
            view: &view,
            width: SIDE,
            height: SIDE,
            scale_factor: 1.0,
            clear_color: wgpu::Color::BLACK,
            instances: &[],
            text: &lines,
            overlay_instances: &[],
            overlay_text: &[],
        };
        last = encode_flat_frame(frame, &mut primitives, Some(&mut text), None);
        queue.submit([encoder.finish()]);
    }
    let atlas = text.atlas.stats();
    assert!(atlas.grows >= 1, "{atlas:?}");
    assert_eq!(last.glyph_atlas_grows, atlas.grows);
    assert_eq!(last.glyph_atlas_compactions, atlas.compactions);
    assert_eq!(last.glyph_atlas_evicted, atlas.evicted_glyphs);
    Ok(())
}

/// A hidden window parks its ordered executor (targets shrunk, the
/// compiled pipelines kept); back at the window size it draws what a new
/// executor draws, without compiling any pipeline again.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_parked_ordered_executor_comes_back_without_new_pipelines(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::{OrderedFrame, OrderedRenderer, PaintCommand};
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let output = Path::new(&device).output;
    let scene = scenes().remove(0).1;
    let commands = vec![PaintCommand::Paint {
        primitives: scene.instances.clone(),
        text: scene.text.clone(),
    }];
    let draw = |renderer: &mut OrderedRenderer| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(OrderedFrame {
            device: &device,
            queue: &queue,
            encoder: &mut encoder,
            output: &output.create_view(&Default::default()),
            size: [SIZE, SIZE],
            scale: 1.0,
            clear: wgpu::Color::WHITE,
            commands: &commands,
        })?;
        queue.submit([encoder.finish()]);
        super::damage::pixels(&device, &queue, &output)
    };
    let mut parked = OrderedRenderer::new(&device, FORMAT, [SIZE, SIZE], 64 << 20)?;
    draw(&mut parked)?;
    let _ = parked.take_creation_timings();
    assert!(parked.park(&device));
    assert_eq!(parked.viewport_size(), [1, 1]);
    parked.resize(&device, [SIZE, SIZE])?;
    let back = draw(&mut parked)?;
    assert!(
        parked.take_creation_timings().is_empty(),
        "no pipeline compiled again"
    );
    let mut fresh = OrderedRenderer::new(&device, FORMAT, [SIZE, SIZE], 64 << 20)?;
    assert_eq!(back, draw(&mut fresh)?, "same pixels as a new executor");
    assert_eq!(parked.output_format(), FORMAT);
    Ok(())
}

/// With a GPU profiler, one timestamp scope encloses the whole
/// partial frame (every region pass and the copy to the window), so its GPU
/// time compares fairly with a whole frame. Before, each region pass opened
/// a scope of its own and the frame reported only the last one.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn one_timestamp_scope_covers_every_region_of_a_partial_frame(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::GpuProfiler;
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    if !adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        return Err("the adapter has no TIMESTAMP_QUERY: this test needs it".into());
    }
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: wgpu::Features::TIMESTAMP_QUERY,
        ..Default::default()
    }))?;
    let profiler = GpuProfiler::new(&device, &queue, 8)?;
    let mut path = Path::new(&device);
    let mut damage = FlatDamage::new();
    let scene = |color: [f32; 4]| Scene {
        instances: vec![card(4.0, 4.0, color), card(116.0, 126.0, color)],
        text: Vec::new(),
        overlay: Vec::new(),
    };
    let frame = |path: &mut Path, damage: &mut FlatDamage, scene: &Scene| {
        let view = path.output.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        let stats = encode_flat_frame_damaged(
            FlatFrame {
                device: &device,
                queue: &queue,
                encoder: &mut encoder,
                view: &view,
                width: SIZE,
                height: SIZE,
                scale_factor: 1.0,
                clear_color: wgpu::Color::WHITE,
                instances: &scene.instances,
                text: &scene.text,
                overlay_instances: &scene.overlay,
                overlay_text: &[],
            },
            &path.output,
            damage,
            &mut path.primitives,
            Some(&mut path.text),
            Some(&profiler),
        );
        queue.submit([encoder.finish()]);
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(30)),
        });
        stats
    };
    frame(&mut path, &mut damage, &scene([0.2, 0.4, 0.8, 1.0]));
    let before = profiler.counters().encoded;
    // Both cards change: two regions far apart, two region passes.
    let stats = frame(&mut path, &mut damage, &scene([0.8, 0.3, 0.2, 1.0]));
    assert_eq!(stats.flat_damage, FlatDamageState::Partial);
    assert!(
        stats.repainted_pixels < u64::from(SIZE) * u64::from(SIZE) / 2,
        "two small regions, not the whole frame: {}",
        stats.repainted_pixels
    );
    assert_eq!(
        profiler.counters().encoded - before,
        1,
        "one scope per frame"
    );
    assert!(stats.gpu_profile_tag.is_some());
    Ok(())
}

/// The stats of a partial frame add up the work of every region. They
/// kept the counters of the last region only (passes, draws, batches,
/// instances, atlas uploads), so two regions reported the work of one.
/// Since every region is drawn in the same passes, a second region
/// adds draws, not passes.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn the_stats_of_a_partial_frame_add_up_every_region() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let mut path = Path::new(&device);
    let mut damage = FlatDamage::new();
    let scene = |a: [f32; 4], b: [f32; 4]| Scene {
        instances: vec![card(4.0, 4.0, a), card(116.0, 126.0, b)],
        text: Vec::new(),
        overlay: Vec::new(),
    };
    let blue = [0.2, 0.4, 0.8, 1.0];
    let red = [0.8, 0.3, 0.2, 1.0];
    let _ = draw(
        &device,
        &queue,
        &mut path,
        &scene(blue, blue),
        1.0,
        Some(&mut damage),
    );
    // One card changes: one region.
    let one = draw(
        &device,
        &queue,
        &mut path,
        &scene(red, blue),
        1.0,
        Some(&mut damage),
    );
    // Both change back, far apart: two regions.
    let two = draw(
        &device,
        &queue,
        &mut path,
        &scene(blue, red),
        1.0,
        Some(&mut damage),
    );
    assert_eq!(one.flat_damage, FlatDamageState::Partial);
    assert_eq!(two.flat_damage, FlatDamageState::Partial);
    assert_eq!((one.damage_regions, two.damage_regions), (1, 2));
    assert!(one.draw_passes > 0 && one.commands_drawn > 0);
    assert_eq!(two.draw_passes, one.draw_passes, "the same passes");
    assert_eq!(two.commands_drawn, 2 * one.commands_drawn, "draws");
    assert_eq!(two.primitive_batches, 2 * one.primitive_batches, "batches");
    assert_eq!(
        two.primitive_instances,
        2 * one.primitive_instances,
        "instances"
    );
    Ok(())
}

/// CPU cost of a partial frame with many labels and four changes far
/// apart, and its passes. Time is noisy, so it is asserted only when
/// `IRON_TIME_BUDGETS` is set (the battery's serial step):
/// `cargo test --release -p iron-engine-ui --test gpu partial_frame_cost -- --nocapture`.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn partial_frame_cost_with_text_and_four_regions() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    for tracked in [false, true] {
        let mut path = Path::new(&device);
        if tracked {
            // As the host runs it, with the GPU memory tracker on.
            let memory = iron_engine_ui::render::GpuMemoryTracker::new();
            path.primitives = PrimitiveRenderer::new_with_memory(&device, FORMAT, memory.clone());
            path.text = TextRenderer::new_with_memory(&device, FORMAT, memory);
        }
        let mut damage = FlatDamage::new();
        let scene = |frame: u32| {
            let mut text = Vec::new();
            for row in 0..16 {
                for col in 0..4 {
                    text.push(label(
                        &format!("Item {row}.{col}"),
                        2.0 + col as f32 * 40.0,
                        10.0 + row as f32 * 10.0,
                    ));
                }
            }
            let mut instances = Vec::new();
            for (x, y) in [(2.0, 2.0), (120.0, 2.0), (2.0, 125.0), (120.0, 125.0)] {
                let shade = if frame.is_multiple_of(2) { 0.3 } else { 0.7 };
                instances.push(GpuPrimitiveInstance {
                    bounds: [x, y, 30.0, 30.0],
                    clip_bounds: [0.0, 0.0, SIZE as f32, SIZE as f32],
                    bg_color: [shade, 0.4, 0.6, 1.0],
                    ..Default::default()
                });
            }
            Scene {
                instances,
                text,
                overlay: Vec::new(),
            }
        };
        for frame in 0..10 {
            let _ = draw(
                &device,
                &queue,
                &mut path,
                &scene(frame),
                1.0,
                Some(&mut damage),
            );
        }
        let mut times = Vec::new();
        let mut last = CompositionStats::default();
        for frame in 10..210 {
            let view = path.output.create_view(&Default::default());
            let mut encoder = device.create_command_encoder(&Default::default());
            let s = scene(frame);
            let started = std::time::Instant::now();
            last = encode_flat_frame_damaged(
                FlatFrame {
                    device: &device,
                    queue: &queue,
                    encoder: &mut encoder,
                    view: &view,
                    width: SIZE,
                    height: SIZE,
                    scale_factor: 1.0,
                    clear_color: wgpu::Color::WHITE,
                    instances: &s.instances,
                    text: &s.text,
                    overlay_instances: &[],
                    overlay_text: &[],
                },
                &path.output,
                &mut damage,
                &mut path.primitives,
                Some(&mut path.text),
                None,
            );
            times.push(started.elapsed().as_secs_f64() * 1e6);
            queue.submit([encoder.finish()]);
        }
        times.sort_by(f64::total_cmp);
        let median = times[times.len() / 2];
        println!(
        "partial frame, tracker {}, 64 labels, {} regions: median {:.1} us, {} passes, {} draws, {} glyph instances",
        if tracked { "on" } else { "off" },
        last.damage_regions,
        median,
        last.draw_passes,
        last.commands_drawn,
        last.glyph_instances
    );
        if crate::support::time_budgets() {
            // About 12.2 us (tracker off) and 12.8 us (on) in release;
            // the limit leaves room for a slower run.
            assert!(median < 32.0, "tracker {tracked}: {median:.1} us");
        }
    }
    Ok(())
}

/// The persistent frame of partial repaint is in the GPU memory
/// tracker (the admission budgets read it), at the bytes of its format, and
/// leaves it when invalidated. It was not tracked, and its retained bytes
/// counted 4 per pixel for every format (8 with a half-float EDR surface).
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn the_persistent_frame_is_tracked_at_the_bytes_of_its_format(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::render::{GpuMemoryKind, GpuMemoryTracker};
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    for (format, texel) in [
        (wgpu::TextureFormat::Rgba8Unorm, 4u64),
        (wgpu::TextureFormat::Rgba16Float, 8),
    ] {
        let memory = GpuMemoryTracker::new();
        let mut primitives = PrimitiveRenderer::new_with_memory(&device, format, memory.clone());
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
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
        let mut damage = FlatDamage::new();
        let mut encoder = device.create_command_encoder(&Default::default());
        let _ = encode_flat_frame_damaged(
            FlatFrame {
                device: &device,
                queue: &queue,
                encoder: &mut encoder,
                view: &view,
                width: SIZE,
                height: SIZE,
                scale_factor: 1.0,
                clear_color: wgpu::Color::WHITE,
                instances: &[card(4.0, 4.0, [0.2, 0.4, 0.8, 1.0])],
                text: &[],
                overlay_instances: &[],
                overlay_text: &[],
            },
            &output,
            &mut damage,
            &mut primitives,
            None,
            None,
        );
        queue.submit([encoder.finish()]);
        let bytes = u64::from(SIZE) * u64::from(SIZE) * texel;
        assert_eq!(damage.retained_bytes(), bytes, "{format:?}");
        let tracked = |m: &GpuMemoryTracker| {
            m.snapshot().live_bytes_by_kind[GpuMemoryKind::FrameTexture as usize]
        };
        assert_eq!(tracked(&memory), bytes, "{format:?}");
        damage.invalidate();
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(30)),
        });
        assert_eq!(tracked(&memory), 0, "{format:?}: invalidated");
    }
    Ok(())
}

/// The mask atlas starts at 1024 and, when it
/// grows, the GPU copies the old page into the new one: the CPU sends only
/// the rows it changed, never the whole new page again. The glyphs packed
/// before the growth still draw: the last frame, which reuses the first
/// frame's text, matches a fresh renderer pixel for pixel.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_growing_atlas_is_copied_on_the_gpu_and_keeps_its_glyphs(
) -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    if !iron_engine_ui::text::layout::TextLayout::has_font() {
        eprintln!("SKIPPED (no font): the atlas growth test needs glyphs");
        return Ok(());
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let cjk = |k: u32| Scene {
        instances: Vec::new(),
        text: (0..18u32)
            .map(|line| {
                let run: String = (0..20u32)
                    .filter_map(|i| char::from_u32(0x4E00 + k * 360 + line * 20 + i))
                    .collect();
                TextDrawCommand::text(
                    &run,
                    0.0,
                    40.0 + line as f32 * 6.0,
                    48,
                    [1.0; 4],
                    [0.0, 0.0, SIZE as f32, SIZE as f32],
                )
            })
            .collect(),
        overlay: Vec::new(),
    };
    let mut grown = Path::new(&device);
    assert_eq!(grown.text.atlas.width, 1024, "the atlas starts at 1024");
    draw(&device, &queue, &mut grown, &cjk(0), 1.0, None);
    let mut grow_frames = 0;
    for k in 1..12u32 {
        let before = grown.text.atlas.stats().grows;
        let stats = draw(&device, &queue, &mut grown, &cjk(k), 1.0, None);
        if grown.text.atlas.stats().grows > before {
            grow_frames += 1;
            let page = u64::from(grown.text.atlas.width) * u64::from(grown.text.atlas.height);
            assert!(
                stats.atlas_upload_bytes < page / 4,
                "frame {k} grew the atlas and sent {} of a {page}-byte page",
                stats.atlas_upload_bytes
            );
        }
    }
    assert!(grow_frames >= 1, "the scene must grow the atlas");
    let mut fresh = Path::new(&device);
    draw(&device, &queue, &mut grown, &cjk(0), 1.0, None);
    draw(&device, &queue, &mut fresh, &cjk(0), 1.0, None);
    let a = super::damage::pixels(&device, &queue, &grown.output)?;
    let b = super::damage::pixels(&device, &queue, &fresh.output)?;
    let differing = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
    assert_eq!(differing, 0, "{differing} pixels differ after the growth");
    assert!(a.chunks(4).any(|p| p[0] > 128), "the text is drawn");
    Ok(())
}

/// Measurement only, no limit. The flat path
/// keeps at most 4 damage regions; for `k` scattered changes it prints the
/// pixels repainted against the pixels that changed (160 × 160 target).
#[test]
#[ignore = "measurement only; run with --release -- --ignored"]
fn e12_flat_damage_overdraw_is_measured() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let scene = |lit: &[usize]| Scene {
        instances: (0..64)
            .map(|i| {
                let color = if lit.contains(&i) {
                    [0.9, 0.2, 0.2, 1.0]
                } else {
                    [0.2, 0.3, 0.4, 1.0]
                };
                card(
                    (i % 8) as f32 * 20.0 + 2.0,
                    (i / 8) as f32 * 20.0 + 2.0,
                    color,
                )
            })
            .collect(),
        text: Vec::new(),
        overlay: Vec::new(),
    };
    let mut path = Path::new(&device);
    let mut damage = FlatDamage::new();
    let area = card(0.0, 0.0, [0.0; 4]).bounds;
    let one = u64::from(area[2] as u32) * u64::from(area[3] as u32);
    for k in [1usize, 2, 4, 8, 16] {
        draw(
            &device,
            &queue,
            &mut path,
            &scene(&[]),
            1.0,
            Some(&mut damage),
        );
        let lit: Vec<usize> = (0..k).map(|j| (j * 13) % 64).collect();
        let s = draw(
            &device,
            &queue,
            &mut path,
            &scene(&lit),
            1.0,
            Some(&mut damage),
        );
        let changed = k as u64 * one;
        eprintln!(
            "flat: {k} changes, {changed} px changed, {} px repainted ({:.1}x), {} regions",
            s.repainted_pixels,
            s.repainted_pixels as f64 / changed as f64,
            s.damage_regions
        );
    }
    Ok(())
}

/// Measurement only, no limit. An atlas held
/// at its largest size (1024 here, so the test is short) gets new CJK glyph
/// sets frame after frame: it prints how often it repacks or resets, the
/// glyphs evicted, and the time of the slowest frame against the median.
#[test]
#[ignore = "measurement only; run with --release -- --ignored"]
fn e12_a_full_atlas_is_measured() -> Result<(), Box<dyn std::error::Error>> {
    let _gpu = gpu_lock();
    if !iron_engine_ui::text::layout::TextLayout::has_font() {
        eprintln!("SKIPPED (no font): filling the atlas needs glyphs");
        return Ok(());
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let mut path = Path::new(&device);
    path.text.atlas.set_max_size(1024);
    let mut times = Vec::new();
    for k in 0..24u32 {
        let scene = Scene {
            instances: Vec::new(),
            text: (0..6u32)
                .map(|line| {
                    let run: String = (0..20u32)
                        .filter_map(|i| char::from_u32(0x4E00 + (k % 8) * 120 + line * 20 + i))
                        .collect();
                    TextDrawCommand::text(
                        &run,
                        0.0,
                        30.0 + line as f32 * 20.0,
                        48,
                        [1.0; 4],
                        [0.0, 0.0, SIZE as f32, SIZE as f32],
                    )
                })
                .collect(),
            overlay: Vec::new(),
        };
        let t = std::time::Instant::now();
        draw(&device, &queue, &mut path, &scene, 1.0, None);
        device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })?;
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let atlas = path.text.atlas.stats();
    let mut sorted = times.clone();
    sorted.sort_by(f64::total_cmp);
    eprintln!(
        "atlas at 1024: grows {}, compactions {}, resets {}, evicted {}; frame median {:.2} ms, slowest {:.2} ms",
        atlas.grows,
        atlas.compactions,
        atlas.resets,
        atlas.evicted_glyphs,
        sorted.get(sorted.len() / 2).copied().unwrap_or(0.0),
        sorted.last().copied().unwrap_or(0.0)
    );
    Ok(())
}
