//! Render quality: analytic oracles instead of executor-vs-executor.
//!
//! - premultiplied output, edge coverage applied once (no dark halo).
//! - two-layer gaussian shadows against a numeric convolution oracle.
//! - half-float intermediates keep dark shadow gradients within one
//!   sRGB step of the oracle; 8-bit linear storage does not.
//! - edge coverage compared with the exact covered area per pixel,
//!   computed from `CornerGeometry::distance`.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use iron_engine_ui::render::{
    CornerGeometry, GpuPrimitiveInstance, OrderedFrame, OrderedRenderer, PaintCommand,
    PrimitiveRenderer, RenderFrameParams,
};
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}
impl Gpu {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
        Ok(Self { device, queue })
    }
    fn target(&self, size: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render quality target"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }
    /// Direct PrimitiveRenderer draw into a linear Rgba8Unorm texture.
    fn draw_direct(
        &self,
        size: u32,
        scale: f32,
        clear: wgpu::Color,
        instances: &[GpuPrimitiveInstance],
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let texture = self.target(size, format);
        let mut renderer = PrimitiveRenderer::new(&self.device, format);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        renderer.render(RenderFrameParams {
            device: &self.device,
            queue: &self.queue,
            encoder: &mut encoder,
            view: &texture.create_view(&Default::default()),
            width: size,
            height: size,
            scale_factor: scale,
            clear_color: clear,
            clear: true,
            instances,
        });
        self.queue.submit([encoder.finish()]);
        self.pixels(&texture)
    }
    fn draw_ordered(
        &self,
        renderer: &mut OrderedRenderer,
        output: &wgpu::Texture,
        scale: f32,
        clear: wgpu::Color,
        commands: &[PaintCommand],
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        renderer.render(OrderedFrame {
            device: &self.device,
            queue: &self.queue,
            encoder: &mut encoder,
            output: &output.create_view(&Default::default()),
            size: [output.width(), output.height()],
            scale,
            clear,
            commands,
        })?;
        self.queue.submit([encoder.finish()]);
        self.pixels(output)
    }
    fn pixels(&self, texture: &wgpu::Texture) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let (width, height) = (texture.width(), texture.height());
        let pitch = (width * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render quality readback"),
            size: u64::from(pitch) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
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
        let mut out = Vec::with_capacity((width * height * 4) as usize);
        for row in mapped.chunks_exact(pitch as usize) {
            out.extend_from_slice(&row[..(width * 4) as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(out)
    }
}

fn color(rgb: f64) -> wgpu::Color {
    wgpu::Color {
        r: rgb,
        g: rgb,
        b: rgb,
        a: 1.0,
    }
}

// ---------------------------------------------------------------- coverage

/// Exact covered fraction of physical pixel (px, py) by a circular rounded
/// box given in logical units, by 128x128 supersampling of the CPU distance
/// field (`CornerGeometry::distance`, the crate's geometry oracle). Pixels
/// whose center is over a pixel away from the contour are fully in or out.
fn area_coverage(px: u32, py: u32, scale: f32, bounds: [f32; 4], radius: f32) -> f32 {
    const N: u32 = 128;
    let half = [bounds[2] * 0.5, bounds[3] * 0.5];
    let center = [bounds[0] + half[0], bounds[1] + half[1]];
    let at_center = CornerGeometry::Circular
        .distance(
            [
                (px as f32 + 0.5) / scale - center[0],
                (py as f32 + 0.5) / scale - center[1],
            ],
            half,
            radius,
        )
        .unwrap_or(f32::INFINITY)
        * scale;
    if at_center.abs() > 1.0 {
        return if at_center < 0.0 { 1.0 } else { 0.0 };
    }
    let mut inside = 0u32;
    for sy in 0..N {
        for sx in 0..N {
            let x = (px as f32 + (sx as f32 + 0.5) / N as f32) / scale;
            let y = (py as f32 + (sy as f32 + 0.5) / N as f32) / scale;
            let d = CornerGeometry::Circular
                .distance([x - center[0], y - center[1]], half, radius)
                .unwrap_or(f32::INFINITY);
            if d < 0.0 {
                inside += 1;
            }
        }
    }
    inside as f32 / (N * N) as f32
}

/// The edge pixel lies on a straight (axis-aligned) part of the contour.
fn on_straight_edge(px: u32, py: u32, scale: f32, bounds: [f32; 4], radius: f32) -> bool {
    let x = (px as f32 + 0.5) / scale;
    let y = (py as f32 + 0.5) / scale;
    let margin = 1.5 / scale;
    let inner_x = x > bounds[0] + radius + margin && x < bounds[0] + bounds[2] - radius - margin;
    let inner_y = y > bounds[1] + radius + margin && y < bounds[1] + bounds[3] - radius - margin;
    inner_x || inner_y
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn white_on_white_fractional_edges_have_no_halo() -> TestResult {
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    // Before the coverage fix an edge pixel with coverage 0.5 came out ~0.875 (sRGB 241).
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let shapes: Vec<_> = [CornerGeometry::Circular, CornerGeometry::Continuous]
            .into_iter()
            .enumerate()
            .map(|(i, geometry)| {
                GpuPrimitiveInstance {
                    bounds: [3.3 + 14.0 * i as f32, 4.45, 11.7, 17.15],
                    corner_radii: [5.0; 4],
                    bg_color: [1.0; 4],
                    // Same-colored border must not darken the edge either.
                    border_color: [1.0; 4],
                    notch_data: [0.0, 0.0, 1.0, 0.0],
                    ..Default::default()
                }
                .with_corner_geometry(geometry)
            })
            .collect();
        let image = gpu.draw_direct(64, scale, color(1.0), &shapes)?;
        let darkest = image.iter().copied().min().unwrap_or(0);
        assert_eq!(darkest, 255, "halo at scale {scale}");
    }
    // Same through the ordered executor (half-float scene, present pass).
    let output = gpu.target(64, wgpu::TextureFormat::Rgba8Unorm);
    let mut ordered = OrderedRenderer::new(
        &gpu.device,
        wgpu::TextureFormat::Rgba8Unorm,
        [64, 64],
        8 * 1024 * 1024,
    )?;
    assert_eq!(
        ordered.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba16Float)
    );
    let commands = vec![PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds: [7.3, 9.6, 30.45, 20.2],
            corner_radii: [9.0; 4],
            bg_color: [1.0; 4],
            ..Default::default()
        }],
        text: vec![],
    }];
    let image = gpu.draw_ordered(&mut ordered, &output, 1.5, color(1.0), &commands)?;
    assert_eq!(image.iter().copied().min(), Some(255));
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn edge_coverage_matches_analytic_area_oracle() -> TestResult {
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    let bounds = [4.3, 5.7, 20.45, 13.2];
    let radius = 4.0;
    let mut worst_straight = 0.0f32;
    let mut worst_corner = 0.0f32;
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let shape = GpuPrimitiveInstance {
            bounds,
            corner_radii: [radius; 4],
            bg_color: [1.0; 4],
            ..Default::default()
        }
        .with_corner_geometry(CornerGeometry::Circular);
        let image = gpu.draw_direct(64, scale, color(0.0), &[shape])?;
        let mut total_gpu = 0.0f64;
        for py in 0..64u32 {
            for px in 0..64u32 {
                let value = image[((py * 64 + px) * 4) as usize] as f32 / 255.0;
                total_gpu += f64::from(value);
                let expected = area_coverage(px, py, scale, bounds, radius);
                if expected <= 0.0 && value == 0.0 {
                    continue;
                }
                let error = (value - expected).abs();
                if on_straight_edge(px, py, scale, bounds, radius) {
                    worst_straight = worst_straight.max(error);
                } else {
                    worst_corner = worst_corner.max(error);
                }
            }
        }
        // Integrated coverage equals the analytic area of the rounded box.
        let area = f64::from(bounds[2] * bounds[3])
            - (4.0 - std::f64::consts::PI) * f64::from(radius * radius);
        let physical = area * f64::from(scale * scale);
        let relative = (total_gpu - physical).abs() / physical;
        eprintln!("scale {scale}: area gpu={total_gpu:.2} exact={physical:.2} rel={relative:.5}");
        assert!(relative < 0.005, "area at scale {scale}: {relative}");
    }
    eprintln!("edge coverage error: straight={worst_straight:.4} corner={worst_corner:.4}");
    // Straight edges: the linear ramp is the exact box-filter coverage, so
    // only 8-bit quantization (+ rounding) remains: <= 2 levels.
    assert!(worst_straight <= 2.0 / 255.0, "straight {worst_straight}");
    // Curved parts: a linear ramp over fwidth vs exact area differs by up to
    // 0.125 for a 45-degree tangent (uniform vs triangular CDF), plus
    // curvature and 8-bit rounding. The area check above bounds the average.
    // Before the coverage fix a 0.5-coverage pixel read 0.125 here (coverage cubed).
    assert!(worst_corner <= 0.15, "corner {worst_corner}");
    Ok(())
}

