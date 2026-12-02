//! Canvas parity on a real wgpu device, in two kinds.
//!
//! **A) Native GPU vector parity.** Each scene is recorded with
//! `Canvas2D::recording`; the GPU draws it as `PaintCommand::Vector` and the
//! CPU reference replays it (`Canvas2D::replay`) into pixels that reach the
//! screen through the external texture path. Both are compared with the same
//! tolerances as the other vector scene tests (edge pixels may differ: GPU fringe vs CPU exact
//! area). Covers even-odd fills, conic gradients, elliptical arcs, the state
//! transform, sub-pixel offsets, pixel-snapped hairlines, text recorded as
//! paths (`fill_text`, `fill_text_on_path`) and recorded global alpha.
//!
//! **B) CPU-raster features through the GPU texture path.** Blend modes,
//! shadows, filters, layers, bitmaps, nine-slice, patterns, alpha masks,
//! anti-aliased clips and LCD text are rasterized on the CPU, uploaded and
//! drawn into an sRGB GPU target, cleared to black. The texture is sampled
//! as sRGB (decoded to linear) and the target encodes on write, so the bytes
//! read back are the CPU premultiplied RGB itself; the check allows a maximum
//! channel difference of 3. On a software rasterizer (llvmpipe, WARP:
//! `DeviceType::Cpu`) the sampler rounds a few texels differently, so up to
//! 0.1% of the painted pixels may reach a difference of 16. The last test compares `ImageData` read back from
//! the GPU target with `get_image_data` on the CPU canvas (opaque scene,
//! tolerance 1). Part A uses a linear `Rgba8Unorm` target, where the vector
//! and texture pipelines are compared against each other.
//!
//! **C) GPU-native effects.** Scenes recorded with `Canvas2D::recording` that
//! use layers, blend modes, shadows, filters, alpha masks, patterns, images,
//! nine-slice and anti-aliased clips are drawn as `PaintCommand::Vector`
//! (effects run natively on the GPU) and compared with the CPU canvas drawn
//! directly; both go through the same sRGB target. Each case asserts that the
//! GPU-native path ran (`renders == 1`). Blending happens on sRGB-encoded
//! premultiplied bytes, exactly like the CPU reference (`scene/blend.rs`),
//! not in linear light: the blend result depends on the encoded values, so
//! the GPU must work in that same space and only the final present decodes.
//! Tolerances: no channel difference above 128, and bounded counts above 48
//! and mean differences, sized from the measured table above the part C
//! helpers. The residual differences are the 1 px GPU fringe on path and clip
//! edges; blend-mode interiors must match within 2 per channel.
//! The caching tests check that unchanged or translated/faded scenes reuse
//! the cached result and that `recording_next` re-renders. A CPU-only test
//! checks that `Canvas2D::replay` of an effects scene equals the direct CPU
//! canvas.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    read_texture_rgba, Affine2, Bitmap, BlendMode, Canvas2D, CanvasColor, CanvasFilter, CanvasFont,
    CanvasText, ColorMatrix, EffectStats, FillRule, GpuMemoryTracker, GradientStop, ImageData,
    ImageFilter, LcdOrder, NineSlice, OrderedFrame, OrderedRenderer, PaintCommand, Path2D, Pattern,
    Shadow, StrokeStyle, VectorPaint, VectorScene,
};
use iron_engine_ui::text::GlyphAtlas;
use std::{sync::Arc, time::Duration};

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    output: wgpu::Texture,
    scale: f32,
    /// Software rasterizer (llvmpipe, WARP): sampling rounds a few texels
    /// differently from the CPU reference.
    software: bool,
}

/// Target in linear-light bytes (`Rgba8Unorm`): the vector and texture
/// pipelines write linear values there, so part A compares GPU against CPU in
/// that same space.
fn gpu(size: [u32; 2]) -> Result<Gpu, Box<dyn std::error::Error>> {
    gpu_fmt(size, wgpu::TextureFormat::Rgba8Unorm)
}

/// Target in sRGB (`Rgba8UnormSrgb`): the GPU encodes on write and the bytes
/// read back are sRGB again, so a texture drawn over black returns the CPU
/// premultiplied bytes (part B).
fn gpu_srgb(size: [u32; 2]) -> Result<Gpu, Box<dyn std::error::Error>> {
    gpu_fmt(size, wgpu::TextureFormat::Rgba8UnormSrgb)
}

fn gpu_fmt(size: [u32; 2], format: wgpu::TextureFormat) -> Result<Gpu, Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("canvas parity output"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    Ok(Gpu {
        device,
        queue,
        output,
        scale: 1.0,
        software: adapter.get_info().device_type == wgpu::DeviceType::Cpu,
    })
}

impl Gpu {
    fn draw(
        &self,
        renderer: &mut OrderedRenderer,
        commands: &[PaintCommand],
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        renderer.render(OrderedFrame {
            device: &self.device,
            queue: &self.queue,
            encoder: &mut encoder,
            output: &self.output.create_view(&Default::default()),
            size: [self.output.width(), self.output.height()],
            scale: self.scale,
            clear: wgpu::Color::BLACK,
            commands,
        })?;
        self.queue.submit([encoder.finish()]);
        self.pixels()
    }

