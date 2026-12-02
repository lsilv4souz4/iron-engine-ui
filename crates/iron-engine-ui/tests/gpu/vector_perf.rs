//! Frame-budget perf test for GPU vector scenes on a real wgpu device.
//! Run in release (`cargo test --release`): budgets are asserted only when
//! `!cfg!(debug_assertions)` and `IRON_TIME_BUDGETS` is set; numbers are always printed. Frame time is
//! encode + submit + GPU wait (no pixel readback inside the timed region).
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    Canvas2D, CanvasColor, GpuMemoryTracker, OrderedFrame, OrderedRenderer, PaintCommand,
    PointInstance, PointShape, VectorScene,
};
use std::time::{Duration, Instant};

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
        label: Some("vector perf output"),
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
    fn pixels(&self) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let (width, height) = (self.output.width(), self.output.height());
        let pitch = (width * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vector perf pixels"),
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

const SIZE: [u32; 2] = [1280, 720];
const STEADY_BUDGET_MS: f64 = 16.7;
const FIRST_BUDGET_MS: f64 = 50.0;

fn renderer(gpu: &Gpu) -> Res<OrderedRenderer> {
    Ok(OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [gpu.output.width(), gpu.output.height()],
        64 * 1024 * 1024,
        GpuMemoryTracker::new(),
    )?)
}

/// Encode + submit + wait for the GPU. Readback is not part of the timing.
fn timed_frame(g: &Gpu, r: &mut OrderedRenderer, commands: &[PaintCommand]) -> Res<f64> {
    let start = Instant::now();
    let mut encoder = g.device.create_command_encoder(&Default::default());
    let view = g.output.create_view(&Default::default());
    r.render(OrderedFrame {
        device: &g.device,
        queue: &g.queue,
        encoder: &mut encoder,
        output: &view,
        size: [g.output.width(), g.output.height()],
        scale: g.scale,
        clear: wgpu::Color::BLACK,
        commands,
    })?;
    g.queue.submit([encoder.finish()]);
    g.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(15)),
    })?;
    Ok(ms(start.elapsed()))
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Deterministic pseudo-random value in [-1, 1] (no RNG crate needed).
fn noise(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x as f32 / u32::MAX as f32 * 2.0 - 1.0
}

fn line_points(n: u32) -> Vec<(f32, f32)> {
    let span = (n - 1) as f32;
    (0..n)
        .map(|i| {
            let x = i as f32 * 1280.0 / span;
            (x, 360.0 + 200.0 * (x * 0.02).sin() + 25.0 * noise(i))
        })
        .collect()
}

fn scatter_points(n: u32) -> Vec<PointInstance> {
    const COLOR: CanvasColor = CanvasColor::rgba(40, 90, 230, 255);
    (0..n)
        .map(|i| PointInstance {
            x: (noise(i) + 1.0) * 0.5 * 1280.0,
            y: (noise(i.wrapping_add(n)) + 1.0) * 0.5 * 720.0,
            radius: 1.5,
            color: COLOR,
        })
        .collect()
}

const LINE_COLOR: CanvasColor = CanvasColor::rgba(30, 170, 80, 255);

fn record_line(points: &[(f32, f32)]) -> Res<VectorScene> {
    let mut c = Canvas2D::recording(1280.0, 720.0, 1.0);
    c.stroke_polyline(points, 2.0, LINE_COLOR);
    c.finish_recording().ok_or_else(|| "no vector scene".into())
}

fn record_scatter(points: &[PointInstance]) -> Res<VectorScene> {
    let mut c = Canvas2D::recording(1280.0, 720.0, 1.0);
    c.fill_points(PointShape::Circle, points);
    c.finish_recording().ok_or_else(|| "no vector scene".into())
}

