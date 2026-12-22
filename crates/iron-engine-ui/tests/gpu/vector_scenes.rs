//! Vector scenes on a real wgpu device (the web host runs the same
//! WGSL). Each scene is recorded once with `Canvas2D::recording`; the GPU
//! draws it as `PaintCommand::Vector` and the CPU reference replays it into
//! pixels (`Canvas2D::replay`) that reach the screen through the external
//! texture path. Both land on the same target and are compared within a
//! pixel tolerance (fills antialias with a 1 px fringe on the GPU and with
//! exact area on the CPU; strokes, points and rects share the SDF formulas).
//! Changing only the transform, clip or opacity uploads no geometry.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use crate::support::gpu::pixel;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    Canvas2D, CanvasColor, GpuMemoryTracker, GradientStop, LineCap, LineJoin, OrderedFrame,
    OrderedRenderer, PaintCommand, Path2D, PointInstance, PointShape, RectInstance,
    SegmentInstance, StrokeStyle, VectorPaint, VectorScene,
};
use std::time::Duration;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    output: wgpu::Texture,
    scale: f32,
}

fn gpu(size: [u32; 2]) -> Result<Gpu, Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("vector scenes output"),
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
    Ok(Gpu {
        device,
        queue,
        output,
        scale: 1.0,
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
            label: Some("vector scenes pixels"),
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
        wgpu::TextureFormat::Rgba8Unorm,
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

const RED: CanvasColor = CanvasColor::rgba(230, 40, 40, 255);
const BLUE: CanvasColor = CanvasColor::rgba(40, 90, 230, 255);
const GREEN: CanvasColor = CanvasColor::rgba(30, 170, 80, 255);

fn finish(mut c: Canvas2D) -> VectorScene {
    c.finish_recording()
        .unwrap_or_else(|| VectorScene::new(0.0, 0.0))
}

fn strokes_scene() -> VectorScene {
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    let zig = |y: f32| {
        let mut p = Path2D::new();
        p.move_to(8.0, y + 12.0)
            .line_to(30.0, y)
            .line_to(52.0, y + 12.0)
            .line_to(74.0, y);
        p
    };
    let caps = [LineCap::Butt, LineCap::Round, LineCap::Square];
    for (i, join) in [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel]
        .into_iter()
        .enumerate()
    {
        let style = StrokeStyle::new(6.0).with_join(join).with_cap(caps[i]);
        c.stroke_path(
            &zig(8.0 + i as f32 * 26.0),
            &style,
            &VectorPaint::Solid(RED),
        );
    }
    // Dashed line and a smooth (many short segments) translucent curve.
    let mut dash = Path2D::new();
    dash.move_to(90.0, 12.0).line_to(150.0, 40.0);
    c.stroke_path(
        &dash,
        &StrokeStyle::new(3.0).with_dash(vec![8.0, 5.0], 0.0),
        &VectorPaint::Solid(BLUE),
    );
    // Dashes that run through joins: each join asks whether the dash is on
    // at its vertex.
    for (join, lift) in [(LineJoin::Miter, 0.0), (LineJoin::Round, 64.0)] {
        let mut path = Path2D::new();
        path.move_to(88.0, 52.0 + lift);
        for (i, x) in [104.0, 120.0, 136.0, 152.0].into_iter().enumerate() {
            path.line_to(x, 52.0 + lift - if i % 2 == 0 { 8.0 } else { 0.0 });
        }
        c.stroke_path(
            &path,
            &StrokeStyle::new(4.0)
                .with_join(join)
                .with_dash(vec![9.0, 4.0], 2.0),
            &VectorPaint::Solid(RED),
        );
    }
    let pts: Vec<(f32, f32)> = (0..=400)
        .map(|i| {
            let x = 8.0 + i as f32 * 0.35;
            (x, 100.0 + 12.0 * (x * 0.08).sin())
        })
        .collect();
    c.stroke_polyline(&pts, 2.0, GREEN.with_alpha(0.6));
    // Closed contour (joins all around).
    let mut tri = Path2D::new();
    tri.move_to(100.0, 60.0)
        .line_to(150.0, 70.0)
        .line_to(120.0, 110.0)
        .close();
    c.stroke_path(
        &tri,
        &StrokeStyle::new(4.0).with_join(LineJoin::Miter),
        &VectorPaint::Solid(BLUE),
    );
    finish(c)
}

fn fills_scene() -> VectorScene {
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    let mut tri = Path2D::new();
    tri.move_to(4.0, 4.0)
        .line_to(60.0, 10.0)
        .line_to(20.0, 56.0);
    c.fill_path(&tri, RED);
    // Pie slice.
    let mut pie = Path2D::new();
    pie.move_to(110.0, 32.0)
        .arc(110.0, 32.0, 28.0, -0.3, 2.2)
        .close();
    c.fill_path(&pie, BLUE);
    // Area under a curve crossing its baseline, with a linear gradient.
    let mut area = Path2D::new();
    area.move_to(4.0, 90.0);
    for i in 0..=60 {
        let x = 4.0 + i as f32 * 2.5;
        area.line_to(x, 90.0 - 22.0 * (x * 0.07).sin());
    }
    area.line_to(154.0, 90.0).close();
    c.fill_path_paint(
        &area,
        &VectorPaint::Linear {
            from: (0.0, 60.0),
            to: (0.0, 116.0),
            stops: vec![
                GradientStop::new(0.0, GREEN),
                GradientStop::new(1.0, GREEN.with_alpha(0.2)),
            ],
        },
    );
    // Radial gradient blob bounded by cubic and quadratic curves.
    let mut blob = Path2D::new();
    blob.move_to(64.0, 40.0)
        .cubic_to(80.0, 20.0, 96.0, 60.0, 80.0, 70.0)
        .quad_to(60.0, 80.0, 64.0, 40.0);
    c.fill_path_paint(
        &blob,
        &VectorPaint::Radial {
            center: (75.0, 50.0),
            radius: 20.0,
            stops: vec![
                GradientStop::new(0.0, CanvasColor::rgba(255, 220, 0, 255)),
                GradientStop::new(1.0, RED),
            ],
        },
    );
    finish(c)
}

fn instances_scene() -> VectorScene {
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    let shapes = [PointShape::Circle, PointShape::Square, PointShape::Diamond];
    for (row, shape) in shapes.into_iter().enumerate() {
        let pts: Vec<PointInstance> = (0..8)
            .map(|i| PointInstance {
                x: 10.0 + i as f32 * 9.3,
                y: 10.0 + row as f32 * 14.0,
                radius: 2.0 + i as f32 * 0.4,
                color: BLUE,
            })
            .collect();
        c.fill_points(shape, &pts);
    }
    // Heatmap-like cells and rounded bars.
    for i in 0..10u8 {
        for j in 0..6u8 {
            c.fill_rect(
                LayoutRect::new(
                    90.0 + f32::from(i) * 6.5,
                    6.0 + f32::from(j) * 6.5,
                    6.5,
                    6.5,
                ),
                CanvasColor::rgba(20 * i, 40 * j, 200, 255),
            );
        }
    }
    let bars: Vec<RectInstance> = (0..6)
        .map(|i| RectInstance {
            rect: LayoutRect::new(
                10.0 + i as f32 * 22.0,
                96.0 - 10.0 * i as f32,
                14.5,
                20.0 + 10.0 * i as f32,
            ),
            color: GREEN,
            radius: 3.0,
        })
        .collect();
    c.fill_rects(&bars);
    // Candle wicks / grid lines.
    let segs: Vec<SegmentInstance> = (0..12)
        .map(|i| SegmentInstance {
            a: (84.0 + i as f32 * 6.0, 60.0),
            b: (86.0 + i as f32 * 6.0, 110.0),
            color: RED,
        })
        .collect();
    c.stroke_segments(1.5, LineCap::Butt, &segs);
    c.stroke_line((4.0, 50.0), (156.0, 50.0), 1.0, RED);
    finish(c)
}

fn clips_scene() -> VectorScene {
    let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
    c.save();
    c.clip_rect(LayoutRect::new(20.0, 20.0, 60.0, 50.0));
    c.fill_rect(LayoutRect::new(0.0, 0.0, 160.0, 120.0), BLUE);
    c.restore();
    c.save();
    let mut disc = Path2D::new();
    disc.arc(120.0, 60.0, 30.0, 0.0, std::f32::consts::TAU);
    c.clip_path(&disc);
    let pts: Vec<(f32, f32)> = (0..40)
        .map(|i| (80.0 + i as f32 * 2.0, if i % 2 == 0 { 30.0 } else { 90.0 }))
        .collect();
    c.stroke_polyline(&pts, 2.0, RED);
    c.restore();
    finish(c)
}

/// The cut between two segments of a stroke is not an edge: no lighter dot at
/// the vertices of a sampled curve, and no darker one where two segments meet.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_sampled_curve_is_solid_along_its_vertices() -> Res {
    let _guard = gpu_lock();
    let gpu = gpu([W, H])?;
    for join in [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel] {
        for (n, width) in [
            (24usize, 3.0f32),
            (90, 3.0),
            (300, 4.0),
            (700, 9.0),
            (2000, 14.0),
            (5000, 20.0),
        ] {
            let (cx, cy, radius) = (80.0f32, 60.0f32, 45.0f32);
            let mut path = Path2D::new();
            path.move_to(cx + radius, cy);
            for i in 1..n {
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                path.line_to(cx + radius * a.cos(), cy + radius * a.sin());
            }
            path.close();
            let mut c = Canvas2D::recording(W as f32, H as f32, 1.0);
            c.stroke_path(
                &path,
                &StrokeStyle::new(width).with_join(join),
                &VectorPaint::Solid(CanvasColor::rgba(255, 255, 255, 128)),
            );
            let (pixels, _) = both(&gpu, &finish(c))?;
            // The chords run this far inside the circle.
            let sagitta = radius * (1.0 - (std::f32::consts::PI / n as f32).cos());
            let (mut low, mut high, mut inside) = (u8::MAX, 0u8, 0);
            for y in 0..H {
                for x in 0..W {
                    let r = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
                    if (r - radius).abs() < width * 0.5 - 0.75 - sagitta {
                        let v = pixels[((y * W + x) * 4) as usize];
                        (low, high, inside) = (low.min(v), high.max(v), inside + 1);
                    }
                }
            }
            if inside < 150 || low < 40 || high - low > 3 {
                return Err(format!(
                    "{join:?}, {n} vertices, width {width}: {low}..{high} over {inside} pixels"
                )
                .into());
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
fn gpu_vector_matches_cpu_reference() -> Res {
    let _gpu = gpu_lock();
    let g = gpu([W, H])?;
    for (name, scene, painted) in [
        ("strokes", strokes_scene(), 1500),
        ("fills", fills_scene(), 4000),
        ("instances", instances_scene(), 2500),
        ("clips", clips_scene(), 2500),
    ] {
        let (a, b) = both(&g, &scene)?;
        #[cfg(feature = "image-png")]
        if let Ok(dir) = std::env::var("R13G_DUMP") {
            for (tag, px) in [("gpu", &a), ("cpu", &b)] {
                let png = iron_engine_ui::image::encode_png_rgba(W, H, px)?;
                std::fs::write(format!("{dir}/{name}_{tag}.png"), png)?;
            }
        }
        check(name, &diff(&a, &b), painted)?;
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_vector_matches_cpu_reference_at_scale_two() -> Res {
    let _gpu = gpu_lock();
    let mut g = gpu([W * 2, H * 2])?;
    g.scale = 2.0;
    for (name, scene, painted) in [
        ("strokes@2", strokes_scene(), 6000),
        ("fills@2", fills_scene(), 16000),
        ("instances@2", instances_scene(), 10000),
    ] {
        let (a, b) = both(&g, &scene)?;
        check(name, &diff(&a, &b), painted)?;
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn transform_clip_and_opacity_change_without_upload() -> Res {
    let _gpu = gpu_lock();
    let g = gpu([W, H])?;
    let mut r = renderer(&g)?;
    let handle = instances_scene().into_handle();
    let full = LayoutRect::new(0.0, 0.0, W as f32, H as f32);
    let first = handle.paint_command(full, full).ok_or("cmd")?;
    g.draw(&mut r, std::slice::from_ref(&first))?;
    let s = r.last_frame_stats();
    if s.vector_uploads != 1 || s.vector_upload_bytes == 0 {
        return Err(format!("first upload: {s:?}").into());
    }
    // Zoom/pan (uv crop stretched), wipe clip and fade: no geometry upload.
    for k in 1..=4 {
        let t = k as f32 / 4.0;
        let cmd = handle
            .paint_command_uv(
                full,
                LayoutRect::new(0.0, 0.0, W as f32 * t, H as f32),
                [0.1 * t, 0.0, 1.0 - 0.2 * t, 1.0],
                t,
            )
            .ok_or("cmd")?;
        g.draw(&mut r, std::slice::from_ref(&cmd))?;
        let s = r.last_frame_stats();
        if s.vector_uploads != 0 || s.vector_commands != 1 || s.vector_draws == 0 {
            return Err(format!("frame {k}: {s:?}").into());
        }
    }
    // A new generation of the same scene id reuses the slot.
    let mut c = Canvas2D::recording_next(handle.scene(), W as f32, H as f32, 1.0);
    c.fill_rect(LayoutRect::new(0.0, 0.0, 10.0, 10.0), RED);
    let scene = finish(c);
    if scene.id() != handle.id() {
        return Err("same id".into());
    }
    let cmd = scene.into_handle().paint_command(full, full).ok_or("cmd")?;
    let out = g.draw(&mut r, std::slice::from_ref(&cmd))?;
    let s = r.last_frame_stats();
    if s.vector_uploads != 1 || s.vector_live != 1 {
        return Err(format!("next generation: {s:?}").into());
    }
    if pixel(&out, W, 5, 5)[0] < 200 {
        return Err("new contents drawn".into());
    }
    let _ = PaintCommand::Paint {
        primitives: Vec::new(),
        text: Vec::new(),
    };
    Ok(())
}
