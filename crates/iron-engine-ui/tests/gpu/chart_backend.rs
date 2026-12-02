//! Charts on the GPU backend. Each chart is painted twice (CPU and
//! GPU) in the same rectangle: the GPU emits `PaintCommand::Vector` (recorded scene),
//! the CPU emits `PaintCommand::ExternalTexture` (rasterized texture). The two
//! lists are drawn by the `OrderedRenderer` and compared per pixel. The
//! animated entry on the GPU rasterizes once and does not resend geometry.
#![cfg(feature = "charts")]
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use crate::support::charts::frame;
use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use support::*;

use iron_engine_ui::charts::{EntryStyle, Md3Chart, Md3Heatmap, Md3Histogram, Series};
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    CanvasBackend, GpuMemoryTracker, OrderedFrame, OrderedRenderer, PaintCommand,
};
use std::{collections::HashSet, time::Duration};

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
        label: Some("charts output"),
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
            label: Some("charts pixels"),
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

const W: u32 = 320;
const H: u32 = 200;

fn fail(msg: impl Into<String>) -> Box<dyn std::error::Error> {
    let text: String = msg.into();
    text.into()
}

fn check(cond: bool, msg: impl Into<String>) -> Res {
    if cond {
        Ok(())
    } else {
        Err(fail(msg))
    }
}

fn renderer(gpu: &Gpu) -> Res<OrderedRenderer> {
    Ok(OrderedRenderer::new_with_memory(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [gpu.output.width(), gpu.output.height()],
        64 * 1024 * 1024,
        GpuMemoryTracker::new(),
    )?)
}

/// (`Vector` commands, `ExternalTexture` commands), counted over the whole frame.
fn census(cmds: &[PaintCommand]) -> (usize, usize) {
    cmds.iter().fold((0, 0), |(v, t), c| match c {
        PaintCommand::Vector { .. } => (v + 1, t),
        PaintCommand::ExternalTexture { .. } => (v, t + 1),
        PaintCommand::Transform { commands, .. } => {
            let (cv, ct) = census(commands);
            (v + cv, t + ct)
        }
        _ => (v, t),
    })
}