// ----------------------------------------------------------------- shadows

/// Abramowitz-Stegun 7.1.26, |error| <= 1.5e-7 (independent of the shader's
/// 7.1.27 approximation).
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let poly = t
        * (0.254_829_592
            + t * (-0.284_496_736
                + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    let value = 1.0 - poly * (-x * x).exp();
    if x < 0.0 {
        -value
    } else {
        value
    }
}

/// CSS-like shadow layer `[offset_y, blur, spread, opacity]` of a circular
/// rounded box, by exact erf in x and a fine (0.02 dp) numeric integral in y.
fn shadow_oracle(p: [f64; 2], bounds: [f32; 4], radius: f32, layer: [f32; 4]) -> f64 {
    let [offset, blur, spread, opacity] = layer.map(f64::from);
    if opacity <= 0.0 {
        return 0.0;
    }
    let half = [
        f64::from(bounds[2]) * 0.5 + spread,
        f64::from(bounds[3]) * 0.5 + spread,
    ];
    let center = [
        f64::from(bounds[0]) + f64::from(bounds[2]) * 0.5,
        f64::from(bounds[1]) + f64::from(bounds[3]) * 0.5 + offset,
    ];
    let r = (f64::from(radius) + spread).clamp(0.0, half[0].min(half[1]));
    let sigma = blur * 0.5;
    let (x, y) = (p[0] - center[0], p[1] - center[1]);
    let step = 0.02;
    let mut total = 0.0;
    let mut qy = -half[1] + step * 0.5;
    while qy < half[1] {
        // Horizontal half extent of the rounded box at height qy.
        let dy = (qy.abs() - (half[1] - r)).max(0.0);
        let extent = half[0] - r + (r * r - dy * dy).max(0.0).sqrt();
        let gy = (-(y - qy).powi(2) / (2.0 * sigma * sigma)).exp()
            / ((2.0 * std::f64::consts::PI).sqrt() * sigma);
        let gx = 0.5
            * (erf((x + extent) / (std::f64::consts::SQRT_2 * sigma))
                - erf((x - extent) / (std::f64::consts::SQRT_2 * sigma)));
        total += gx * gy * step;
        qy += step;
    }
    total.clamp(0.0, 1.0) * opacity.min(1.0)
}

/// Linear value of a black shadow over `background`, outside the shape.
fn expected_shadow(p: [f64; 2], bounds: [f32; 4], radius: f32, layers: &[[f32; 4]]) -> f64 {
    // Layers combine with OVER: 1 - prod(1 - a_i).
    let mut transparent = 1.0;
    for layer in layers {
        transparent *= 1.0 - shadow_oracle(p, bounds, radius, *layer);
    }
    1.0 - transparent
}

fn outside(px: u32, py: u32, scale: f32, bounds: [f32; 4], radius: f32) -> bool {
    let x = (px as f32 + 0.5) / scale;
    let y = (py as f32 + 0.5) / scale;
    let half = [bounds[2] * 0.5, bounds[3] * 0.5];
    let d = CornerGeometry::Circular
        .distance(
            [x - bounds[0] - half[0], y - bounds[1] - half[1]],
            half,
            radius,
        )
        .unwrap_or(f32::INFINITY);
    d * scale > 1.0
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn shadow_layers_match_gaussian_oracle() -> TestResult {
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    let bounds = [18.25, 14.5, 26.0, 20.0];
    let radius = 6.0;
    let level3 = md3_design::tokens::Elevation::Level3;
    let cases: [(&str, [f32; 4], [f32; 4]); 4] = [
        ("ambient with spread", [4.0, 8.0, 3.0, 0.6], [0.0; 4]),
        ("key only", [0.0; 4], [1.0, 3.0, 0.0, 0.6]),
        ("hard spread", [2.0, 0.0, 2.0, 0.5], [0.0; 4]),
        (
            "MD3 level 3",
            level3.to_shader_params(),
            level3.to_key_shader_params(),
        ),
    ];
    for scale in [1.0f32, 1.5] {
        for (name, ambient, key) in cases {
            let shape = GpuPrimitiveInstance {
                bounds,
                corner_radii: [radius; 4],
                // Transparent surface: only the shadow outside the shape shows.
                bg_color: [0.0; 4],
                shadow_data: ambient,
                shadow_key: key,
                ..Default::default()
            }
            .with_corner_geometry(CornerGeometry::Circular);
            let image = gpu.draw_direct(96, scale, color(1.0), &[shape])?;
            let mut worst = 0.0f64;
            let mut darkest = 1.0f64;
            for py in 0..96u32 {
                for px in 0..96u32 {
                    if !outside(px, py, scale, bounds, radius) {
                        continue;
                    }
                    let p = [
                        (f64::from(px) + 0.5) / f64::from(scale),
                        (f64::from(py) + 0.5) / f64::from(scale),
                    ];
                    let alpha = expected_shadow(p, bounds, radius, &[ambient, key]);
                    let value = f64::from(image[((py * 96 + px) * 4) as usize]) / 255.0;
                    darkest = darkest.min(value);
                    // Hard-edged layers are compared away from their contour.
                    if ambient[1] == 0.0 {
                        let a =
                            shadow_oracle(p, bounds, radius, [ambient[0], 0.4, ambient[2], 1.0]);
                        if a > 0.02 && a < 0.98 {
                            continue;
                        }
                    }
                    worst = worst.max((value - (1.0 - alpha)).abs());
                }
            }
            eprintln!("{name} @ {scale}: worst={worst:.4} darkest={darkest:.3}");
            assert!(darkest < 0.9, "{name}: shadow missing");
            // Shader: 4-sample Wallace integration + A&S 7.1.27 erf. Bound
            // measured, with margin; 8-bit output adds 1/510.
            assert!(worst <= 0.02, "{name} @ {scale}: {worst}");
        }
    }
    Ok(())
}

fn srgb(linear: f64) -> f64 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

/// Max error, in 8-bit sRGB steps, of a large soft shadow over a dark
/// surface rendered through `renderer` into an Rgba8UnormSrgb output.
fn dark_shadow_error(
    gpu: &Gpu,
    renderer: &mut OrderedRenderer,
) -> Result<f64, Box<dyn std::error::Error>> {
    let size = 128u32;
    let background = 0.007f64; // MD3 dark surface #141218 is ~0.007 linear.
    let bounds = [40.0, 40.0, 48.0, 48.0];
    let radius = 12.0;
    let layer = [8.0, 40.0, 6.0, 0.30];
    let output = gpu.target(size, wgpu::TextureFormat::Rgba8UnormSrgb);
    let commands = vec![PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds,
            corner_radii: [radius; 4],
            bg_color: [0.0; 4],
            shadow_data: layer,
            ..Default::default()
        }
        .with_corner_geometry(CornerGeometry::Circular)],
        text: vec![],
    }];
    let image = gpu.draw_ordered(renderer, &output, 1.0, color(background), &commands)?;
    let mut worst = 0.0f64;
    for py in 0..size {
        for px in 0..size {
            if !outside(px, py, 1.0, bounds, radius) {
                continue;
            }
            let p = [f64::from(px) + 0.5, f64::from(py) + 0.5];
            let alpha = shadow_oracle(p, bounds, radius, layer);
            let expected = srgb(background * (1.0 - alpha)) * 255.0;
            let value = f64::from(image[((py * size + px) * 4) as usize]);
            worst = worst.max((value - expected).abs());
        }
    }
    Ok(worst)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn half_float_intermediates_remove_dark_shadow_banding() -> TestResult {
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut high = OrderedRenderer::new(&gpu.device, format, [128, 128], 8 * 1024 * 1024)?;
    assert_eq!(
        high.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba16Float)
    );
    // 6 x 128*128*8 bytes do not fit, 128*128*4 do: the compact format,
    // 8-bit with the sRGB curve (8-bit linear before).
    let mut low = OrderedRenderer::new(&gpu.device, format, [128, 128], 300_000)?;
    assert_eq!(
        low.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba8UnormSrgb)
    );
    let high_error = dark_shadow_error(&gpu, &mut high)?;
    let low_error = dark_shadow_error(&gpu, &mut low)?;
    eprintln!("dark shadow sRGB error: Rgba16Float={high_error:.2} Rgba8UnormSrgb={low_error:.2}");
    // One sRGB step plus rounding: no visible bands.
    assert!(high_error <= 1.5, "half-float banding {high_error}");
    assert!(low_error <= 1.5, "8-bit sRGB banding {low_error}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn half_float_scene_degrades_to_eight_bit_on_resize_over_budget() -> TestResult {
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    // 64x64 half-float fits 6x in 200 kB; 128x128 does not, 8-bit does.
    let mut renderer = OrderedRenderer::new(&gpu.device, format, [64, 64], 200_000)?;
    assert_eq!(
        renderer.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba16Float)
    );
    assert_eq!(renderer.allocated_material_bytes(), 64 * 64 * 8);
    renderer.resize(&gpu.device, [128, 128])?;
    assert_eq!(
        renderer.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba8UnormSrgb)
    );
    assert_eq!(renderer.allocated_material_bytes(), 128 * 128 * 4);
    // Never upgrades back on a later shrink (no oscillation while dragging).
    renderer.resize(&gpu.device, [64, 64])?;
    assert_eq!(
        renderer.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba8UnormSrgb)
    );
    let output = gpu.target(64, format);
    let commands = vec![PaintCommand::Paint {
        primitives: vec![GpuPrimitiveInstance {
            bounds: [8.0, 8.0, 16.0, 16.0],
            bg_color: [1.0, 0.0, 0.0, 1.0],
            ..Default::default()
        }],
        text: vec![],
    }];
    let image = gpu.draw_ordered(&mut renderer, &output, 1.0, color(0.0), &commands)?;
    assert_eq!(
        &image[(16 * 64 + 16) * 4..(16 * 64 + 16) * 4 + 4],
        &[255, 0, 0, 255]
    );
    Ok(())
}

