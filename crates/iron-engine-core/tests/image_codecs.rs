//! BMP decoding, the decode cache and the gallery's bundled image
//! assets (generated here, reproducibly, with the `png` dev-dependency's
//! encoder; set `IRON_WRITE_ASSETS=1` to rewrite them).
#![allow(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::chunks_exact_to_as_chunks
)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::image::{
    decode, decode_bmp, decode_cache_stats, decode_cached, decode_png, encode_bmp, DecodeLimits,
    ImageError,
};
use std::path::PathBuf;

fn pattern(w: u32, h: u32) -> Vec<u8> {
    (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            [
                (x * 255 / w) as u8,
                (y * 255 / h) as u8,
                ((x ^ y) * 9) as u8,
                (40 + (x + y) * 3).min(255) as u8,
            ]
        })
        .collect()
}

#[test]
fn bmp_24_and_32_bit_bottom_up_and_top_down() {
    let (w, h) = (7, 5);
    let rgba = pattern(w, h);
    // 32-bit with alpha (BI_BITFIELDS), bottom-up.
    let bmp32 = encode_bmp(w, h, &rgba, true);
    assert_eq!(
        decode_bmp(&bmp32, &DecodeLimits::default()).unwrap().pixels,
        rgba
    );
    // 24-bit (rows padded to 4 bytes: 7 * 3 = 21 → 24), opaque.
    let opaque: Vec<u8> = rgba
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2], 255])
        .collect();
    let bmp24 = encode_bmp(w, h, &opaque, false);
    assert_eq!(
        decode_bmp(&bmp24, &DecodeLimits::default()).unwrap().pixels,
        opaque
    );
    // Top-down: negative height and rows stored first-to-last.
    let mut top_down = bmp24.clone();
    top_down[22..26].copy_from_slice(&(-(h as i32)).to_le_bytes());
    let offset = 54;
    let stride = 24;
    let rows: Vec<Vec<u8>> = bmp24[offset..].chunks(stride).map(<[u8]>::to_vec).collect();
    for (i, row) in rows.iter().rev().enumerate() {
        top_down[offset + i * stride..offset + (i + 1) * stride].copy_from_slice(row);
    }
    assert_eq!(
        decode_bmp(&top_down, &DecodeLimits::default())
            .unwrap()
            .pixels,
        opaque
    );
    // 32-bit BI_RGB whose alpha bytes are all zero is opaque.
    let mut rgb32 = encode_bmp(w, h, &opaque, true);
    rgb32[30..34].copy_from_slice(&0u32.to_le_bytes());
    for px in rgb32[70..].chunks_exact_mut(4) {
        px[3] = 0;
    }
    let decoded = decode_bmp(&rgb32, &DecodeLimits::default()).unwrap();
    assert!(decoded.pixels.chunks_exact(4).all(|p| p[3] == 255));
}

#[test]
fn bmp_errors_are_typed() {
    let bmp = encode_bmp(4, 4, &pattern(4, 4), false);
    assert_eq!(
        decode_bmp(&bmp[..40], &DecodeLimits::default()),
        Err(ImageError::Truncated)
    );
    assert_eq!(
        decode_bmp(&bmp[..60], &DecodeLimits::default()),
        Err(ImageError::Truncated)
    );
    let mut eight = bmp.clone();
    eight[28] = 8;
    assert_eq!(
        decode_bmp(&eight, &DecodeLimits::default()),
        Err(ImageError::Unsupported("BMP bit depth"))
    );
    let mut rle = bmp.clone();
    rle[30] = 1;
    assert_eq!(
        decode_bmp(&rle, &DecodeLimits::default()),
        Err(ImageError::Unsupported("BMP compression"))
    );
    assert_eq!(
        decode_bmp(b"PNG", &DecodeLimits::default()),
        Err(ImageError::BadSignature)
    );
    let tiny = DecodeLimits {
        max_width: 2,
        max_height: 2,
        max_pixels: 4,
    };
    assert_eq!(decode_bmp(&bmp, &tiny), Err(ImageError::TooLarge));
    // Random corruption never panics.
    let mut seed = 7u32;
    for _ in 0..500 {
        let mut copy = bmp.clone();
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let at = seed as usize % copy.len();
        copy[at] = (seed >> 24) as u8;
        let _ = decode(&copy, &DecodeLimits::default());
    }
}

#[test]
fn decode_cached_decodes_each_content_once() {
    let png = encode_png(&pattern(9, 9), 9, 9);
    let before = decode_cache_stats();
    let a = decode_cached(&png).unwrap();
    let b = decode_cached(&png.clone()).unwrap();
    let after = decode_cache_stats();
    assert_eq!(after.decodes - before.decodes, 1, "one real decode");
    assert!(after.hits > before.hits);
    assert!(
        std::sync::Arc::ptr_eq(&a.pixels, &b.pixels),
        "same pixels shared"
    );
    assert_eq!((a.width, a.height), (9, 9));
}

fn encode_png(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::High);
        let mut writer = e.write_header().unwrap();
        writer.write_image_data(rgba).unwrap();
    }
    out
}