/// Transform of each `Vector` of the frame (as text, for comparison).
fn vector_transforms(cmds: &[PaintCommand], out: &mut Vec<String>) {
    for c in cmds {
        match c {
            PaintCommand::Vector { transform, .. } => out.push(format!("{transform:?}")),
            PaintCommand::Transform { commands, .. } => vector_transforms(commands, out),
            _ => {}
        }
    }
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

/// Tolerance: mean <= 3.0 and at most `painted / 50 + 16` pixels with
/// difference above 128. The diff is always printed.
fn compare(name: &str, gpu_px: &[u8], cpu_px: &[u8]) -> Res {
    let d = diff(gpu_px, cpu_px);
    eprintln!("{name}: {d:?}");
    check(
        d.painted > 0,
        format!("{name}: CPU reference painted nothing"),
    )?;
    check(
        d.mean <= 3.0 && d.over128 <= d.painted / 50 + 16,
        format!("{name}: GPU and CPU differ: {d:?}"),
    )
}

/// Draws the two lists on fresh targets and checks that the GPU used the scene.
fn render_pair(
    g: &Gpu,
    gpu_cmds: &[PaintCommand],
    cpu_cmds: &[PaintCommand],
) -> Res<(Vec<u8>, Vec<u8>)> {
    let mut r = renderer(g)?;
    let gpu_px = g.draw(&mut r, gpu_cmds)?;
    let stats = r.last_frame_stats();
    check(
        stats.vector_commands >= 1,
        format!("GPU frame drew no vector command: {stats:?}"),
    )?;
    let mut r = renderer(g)?;
    let cpu_px = g.draw(&mut r, cpu_cmds)?;
    Ok((gpu_px, cpu_px))
}

fn labels() -> Vec<String> {
    vec!["a".into(), "b".into(), "c".into()]
}

fn hist_values() -> Vec<f64> {
    (0..500).map(|i| f64::from((i * 37) % 101) / 10.0).collect()
}

fn heat_cols() -> Vec<String> {
    vec!["Seg".into(), "Ter".into(), "Qua".into()]
}

fn heat_rows() -> Vec<String> {
    vec!["08h".into(), "09h".into()]
}

fn heat_values() -> Vec<Vec<f64>> {
    vec![vec![1.0, 4.0, 3.0], vec![2.0, 5.0, 6.0]]
}

/// Same chart with each backend; the entry is settled (no animation).
fn parity<C: Widget>(name: &str, make: impl Fn(CanvasBackend) -> C) -> Res {
    let _lock = gpu_lock();
    let g = gpu([W, H])?;
    let rect = LayoutRect::new(0.0, 0.0, W as f32, H as f32);
    let theme = ThemeManager::default();

    let mut on_gpu = make(CanvasBackend::Gpu);
    std_layout(&mut on_gpu, 320.0)?;
    let gpu_cmds = frame(&on_gpu, rect, &theme);
    let (vectors, textures) = census(&gpu_cmds);
    check(
        vectors >= 1 && textures == 0,
        format!("{name}: GPU frame with {vectors} Vector and {textures} ExternalTexture"),
    )?;

    let mut on_cpu = make(CanvasBackend::Cpu);
    std_layout(&mut on_cpu, 320.0)?;
    let cpu_cmds = frame(&on_cpu, rect, &theme);
    let (vectors, textures) = census(&cpu_cmds);
    check(
        textures >= 1 && vectors == 0,
        format!("{name}: CPU frame with {vectors} Vector and {textures} ExternalTexture"),
    )?;

    let (gpu_px, cpu_px) = render_pair(&g, &gpu_cmds, &cpu_cmds)?;
    compare(name, &gpu_px, &cpu_px)
}

#[test]
fn chart_kinds_match_between_cpu_and_gpu() -> Res {
    parity("line", |b| {
        Md3Chart::line(vec![
            Series::from_values("Receita", &[3.0, 5.0, 4.0, 8.0, 6.0]),
            Series::from_values("Custo", &[2.0, 2.5, 3.0, 3.5, 4.0]),
        ])
        .with_canvas_backend(b)
        .without_entry_animation()
    })?;
    parity("area", |b| {
        Md3Chart::area(vec![Series::from_values(
            "Visitas",
            &[120.0, 180.0, 150.0, 220.0],
        )])
        .with_canvas_backend(b)
        .without_entry_animation()
    })?;
    parity("barras", |b| {
        Md3Chart::bar(
            labels(),
            vec![
                Series::from_values("2025", &[10.0, 20.0, 15.0]),
                Series::from_values("2026", &[12.0, 18.0, 30.0]),
            ],
        )
        .with_canvas_backend(b)
        .without_entry_animation()
    })?;
    parity("scatter", |b| {
        Md3Chart::scatter(vec![Series::new(
            "P",
            (0..10).map(|i| (f64::from(i), f64::from(i * i))).collect(),
        )])
        .with_canvas_backend(b)
        .without_entry_animation()
    })?;
    parity("pizza", |b| {
        Md3Chart::pie(labels(), &[1.0, 2.0, 3.0])
            .with_canvas_backend(b)
            .without_entry_animation()
    })?;
    parity("histograma", |b| {
        Md3Histogram::histogram("Latency", &hist_values())
            .with_canvas_backend(b)
            .without_entry_animation()
    })?;
    parity("mapa de calor", |b| {
        Md3Heatmap::heatmap(heat_cols(), heat_rows(), heat_values())
            .with_canvas_backend(b)
            .without_entry_animation()
    })
}

#[test]
fn fade_entry_on_gpu_rasterizes_once_and_uploads_no_geometry() -> Res {
    let _lock = gpu_lock();
    let g = gpu([W, H])?;
    let mut r = renderer(&g)?;
    let rect = LayoutRect::new(0.0, 0.0, W as f32, H as f32);
    let theme = ThemeManager::default();
    let mut c = Md3Chart::line(vec![Series::from_values("R", &[3.0, 5.0, 4.0, 8.0, 6.0])])
        .with_entry_style(EntryStyle::Fade)
        .with_canvas_backend(CanvasBackend::Gpu);
    std_layout(&mut c, 320.0)?;

    // Step 0 (zero progress) paints nothing, and frames with zero opacity
    // are dropped by the renderer. The first scene drawn may send
    // geometry; the following ones send nothing again.
    let mut steps = 0usize;
    let mut drawn = 0usize;
    loop {
        let cmds = frame(&c, rect, &theme);
        if census(&cmds).0 > 0 {
            g.draw(&mut r, &cmds)?;
            let s = r.last_frame_stats();
            if s.vector_commands >= 1 {
                if drawn > 0 {
                    check(
                        s.vector_uploads == 0,
                        format!("fade passo {steps}: reenviou geometria: {s:?}"),
                    )?;
                }
                drawn += 1;
            }
        }
        steps += 1;
        if !c.tick(FRAME) {
            break;
        }
        check(steps < 600, "the Fade entry does not settle")?;
    }
    check(drawn > 1, format!("fade: only {drawn} vector scenes drawn"))?;
    check(
        c.rasters_built() == 1,
        format!(
            "the Fade entry on the GPU rasterized {} times",
            c.rasters_built()
        ),
    )
}

#[test]
fn bar_entry_on_gpu_emits_vector_with_changing_transform() -> Res {
    let _lock = gpu_lock();
    let g = gpu([W, H])?;
    let mut r = renderer(&g)?;
    let rect = LayoutRect::new(0.0, 0.0, W as f32, H as f32);
    let theme = ThemeManager::default();
    let mut c = Md3Chart::bar(
        labels(),
        vec![
            Series::from_values("2025", &[10.0, 20.0, 15.0]),
            Series::from_values("2026", &[12.0, 18.0, 30.0]),
        ],
    )
    .with_canvas_backend(CanvasBackend::Gpu);
    std_layout(&mut c, 320.0)?;

    let mut transforms = HashSet::new();
    let mut steps = 0usize;
    loop {
        let cmds = frame(&c, rect, &theme);
        // Step 0 (zero progress) paints nothing: only frames with content count.
        let (vectors, textures) = census(&cmds);
        if vectors + textures > 0 {
            check(
                vectors >= 1 && textures == 0,
                format!("barras passo {steps}: {vectors} Vector, {textures} ExternalTexture"),
            )?;
            let mut found = Vec::new();
            vector_transforms(&cmds, &mut found);
            transforms.extend(found);
            g.draw(&mut r, &cmds)?;
        }
        steps += 1;
        if !c.tick(FRAME) {
            break;
        }
        check(steps < 600, "the bars entry does not settle")?;
    }
    check(
        transforms.len() > 1,
        format!(
            "bars: the scene transform did not change ({} value)",
            transforms.len()
        ),
    )?;
    check(
        c.rasters_built() == 1,
        format!("bars on the GPU rasterized {} times", c.rasters_built()),
    )
}