/// First frame (with upload) and a steady frame with a uv crop (no upload).
/// Returns (first_ms, steady_ms).
fn single_scene_budget(g: &Gpu, name: &str, scene: VectorScene) -> Res<(f64, f64)> {
    let full = LayoutRect::new(0.0, 0.0, 1280.0, 720.0);
    let handle = scene.into_handle();
    let mut r = renderer(g)?;
    // Warm-up: pipelines (lazy, first Vector command) and shader compile are
    // a one-time cost per renderer, not per scene.
    let mut warm = Canvas2D::recording(8.0, 8.0, 1.0);
    warm.stroke_polyline(
        &[(0.0, 0.0), (8.0, 8.0)],
        1.0,
        CanvasColor::rgba(1, 1, 1, 255),
    );
    warm.fill_points(
        PointShape::Circle,
        &[PointInstance {
            x: 4.0,
            y: 4.0,
            radius: 1.0,
            color: CanvasColor::rgba(1, 1, 1, 255),
        }],
    );
    if let Some(w) = warm
        .finish_recording()
        .and_then(|s| s.into_handle().paint_command(full, full))
    {
        timed_frame(g, &mut r, std::slice::from_ref(&w))?;
    }
    let cmd = handle
        .paint_command(full, full)
        .ok_or("no vector command")?;
    let first = timed_frame(g, &mut r, std::slice::from_ref(&cmd))?;
    let s = r.last_frame_stats();
    if s.vector_uploads != 1 {
        return Err(format!("{name}: first frame stats {s:?}").into());
    }
    let pixels = g.pixels()?;
    if !pixels.iter().any(|v| *v > 0) {
        return Err(format!("{name}: GPU drew nothing").into());
    }
    let crop = handle
        .paint_command_uv(full, full, [0.25, 0.25, 0.5, 0.5], 1.0)
        .ok_or("no uv command")?;
    let steady = timed_frame(g, &mut r, std::slice::from_ref(&crop))?;
    let s = r.last_frame_stats();
    if s.vector_uploads != 0 {
        return Err(format!("{name}: steady frame uploaded: {s:?}").into());
    }
    eprintln!("{name}: first {first:.2} ms, steady {steady:.2} ms");
    Ok((first, steady))
}

