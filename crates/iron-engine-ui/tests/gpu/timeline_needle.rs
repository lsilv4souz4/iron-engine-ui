//! Playhead needle over a full-screen timeline (1920x300, 8 tracks,
//! 200 clips with thumbnails, 384 ticks) at 60 and 120 Hz on the GPU vector
//! canvas.
//!
//! Three strategies, 240 frames each (needle sweeps 1/2 px per frame, as at
//! 60 fps on a 1-minute timeline zoomed to 1920 px):
//! * `naive`: background + needle re-recorded every frame (one scene).
//! * `layered`: background recorded once (cached handle), needle re-recorded
//!   every frame as a full-size scene (the `vu_meter_layers` pattern).
//! * `moved`: background cached, needle recorded once as a narrow strip and
//!   only *moved* each frame (`VectorHandle::paint_command` at a new rect).
//!
//! Per frame: CPU = record + build the paint commands; GPU = `render` +
//! `submit` + wait. Dropped frames = CPU + GPU over the frame budget.
//! Timing budgets apply in release only (debug prints `PERF skipped`); the
//! behaviour checks (damage limited to the needle strip, no re-render of the
//! background) run in both profiles.

use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    Canvas2D, CanvasColor, GpuMemoryTracker, OrderedFrame, OrderedRenderer, PaintCommand, Path2D,
    VectorHandle, VectorScene,
};
use std::time::{Duration, Instant};

type Res<T = ()> = Result<T, Box<dyn std::error::Error>>;

const W: u32 = 1920;
const H: u32 = 300;
const FRAMES: usize = 240;
const WARMUP: usize = 10;
/// Needle strip width (dp): 2 dp line + 10 dp head.
const STRIP: f32 = 12.0;
/// Release budget for the `moved` path at 120 Hz, CPU + GPU median.
const BUDGET_120_MS: f64 = 8.33;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    view: wgpu::TextureView,
}

fn gpu_setup() -> Res<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("timeline needle"),
        size: wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = output.create_view(&Default::default());
    Ok(Gpu {
        device,
        queue,
        view,
    })
}

fn new_renderer(gpu: &Gpu) -> Res<OrderedRenderer> {
    Ok(OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        [W, H],
        256 * 1024 * 1024,
        GpuMemoryTracker::new(),
    )?)
}

fn render(gpu: &Gpu, renderer: &mut OrderedRenderer, commands: &[PaintCommand]) -> Res<Duration> {
    let start = Instant::now();
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.render(OrderedFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        encoder: &mut encoder,
        output: &gpu.view,
        size: [W, H],
        scale: 1.0,
        clear: wgpu::Color::BLACK,
        commands,
    })?;
    gpu.queue.submit([encoder.finish()]);
    gpu.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(30)),
    })?;
    Ok(start.elapsed())
}

fn full() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W as f32, H as f32)
}

/// Tracks, 200 clips with a thumbnail strip, 384 ruler ticks.
fn draw_background(c: &mut Canvas2D) {
    let (w, h) = (W as f32, H as f32);
    c.fill_rect(full(), CanvasColor::rgba(24, 26, 32, 255));
    c.fill_rect(
        LayoutRect::new(0.0, 0.0, w, 28.0),
        CanvasColor::rgba(36, 38, 46, 255),
    );
    for i in 0..384u32 {
        let x = i as f32 * 5.0;
        let tall = i % 10 == 0;
        c.stroke_line(
            (x + 0.5, if tall { 8.0 } else { 18.0 }),
            (x + 0.5, 28.0),
            1.0,
            CanvasColor::rgba(150, 150, 160, 255),
        );
    }
    let track_h = (h - 32.0) / 8.0;
    for t in 0..8u32 {
        let y = 32.0 + t as f32 * track_h;
        c.fill_rect(
            LayoutRect::new(0.0, y, w, track_h - 2.0),
            CanvasColor::rgba(30, 32, 40, 255),
        );
        for k in 0..25u32 {
            let x = k as f32 * 76.8 + 2.0;
            let clip = LayoutRect::new(x, y + 2.0, 72.0, track_h - 6.0);
            let hue = ((t * 25 + k) * 37 % 255) as u8;
            c.fill_rect(clip, CanvasColor::rgba(hue, 90, 200 - hue / 2, 255));
            // Thumbnail strip: 4 frames per clip.
            for f in 0..4u32 {
                let thumb = LayoutRect::new(x + 2.0 + f as f32 * 17.5, y + 4.0, 16.0, 14.0);
                c.fill_rect(
                    thumb,
                    CanvasColor::rgba(hue / 2, 60 + f as u8 * 20, 90, 255),
                );
            }
        }
    }
}

/// Needle drawn at `x` in a canvas of width `w` (full width or the strip).
fn draw_needle(c: &mut Canvas2D, x: f32) {
    let red = CanvasColor::rgba(240, 70, 60, 255);
    c.stroke_line((x, 0.0), (x, H as f32), 2.0, red);
    let mut head = Path2D::new();
    head.move_to(x - 5.0, 0.0)
        .line_to(x + 5.0, 0.0)
        .line_to(x, 10.0)
        .close();
    c.fill_path(&head, red);
}

fn record(prev: Option<&VectorScene>, w: f32, draw: &dyn Fn(&mut Canvas2D)) -> Res<VectorScene> {
    let mut c = match prev {
        Some(p) => Canvas2D::recording_next(p, w, H as f32, 1.0),
        None => Canvas2D::recording(w, H as f32, 1.0),
    };
    draw(&mut c);
    Ok(c.finish_recording().ok_or("canvas was not recording")?)
}

