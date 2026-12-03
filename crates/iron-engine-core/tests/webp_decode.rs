//! The in-house WebP decoder against libwebp.
//!
//! The fixtures in `tests/data/webp` were encoded by libwebp 1.6 through
//! Pillow (`tests/data/webp/generate.py` rewrites them), and each `.png`
//! next to a `.webp` is libwebp's own RGBA decode of it. Lossless files must
//! match bit for bit. Lossy files must match too: VP8 decoding is exactly
//! specified and the YUV to RGB step follows libwebp's integer code, so the
//! tolerance is 0 (measured: 0 on every fixture, and on a 252-file sweep of
//! sizes 1x1 to 250x190, qualities 0 to 100, methods 0/3/6, with and
//! without alpha).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::image::{
    decode, decode_png, decode_webp, detect_format, is_webp, probe_dimensions, webp_dimensions,
    DecodeLimits, ImageError, ImageFormat,
};

#[cfg(not(target_arch = "wasm32"))]
fn data(name: &str) -> Vec<u8> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/webp")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// wasm32 has no file system: the fixtures are embedded in the test.
#[cfg(target_arch = "wasm32")]
fn data(name: &str) -> Vec<u8> {
    iron_wasm_test::embed_dir!("tests/data/webp")
        .iter()
        .find(|(file, _)| *file == name)
        .map(|(_, bytes)| bytes.to_vec())
        .unwrap_or_else(|| panic!("{name}: not embedded"))
}

#[cfg(not(target_arch = "wasm32"))]
fn jpeg_data(name: &str) -> Vec<u8> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/jpeg")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// wasm32 has no file system: the fixtures are embedded in the test.
#[cfg(target_arch = "wasm32")]
fn jpeg_data(name: &str) -> Vec<u8> {
    iron_wasm_test::embed_dir!("tests/data/jpeg")
        .iter()
        .find(|(file, _)| *file == name)
        .map(|(_, bytes)| bytes.to_vec())
        .unwrap_or_else(|| panic!("{name}: not embedded"))
}

/// Largest channel difference against libwebp and the number of differing
/// channel values.
fn compare(name: &str) -> (u8, usize) {
    let webp = data(&format!("{name}.webp"));
    let reference = decode_png(&data(&format!("{name}.png")), &DecodeLimits::default()).unwrap();
    let ours =
        decode_webp(&webp, &DecodeLimits::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(
        (ours.width, ours.height),
        (reference.width, reference.height),
        "{name}"
    );
    assert_eq!(
        webp_dimensions(&webp),
        Some((ours.width, ours.height)),
        "{name}"
    );
    let mut max = 0u8;
    let mut diffs = 0usize;
    for (a, b) in ours.pixels.iter().zip(reference.pixels.iter()) {
        let d = a.abs_diff(*b);
        max = max.max(d);
        diffs += usize::from(d != 0);
    }
    (max, diffs)
}

fn assert_exact(names: &[&str]) {
    let mut failed = Vec::new();
    for name in names {
        let (max, diffs) = compare(name);
        eprintln!("{name}: max {max}, {diffs} values differ");
        if max != 0 {
            failed.push(format!("{name}: max {max}, {diffs} values"));
        }
    }
    assert!(failed.is_empty(), "differences against libwebp: {failed:?}");
}

#[test]
fn lossless_matches_libwebp_bit_for_bit() {
    assert_exact(&[
        "lossless_rgb",
        "lossless_rgba",
        "lossless_m0",
        "lossless_big",
        "lossless_palette2",
        "lossless_palette4",
        "lossless_palette11",
        "lossless_palette200",
        "lossless_1x1",
        "lossless_tall",
    ]);
}

#[test]
fn lossy_matches_libwebp_exactly() {
    assert_exact(&[
        "lossy_q5",
        "lossy_q30",
        "lossy_q75",
        "lossy_q95",
        "lossy_q100",
        "lossy_big",
        "lossy_1x1",
        "lossy_odd",
    ]);
}

#[test]
fn simple_filter_sharpness_and_token_partitions_match_libwebp() {
    // Header rewrites of encoded files (see generate.py / transcode.py):
    // libwebp's encoder, through Pillow, always uses the normal filter
    // without sharpness and a single token partition.
    assert_exact(&[
        "lossy_simple_filter",
        "lossy_simple_sharp",
        "lossy_normal_sharp",
        "lossy_partitions4",
        "lossy_partitions8_simple",
    ]);
}

#[test]
fn lossy_with_alpha_matches_libwebp_exactly() {
    assert_exact(&[
        "lossy_alpha",
        "lossy_alpha_q20",
        "lossy_alpha_big",
        "lossy_alpha_m0",
    ]);
}

#[test]
fn animation_decodes_the_first_frame() {
    assert_exact(&["animated"]);
}

#[test]
fn detection_and_generic_decode() {
    let webp = data("lossy_q75.webp");
    assert!(is_webp(&webp));
    assert_eq!(detect_format(&webp), Some(ImageFormat::WebP));
    let a = decode(&webp, &DecodeLimits::default()).unwrap();
    let b = decode_webp(&webp, &DecodeLimits::default()).unwrap();
    assert_eq!(a, b);
    assert!(!is_webp(b"RIFF\0\0\0\0WAVE"));
}

#[test]
fn limits_are_checked_before_decoding() {
    let tiny = DecodeLimits {
        max_width: 16,
        max_height: 16,
        max_pixels: 256,
    };
    for name in ["lossless_rgba", "lossy_q75", "lossy_alpha", "animated"] {
        let webp = data(&format!("{name}.webp"));
        assert_eq!(
            decode_webp(&webp, &tiny),
            Err(ImageError::TooLarge),
            "{name}"
        );
    }
}

#[test]
fn truncated_files_are_errors() {
    for name in ["lossless_big", "lossy_big", "lossy_alpha_big", "animated"] {
        let webp = data(&format!("{name}.webp"));
        for cut in [0, 5, 12, 20, 30, webp.len() / 2, webp.len() - 1] {
            assert!(
                decode_webp(&webp[..cut], &DecodeLimits::default()).is_err(),
                "{name} cut at {cut}"
            );
        }
    }
}

#[test]
fn probe_dimensions_reads_every_header() {
    let jpeg = jpeg_data("progressive_420.jpg");
    let png = jpeg_data("progressive_420.png");
    assert_eq!(detect_format(&jpeg), Some(ImageFormat::Jpeg));
    assert_eq!(probe_dimensions(&jpeg), Some((37, 29)));
    assert_eq!(probe_dimensions(&png), Some((37, 29)));
    for name in [
        "lossy_q75",
        "lossless_rgba",
        "lossy_alpha",
        "animated",
        "lossless_tall",
    ] {
        let webp = data(&format!("{name}.webp"));
        let img = decode_webp(&webp, &DecodeLimits::default()).unwrap();
        assert_eq!(
            probe_dimensions(&webp),
            Some((img.width, img.height)),
            "{name}"
        );
    }
    assert_eq!(probe_dimensions(b"RIFF"), None);
    assert_eq!(probe_dimensions(&jpeg[..20]), None);
}