/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gpu_vector_frame_budgets() -> Res {
    let _gpu = gpu_lock();
    let g = gpu(SIZE)?;
    let full = LayoutRect::new(0.0, 0.0, 1280.0, 720.0);
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut failures: Vec<String> = Vec::new();

    // A. 1,000,000-point line.
    let pts = line_points(1_000_000);
    let t = Instant::now();
    let scene = record_line(&pts)?;
    let record_ms = ms(t.elapsed());
    // Reference: the CPU path (legacy rasterizer + texture upload) of the same line.
    let t = Instant::now();
    let mut cpu = Canvas2D::new(1280.0, 720.0, 1.0);
    cpu.stroke_polyline(&pts, 2.0, CanvasColor::rgba(40, 90, 230, 255));
    let cpu_tex = cpu.upload(&mut None)?;
    let cpu_ms = ms(t.elapsed());
    cpu_tex.release();
    rows.push((
        "A line 1M: CPU raster + upload (before)".into(),
        format!("{cpu_ms:.2} ms"),
    ));
    drop(pts);
    let (first, steady) = single_scene_budget(&g, "A line 1M", scene)?;
    rows.push((
        "A line 1M: CPU prep record".into(),
        format!("{record_ms:.2} ms"),
    ));
    rows.push((
        "A line 1M: first frame incl upload".into(),
        format!("{first:.2} ms"),
    ));
    rows.push(("A line 1M: steady frame".into(), format!("{steady:.2} ms")));
    if steady >= STEADY_BUDGET_MS {
        failures.push(format!("A steady {steady:.2} ms >= {STEADY_BUDGET_MS} ms"));
    }
    if first >= FIRST_BUDGET_MS {
        failures.push(format!("A first {first:.2} ms >= {FIRST_BUDGET_MS} ms"));
    }

    // B. 1,000,000-point scatter.
    let pts = scatter_points(1_000_000);
    let t = Instant::now();
    let scene = record_scatter(&pts)?;
    let record_ms = ms(t.elapsed());
    drop(pts);
    let (first, steady) = single_scene_budget(&g, "B scatter 1M", scene)?;
    rows.push((
        "B scatter 1M: CPU prep record".into(),
        format!("{record_ms:.2} ms"),
    ));
    rows.push((
        "B scatter 1M: first frame incl upload".into(),
        format!("{first:.2} ms"),
    ));
    rows.push((
        "B scatter 1M: steady frame".into(),
        format!("{steady:.2} ms"),
    ));
    if steady >= STEADY_BUDGET_MS {
        failures.push(format!("B steady {steady:.2} ms >= {STEADY_BUDGET_MS} ms"));
    }
    if first >= FIRST_BUDGET_MS {
        failures.push(format!("B first {first:.2} ms >= {FIRST_BUDGET_MS} ms"));
    }

    // C. Zoom and pan over a 100,000-point line: 120 frames, new uv each time.
    let pts = line_points(100_000);
    let scene = record_line(&pts)?;
    let handle = scene.into_handle();
    let mut r = renderer(&g)?;
    let mut frame_ms: Vec<f64> = Vec::with_capacity(120);
    for k in 0..120u32 {
        let z = k as f32 / 119.0;
        let w = 1.0 - 0.9 * z;
        let u = (1.0 - w) * (0.5 + 0.5 * (k as f32 * 0.3).sin());
        let v = (1.0 - w) * 0.5;
        let cmd = handle
            .paint_command_uv(full, full, [u, v, w, w], 1.0)
            .ok_or("no uv command")?;
        let frame = timed_frame(&g, &mut r, std::slice::from_ref(&cmd))?;
        let s = r.last_frame_stats();
        if k == 0 && s.vector_uploads != 1 {
            return Err(format!("C first frame: {s:?}").into());
        }
        if k > 0 && s.vector_uploads != 0 {
            return Err(format!("C frame {k} uploaded geometry: {s:?}").into());
        }
        frame_ms.push(frame);
    }
    let first_c = frame_ms[0];
    let steady_c = &frame_ms[1..];
    let avg = steady_c.iter().sum::<f64>() / steady_c.len() as f64;
    let max = steady_c.iter().copied().fold(0.0_f64, f64::max);
    let fps = 1000.0 / avg;
    rows.push((
        "C zoom/pan 100k: first frame incl upload".into(),
        format!("{first_c:.2} ms"),
    ));
    rows.push((
        "C zoom/pan 100k: average steady frame (119)".into(),
        format!("{avg:.2} ms"),
    ));
    rows.push((
        "C zoom/pan 100k: max steady frame".into(),
        format!("{max:.2} ms"),
    ));
    rows.push((
        "C zoom/pan 100k: fps (from average)".into(),
        format!("{fps:.1}"),
    ));
    if avg >= STEADY_BUDGET_MS {
        failures.push(format!("C average {avg:.2} ms >= {STEADY_BUDGET_MS} ms"));
    }

    // D. Idle: identical command list twice.
    let mut r = renderer(&g)?;
    let cmd = handle
        .paint_command(full, full)
        .ok_or("no vector command")?;
    let cmds = std::slice::from_ref(&cmd);
    let _first_idle = timed_frame(&g, &mut r, cmds)?;
    let idle = timed_frame(&g, &mut r, cmds)?;
    let s = r.last_frame_stats();
    let reason = if s.scene_reused {
        "scene_reused"
    } else if s.vector_uploads == 0 {
        "vector_uploads == 0"
    } else {
        "neither"
    };
    if !(s.scene_reused || s.vector_uploads == 0) {
        return Err(format!("D idle frame uploaded and was not reused: {s:?}").into());
    }
    rows.push((
        "D idle: second identical frame".into(),
        format!("{idle:.2} ms"),
    ));
    rows.push(("D idle: second frame reuse signal".into(), reason.into()));

    eprintln!("\n{:<46} {:>14}", "metric", "value");
    for (name, value) in &rows {
        eprintln!("{name:<46} {value:>14}");
    }
    eprintln!("(release budgets: steady < {STEADY_BUDGET_MS} ms, first < {FIRST_BUDGET_MS} ms)");

    if !cfg!(debug_assertions) && crate::support::time_budgets() && !failures.is_empty() {
        return Err(format!("budget failures: {}", failures.join("; ")).into());
    }
    Ok(())
}
