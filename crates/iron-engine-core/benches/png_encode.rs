#![allow(clippy::panic, clippy::indexing_slicing, missing_docs)]
//! size and time of the PNG encoder per level, on window-sized
//! images made from real pixels in the repository:
//!
//! * `ui 1920x1080`: gallery captures tiled
//!   to a full-HD window;
//! * `photo 1920x1080`: the gallery's photographic icon tiled the same way,
//!   made opaque (a capture has no transparency);
//! * `photo+alpha 1024`: the icon as it is (RGBA with transparent corners).
//!
//! Level 0 is the encoder with stored blocks and no filter. Each cell
//! is the median of 5 runs; every output is decoded back and compared.
//!
//! `cargo bench -p iron-engine-core --features image-png --bench png_encode`

use iron_engine_core::image::{decode_png, encode_png_rgba_level, DecodeLimits, RgbaImage};
use iron_engine_core::time::Instant;
use std::time::Duration;

const RUNS: usize = 5;

fn load(relative: &str) -> RgbaImage {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    decode_png(&bytes, &DecodeLimits::default()).unwrap_or_else(|e| panic!("{relative}: {e}"))
}

/// Tiles `sources` (one after the other, left to right, top to bottom) into
/// a `w` x `h` image.
fn tile(sources: &[RgbaImage], w: u32, h: u32, opaque: bool) -> Vec<u8> {
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let index = ((y / 832) * 2 + x / 1282) as usize % sources.len();
            let src = &sources[index];
            let (sx, sy) = (x % src.width, y % src.height);
            let at = ((sy * src.width + sx) * 4) as usize;
            let to = ((y * w + x) * 4) as usize;
            out[to..to + 4].copy_from_slice(&src.pixels[at..at + 4]);
            if opaque {
                out[to + 3] = 255;
            }
        }
    }
    out
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

fn main() {
    let ui = [
        load("../../docs/revisao-9/galeria-nova/galeria-home.png"),
        load("../../docs/revisao-9/galeria-nova/galeria-charts_r9.png"),
        load("../../docs/revisao-9/galeria-nova/galeria-buttons.png"),
        load("../../docs/revisao-9/galeria-nova/galeria-data_r9.png"),
    ];
    let icon = load("../../examples/iron-gallery/assets/iron-gallery.png");
    let samples = [
        ("ui 1920x1080", 1920, 1080, tile(&ui, 1920, 1080, true)),
        (
            "photo 1920x1080",
            1920,
            1080,
            tile(std::slice::from_ref(&icon), 1920, 1080, true),
        ),
        ("photo+alpha 1024", 1024, 1024, icon.pixels.clone()),
    ];
    println!(
        "{:<18} {:>5} {:>12} {:>8} {:>11}",
        "image", "level", "bytes", "ratio", "encode ms"
    );
    for (name, w, h, rgba) in &samples {
        for level in [0u8, 1, 3, 6, 9] {
            let mut times = Vec::with_capacity(RUNS);
            let mut size = 0;
            for _ in 0..RUNS {
                let started = Instant::now();
                let png = encode_png_rgba_level(*w, *h, rgba, level).unwrap_or_default();
                times.push(started.elapsed());
                size = png.len();
                let back = decode_png(&png, &DecodeLimits::default());
                assert!(
                    back.is_ok_and(|b| b.pixels == *rgba),
                    "{name} level {level}: the PNG does not decode to the same pixels"
                );
            }
            println!(
                "{:<18} {:>5} {:>12} {:>7.1}% {:>11.1}",
                name,
                level,
                size,
                size as f64 * 100.0 / rgba.len() as f64,
                median(times).as_secs_f64() * 1000.0
            );
        }
    }
}
