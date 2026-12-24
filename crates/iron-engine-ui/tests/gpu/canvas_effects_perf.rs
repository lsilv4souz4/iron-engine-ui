//! GPU-native canvas effects, performance and behaviour (recording mode).
//!
//! Timing tests (release only; debug prints `PERF skipped (debug)`) re-record
//! the scene with `Canvas2D::recording_next` every iteration so the GPU
//! redraws it (new generation, pool reuse), then time `render` + `submit` +
//! wait for the GPU. Recording and the CPU canvas are timed separately.
//!
//! Behaviour tests run in both profiles: texture-pool reuse after warm-up and
//! zero idle work (cache hits, present-only passes, translation reuse).
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    BlendMode, Canvas2D, CanvasColor, CanvasFilter, GpuMemoryTracker, OrderedFrame,
    OrderedRenderer, PaintCommand, Path2D, Shadow, VectorScene,
};
use std::time::{Duration, Instant};

type Res<T = ()> = Result<T, Box<dyn std::error::Error>>;

const W: u32 = 1024;
const H: u32 = 768;
const WARMUP: usize = 3;
const RUNS: usize = 10;
/// Very generous per-frame bound for the release timing tests.
const MAX_FRAME_MS: f64 = 2000.0;

const BLUE: CanvasColor = CanvasColor::rgba(40, 90, 230, 255);
const RED: CanvasColor = CanvasColor::rgba(230, 40, 40, 255);
const GREEN: CanvasColor = CanvasColor::rgba(30, 170, 80, 255);

/// sRGB target, 1024x768, as in the other canvas GPU tests.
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
        label: Some("canvas effects perf output"),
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

/// One frame: render into an encoder, submit, wait for the GPU. Returns the
/// wall time of that span.
fn render_once(gpu: &Gpu, renderer: &mut OrderedRenderer, cmd: &PaintCommand) -> Res<Duration> {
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
        commands: std::slice::from_ref(cmd),
    })?;
    gpu.queue.submit([encoder.finish()]);
    gpu.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(30)),
    })?;
    Ok(start.elapsed())
}

fn full_rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W as f32, H as f32)
}

fn rect_path(x: f32, y: f32, w: f32, h: f32) -> Path2D {
    let mut p = Path2D::new();
    p.rect(LayoutRect::new(x, y, w, h));
    p
}

/// Records `draw` into a scene: the first one is new, the next ones reuse the
/// previous scene's id with a new generation (so the GPU redraws it).
fn record(prev: Option<&VectorScene>, draw: &dyn Fn(&mut Canvas2D)) -> Res<VectorScene> {
    let mut c = match prev {
        Some(p) => Canvas2D::recording_next(p, W as f32, H as f32, 1.0),
        None => Canvas2D::recording(W as f32, H as f32, 1.0),
    };
    draw(&mut c);
    Ok(c.finish_recording().ok_or("canvas was not recording")?)
}

/// Median (mean of the two middle values for an even count) and best, in ms.
fn summarize(mut times: Vec<Duration>) -> (f64, f64) {
    times.sort();
    let ms = |d: &Duration| d.as_secs_f64() * 1000.0;
    let n = times.len();
    let median = if n.is_multiple_of(2) {
        (ms(&times[n / 2 - 1]) + ms(&times[n / 2])) / 2.0
    } else {
        ms(&times[n / 2])
    };
    (median, ms(&times[0]))
}

/// GPU wall time per frame (re-recorded every iteration), warm-up excluded.
fn measure_gpu(draw: &dyn Fn(&mut Canvas2D)) -> Res<(f64, f64)> {
    let gpu = gpu_setup()?;
    let mut renderer = new_renderer(&gpu)?;
    let mut prev: Option<VectorScene> = None;
    let mut times = Vec::with_capacity(RUNS);
    for i in 0..WARMUP + RUNS {
        let scene = record(prev.as_ref(), draw)?;
        let cmd = scene
            .clone()
            .into_handle()
            .paint_command(full_rect(), full_rect())
            .ok_or("no vector command")?;
        let elapsed = render_once(&gpu, &mut renderer, &cmd)?;
        if i >= WARMUP {
            times.push(elapsed);
        }
        prev = Some(scene);
    }
    Ok(summarize(times))
}