fn encode_palette_png() -> Vec<u8> {
    // 48x48, 4-bit palette of 16 hues with transparent corners (tRNS).
    let (w, h) = (48u32, 48u32);
    let mut palette = Vec::new();
    for i in 0..16u32 {
        palette.extend_from_slice(&[(i * 16) as u8, (255 - i * 12) as u8, (64 + i * 10) as u8]);
    }
    let mut trns = vec![255u8; 16];
    trns[0] = 0;
    let mut data = Vec::new();
    for y in 0..h {
        let mut row = Vec::new();
        for x in (0..w).step_by(2) {
            let index = |x: u32| {
                let (dx, dy) = (x as i32 - 24, y as i32 - 24);
                if dx * dx + dy * dy > 23 * 23 {
                    0u8
                } else {
                    1 + ((x / 4 + y / 4) % 15) as u8
                }
            };
            row.push(index(x) << 4 | index(x + 1));
        }
        data.extend_from_slice(&row);
    }
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Indexed);
        e.set_depth(png::BitDepth::Four);
        e.set_palette(palette);
        e.set_trns(trns);
        e.set_compression(png::Compression::High);
        let mut writer = e.write_header().unwrap();
        writer.write_image_data(&data).unwrap();
    }
    out
}

fn gradient_rgba() -> (u32, u32, Vec<u8>) {
    // 96x64 sunset gradient with a soft circular alpha falloff.
    let (w, h) = (96u32, 64u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let t = y as f32 / (h - 1) as f32;
            let r = (255.0 * (1.0 - 0.3 * t)) as u8;
            let g = (120.0 + 100.0 * (x as f32 / w as f32) * (1.0 - t)) as u8;
            let b = (80.0 + 150.0 * t) as u8;
            let (dx, dy) = (x as f32 - 48.0, y as f32 - 32.0);
            let d = (dx * dx / (48.0 * 48.0) + dy * dy / (32.0 * 32.0)).sqrt();
            let a = ((1.15 - d) * 4.0).clamp(0.0, 1.0);
            px.extend_from_slice(&[r, g, b, (a * 255.0) as u8]);
        }
    }
    (w, h, px)
}

fn photo_rgb() -> (u32, u32, Vec<u8>) {
    // 64x48 "landscape": sky, sun, hills (opaque, 24-bit BMP).
    let (w, h) = (64u32, 48u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let hill = 30.0 + 6.0 * ((x as f32) * 0.15).sin();
            let (dx, dy) = (x as f32 - 46.0, y as f32 - 12.0);
            let c = if dx * dx + dy * dy < 36.0 {
                [255, 214, 90]
            } else if (y as f32) > hill {
                [40, (110 + y) as u8, 60]
            } else {
                [(90 + y * 2) as u8, (150 + y) as u8, 235]
            };
            px.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    (w, h, px)
}

fn assets() -> Vec<(&'static str, Vec<u8>)> {
    let (gw, gh, gradient) = gradient_rgba();
    let (pw, ph, photo) = photo_rgb();
    let badge = pattern(32, 32);
    vec![
        ("gradient.png", encode_png(&gradient, gw, gh)),
        ("palette.png", encode_palette_png()),
        ("photo.bmp", encode_bmp(pw, ph, &photo, false)),
        ("badge.bmp", encode_bmp(32, 32, &badge, true)),
    ]
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes repository files; wasm32 has no file system"
)]
fn gallery_assets_are_reproducible_and_decode() {
    let dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/iron-gallery/assets/images");
    for (name, bytes) in assets() {
        let path = dir.join(name);
        if std::env::var_os("IRON_WRITE_ASSETS").is_some() {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, &bytes).unwrap();
        }
        let committed = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(committed, bytes, "{name} differs from its generator");
        let image = decode(&committed, &DecodeLimits::default()).unwrap();
        assert!(image.width > 0 && image.height > 0);
    }
}

/// Release-mode timing of a 2048x2048 RGBA PNG (compressed by `png`):
/// `cargo test -p iron-engine-core --features image-png --release --test image_codecs -- --ignored --nocapture`.
#[test]
#[ignore = "measurement: run with --release -- --ignored --nocapture"]
fn decode_time_2048_png() {
    let (w, h) = (2048u32, 2048u32);
    let rgba: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            [(x / 8) as u8, (y / 8) as u8, ((x * y) >> 10) as u8, 255]
        })
        .collect();
    let png = encode_png(&rgba, w, h);
    let start = iron_engine_core::time::Instant::now();
    let runs = 5;
    for _ in 0..runs {
        let image = decode_png(&png, &DecodeLimits::default()).unwrap();
        assert_eq!(image.pixels.len(), rgba.len());
    }
    let ours = start.elapsed() / runs;
    let start = iron_engine_core::time::Instant::now();
    for _ in 0..runs {
        let mut d = png::Decoder::new(std::io::Cursor::new(&png))
            .read_info()
            .unwrap();
        let mut buf = vec![0; d.output_buffer_size().unwrap()];
        d.next_frame(&mut buf).unwrap();
    }
    let reference = start.elapsed() / runs;
    println!(
        "2048x2048 RGBA PNG ({} KiB): iron-engine-core {:.1} ms, png crate {:.1} ms",
        png.len() / 1024,
        ours.as_secs_f64() * 1e3,
        reference.as_secs_f64() * 1e3
    );
}