    fn pixels(&self) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let (width, height) = (self.output.width(), self.output.height());
        let pitch = (width * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("canvas parity pixels"),
            size: u64::from(pitch) * u64::from(height),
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
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(15)),
        })?;
        rx.recv_timeout(Duration::from_secs(15))??;
        let mapped = buffer.slice(..).get_mapped_range()?;
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in mapped.chunks(pitch as usize) {
            pixels.extend_from_slice(&row[..(width * 4) as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(pixels)
    }
}

type Res<T = ()> = Result<T, Box<dyn std::error::Error>>;

const W: u32 = 160;
const H: u32 = 120;

fn renderer(gpu: &Gpu) -> Res<OrderedRenderer> {
    Ok(OrderedRenderer::new_with_memory(
        &gpu.device,
        gpu.output.format(),
        [gpu.output.width(), gpu.output.height()],
        64 * 1024 * 1024,
        GpuMemoryTracker::new(),
    )?)
}

/// GPU (vector) and CPU (replayed texture) images of `scene`.
fn both(gpu: &Gpu, scene: &VectorScene) -> Res<(Vec<u8>, Vec<u8>)> {
    let (w, h) = scene.size();
    let rect = LayoutRect::new(0.0, 0.0, w, h);
    let mut r = renderer(gpu)?;
    let handle = scene.clone().into_handle();
    let cmd = handle
        .paint_command(rect, rect)
        .ok_or("no vector command")?;
    let gpu_px = gpu.draw(&mut r, std::slice::from_ref(&cmd))?;
    let stats = r.last_frame_stats();
    if stats.vector_commands != 1 || stats.vector_uploads != 1 {
        return Err(format!("vector stats: {stats:?}").into());
    }
    let mut cpu = Canvas2D::new(w, h, gpu.scale);
    cpu.replay(scene);
    let texture = cpu.upload(&mut None)?;
    let tex = Canvas2D::paint_command(texture, rect, rect).ok_or("no texture command")?;
    let mut r = renderer(gpu)?;
    let cpu_px = gpu.draw(&mut r, std::slice::from_ref(&tex))?;
    texture.release();
    Ok((gpu_px, cpu_px))
}

#[derive(Debug, Default)]
struct Diff {
    /// Pixels whose largest channel difference exceeds 8, 48 and 128.
    over8: usize,
    over48: usize,
    over128: usize,
    /// Mean absolute channel difference over the whole image.
    mean: f64,
    /// Pixels painted (non-black) by the CPU reference.
    painted: usize,
}

fn diff(a: &[u8], b: &[u8]) -> Diff {
    let mut d = Diff::default();
    let mut sum = 0u64;
    for (pa, pb) in a.chunks(4).zip(b.chunks(4)) {
        let m = (0..3)
            .map(|k| (i32::from(pa[k]) - i32::from(pb[k])).unsigned_abs())
            .max()
            .unwrap_or(0);
        sum += u64::from(m);
        d.over8 += usize::from(m > 8);
        d.over48 += usize::from(m > 48);
        d.over128 += usize::from(m > 128);
        d.painted += usize::from(pb[..3].iter().any(|v| *v > 0));
    }
    d.mean = sum as f64 / (a.len() / 4).max(1) as f64;
    d
}

/// Scenes dominated by half-pixel fill edges: the GPU fill fringe (1 px
/// from the trapezoid edge lines) is not exact-area like the CPU, so
/// isolated edge pixels may differ a lot; the bulk must still match.
fn check_edges(name: &str, d: &Diff, painted_min: usize) -> Res {
    eprintln!("{name}: {d:?}");
    if d.painted < painted_min {
        return Err(format!("{name}: CPU reference painted too little: {d:?}").into());
    }
    if d.over48 > d.painted / 15 + 32 || d.over128 > d.painted / 50 + 8 || d.mean > 2.0 {
        return Err(format!("{name}: GPU and CPU differ: {d:?}").into());
    }
    Ok(())
}

/// Edge pixels may differ (fringe vs exact area); the bulk must match.
fn check(name: &str, d: &Diff, painted_min: usize) -> Res {
    eprintln!("{name}: {d:?}");
    if d.painted < painted_min {
        return Err(format!("{name}: CPU reference painted too little: {d:?}").into());
    }
    if d.over48 > d.painted / 50 + 32 || d.over128 > 8 || d.mean > 2.0 {
        return Err(format!("{name}: GPU and CPU differ: {d:?}").into());
    }
    Ok(())
}

/// Exact check for CPU raster through the texture path: the GPU image must
/// equal the CPU premultiplied pixels within 3 per channel.
#[derive(Debug)]
struct Exact {
    max: u32,
    mean: f64,
    over3: usize,
    painted: usize,
}

fn exact(g: &Gpu, name: &str, gpu_px: &[u8], cpu_px: &[u8], painted_min: usize) -> Res {
    let mut e = Exact {
        max: 0,
        mean: 0.0,
        over3: 0,
        painted: 0,
    };
    let mut sum = 0u64;
    for (pa, pb) in gpu_px.chunks(4).zip(cpu_px.chunks(4)) {
        // Alpha is not compared: the target is cleared to opaque black, so
        // its alpha is 255 everywhere, while the expected premultiplied RGB
        // over black is the CPU rgb itself.
        let mut pm = 0u32;
        for k in 0..3 {
            let d = (i32::from(pa[k]) - i32::from(pb[k])).unsigned_abs();
            pm = pm.max(d);
            sum += u64::from(d);
        }
        e.max = e.max.max(pm);
        e.over3 += usize::from(pm > 3);
        e.painted += usize::from(pb[..3].iter().any(|v| *v > 0));
    }
    e.mean = sum as f64 / (gpu_px.len() / 4 * 3).max(1) as f64;
    eprintln!("{name}: {e:?}");
    if e.painted < painted_min {
        return Err(format!("{name}: CPU raster painted too little: {e:?}").into());
    }
    let software_ok = g.software && e.max <= 16 && e.over3 * 1000 <= e.painted;
    if e.max > 3 && !software_ok {
        return Err(format!("{name}: GPU texture differs from CPU raster: {e:?}").into());
    }
    Ok(())
}

const RED: CanvasColor = CanvasColor::rgba(230, 40, 40, 255);
const BLUE: CanvasColor = CanvasColor::rgba(40, 90, 230, 255);
const GREEN: CanvasColor = CanvasColor::rgba(30, 170, 80, 255);

fn finish(mut c: Canvas2D) -> VectorScene {
    c.finish_recording()
        .unwrap_or_else(|| VectorScene::new(0.0, 0.0))
}

fn circle(cx: f32, cy: f32, r: f32) -> Path2D {
    let mut p = Path2D::new();
    p.arc(cx, cy, r, 0.0, std::f32::consts::TAU).close();
    p
}

fn rect_path(x: f32, y: f32, w: f32, h: f32) -> Path2D {
    let mut p = Path2D::new();
    p.rect(LayoutRect::new(x, y, w, h));
    p
}

fn roboto() -> Res<GlyphAtlas> {
    let mut atlas = GlyphAtlas::new(512);
    let data: &[u8] = include_bytes!("../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
    atlas.set_primary_font(Arc::from(data), 0)?;
    Ok(atlas)
}

/// Ellipse point at parameter `a` (same transform as `Path2D::ellipse`).
fn ell_pt(cx: f32, cy: f32, rx: f32, ry: f32, rot: f32, a: f32) -> (f32, f32) {
    let (sr, cr) = rot.sin_cos();
    let (x, y) = (rx * a.cos(), ry * a.sin());
    (cx + x * cr - y * sr, cy + x * sr + y * cr)
}

// ---------------------------------------------------------------- A) vector

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn vector_even_odd_fill_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu([W, H])?;
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    // Square with an inner square: even-odd leaves a hole.
    let mut frame = Path2D::new();
    frame
        .move_to(6.0, 6.0)
        .line_to(66.0, 6.0)
        .line_to(66.0, 66.0)
        .line_to(6.0, 66.0)
        .close()
        .move_to(22.0, 22.0)
        .line_to(50.0, 22.0)
        .line_to(50.0, 50.0)
        .line_to(22.0, 50.0)
        .close();
    c.set_fill_rule(FillRule::EvenOdd);
    c.set_fill(RED);
    c.fill(&frame);
    // Self-intersecting pentagram (the centre pentagon is the "odd" region).
    let mut star = Path2D::new();
    for k in 0..5 {
        let a = -std::f32::consts::FRAC_PI_2 + k as f32 * 4.0 * std::f32::consts::PI / 5.0;
        let (x, y) = (120.0 + 42.0 * a.cos(), 60.0 + 42.0 * a.sin());
        if k == 0 {
            star.move_to(x, y);
        } else {
            star.line_to(x, y);
        }
    }
    star.close();
    c.set_fill(BLUE);
    c.fill(&star);
    c.set_fill_rule(FillRule::NonZero);
    let scene = finish(c);
    let (a, b) = both(&g, &scene)?;
    check("even_odd", &diff(&a, &b), 200)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn vector_conic_gradient_fill_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu([W, H])?;
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    c.fill_path_paint(
        &circle(50.0, 60.0, 45.0),
        &VectorPaint::Conic {
            center: (50.0, 60.0),
            angle: 0.0,
            stops: vec![
                GradientStop::new(0.0, RED),
                GradientStop::new(0.33, GREEN),
                GradientStop::new(0.66, BLUE),
                GradientStop::new(1.0, RED),
            ],
        },
    );
    c.fill_path_paint(
        &circle(130.0, 60.0, 22.0),
        &VectorPaint::Conic {
            center: (130.0, 60.0),
            angle: 1.2,
            stops: vec![
                GradientStop::new(0.0, BLUE),
                GradientStop::new(0.5, CanvasColor::rgba(255, 220, 0, 255)),
                GradientStop::new(1.0, BLUE),
            ],
        },
    );
    let scene = finish(c);
    let (a, b) = both(&g, &scene)?;
    check("conic", &diff(&a, &b), 1500)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn vector_elliptical_arcs_match_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu([W, H])?;
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    // Rotated ellipse sector, filled with a linear gradient.
    let (cx, cy, rx, ry, rot) = (45.0, 40.0, 34.0, 16.0, 0.5);
    let start = ell_pt(cx, cy, rx, ry, rot, 0.0);
    let mut pie = Path2D::new();
    pie.move_to(cx, cy)
        .line_to(start.0, start.1)
        .ellipse(cx, cy, rx, ry, rot, 0.0, 4.0, false);
    pie.close();
    c.fill_path_paint(
        &pie,
        &VectorPaint::Linear {
            from: (0.0, 20.0),
            to: (0.0, 60.0),
            stops: vec![GradientStop::new(0.0, GREEN), GradientStop::new(1.0, BLUE)],
        },
    );
    // SVG arcs: a stroked arc, and a filled half-ellipse with large-arc flag.
    c.set_stroke_style(StrokeStyle::new(3.0));
    c.set_stroke(RED);
    let mut svg = Path2D::new();
    svg.move_to(96.0, 80.0)
        .arc_to_svg(28.0, 14.0, -0.4, false, true, 150.0, 60.0);
    c.stroke(&svg);
    let mut half = Path2D::new();
    half.move_to(8.0, 110.0)
        .arc_to_svg(40.0, 20.0, 0.0, true, false, 88.0, 110.0)
        .close();
    c.set_fill(BLUE);
    c.fill(&half);
    let scene = finish(c);
    let (a, b) = both(&g, &scene)?;
    check("arcs", &diff(&a, &b), 300)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn vector_state_transform_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu([W, H])?;
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    c.save();
    c.translate(60.0, 60.0);
    c.rotate(0.3);
    c.scale_by(1.5, 0.8);
    c.set_fill(BLUE);
    c.fill(&rect_path(-15.0, -10.0, 30.0, 20.0));
    c.set_stroke_style(StrokeStyle::new(3.0));
    c.set_stroke(RED);
    let mut tri = Path2D::new();
    tri.move_to(-30.0, 25.0)
        .line_to(0.0, -25.0)
        .line_to(30.0, 25.0)
        .close();
    c.stroke(&tri);
    c.restore();
    // Outside the saved state again: untransformed, thin stroke.
    c.set_stroke_style(StrokeStyle::new(1.0));
    c.set_stroke(GREEN);
    c.stroke(&rect_path(120.0, 10.0, 30.0, 30.0));
    let scene = finish(c);
    let (a, b) = both(&g, &scene)?;
    check("transform", &diff(&a, &b), 300)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn vector_subpixel_offsets_match_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu([W, H])?;
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    let offs = [0.0f32, 0.25, 0.5, 0.75];
    for (j, o) in offs.iter().enumerate() {
        let x = 6.0 + j as f32 * 38.0 + o;
        for i in 0..6 {
            let y = 6.0 + i as f32 * 18.0 + o;
            c.set_fill(RED);
            c.fill(&rect_path(x, y, 6.5, 6.5));
            c.set_fill(BLUE);
            c.fill(&circle(x + 19.0, y + 3.0, 3.2));
            let mut line = Path2D::new();
            line.move_to(x + 26.0, y).line_to(x + 34.0, y + 6.0);
            c.set_stroke_style(StrokeStyle::new(1.0));
            c.set_stroke(GREEN);
            c.stroke(&line);
        }
    }
    let scene = finish(c);
    let (a, b) = both(&g, &scene)?;
    check_edges("subpixel", &diff(&a, &b), 800)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn vector_pixel_snap_hairlines_match_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu([W, H])?;
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    c.set_stroke_style(StrokeStyle::new(1.0));
    c.set_stroke(RED);
    c.set_pixel_snap(true);
    for y in [10.3f32, 20.7, 31.5, 44.25] {
        let mut p = Path2D::new();
        p.move_to(8.0, y).line_to(150.0, y);
        c.stroke(&p);
    }
    let mut v = Path2D::new();
    v.move_to(100.4, 56.0).line_to(100.4, 110.0);
    c.stroke(&v);
    c.set_pixel_snap(false);
    let scene = finish(c);
    let (a, b) = both(&g, &scene)?;
    check("pixel_snap", &diff(&a, &b), 500)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn vector_text_as_paths_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu([W, H])?;
    let mut atlas = roboto()?;
    let mut ctx = CanvasText::new();
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    c.state_mut().font = CanvasFont {
        size: 12.0,
        weight: 0,
    };
    c.fill_text(&mut ctx, &mut atlas, "Iron canvas 12", 8.0, 24.0);
    c.state_mut().font = CanvasFont {
        size: 24.0,
        weight: 0,
    };
    c.set_fill(BLUE);
    c.fill_text(&mut ctx, &mut atlas, "Glyphs 24", 8.0, 66.0);
    c.state_mut().font = CanvasFont {
        size: 12.0,
        weight: 0,
    };
    c.set_fill(RED);
    let mut curve = Path2D::new();
    curve.move_to(10.0, 110.0).quad_to(80.0, 70.0, 150.0, 104.0);
    c.fill_text_on_path(&mut ctx, &mut atlas, "along a curve", &curve, 0.0);
    let scene = finish(c);
    let (a, b) = both(&g, &scene)?;
    check_edges("text_paths", &diff(&a, &b), 800)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn vector_global_alpha_folds_into_paint_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu([W, H])?;
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    c.set_global_alpha(0.5);
    c.set_fill(BLUE);
    c.fill(&circle(50.0, 60.0, 40.0));
    c.set_global_alpha(0.25);
    c.set_fill(RED);
    c.fill(&rect_path(80.0, 20.0, 60.0, 80.0));
    c.set_global_alpha(1.0);
    c.set_fill(GREEN);
    c.fill(&rect_path(100.0, 80.0, 30.0, 20.0));
    let scene = finish(c);
    let (a, b) = both(&g, &scene)?;
    check("global_alpha", &diff(&a, &b), 1000)
}

// -------------------------------------------------- B) CPU raster via texture

/// Uploads the CPU canvas as a texture and draws it over black on the GPU.
/// Returns (GPU pixels, CPU premultiplied pixels).
fn cpu_via_gpu(g: &Gpu, cpu: &Canvas2D) -> Res<(Vec<u8>, Vec<u8>)> {
    let (w, h) = cpu.size_px();
    let rect = LayoutRect::new(0.0, 0.0, w as f32, h as f32);
    let texture = cpu.upload(&mut None)?;
    let tex = Canvas2D::paint_command(texture, rect, rect).ok_or("no texture command")?;
    let mut r = renderer(g)?;
    let gpu_px = g.draw(&mut r, std::slice::from_ref(&tex))?;
    texture.release();
    Ok((gpu_px, cpu.pixels().to_vec()))
}

fn checker(n: u32) -> Res<Bitmap> {
    let mut img = ImageData::new(n, n);
    for y in 0..n {
        for x in 0..n {
            let c = if (x + y) % 2 == 0 {
                [230, 40, 40, 255]
            } else {
                [30, 90, 230, 255]
            };
            img.set(x, y, c);
        }
    }
    Ok(Bitmap::from_image_data(&img))
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_blend_modes_through_gpu_match_cpu() -> Res {
    let _gpu = gpu_lock();
    let (w, h) = (480u32, 120u32);
    let g = gpu_srgb([w, h])?;
    let mut c = Canvas2D::new(w as f32, h as f32, 1.0);
    c.fill_rect(
        LayoutRect::new(0.0, 0.0, w as f32, h as f32),
        CanvasColor::rgba(60, 140, 200, 255),
    );
    for i in 0..BlendMode::ALL.len() {
        let x = i as f32 * 20.0 + 2.0;
        let band = if i % 2 == 0 {
            CanvasColor::rgba(240, 200, 40, 255)
        } else {
            CanvasColor::rgba(250, 250, 250, 255)
        };
        c.fill_rect(LayoutRect::new(x, 0.0, 16.0, 60.0), band);
    }
    for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
        let x = i as f32 * 20.0 + 2.0;
        c.set_blend_mode(mode);
        c.fill_rect(
            LayoutRect::new(x, 30.0, 16.0, 80.0),
            CanvasColor::rgba(200, 60, 160, 190),
        );
        c.set_blend_mode(BlendMode::SrcOver);
    }
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "blend_modes", &a, &b, 3000)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_shadow_through_gpu_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    c.set_shadow(Some(Shadow::new(
        CanvasColor::rgba(0, 0, 0, 180),
        6.0,
        6.0,
        3.0,
    )));
    c.fill_path(&circle(50.0, 50.0, 25.0), RED);
    c.fill_rect(LayoutRect::new(100.0, 30.0, 40.0, 40.0), GREEN);
    c.set_shadow(None);
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "shadow", &a, &b, 1500)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_blur_filter_through_gpu_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    c.set_filters(vec![CanvasFilter::Blur(3.0)]);
    c.fill_rect(LayoutRect::new(20.0, 20.0, 40.0, 40.0), GREEN);
    c.fill_path(&circle(110.0, 60.0, 20.0), RED);
    c.set_filters(Vec::new());
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "blur", &a, &b, 1500)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_color_matrix_filters_through_gpu_match_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    c.set_filters(vec![CanvasFilter::Color(ColorMatrix::grayscale(1.0))]);
    c.fill_rect(LayoutRect::new(4.0, 4.0, 70.0, 50.0), RED);
    c.fill_rect(LayoutRect::new(4.0, 60.0, 70.0, 50.0), BLUE);
    c.set_filters(vec![CanvasFilter::Color(ColorMatrix::sepia(1.0))]);
    c.fill_rect(LayoutRect::new(84.0, 4.0, 70.0, 50.0), GREEN);
    c.fill_rect(
        LayoutRect::new(84.0, 60.0, 70.0, 50.0),
        CanvasColor::rgba(200, 100, 50, 255),
    );
    c.set_filters(Vec::new());
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "color_matrix", &a, &b, 3000)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_save_layer_group_opacity_through_gpu_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    c.fill_rect(
        LayoutRect::new(0.0, 0.0, W as f32, H as f32),
        CanvasColor::rgba(250, 250, 240, 255),
    );
    c.save_layer(0.5, BlendMode::SrcOver, Vec::new());
    c.fill_rect(LayoutRect::new(10.0, 10.0, 80.0, 80.0), RED);
    c.fill_rect(LayoutRect::new(50.0, 40.0, 80.0, 60.0), BLUE);
    c.restore();
    c.save_layer(0.8, BlendMode::Multiply, vec![CanvasFilter::Blur(2.0)]);
    c.fill_rect(LayoutRect::new(60.0, 20.0, 60.0, 70.0), GREEN);
    c.restore();
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "save_layer", &a, &b, 5000)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_bitmap_upscale_filters_through_gpu_match_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    let bm = checker(4)?;
    for (k, filter) in [
        ImageFilter::Nearest,
        ImageFilter::Bilinear,
        ImageFilter::Bicubic,
    ]
    .into_iter()
    .enumerate()
    {
        c.set_image_filter(filter);
        let dx = 4.0 + k as f32 * 52.0;
        c.draw_bitmap(
            &bm,
            LayoutRect::new(0.0, 0.0, 4.0, 4.0),
            LayoutRect::new(dx, 4.0, 40.0, 40.0),
        );
    }
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "bitmap_upscale", &a, &b, 3000)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_bitmap_mipmap_downscale_through_gpu_match_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    let mut img = ImageData::new(64, 64);
    for y in 0..64 {
        for x in 0..64 {
            let v = if (x + y) % 2 == 0 { 255 } else { 0 };
            img.set(x, y, [v, 128, 255 - v, 255]);
        }
    }
    let bm = Bitmap::from_image_data(&img).with_mipmaps();
    c.set_image_filter(ImageFilter::Bilinear);
    c.draw_bitmap(
        &bm,
        LayoutRect::new(0.0, 0.0, 64.0, 64.0),
        LayoutRect::new(4.0, 4.0, 40.0, 40.0),
    );
    c.draw_bitmap(
        &bm,
        LayoutRect::new(0.0, 0.0, 64.0, 64.0),
        LayoutRect::new(60.0, 4.0, 20.0, 20.0),
    );
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "mipmap_downscale", &a, &b, 1500)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_nine_slice_through_gpu_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    let mut img = ImageData::new(12, 12);
    for y in 0..12 {
        for x in 0..12 {
            img.set(x, y, [(x * 20) as u8, (y * 20) as u8, 128, 255]);
        }
    }
    let bm = Bitmap::from_image_data(&img);
    c.draw_nine_slice(
        &bm,
        NineSlice::uniform(3.0),
        LayoutRect::new(4.0, 4.0, 120.0, 90.0),
    );
    c.draw_nine_slice(
        &bm,
        NineSlice::uniform(3.0),
        LayoutRect::new(130.0, 4.0, 24.0, 24.0),
    );
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "nine_slice", &a, &b, 3000)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_pattern_fill_through_gpu_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    let bm = Arc::new(checker(4)?);
    c.set_fill(Pattern::repeat(bm).with_transform(Affine2::scale(4.0, 4.0)));
    c.fill(&rect_path(4.0, 4.0, 150.0, 110.0));
    c.set_fill(RED);
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "pattern", &a, &b, 5000)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_alpha_mask_through_gpu_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    let mut img = ImageData::new(16, 16);
    for y in 0..16 {
        for x in 0..16 {
            img.set(x, y, [255, 255, 255, (x * 16 + y) as u8]);
        }
    }
    let mask = Arc::new(Bitmap::from_image_data(&img));
    c.set_alpha_mask(Some((mask, LayoutRect::new(0.0, 0.0, W as f32, H as f32))));
    c.fill_rect(
        LayoutRect::new(0.0, 0.0, W as f32, H as f32),
        CanvasColor::rgba(40, 160, 90, 255),
    );
    c.fill_path(&circle(80.0, 60.0, 40.0), RED);
    c.set_alpha_mask(None);
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "alpha_mask", &a, &b, 5000)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_aa_clip_polygon_through_gpu_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    let mut poly = Path2D::new();
    for i in 0..200 {
        let a = i as f32 * std::f32::consts::TAU / 200.0;
        let r = 52.0 + 14.0 * (a * 5.0).cos();
        let (x, y) = (80.0 + r * a.cos(), 60.0 + r * a.sin());
        if i == 0 {
            poly.move_to(x, y);
        } else {
            poly.line_to(x, y);
        }
    }
    poly.close();
    c.save();
    c.clip(&poly);
    c.fill_rect(LayoutRect::new(0.0, 0.0, W as f32, H as f32), GREEN);
    c.restore();
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "aa_clip", &a, &b, 5000)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_lcd_text_on_opaque_background_through_gpu_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut atlas = roboto()?;
    let mut ctx = CanvasText::new();
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    c.fill_rect(
        LayoutRect::new(0.0, 0.0, W as f32, H as f32),
        CanvasColor::rgba(255, 255, 255, 255),
    );
    c.state_mut().lcd = Some(LcdOrder::Rgb);
    c.state_mut().font = CanvasFont {
        size: 14.0,
        weight: 0,
    };
    c.fill_text(&mut ctx, &mut atlas, "LCD text Iron 123", 6.0, 30.0);
    c.state_mut().font = CanvasFont {
        size: 20.0,
        weight: 0,
    };
    c.fill_text(&mut ctx, &mut atlas, "Subpixel", 6.0, 62.0);
    c.state_mut().lcd = None;
    let (a, b) = cpu_via_gpu(&g, &c)?;
    exact(&g, "lcd_text", &a, &b, 1000)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn raster_image_data_readback_matches_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
    c.fill_rect(
        LayoutRect::new(0.0, 0.0, W as f32, H as f32),
        CanvasColor::rgba(20, 20, 30, 255),
    );
    for i in 0..8 {
        let x = 6.0 + i as f32 * 18.0;
        c.fill_rect(
            LayoutRect::new(x, 60.0, 12.0, 50.0 - i as f32 * 4.0),
            CanvasColor::rgba((40 * i) as u8, 200, (255 - 30 * i) as u8, 255),
        );
    }
    c.draw_bitmap(
        &checker(4)?,
        LayoutRect::new(0.0, 0.0, 4.0, 4.0),
        LayoutRect::new(90.0, 10.0, 60.0, 40.0),
    );
    c.fill_path(&circle(40.0, 30.0, 14.0), GREEN);
    let cpu_img = c.get_image_data(0, 0, W, H);
    let (w, h) = c.size_px();
    let rect = LayoutRect::new(0.0, 0.0, w as f32, h as f32);
    let texture = c.upload(&mut None)?;
    let tex = Canvas2D::paint_command(texture, rect, rect).ok_or("no texture command")?;
    let mut r = renderer(&g)?;
    g.draw(&mut r, std::slice::from_ref(&tex))?;
    texture.release();
    let gpu_img = read_texture_rgba(&g.device, &g.queue, &g.output, [0, 0, W, H], true)
        .map_err(|e| format!("readback: {e}"))?;
    let mut worst = 0i32;
    let mut painted = 0usize;
    for (pa, pb) in gpu_img.data.chunks(4).zip(cpu_img.data.chunks(4)) {
        for k in 0..4 {
            worst = worst.max((i32::from(pa[k]) - i32::from(pb[k])).abs());
        }
        painted += usize::from(pb[..3].iter().any(|v| *v > 0));
    }
    eprintln!("image_data_readback: max={worst} painted={painted}");
    if painted < 1000 {
        return Err(format!("CPU reference painted too little: {painted}").into());
    }
    if worst > 1 {
        return Err(format!("ImageData readback differs by {worst}").into());
    }
    Ok(())
}
// ------------------------------------------------ C) GPU-native effects
//
// Measured GPU vs CPU (same sRGB target), first run, per test:
//
// | test                                  | over8 | over48 | over128 | mean  | painted |
// |---------------------------------------|-------|--------|---------|-------|---------|
// | blend_modes_opaque_background         |  3640 |    600 |       0 | 2.051 |   48320 |
// | blend_modes_semi_transparent_band     |  4140 |    900 |       0 | 2.890 |   34080 |
// | shadow_blur3                          |    40 |      4 |       0 | 0.067 |    2040 |
// | shadow_blur0                          |    80 |     80 |       0 | 0.238 |    2000 |
// | blur_sigma1 (exact kernel)            |   232 |      0 |       0 | 0.171 |    2096 |
// | blur_sigma3 (three boxes)             |     0 |      0 |       0 | 0.178 |    3028 |
// | blur_sigma16 (downsampled, looser)    |     0 |      0 |       0 | 0.315 |   14356 |
// | color_grayscale                       |    98 |      0 |       0 | 0.112 |   19200 |
// | color_sepia                           |   100 |      0 |       0 | 0.354 |   19200 |
// | color_saturate(0.3)                   |    96 |      0 |       0 | 0.326 |   19200 |
// | color_hue_rotate(90)                  |   114 |      0 |       0 | 0.340 |   19200 |
// | color_invert(1)                       |   116 |      0 |       0 | 0.379 |   19200 |
// | save_layer_group_opacity_0.5          |   210 |      0 |       0 | 0.263 |   19200 |
// | save_layer_multiply_blur              |     0 |      0 |       0 | 0.294 |   19200 |
// | alpha_mask                            |   160 |      0 |       0 | 0.302 |    8000 |
// | pattern_fill                          |    52 |      2 |       0 | 0.095 |    5158 |
// | pattern_stroke (width 6)              |     0 |      0 |       0 | 0.005 |    1810 |
// | image_upscale_nearest                 |     0 |      0 |       0 | 0.000 |   14000 |
// | image_upscale_bilinear                |     0 |      0 |       0 | 0.046 |   14000 |
// | image_upscale_bicubic                 |     0 |      0 |       0 | 0.063 |   14000 |
// | image_mipmap_64_to_12                 |     0 |      0 |       0 | 0.000 |     144 |
// | image_rotated(0.3)                    |     0 |      0 |       0 | 0.023 |    4940 |
// | nine_slice                            |     0 |      0 |       0 | 0.038 |    7000 |
// | aa_clip_circle                        |   120 |     64 |       0 | 0.267 |    4856 |
// | aa_clip_even_odd_ring                 |    88 |     12 |       0 | 0.181 |    6168 |
// | nested_clip_contains_blend_layer      |   190 |      0 |       0 | 0.317 |   19200 |
// | global_alpha_0.5_pattern              |    28 |      0 |       0 | 0.058 |    8012 |
//
// The over48 pixels of the blend scenes are on the 1 px outline of the
// band shapes (GPU fringe; for the opaque scene they are exactly the
// columns next to the band edges). Band centres match within 2 per mode.
// Shadow blur0 and the clip edges show the same 1 px fringe.

