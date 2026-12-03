//! E4a: the in-house JPEG decoder against libjpeg.
//!
//! The fixtures in `tests/data/jpeg` were written by Pillow (libjpeg) from
//! one synthetic picture (gradients, a sine pattern and a yellow disc,
//! 37 x 29, odd on purpose so partial MCUs are exercised), and each `.png`
//! next to a `.jpg` is libjpeg's own decode of it. Two decoders may differ
//! by rounding in the IDCT and the chroma upsampling, so the comparison has
//! a small tolerance. Measured: mean under 0.2 levels, never more than 3
//! levels on any channel; the test allows a mean of 0.5 and 4 levels.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::image::{decode, decode_jpeg, decode_png, is_jpeg, DecodeLimits, ImageError};

#[cfg(not(target_arch = "wasm32"))]
fn data(name: &str) -> Vec<u8> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/jpeg")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// wasm32 has no file system: the fixtures are embedded in the test.
#[cfg(target_arch = "wasm32")]
fn data(name: &str) -> Vec<u8> {
    iron_wasm_test::embed_dir!("tests/data/jpeg")
        .iter()
        .find(|(file, _)| *file == name)
        .map(|(_, bytes)| bytes.to_vec())
        .unwrap_or_else(|| panic!("{name}: not embedded"))
}

/// Mean and largest absolute difference over the RGB channels.
fn compare(name: &str) -> (f64, u8) {
    let jpg = data(&format!("{name}.jpg"));
    let reference = decode_png(&data(&format!("{name}.png")), &DecodeLimits::default()).unwrap();
    let ours = decode_jpeg(&jpg, &DecodeLimits::default()).unwrap();
    assert_eq!(
        (ours.width, ours.height),
        (reference.width, reference.height),
        "{name}"
    );
    let mut sum = 0u64;
    let mut max = 0u8;
    let mut n = 0u64;
    for (a, b) in ours
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reference.pixels.as_chunks::<4>().0.iter())
    {
        assert_eq!(a[3], 255, "{name}: JPEG is opaque");
        for c in 0..3 {
            let d = a[c].abs_diff(b[c]);
            sum += u64::from(d);
            max = max.max(d);
            n += 1;
        }
    }
    (sum as f64 / n as f64, max)
}

fn assert_close(name: &str, max_allowed: u8) {
    let (mean, max) = compare(name);
    eprintln!("{name}: mean {mean:.3}, max {max}");
    assert!(mean < 0.5, "{name}: mean difference {mean:.3}");
    assert!(max <= max_allowed, "{name}: largest difference {max}");
}

#[test]
fn baseline_444_matches_libjpeg() {
    // No subsampling: only IDCT rounding separates the two decoders.
    assert_close("baseline_444", 4);
}

#[test]
fn baseline_420_and_422_match_libjpeg() {
    assert_close("baseline_420", 4);
    assert_close("baseline_422", 4);
}

#[test]
fn grayscale_matches_libjpeg() {
    assert_close("gray", 4);
    let img = decode_jpeg(&data("gray.jpg"), &DecodeLimits::default()).unwrap();
    assert!(img
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| p[0] == p[1] && p[1] == p[2]));
}

#[test]
fn progressive_matches_libjpeg() {
    assert_close("progressive_444", 4);
    assert_close("progressive_420", 4);
    assert_close("progressive_large", 4);
}

#[test]
fn restart_markers_are_followed() {
    assert_close("restart_420", 4);
}

#[test]
fn generic_decode_accepts_jpeg_by_signature() {
    let jpg = data("baseline_420.jpg");
    assert!(is_jpeg(&jpg));
    let img = decode(&jpg, &DecodeLimits::default()).unwrap();
    assert_eq!((img.width, img.height), (37, 29));
    assert!(!img.premultiplied);
}

#[test]
fn limits_are_checked_before_decoding() {
    let tiny = DecodeLimits {
        max_width: 16,
        max_height: 16,
        max_pixels: 256,
    };
    assert_eq!(
        decode_jpeg(&data("baseline_444.jpg"), &tiny),
        Err(ImageError::TooLarge)
    );
}

#[test]
fn malformed_input_errors_and_never_panics() {
    assert_eq!(
        decode_jpeg(b"not a jpeg", &DecodeLimits::default()),
        Err(ImageError::BadSignature)
    );
    for name in ["baseline_420.jpg", "progressive_420.jpg", "restart_420.jpg"] {
        let jpg = data(name);
        // Every truncation.
        for len in 0..jpg.len() {
            let _ = decode_jpeg(&jpg[..len], &DecodeLimits::default());
        }
        // Single-byte corruptions all over the file, deterministic.
        let mut seed = 0x2545_f491_u32;
        for _ in 0..2000 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let mut bad = jpg.clone();
            let at = seed as usize % bad.len();
            bad[at] = (seed >> 8) as u8;
            let _ = decode_jpeg(&bad, &DecodeLimits::default());
        }
    }
}

/// A gray frame with one quantization table, a DC table whose only code is
/// category `dc_category`, an AC table whose only code is end-of-block, and
/// `scans` scans with no entropy data (the decoder feeds zeros).
fn hostile(width: u16, height: u16, dc_category: u8, scans: usize) -> Vec<u8> {
    let mut f: Vec<u8> = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
    f.extend(std::iter::repeat_n(1u8, 64));
    f.extend_from_slice(&[0xFF, 0xC0, 0, 11, 8]);
    f.extend_from_slice(&height.to_be_bytes());
    f.extend_from_slice(&width.to_be_bytes());
    f.extend_from_slice(&[1, 1, 0x11, 0]);
    for (class, value) in [(0u8, dc_category), (1, 0)] {
        f.extend_from_slice(&[0xFF, 0xC4, 0, 20, class << 4, 1]);
        f.extend(std::iter::repeat_n(0u8, 15));
        f.push(value);
    }
    for _ in 0..scans {
        f.extend_from_slice(&[0xFF, 0xDA, 0, 8, 1, 1, 0x00, 0, 63, 0]);
    }
    f.extend_from_slice(&[0xFF, 0xD9]);
    f
}

/// A DC difference of category 16 added to every block
/// used to overflow `i32` (a panic in debug builds) after about 32 769 blocks.
#[test]
fn a_huge_dc_sum_does_not_overflow() {
    let file = hostile(1456, 1456, 16, 1);
    let decoded = decode_jpeg(&file, &DecodeLimits::default());
    assert!(decoded.is_ok(), "{decoded:?}");
}

/// Each scan walks the whole frame: more than 1 000 scans are refused, and a
/// frame with no scan at all is not decoded.
#[test]
fn too_many_scans_or_none_are_refused() {
    let limits = DecodeLimits::default();
    assert!(matches!(
        decode_jpeg(&hostile(64, 64, 0, 1_001), &limits),
        Err(ImageError::BadData("too many scans"))
    ));
    assert!(decode_jpeg(&hostile(64, 64, 0, 1_000), &limits).is_ok());
    assert!(matches!(
        decode_jpeg(&hostile(2048, 2048, 0, 0), &limits),
        Err(ImageError::BadData("no scan"))
    ));
}