/// CPU canvas drawing time (only the `draw` calls are timed), warm-up excluded.
fn measure_cpu(draw: &dyn Fn(&mut Canvas2D)) -> (f64, f64) {
    let mut times = Vec::with_capacity(RUNS);
    for i in 0..WARMUP + RUNS {
        let mut c = Canvas2D::new(W as f32, H as f32, 1.0);
        let start = Instant::now();
        draw(&mut c);
        let elapsed = start.elapsed();
        if i >= WARMUP {
            times.push(elapsed);
        }
    }
    summarize(times)
}

/// Runs one timing case: prints the GPU and CPU lines and checks the bound.
fn perf_case(name: &str, draw: &dyn Fn(&mut Canvas2D)) -> Res {
    if cfg!(debug_assertions) {
        eprintln!("SKIPPED (debug build): the timing of {name} needs --release");
        return Ok(());
    }
    let (gm, gb) = measure_gpu(draw)?;
    eprintln!("PERF {name}: median={gm:.2} ms best={gb:.2} ms");
    let (cm, cb) = measure_cpu(draw);
    eprintln!("PERF cpu_{name}: median={cm:.2} ms best={cb:.2} ms");
    if gm > MAX_FRAME_MS {
        return Err(format!("{name}: median {gm:.2} ms exceeds {MAX_FRAME_MS} ms").into());
    }
    Ok(())
}

// ---- scenes (shared by the GPU recording and the CPU canvas) ----

fn draw_blur(sigma: f32) -> impl Fn(&mut Canvas2D) {
    move |c: &mut Canvas2D| {
        c.set_fill(BLUE);
        c.set_filters(vec![CanvasFilter::Blur(sigma)]);
        c.fill(&rect_path(0.0, 0.0, W as f32, H as f32));
        c.set_filters(Vec::new());
    }
}

fn draw_shadows(c: &mut Canvas2D) {
    c.set_fill(RED);
    c.set_shadow(Some(Shadow::new(
        CanvasColor::rgba(0, 0, 0, 128),
        3.0,
        3.0,
        4.0,
    )));
    for row in 0..10 {
        for col in 0..10 {
            let cx = 50.0 + col as f32 * 90.0;
            let cy = 50.0 + row as f32 * 70.0;
            let mut p = Path2D::new();
            p.arc(cx, cy, 12.0, 0.0, std::f32::consts::TAU);
            p.close();
            c.fill(&p);
        }
    }
    c.set_shadow(None);
}

fn draw_blend(c: &mut Canvas2D) {
    c.fill_rect(full_rect(), CanvasColor::rgba(245, 245, 245, 255));
    for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
        let i = i as u32;
        c.set_blend_mode(mode);
        c.set_fill(CanvasColor::rgba(
            (i * 37 % 256) as u8,
            (i * 91 % 256) as u8,
            (i * 53 % 256) as u8,
            180,
        ));
        c.fill(&rect_path(0.0, 0.0, W as f32, H as f32));
    }
    c.set_blend_mode(BlendMode::SrcOver);
}

fn draw_save_layer(c: &mut Canvas2D) {
    c.save_layer(1.0, BlendMode::SrcOver, Vec::new());
    c.set_fill(GREEN);
    c.fill(&rect_path(200.0, 150.0, 400.0, 300.0));
    c.restore();
}