// Limits: over48 <= max(1.5 x measured, measured + 16) (the 16 px slack is
// the minimum), mean <= 1.5 x measured + 0.05. Blur sigma 16 is looser on
// purpose (downsampled path, see its test). Numbers in the table above.
const LIM_BICUBIC_MEAN: f64 = 0.15;
const LIM_BICUBIC_O48: usize = 16;
const LIM_BILINEAR_MEAN: f64 = 0.12;
const LIM_BILINEAR_O48: usize = 16;
const LIM_BLEND_OPAQUE_MEAN: f64 = 3.2;
const LIM_BLEND_OPAQUE_O48: usize = 900;
const LIM_BLEND_SEMI_MEAN: f64 = 4.4;
const LIM_BLEND_SEMI_O48: usize = 1350;
const LIM_BLUR16_MEAN: f64 = 1.0;
const LIM_BLUR16_O48: usize = 32;
const LIM_BLUR1_MEAN: f64 = 0.31;
const LIM_BLUR1_O48: usize = 16;
const LIM_BLUR3_MEAN: f64 = 0.32;
const LIM_BLUR3_O48: usize = 16;
const LIM_CLIP_CIRCLE_MEAN: f64 = 0.45;
const LIM_CLIP_CIRCLE_O48: usize = 96;
const LIM_CLIP_RING_MEAN: f64 = 0.32;
const LIM_CLIP_RING_O48: usize = 28;
const LIM_COLOR_GRAY_MEAN: f64 = 0.22;
const LIM_COLOR_GRAY_O48: usize = 16;
const LIM_COLOR_HUE_MEAN: f64 = 0.57;
const LIM_COLOR_HUE_O48: usize = 16;
const LIM_COLOR_INVERT_MEAN: f64 = 0.62;
const LIM_COLOR_INVERT_O48: usize = 16;
const LIM_COLOR_SAT_MEAN: f64 = 0.54;
const LIM_COLOR_SAT_O48: usize = 16;
const LIM_COLOR_SEPIA_MEAN: f64 = 0.59;
const LIM_COLOR_SEPIA_O48: usize = 16;
const LIM_GLOBAL_ALPHA_MEAN: f64 = 0.14;
const LIM_GLOBAL_ALPHA_O48: usize = 16;
const LIM_LAYER_MULT_MEAN: f64 = 0.50;
const LIM_LAYER_MULT_O48: usize = 16;
const LIM_LAYER_OPACITY_MEAN: f64 = 0.45;
const LIM_LAYER_OPACITY_O48: usize = 16;
const LIM_MASK_MEAN: f64 = 0.51;
const LIM_MASK_O48: usize = 16;
const LIM_MIPMAP_MEAN: f64 = 0.05;
const LIM_MIPMAP_O48: usize = 16;
const LIM_NEAREST_MEAN: f64 = 0.05;
const LIM_NEAREST_O48: usize = 16;
const LIM_NESTED_MEAN: f64 = 0.53;
const LIM_NESTED_O48: usize = 16;
const LIM_NINE_MEAN: f64 = 0.11;
const LIM_NINE_O48: usize = 16;
const LIM_PATTERN_FILL_MEAN: f64 = 0.20;
const LIM_PATTERN_FILL_O48: usize = 18;
const LIM_PATTERN_STROKE_MEAN: f64 = 0.06;
const LIM_PATTERN_STROKE_O48: usize = 16;
const LIM_ROTATED_MEAN: f64 = 0.09;
const LIM_ROTATED_O48: usize = 16;
const LIM_SHADOW_BLUR0_MEAN: f64 = 0.41;
const LIM_SHADOW_BLUR0_O48: usize = 120;
const LIM_SHADOW_BLUR3_MEAN: f64 = 0.15;
const LIM_SHADOW_BLUR3_O48: usize = 20;

