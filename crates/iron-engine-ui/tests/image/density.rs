//! `Md3Image` picks the candidate of an `ImageSet` that fits the
//! screen density (HTML `srcset`). A scale change (window moved to another
//! monitor) picks again, releases the old texture and decodes the new
//! candidate once; at rest nothing is chosen, decoded or uploaded again. On a
//! real wgpu device the drawn pixels prove which candidate was shown.
#![cfg(feature = "image-png")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Test code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support::gpu::{block_on, gpu_lock, pixel};
use crate::support::image::serial;

use iron_engine_ui::css::values::{set_frame_scale_factor, CssContext};
use iron_engine_ui::image::{decode_cache_stats, encode_png_rgba};
use iron_engine_ui::layout::{LayoutEngine, LayoutRect};
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::{OrderedFrame, OrderedRenderer, PaintCommand};
use iron_engine_ui::widgets::{shared_image_textures, ImageSet};
use std::time::Duration;

/// A solid `w` x `h` PNG (small: decoded inline on the first visible paint).
fn solid_png(w: u32, h: u32, rgba: [u8; 4]) -> ImageSource {
    let pixels: Vec<u8> = (0..w * h).flat_map(|_| rgba).collect();
    ImageSource::png(encode_png_rgba(w, h, &pixels).unwrap())
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

/// 1x = red 8 x 8 px, 2x = green 16 x 16 px (both 8 x 8 dp).
fn red_green(seed: u8) -> ImageSet {
    // `seed` keeps each test's content (and decode-cache entry) distinct.
    let tint = |c: [u8; 4]| [c[0], c[1], seed, c[3]];
    ImageSet::new()
        .with_density(1.0, solid_png(8, 8, tint(RED)))
        .with_density(2.0, solid_png(16, 16, tint(GREEN)))
}

/// Layout at `scale` (window 400 x 300 dp), like a host frame.
fn lay_out(image: &mut Md3Image, scale: f32) -> LayoutRect {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(400.0, 300.0).with_scale_factor(scale);
    let node = image.layout(&mut engine, &ctx);
    engine.compute_layout(node, 400.0, 300.0).unwrap();
    engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .unwrap()
}

/// Paint at `scale`: render + ordered paint of the base layer.
fn paint(image: &Md3Image, rect: LayoutRect, scale: f32) -> Vec<PaintCommand> {
    set_frame_scale_factor(scale);
    let theme = ThemeManager::default();
    let mut prims = Vec::new();
    image.render(rect, rect, &theme, &mut prims);
    let mut out = Vec::new();
    image.ordered_paint(rect, rect, &theme, &prims, &[], false, &mut out);
    out
}

fn frame(image: &mut Md3Image, scale: f32) -> (LayoutRect, Vec<PaintCommand>) {
    let rect = lay_out(image, scale);
    let commands = paint(image, rect, scale);
    (rect, commands)
}

fn drawn_rect(commands: &[PaintCommand]) -> Option<LayoutRect> {
    commands.iter().find_map(|c| match c {
        PaintCommand::ExternalTexture { rect, .. } => Some(*rect),
        _ => None,
    })
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "written for the native load path, where the paint starts the decode; on wasm32 the load runs in tick"
)]
fn a_scale_change_repicks_releases_the_old_texture_and_rest_does_no_work() {
    let _serial = serial();
    let textures = shared_image_textures();
    let mut image = Md3Image::with_sources(red_green(11));
    let decodes = decode_cache_stats().decodes;
    let (rect, commands) = frame(&mut image, 1.0);
    // Natural size in dp: 8 px at 1x = 8 dp.
    assert_eq!((rect.width, rect.height), (8.0, 8.0));
    assert_eq!(image.chosen_source(), Some(0));
    assert_eq!(image.texture().and_then(|t| t.size()), Some((8, 8)));
    assert_eq!(drawn_rect(&commands), Some(rect));
    assert_eq!(decode_cache_stats().decodes, decodes + 1);
    assert_eq!(shared_image_textures(), textures + 1);

    // At rest: no new choice, decode or texture; tick stays false.
    let picks = iron_engine_ui::widgets::image::image_source_picks();
    let first = image.texture();
    for _ in 0..30 {
        frame(&mut image, 1.0);
        assert!(!image.tick(1.0 / 60.0));
    }
    assert_eq!(iron_engine_ui::widgets::image::image_source_picks(), picks);
    assert_eq!(decode_cache_stats().decodes, decodes + 1);
    assert_eq!(image.texture(), first);

    // The window moves to a 2x monitor: the layout picks 2x and releases 1x.
    let rect = lay_out(&mut image, 2.0);
    assert_eq!(image.chosen_source(), Some(1));
    assert_eq!(image.source_density(), 2.0);
    assert_eq!(
        (rect.width, rect.height),
        (8.0, 8.0),
        "16 px at 2x = 8 dp: same box"
    );
    assert_eq!(shared_image_textures(), textures, "old texture released");
    let commands = paint(&image, rect, 2.0);
    assert_eq!(image.texture().and_then(|t| t.size()), Some((16, 16)));
    assert_eq!(drawn_rect(&commands), Some(rect), "drawn at its dp size");
    assert_eq!(decode_cache_stats().decodes, decodes + 2);
    assert_eq!(shared_image_textures(), textures + 1);

    // Rest at 2x: nothing more.
    let picks = iron_engine_ui::widgets::image::image_source_picks();
    for _ in 0..30 {
        frame(&mut image, 2.0);
        assert!(!image.tick(1.0 / 60.0));
    }
    assert_eq!(iron_engine_ui::widgets::image::image_source_picks(), picks);
    assert_eq!(decode_cache_stats().decodes, decodes + 2);

    // Fractional 1.25x still needs the 2x candidate; back at 1x, 1x again.
    frame(&mut image, 1.25);
    assert_eq!(image.chosen_source(), Some(1));
    frame(&mut image, 1.0);
    assert_eq!(image.chosen_source(), Some(0));
    assert_eq!(image.texture().and_then(|t| t.size()), Some((8, 8)));
    assert_eq!(shared_image_textures(), textures + 1);
    drop(image);
    assert_eq!(shared_image_textures(), textures, "drop releases");
    set_frame_scale_factor(1.0);
}