/// A solid border covers its width times the scale in pixels at every
/// scale, like a dashed or dotted one. The solid coverage mixed dp (half the
/// width) with pixels: right at scale 1, but at scale 2 a 1 dp border covered
/// about 1 px instead of 2, with a soft triangular profile.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_solid_border_covers_its_width_at_every_scale() -> TestResult {
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    const SIZE: u32 = 96;
    for scale in [1.0f32, 1.25, 1.5, 2.0, 3.0] {
        for width in [1.0f32, 2.0] {
            let side = SIZE as f32 / scale;
            let border = GpuPrimitiveInstance {
                bounds: [4.0, 4.0, side - 8.0, side - 8.0],
                clip_bounds: [0.0, 0.0, side, side],
                bg_color: [0.0; 4],
                border_color: [1.0, 1.0, 1.0, 1.0],
                notch_data: [-1.0, -1.0, width, 0.0],
                ..Default::default()
            };
            let image = gpu.draw_direct(SIZE, scale, wgpu::Color::BLACK, &[border])?;
            // Coverage across the left edge, on the middle row.
            let row = (SIZE / 2) as usize;
            let covered: f32 = (0..(SIZE / 2) as usize)
                .map(|x| f32::from(image[(row * SIZE as usize + x) * 4]) / 255.0)
                .sum();
            let expected = width * scale;
            assert!(
                (covered - expected).abs() < 0.15,
                "scale {scale}, {width} dp: {covered:.2} px covered, {expected:.2} expected"
            );
        }
    }
    Ok(())
}

/// With `IntermediatePrecision::High` the intermediates stay
/// half-float at sizes the budget would not fit, and on a resize to a larger
/// viewport; the budget grows to six half-float scenes.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn high_precision_keeps_half_float_beyond_the_budget() -> TestResult {
    use iron_engine_ui::render::{GpuMemoryTracker, IntermediatePrecision};
    let _gpu = gpu_lock();
    let gpu = Gpu::new()?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = OrderedRenderer::new_with_precision(
        &gpu.device,
        format,
        [128, 128],
        300_000,
        GpuMemoryTracker::default(),
        IntermediatePrecision::High,
    )?;
    assert_eq!(
        renderer.intermediate_precision(),
        IntermediatePrecision::High
    );
    assert_eq!(
        renderer.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba16Float)
    );
    renderer.resize(&gpu.device, [256, 256])?;
    assert_eq!(
        renderer.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba16Float)
    );
    assert_eq!(renderer.allocated_material_bytes(), 256 * 256 * 8);
    // The default stays compact there.
    let compact = OrderedRenderer::new(&gpu.device, format, [128, 128], 300_000)?;
    assert_eq!(
        compact.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba8UnormSrgb)
    );
    Ok(())
}