/// Blend/Porter-Duff scenes use their own canvas: 24 bands of 20 px.
const BW: u32 = 480;
const BH: u32 = 120;

/// GPU-native comparison: `draw` is recorded (GPU draws it as
/// `PaintCommand::Vector`) and also drawn on the CPU canvas. Both images go
/// through the same sRGB target. Returns (GPU, CPU, GPU renderer stats).
fn fx_pair(w: u32, h: u32, draw: impl Fn(&mut Canvas2D)) -> Res<(Vec<u8>, Vec<u8>, EffectStats)> {
    let g = gpu_srgb([w, h])?;
    let mut rec = Canvas2D::recording(w as f32, h as f32, 1.0);
    draw(&mut rec);
    let scene = finish(rec);
    let rect = LayoutRect::new(0.0, 0.0, w as f32, h as f32);
    let cmd = scene
        .into_handle()
        .paint_command(rect, rect)
        .ok_or("no vector command")?;
    let mut r = renderer(&g)?;
    let gpu_px = g.draw(&mut r, std::slice::from_ref(&cmd))?;
    let stats = r.vector_effect_stats();
    let mut cpu = Canvas2D::new(w as f32, h as f32, 1.0);
    draw(&mut cpu);
    // Only the GPU-drawn copy of the CPU canvas: same target as the GPU scene.
    let (cpu_gpu, _) = cpu_via_gpu(&g, &cpu)?;
    Ok((gpu_px, cpu_gpu, stats))
}