#[test]
fn width_descriptors_follow_the_box_width() {
    let _serial = serial();
    // 200 px and 400 px wide candidates in a 100 dp box: 2x and 4x.
    let set = ImageSet::new()
        .with_width(200, solid_png(200, 100, [1, 2, 3, 255]))
        .with_width(400, solid_png(400, 200, [4, 5, 6, 255]));
    let mut image = Md3Image::with_sources(set).with_size(100.0, 50.0);
    frame(&mut image, 1.0);
    assert_eq!(image.chosen_source(), Some(0));
    assert_eq!(image.source_density(), 2.0);
    frame(&mut image, 3.0);
    assert_eq!(image.chosen_source(), Some(1));
    assert_eq!(image.source_density(), 4.0);
    set_frame_scale_factor(1.0);
}

// ------------------------------------------------------------------ GPU

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn gpu() -> Result<Gpu, Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    Ok(Gpu { device, queue })
}

impl Gpu {
    /// Draws `commands` at `scale` into a `size` x `size` px target and reads it back.
    fn draw(
        &self,
        commands: &[PaintCommand],
        size: u32,
        scale: f32,
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let output = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("density output"),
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
        });
        let mut renderer =
            OrderedRenderer::new(&self.device, format, [size, size], 64 * 1024 * 1024)?;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        renderer.render(OrderedFrame {
            device: &self.device,
            queue: &self.queue,
            encoder: &mut encoder,
            output: &output.create_view(&Default::default()),
            size: [size, size],
            scale,
            clear: wgpu::Color::BLACK,
            commands,
        })?;
        self.queue.submit([encoder.finish()]);
        let pitch = (size * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("density pixels"),
            size: u64::from(pitch) * u64::from(size),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(size),
                },
            },
            wgpu::Extent3d {
                width: size,
                height: size,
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
        let mut pixels = Vec::with_capacity((size * size * 4) as usize);
        for row in mapped.chunks(pitch as usize) {
            pixels.extend_from_slice(&row[..(size * 4) as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(pixels)
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn the_gpu_draws_the_1x_candidate_at_scale_1_and_the_2x_at_scale_2(
) -> Result<(), Box<dyn std::error::Error>> {
    let _serial = serial();
    let _gpu = gpu_lock();
    let gpu = gpu()?;
    // 1x = red, 2x = green; a 16 x 16 dp box placed at (4, 4) dp.
    let set = ImageSet::new()
        .with_density(1.0, solid_png(16, 16, RED))
        .with_density(2.0, solid_png(32, 32, GREEN));
    let mut image = Md3Image::with_sources(set).with_size(16.0, 16.0);
    for (scale, want, label) in [(1.0, RED, "1x"), (2.0, GREEN, "2x"), (1.0, RED, "1x again")] {
        let rect = lay_out(&mut image, scale);
        let rect = LayoutRect::new(4.0, 4.0, rect.width, rect.height);
        let commands = paint(&image, rect, scale);
        assert!(drawn_rect(&commands).is_some(), "{label}: texture drawn");
        let size = (24.0 * scale) as u32;
        let pixels = gpu.draw(&commands, size, scale)?;
        // Center of the box (12 dp) and outside it (1 dp, the black clear).
        let at = |dp: f32| (dp * scale) as u32;
        let inside = pixel(&pixels, size, at(12.0), at(12.0));
        let outside = pixel(&pixels, size, at(1.0), at(1.0));
        let close = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 8);
        assert!(
            close(inside, want),
            "{label}: drew {inside:?}, want {want:?}"
        );
        assert!(
            close(outside, [0, 0, 0, 255]),
            "{label}: background {outside:?}"
        );
        // The last box pixel at the device resolution is still the image.
        let edge = pixel(&pixels, size, at(20.0) - 1, at(20.0) - 1);
        assert!(close(edge, want), "{label}: edge {edge:?}");
    }
    set_frame_scale_factor(1.0);
    Ok(())
}