// ---- timing tests (release) ----

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn perf_gpu_blur_sigma2() -> Res {
    let _g = gpu_lock();
    perf_case("blur_sigma2", &draw_blur(2.0))
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn perf_gpu_blur_sigma8() -> Res {
    let _g = gpu_lock();
    perf_case("blur_sigma8", &draw_blur(8.0))
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn perf_gpu_blur_sigma32() -> Res {
    let _g = gpu_lock();
    perf_case("blur_sigma32", &draw_blur(32.0))
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn perf_gpu_shadows_100() -> Res {
    let _g = gpu_lock();
    perf_case("shadows_100", &draw_shadows)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn perf_gpu_blend_24() -> Res {
    let _g = gpu_lock();
    perf_case("blend_24", &draw_blend)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn perf_gpu_save_layer() -> Res {
    let _g = gpu_lock();
    perf_case("save_layer", &draw_save_layer)
}

// ---- behaviour tests (both profiles) ----

/// Renders 3 warm-up frames, then 20 re-recorded frames: the texture pool must
/// not allocate and every frame must redraw the scene.
fn check_pool_reuse(draw: &dyn Fn(&mut Canvas2D)) -> Res {
    let gpu = gpu_setup()?;
    let mut renderer = new_renderer(&gpu)?;
    let mut prev: Option<VectorScene> = None;
    let rect = full_rect();
    let frame = |renderer: &mut OrderedRenderer, prev: &mut Option<VectorScene>| -> Res {
        let scene = record(prev.as_ref(), draw)?;
        let cmd = scene
            .clone()
            .into_handle()
            .paint_command(rect, rect)
            .ok_or("no vector command")?;
        render_once(&gpu, renderer, &cmd)?;
        *prev = Some(scene);
        Ok(())
    };
    for _ in 0..WARMUP {
        frame(&mut renderer, &mut prev)?;
    }
    let before = renderer.vector_effect_stats();
    for _ in 0..20 {
        frame(&mut renderer, &mut prev)?;
    }
    let after = renderer.vector_effect_stats();
    if after.pool_allocations != before.pool_allocations {
        return Err(format!(
            "pool allocated per frame: {} -> {}",
            before.pool_allocations, after.pool_allocations
        )
        .into());
    }
    if after.renders - before.renders != 20 {
        return Err(format!(
            "expected 20 redraws for 20 re-recorded frames, got {}",
            after.renders - before.renders
        )
        .into());
    }
    eprintln!(
        "pool: allocations after warm-up={} free={} renders +{}",
        after.pool_allocations,
        after.pool_free,
        after.renders - before.renders
    );
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn perf_gpu_pool_reuse_blur8() -> Res {
    let _g = gpu_lock();
    check_pool_reuse(&draw_blur(8.0))
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn perf_gpu_pool_reuse_shadows() -> Res {
    let _g = gpu_lock();
    check_pool_reuse(&draw_shadows)
}

/// After one render, identical frames are cache hits with one (present) pass;
/// an integer-pixel translation of the command also does not re-render.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn perf_gpu_idle_no_work() -> Res {
    let _g = gpu_lock();
    let gpu = gpu_setup()?;
    let mut renderer = new_renderer(&gpu)?;
    let draw = draw_blur(8.0);
    let scene = record(None, &draw)?;
    let handle = scene.into_handle();
    let cmd = handle
        .paint_command(full_rect(), full_rect())
        .ok_or("no vector command")?;
    render_once(&gpu, &mut renderer, &cmd)?;
    let base = renderer.vector_effect_stats();

    // Identical command lists are short-circuited by the OrderedRenderer scene
    // cache (`scene_reused`): the vector effect pipeline is not entered,
    // so its counters do not move and no effect pass is encoded.
    for _ in 0..10 {
        render_once(&gpu, &mut renderer, &cmd)?;
        if !renderer.last_frame_stats().scene_reused {
            return Err("identical frame was not reused from the scene cache".into());
        }
    }
    let idle = renderer.vector_effect_stats();
    if idle.renders != base.renders {
        return Err(format!("idle frames re-rendered: {base:?} -> {idle:?}").into());
    }
    if idle.cache_hits != base.cache_hits {
        return Err(format!("identical frames entered the vector path: {idle:?}").into());
    }

    let moved = LayoutRect::new(7.0, 4.0, W as f32, H as f32);
    let cmd_moved = handle
        .paint_command(moved, moved)
        .ok_or("no vector command")?;
    render_once(&gpu, &mut renderer, &cmd_moved)?;
    let shifted = renderer.vector_effect_stats();
    if shifted.renders != idle.renders {
        return Err(
            format!("integer translation re-rendered the scene: {idle:?} -> {shifted:?}").into(),
        );
    }
    if shifted.cache_hits != idle.cache_hits + 1 || shifted.last_passes != 1 {
        return Err(format!("translated frame: {shifted:?}").into());
    }
    eprintln!("idle: {shifted:?}");
    Ok(())
}