/// The scene must have gone through the GPU-native path (one render, no
/// CPU fallback).
fn expect_native(name: &str, stats: &EffectStats) -> Res {
    eprintln!("{name}: {stats:?}");
    if stats.renders != 1 {
        return Err(format!("{name}: GPU-native path not used: {stats:?}").into());
    }
    Ok(())
}

/// Effect comparison: no channel difference above 128 anywhere, and the
/// pixels over 48 and the mean bounded by the per-test limits.
fn check_fx(name: &str, d: &Diff, painted_min: usize, max_over48: usize, max_mean: f64) -> Res {
    eprintln!("{name}: {d:?}");
    if d.painted < painted_min {
        return Err(format!("{name}: CPU reference painted too little: {d:?}").into());
    }
    if d.over128 != 0 || d.over48 > max_over48 || d.mean > max_mean {
        return Err(format!(
            "{name}: GPU and CPU differ (limits over48<={max_over48}, mean<={max_mean}): {d:?}"
        )
        .into());
    }
    Ok(())
}

/// One GPU-native case: GPU-native path asserted, then `check_fx`.
fn fx_case(
    name: &str,
    w: u32,
    h: u32,
    draw: impl Fn(&mut Canvas2D),
    painted_min: usize,
    max_over48: usize,
    max_mean: f64,
) -> Res {
    let (a, b, stats) = fx_pair(w, h, draw)?;
    expect_native(name, &stats)?;
    check_fx(name, &diff(&a, &b), painted_min, max_over48, max_mean)
}