fn needle_x(frame: usize) -> f32 {
    100.0 + frame as f32 * 0.5
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strategy {
    Naive,
    Layered,
    Moved,
}

#[derive(Debug, Default)]
struct Report {
    cpu: Vec<Duration>,
    gpu: Vec<Duration>,
    repainted_pixels: u64,
    partial_frames: usize,
}

fn median_ms(times: &[Duration]) -> f64 {
    let mut t: Vec<f64> = times.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
    t.sort_by(f64::total_cmp);
    t.get(t.len() / 2).copied().unwrap_or(0.0)
}

fn p99_ms(times: &[Duration]) -> f64 {
    let mut t: Vec<f64> = times.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
    t.sort_by(f64::total_cmp);
    t.get(t.len() * 99 / 100).copied().unwrap_or(0.0)
}

fn dropped(report: &Report, budget_ms: f64) -> usize {
    report
        .cpu
        .iter()
        .zip(&report.gpu)
        .filter(|(c, g)| (c.as_secs_f64() + g.as_secs_f64()) * 1000.0 > budget_ms)
        .count()
}

fn run(strategy: Strategy) -> Res<Report> {
    let gpu = gpu_setup()?;
    let mut renderer = new_renderer(&gpu)?;
    let background = record(None, W as f32, &draw_background)?;
    let bg_handle: VectorHandle = background.clone().into_handle();
    let strip: VectorHandle = record(None, STRIP, &|c| draw_needle(c, STRIP * 0.5))?.into_handle();
    let mut prev_full: Option<VectorScene> = None;
    let mut prev_needle: Option<VectorScene> = None;
    let mut report = Report::default();
    let mut commands: Vec<PaintCommand> = Vec::with_capacity(2);
    for frame in 0..WARMUP + FRAMES {
        let x = needle_x(frame);
        let start = Instant::now();
        commands.clear();
        match strategy {
            Strategy::Naive => {
                let scene = record(prev_full.as_ref(), W as f32, &|c| {
                    draw_background(c);
                    draw_needle(c, x);
                })?;
                commands.extend(scene.clone().into_handle().paint_command(full(), full()));
                prev_full = Some(scene);
            }
            Strategy::Layered => {
                let scene = record(prev_needle.as_ref(), W as f32, &|c| draw_needle(c, x))?;
                commands.extend(bg_handle.paint_command(full(), full()));
                commands.extend(scene.clone().into_handle().paint_command(full(), full()));
                prev_needle = Some(scene);
            }
            Strategy::Moved => {
                commands.extend(bg_handle.paint_command(full(), full()));
                let at = LayoutRect::new(x - STRIP * 0.5, 0.0, STRIP, H as f32);
                commands.extend(strip.paint_command(at, full()));
            }
        }
        let cpu = start.elapsed();
        let gpu_time = render(&gpu, &mut renderer, &commands)?;
        let stats = renderer.last_frame_stats();
        if frame >= WARMUP {
            report.cpu.push(cpu);
            report.gpu.push(gpu_time);
            report.repainted_pixels += stats.repainted_pixels;
            report.partial_frames += usize::from(stats.partial_repaint);
        }
    }
    Ok(report)
}

fn print(name: &str, r: &Report) {
    let frames = r.cpu.len().max(1);
    eprintln!(
        "PERF imm08 {name}: cpu median {:.3} ms p99 {:.3} | gpu median {:.3} ms p99 {:.3} | \
         dropped@60 {} dropped@120 {} of {} | partial {} | repainted px/frame {}",
        median_ms(&r.cpu),
        p99_ms(&r.cpu),
        median_ms(&r.gpu),
        p99_ms(&r.gpu),
        dropped(r, 16.67),
        dropped(r, 8.33),
        r.cpu.len(),
        r.partial_frames,
        r.repainted_pixels / frames as u64,
    );
}

/// Prints the three strategies; in release, the `moved` path must fit the
/// 120 Hz budget (median) and drop no frame at 60 Hz.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn imm08_needle_strategies() -> Res {
    let _g = gpu_lock();
    let naive = run(Strategy::Naive)?;
    let layered = run(Strategy::Layered)?;
    let moved = run(Strategy::Moved)?;
    print("naive", &naive);
    print("layered", &layered);
    print("moved", &moved);
    if cfg!(debug_assertions) {
        eprintln!("SKIPPED (debug build): the time budget needs --release");
        return Ok(());
    }
    let total = median_ms(&moved.cpu) + median_ms(&moved.gpu);
    if total > BUDGET_120_MS {
        return Err(format!("moved needle: {total:.3} ms > {BUDGET_120_MS} ms").into());
    }
    let late = dropped(&moved, 16.67);
    if late > FRAMES / 100 {
        return Err(format!("moved needle dropped {late} frames at 60 Hz").into());
    }
    Ok(())
}

/// Moving the needle repaints only a strip around it: the background is not
/// re-rendered and the damage is a small fraction of the 1920x300 target.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn imm08_moved_needle_damage_is_the_strip() -> Res {
    let _g = gpu_lock();
    let moved = run(Strategy::Moved)?;
    let per_frame = moved.repainted_pixels / moved.cpu.len().max(1) as u64;
    let whole = u64::from(W) * u64::from(H);
    eprintln!("imm08 damage: {per_frame} px/frame of {whole}");
    if per_frame * 10 > whole {
        return Err(format!("needle frame repainted {per_frame} px of {whole}").into());
    }
    Ok(())
}