/// Blend modes over an opaque background: each mode works in its own
/// 20 px band, clipped so whole-canvas modes (Clear, SrcIn, DstAtop, ...)
/// cannot wipe the other bands.
fn blend_opaque(c: &mut Canvas2D) {
    c.fill_rect(
        LayoutRect::new(0.0, 0.0, BW as f32, BH as f32),
        CanvasColor::rgba(60, 140, 200, 255),
    );
    for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
        let x = i as f32 * 20.0;
        c.save();
        c.clip(&rect_path(x, 0.0, 20.0, BH as f32));
        c.fill_rect(
            LayoutRect::new(x + 2.0, 0.0, 16.0, 60.0),
            CanvasColor::rgba(240, 200, 40, 255),
        );
        c.set_blend_mode(mode);
        c.set_fill(CanvasColor::rgba(200, 60, 160, 190));
        c.fill(&rect_path(x + 2.0, 30.0, 16.0, 80.0));
        c.set_blend_mode(BlendMode::SrcOver);
        c.restore();
    }
}

/// Blend modes over a semi-transparent band (yellow at alpha 128).
fn blend_semi(c: &mut Canvas2D) {
    for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
        let x = i as f32 * 20.0;
        c.save();
        c.clip(&rect_path(x, 0.0, 20.0, BH as f32));
        c.set_fill(CanvasColor::rgba(240, 200, 40, 128));
        c.fill(&rect_path(x + 2.0, 0.0, 16.0, 60.0));
        c.set_blend_mode(mode);
        c.set_fill(CanvasColor::rgba(200, 60, 160, 190));
        c.fill(&rect_path(x + 2.0, 30.0, 16.0, 80.0));
        c.set_blend_mode(BlendMode::SrcOver);
        c.restore();
    }
}

/// Interior of every band (centre pixel, inside both shapes) must match
/// within 2 per channel: edge fringes are excluded by construction.
fn check_blend_centres(name: &str, a: &[u8], b: &[u8]) -> Res {
    for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
        let (x, y) = (i * 20 + 10, 45usize);
        let o = (y * BW as usize + x) * 4;
        let worst = (0..3)
            .map(|k| (i32::from(a[o + k]) - i32::from(b[o + k])).abs())
            .max()
            .unwrap_or(0);
        if worst > 2 {
            return Err(format!(
                "{name}: {mode:?} centre ({x},{y}) differs by {worst}: gpu={:?} cpu={:?}",
                &a[o..o + 3],
                &b[o..o + 3]
            )
            .into());
        }
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_blend_modes_opaque_background() -> Res {
    let _gpu = gpu_lock();
    let (a, b, stats) = fx_pair(BW, BH, blend_opaque)?;
    expect_native("blend_opaque", &stats)?;
    check_fx(
        "blend_opaque",
        &diff(&a, &b),
        20000,
        LIM_BLEND_OPAQUE_O48,
        LIM_BLEND_OPAQUE_MEAN,
    )?;
    check_blend_centres("blend_opaque", &a, &b)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_blend_modes_semi_transparent_band() -> Res {
    let _gpu = gpu_lock();
    let (a, b, stats) = fx_pair(BW, BH, blend_semi)?;
    expect_native("blend_semi", &stats)?;
    check_fx(
        "blend_semi",
        &diff(&a, &b),
        5000,
        LIM_BLEND_SEMI_O48,
        LIM_BLEND_SEMI_MEAN,
    )?;
    check_blend_centres("blend_semi", &a, &b)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_shadow_blur3() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "shadow_blur3",
        W,
        H,
        |c| {
            c.set_shadow(Some(Shadow::new(
                CanvasColor::rgba(0, 0, 0, 180),
                6.0,
                6.0,
                3.0,
            )));
            c.set_fill(RED);
            c.fill(&circle(50.0, 50.0, 25.0));
            c.set_shadow(None);
        },
        1000,
        LIM_SHADOW_BLUR3_O48,
        LIM_SHADOW_BLUR3_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_shadow_blur0() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "shadow_blur0",
        W,
        H,
        |c| {
            c.set_shadow(Some(Shadow::new(
                CanvasColor::rgba(0, 0, 0, 180),
                6.0,
                6.0,
                0.0,
            )));
            c.set_fill(RED);
            c.fill(&rect_path(20.0, 20.0, 50.0, 40.0));
        },
        1000,
        LIM_SHADOW_BLUR0_O48,
        LIM_SHADOW_BLUR0_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_blur_sigma1_exact_kernel() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "blur_sigma1",
        W,
        H,
        |c| {
            c.set_filters(vec![CanvasFilter::Blur(1.0)]);
            c.set_fill(GREEN);
            c.fill(&rect_path(20.0, 20.0, 40.0, 40.0));
        },
        1000,
        LIM_BLUR1_O48,
        LIM_BLUR1_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_blur_sigma3_three_box() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "blur_sigma3",
        W,
        H,
        |c| {
            c.set_filters(vec![CanvasFilter::Blur(3.0)]);
            c.set_fill(GREEN);
            c.fill(&rect_path(20.0, 20.0, 40.0, 40.0));
        },
        1000,
        LIM_BLUR3_O48,
        LIM_BLUR3_MEAN,
    )
}

/// Downsampled path (σ above the full-resolution limit): looser limits, the
/// blur is computed at 1/4 or 1/8 resolution and upsampled.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_blur_sigma16_downsampled() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "blur_sigma16",
        W,
        H,
        |c| {
            c.set_filters(vec![CanvasFilter::Blur(16.0)]);
            c.set_fill(GREEN);
            c.fill(&rect_path(40.0, 30.0, 60.0, 50.0));
        },
        5000,
        LIM_BLUR16_O48,
        LIM_BLUR16_MEAN,
    )
}

/// Two shapes with different colours, so the colour matrix acts on both.
fn color_scene(c: &mut Canvas2D, m: ColorMatrix) {
    c.fill_rect(
        LayoutRect::new(0.0, 0.0, W as f32, H as f32),
        CanvasColor::rgba(40, 60, 90, 255),
    );
    c.set_filters(vec![CanvasFilter::Color(m)]);
    c.set_fill(CanvasColor::rgba(200, 100, 50, 220));
    c.fill(&rect_path(15.0, 15.0, 70.0, 70.0));
    c.set_fill(CanvasColor::rgba(30, 170, 80, 200));
    c.fill(&circle(110.0, 60.0, 35.0));
    c.set_filters(Vec::new());
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_color_grayscale() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "color_grayscale",
        W,
        H,
        |c| color_scene(c, ColorMatrix::grayscale(1.0)),
        1000,
        LIM_COLOR_GRAY_O48,
        LIM_COLOR_GRAY_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_color_sepia() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "color_sepia",
        W,
        H,
        |c| color_scene(c, ColorMatrix::sepia(1.0)),
        1000,
        LIM_COLOR_SEPIA_O48,
        LIM_COLOR_SEPIA_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_color_saturate_0_3() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "color_saturate",
        W,
        H,
        |c| color_scene(c, ColorMatrix::saturate(0.3)),
        1000,
        LIM_COLOR_SAT_O48,
        LIM_COLOR_SAT_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_color_hue_rotate_90() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "color_hue_rotate",
        W,
        H,
        |c| color_scene(c, ColorMatrix::hue_rotate(90.0)),
        1000,
        LIM_COLOR_HUE_O48,
        LIM_COLOR_HUE_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_color_invert() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "color_invert",
        W,
        H,
        |c| color_scene(c, ColorMatrix::invert(1.0)),
        1000,
        LIM_COLOR_INVERT_O48,
        LIM_COLOR_INVERT_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_save_layer_group_opacity() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "layer_group_opacity",
        W,
        H,
        |c| {
            c.fill_rect(
                LayoutRect::new(0.0, 0.0, W as f32, H as f32),
                CanvasColor::rgba(230, 230, 200, 255),
            );
            c.save_layer(0.5, BlendMode::SrcOver, Vec::new());
            c.set_fill(RED);
            c.fill(&rect_path(10.0, 10.0, 60.0, 60.0));
            c.set_fill(BLUE);
            c.fill(&rect_path(40.0, 40.0, 60.0, 60.0));
            c.restore();
        },
        1000,
        LIM_LAYER_OPACITY_O48,
        LIM_LAYER_OPACITY_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_save_layer_multiply_blur() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "layer_multiply_blur",
        W,
        H,
        |c| {
            c.fill_rect(
                LayoutRect::new(0.0, 0.0, W as f32, H as f32),
                CanvasColor::rgba(200, 180, 120, 255),
            );
            c.save_layer(1.0, BlendMode::Multiply, vec![CanvasFilter::Blur(2.0)]);
            c.set_fill(RED);
            c.fill(&circle(60.0, 60.0, 35.0));
            c.set_fill(BLUE);
            c.fill(&rect_path(90.0, 40.0, 50.0, 50.0));
            c.restore();
        },
        1000,
        LIM_LAYER_MULT_O48,
        LIM_LAYER_MULT_MEAN,
    )
}

/// 16x16 mask with alpha 255 / 70 in a checker, stretched over the canvas.
fn mask_bitmap() -> Res<Bitmap> {
    let mut img = ImageData::new(16, 16);
    for y in 0..16 {
        for x in 0..16 {
            let a = if (x + y) % 2 == 0 { 255 } else { 70 };
            img.set(x, y, [30, 90, 230, a]);
        }
    }
    Ok(Bitmap::from_image_data(&img))
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_alpha_mask() -> Res {
    let _gpu = gpu_lock();
    let mask = Arc::new(mask_bitmap()?);
    fx_case(
        "alpha_mask",
        W,
        H,
        move |c| {
            c.set_alpha_mask(Some((
                Arc::clone(&mask),
                LayoutRect::new(0.0, 0.0, W as f32, H as f32),
            )));
            c.set_fill(RED);
            c.fill(&rect_path(10.0, 10.0, 100.0, 80.0));
            c.set_alpha_mask(None);
        },
        1000,
        LIM_MASK_O48,
        LIM_MASK_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_pattern_fill() -> Res {
    let _gpu = gpu_lock();
    let tile = Arc::new(checker(8)?);
    fx_case(
        "pattern_fill",
        W,
        H,
        move |c| {
            c.set_fill(Pattern::repeat(Arc::clone(&tile)));
            c.fill(&circle(60.0, 60.0, 40.0));
        },
        1000,
        LIM_PATTERN_FILL_O48,
        LIM_PATTERN_FILL_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_pattern_stroke() -> Res {
    let _gpu = gpu_lock();
    let tile = Arc::new(checker(8)?);
    fx_case(
        "pattern_stroke",
        W,
        H,
        move |c| {
            c.set_stroke(Pattern::repeat(Arc::clone(&tile)));
            c.set_stroke_style(StrokeStyle::new(6.0));
            c.stroke(&circle(80.0, 60.0, 40.0));
        },
        500,
        LIM_PATTERN_STROKE_O48,
        LIM_PATTERN_STROKE_MEAN,
    )
}

fn upscale_case(name: &str, filter: ImageFilter, o48: usize, mean: f64) -> Res {
    let _gpu = gpu_lock();
    let tile = Arc::new(checker(8)?);
    fx_case(
        name,
        W,
        H,
        move |c| {
            c.set_image_filter(filter);
            c.draw_bitmap_shared(
                &tile,
                LayoutRect::new(0.0, 0.0, 8.0, 8.0),
                LayoutRect::new(10.0, 10.0, 140.0, 100.0),
            );
        },
        1000,
        o48,
        mean,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_image_upscale_nearest() -> Res {
    upscale_case(
        "image_nearest",
        ImageFilter::Nearest,
        LIM_NEAREST_O48,
        LIM_NEAREST_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_image_upscale_bilinear() -> Res {
    upscale_case(
        "image_bilinear",
        ImageFilter::Bilinear,
        LIM_BILINEAR_O48,
        LIM_BILINEAR_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_image_upscale_bicubic() -> Res {
    upscale_case(
        "image_bicubic",
        ImageFilter::Bicubic,
        LIM_BICUBIC_O48,
        LIM_BICUBIC_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_image_mipmap_downscale_64_to_12() -> Res {
    let _gpu = gpu_lock();
    let tile = Arc::new(checker(64)?.with_mipmaps());
    fx_case(
        "image_mipmap",
        W,
        H,
        move |c| {
            c.draw_bitmap_shared(
                &tile,
                LayoutRect::new(0.0, 0.0, 64.0, 64.0),
                LayoutRect::new(10.0, 10.0, 12.0, 12.0),
            );
        },
        100,
        LIM_MIPMAP_O48,
        LIM_MIPMAP_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_image_rotated() -> Res {
    let _gpu = gpu_lock();
    let tile = Arc::new(checker(8)?);
    fx_case(
        "image_rotated",
        W,
        H,
        move |c| {
            c.translate(80.0, 60.0);
            c.rotate(0.3);
            c.draw_bitmap_shared(
                &tile,
                LayoutRect::new(0.0, 0.0, 8.0, 8.0),
                LayoutRect::new(-40.0, -30.0, 80.0, 60.0),
            );
        },
        1000,
        LIM_ROTATED_O48,
        LIM_ROTATED_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_nine_slice() -> Res {
    let _gpu = gpu_lock();
    let tile = Arc::new(checker(8)?);
    fx_case(
        "nine_slice",
        W,
        H,
        move |c| {
            c.draw_nine_slice_shared(
                &tile,
                NineSlice::uniform(2.0),
                LayoutRect::new(10.0, 10.0, 100.0, 70.0),
            );
        },
        1000,
        LIM_NINE_O48,
        LIM_NINE_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_aa_clip_circle() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "aa_clip_circle",
        W,
        H,
        |c| {
            c.save();
            c.clip(&circle(60.0, 50.0, 35.0));
            c.set_fill(BLUE);
            c.fill(&rect_path(0.0, 0.0, 160.0, 120.0));
            c.restore();
            c.set_fill(RED);
            c.fill(&rect_path(100.0, 80.0, 30.0, 30.0));
        },
        1000,
        LIM_CLIP_CIRCLE_O48,
        LIM_CLIP_CIRCLE_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_aa_clip_even_odd_ring() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "aa_clip_even_odd_ring",
        W,
        H,
        |c| {
            let mut ring = Path2D::new();
            ring.arc(80.0, 60.0, 50.0, 0.0, std::f32::consts::TAU)
                .close()
                .move_to(105.0, 60.0)
                .arc(80.0, 60.0, 25.0, 0.0, std::f32::consts::TAU)
                .close();
            c.set_fill_rule(FillRule::EvenOdd);
            c.save();
            c.clip(&ring);
            c.set_fill_rule(FillRule::NonZero);
            c.set_fill(BLUE);
            c.fill(&rect_path(0.0, 0.0, 160.0, 120.0));
            c.restore();
        },
        1000,
        LIM_CLIP_RING_O48,
        LIM_CLIP_RING_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_nested_clip_contains_blend_layer() -> Res {
    let _gpu = gpu_lock();
    fx_case(
        "nested_clip_layer_blend",
        W,
        H,
        |c| {
            c.fill_rect(
                LayoutRect::new(0.0, 0.0, W as f32, H as f32),
                CanvasColor::rgba(60, 140, 200, 255),
            );
            c.save();
            c.clip(&circle(80.0, 60.0, 50.0));
            c.save_layer(1.0, BlendMode::Screen, Vec::new());
            c.set_fill(RED);
            c.fill(&rect_path(40.0, 30.0, 60.0, 60.0));
            c.set_fill(BLUE);
            c.fill(&rect_path(70.0, 50.0, 60.0, 60.0));
            c.restore();
            c.restore();
        },
        1000,
        LIM_NESTED_O48,
        LIM_NESTED_MEAN,
    )
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_global_alpha_pattern_fill() -> Res {
    let _gpu = gpu_lock();
    let tile = Arc::new(checker(8)?);
    fx_case(
        "global_alpha_pattern",
        W,
        H,
        move |c| {
            c.set_global_alpha(0.5);
            c.set_fill(Pattern::repeat(Arc::clone(&tile)));
            c.fill(&circle(80.0, 60.0, 50.0));
            c.set_global_alpha(1.0);
        },
        1000,
        LIM_GLOBAL_ALPHA_O48,
        LIM_GLOBAL_ALPHA_MEAN,
    )
}

/// A recorded scene with shadow, layer, clip, image and pattern, used by
/// the caching tests.
fn cache_scene(c: &mut Canvas2D) {
    c.set_shadow(Some(Shadow::new(
        CanvasColor::rgba(0, 0, 0, 150),
        4.0,
        4.0,
        3.0,
    )));
    c.set_fill(RED);
    c.fill(&circle(50.0, 50.0, 25.0));
    c.set_shadow(None);
    c.save_layer(0.7, BlendMode::Multiply, Vec::new());
    c.set_fill(GREEN);
    c.fill(&rect_path(90.0, 20.0, 50.0, 60.0));
    c.restore();
}

fn cache_rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W as f32, H as f32)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_cache_same_command_twice() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut rec = Canvas2D::recording(W as f32, H as f32, 1.0);
    cache_scene(&mut rec);
    let handle = finish(rec).into_handle();
    let rect = cache_rect();
    let mut r = renderer(&g)?;
    let first_cmd = handle
        .paint_command(rect, rect)
        .ok_or("no vector command")?;
    let first = g.draw(&mut r, std::slice::from_ref(&first_cmd))?;
    let s1 = r.vector_effect_stats();
    let second_cmd = handle
        .paint_command(rect, rect)
        .ok_or("no vector command")?;
    let second = g.draw(&mut r, std::slice::from_ref(&second_cmd))?;
    let s2 = r.vector_effect_stats();
    // An identical command list is caught by the renderer's scene cache
    // before the vector path, so the effect counters do not move.
    let reused = r.last_frame_stats().scene_reused;
    eprintln!("cache_same: first {s1:?} second {s2:?} scene_reused {reused}");
    if s1.renders != 1 || s2.renders != 1 || !reused {
        return Err(format!("cache not reused: first {s1:?} second {s2:?}").into());
    }
    if first != second {
        return Err("cached frame differs from the first frame".into());
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_cache_translate_and_opacity_reuse() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut rec = Canvas2D::recording(W as f32, H as f32, 1.0);
    cache_scene(&mut rec);
    let handle = finish(rec).into_handle();
    let rect = cache_rect();
    let mut r = renderer(&g)?;
    let first_cmd = handle
        .paint_command(rect, rect)
        .ok_or("no vector command")?;
    g.draw(&mut r, std::slice::from_ref(&first_cmd))?;
    let s1 = r.vector_effect_stats();
    // Whole-pixel translation: same scene, shifted placement.
    let moved = LayoutRect::new(5.0, 3.0, W as f32, H as f32);
    let moved_cmd = handle
        .paint_command(moved, rect)
        .ok_or("no vector command")?;
    g.draw(&mut r, std::slice::from_ref(&moved_cmd))?;
    let s2 = r.vector_effect_stats();
    // Different opacity: the scene is sampled at half opacity.
    let fade_cmd = handle
        .paint_command_uv(rect, rect, [0.0, 0.0, 1.0, 1.0], 0.5)
        .ok_or("no vector command")?;
    g.draw(&mut r, std::slice::from_ref(&fade_cmd))?;
    let s3 = r.vector_effect_stats();
    eprintln!("cache_reuse: after first {s1:?} after moved {s2:?} after fade {s3:?}");
    if s1.renders != 1 || s2.renders != 1 || s3.renders != 1 {
        return Err(format!("unexpected re-render: {s1:?} {s2:?} {s3:?}").into());
    }
    if s2.cache_hits != 1 || s3.cache_hits != 2 {
        return Err(format!("expected cache hits: {s2:?} {s3:?}").into());
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_native_cache_recording_next_rerenders() -> Res {
    let _gpu = gpu_lock();
    let g = gpu_srgb([W, H])?;
    let mut r = renderer(&g)?;
    let rect = cache_rect();
    let mut rec1 = Canvas2D::recording(W as f32, H as f32, 1.0);
    cache_scene(&mut rec1);
    let scene1 = finish(rec1);
    let cmd1 = scene1
        .clone()
        .into_handle()
        .paint_command(rect, rect)
        .ok_or("no vector command")?;
    g.draw(&mut r, std::slice::from_ref(&cmd1))?;
    let s1 = r.vector_effect_stats();
    // New generation of the same scene: the cache entry must not be reused.
    let mut rec2 = Canvas2D::recording_next(&scene1, W as f32, H as f32, 1.0);
    rec2.set_fill(BLUE);
    rec2.fill(&rect_path(10.0, 10.0, 40.0, 40.0));
    cache_scene(&mut rec2);
    let cmd2 = finish(rec2)
        .into_handle()
        .paint_command(rect, rect)
        .ok_or("no vector command")?;
    g.draw(&mut r, std::slice::from_ref(&cmd2))?;
    let s2 = r.vector_effect_stats();
    eprintln!("cache_next: first {s1:?} next {s2:?}");
    if s1.renders != 1 || s2.renders != 2 {
        return Err(format!("expected a second render: {s1:?} {s2:?}").into());
    }
    Ok(())
}

/// CPU only: a recorded scene replayed with `Canvas2D::replay` must equal
/// the direct CPU canvas (layer, blend, shadow, clip, image, pattern).
fn mixed_scene(c: &mut Canvas2D, tile: &Arc<Bitmap>) {
    c.fill_rect(
        LayoutRect::new(0.0, 0.0, W as f32, H as f32),
        CanvasColor::rgba(60, 140, 200, 255),
    );
    c.draw_bitmap_shared(
        tile,
        LayoutRect::new(0.0, 0.0, 8.0, 8.0),
        LayoutRect::new(0.0, 0.0, 50.0, 50.0),
    );
    c.save_layer(0.7, BlendMode::Multiply, vec![CanvasFilter::Blur(2.0)]);
    c.set_shadow(Some(Shadow::new(
        CanvasColor::rgba(0, 0, 0, 150),
        4.0,
        4.0,
        3.0,
    )));
    c.set_fill(RED);
    c.fill(&circle(60.0, 60.0, 30.0));
    c.set_shadow(None);
    c.restore();
    c.save();
    c.clip(&circle(100.0, 60.0, 35.0));
    c.set_fill(Pattern::repeat(Arc::clone(tile)));
    c.fill(&rect_path(60.0, 20.0, 90.0, 90.0));
    c.restore();
    c.set_blend_mode(BlendMode::Screen);
    c.set_fill(CanvasColor::rgba(40, 90, 230, 200));
    c.fill(&rect_path(120.0, 10.0, 30.0, 30.0));
    c.set_blend_mode(BlendMode::SrcOver);
}

#[test]
fn cpu_replay_mixed_effects_matches_direct_canvas() -> Res {
    let tile = Arc::new(checker(8)?);
    let mut direct = Canvas2D::new(W as f32, H as f32, 1.0);
    mixed_scene(&mut direct, &tile);
    let mut rec = Canvas2D::recording(W as f32, H as f32, 1.0);
    mixed_scene(&mut rec, &tile);
    let scene = finish(rec);
    let mut replayed = Canvas2D::new(W as f32, H as f32, 1.0);
    replayed.replay(&scene);
    let (a, b) = (direct.pixels(), replayed.pixels());
    let mut worst = 0i32;
    let mut painted = 0usize;
    for (pa, pb) in a.chunks(4).zip(b.chunks(4)) {
        for k in 0..4 {
            worst = worst.max((i32::from(pa[k]) - i32::from(pb[k])).abs());
        }
        painted += usize::from(pa[..3].iter().any(|v| *v > 0));
    }
    eprintln!("cpu_replay: max={worst} painted={painted}");
    if painted < 1000 {
        return Err(format!("direct canvas painted too little: {painted}").into());
    }
    if worst > 2 {
        return Err(format!("replay differs from direct canvas by {worst}").into());
    }
    Ok(())
}

/// A stroke along a smooth curve (a polyline with tiny turns) drew
/// faint "whiskers" at every vertex, on the GPU and on the CPU: the join
/// polygon's distance (the largest of its half-plane distances) stays near
/// zero far behind a flat polygon. No pixel farther than the stroke's reach
/// from the curve may be painted.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn smooth_curve_strokes_have_no_whiskers_on_the_gpu_or_the_cpu() -> Res {
    let _gpu = gpu_lock();
    let g = gpu([W, H])?;
    for (vertices, width) in [(120usize, 2.0f32), (400, 2.0), (80, 8.0)] {
        let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
        c.set_stroke_style(StrokeStyle::new(width));
        c.set_stroke(CanvasColor::rgba(255, 255, 255, 255));
        let mut p = Path2D::new();
        for i in 0..=vertices {
            let a = i as f32 / vertices as f32 * std::f32::consts::TAU;
            let (x, y) = (80.0 + 45.0 * a.cos(), 60.0 + 45.0 * a.sin());
            if i == 0 {
                p.move_to(x, y);
            } else {
                p.line_to(x, y);
            }
        }
        c.stroke(&p);
        let scene = finish(c);
        let (gpu_px, cpu_px) = both(&g, &scene)?;
        let reach = width * 0.5 + 1.5;
        for (name, px) in [("gpu", &gpu_px), ("cpu", &cpu_px)] {
            for y in 0..H {
                for x in 0..W {
                    let dx = x as f32 + 0.5 - 80.0;
                    let dy = y as f32 + 0.5 - 60.0;
                    let off = ((dx * dx + dy * dy).sqrt() - 45.0).abs();
                    let i = ((y * W + x) * 4) as usize;
                    if off > reach && px[i] > 2 {
                        return Err(format!(
                            "{name}: ink {} at ({x}, {y}), {off:.1} px from the curve ({vertices} vertices, width {width})",
                            px[i]
                        )
                        .into());
                    }
                }
            }
        }
    }
    Ok(())
}
