//! The in-house PNG decoder against the PngSuite reference images
//! (vendored in `tests/data/pngsuite`, provenance and SHA-256 in
//! `provenance.json`), compared pixel by pixel with the `png` crate
//! (dev-dependency only). Corrupt files (`x*.png`) must return errors.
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

use iron_engine_core::image::{decode_png, DecodeLimits, ImageError};

/// Every file of `tests/data/pngsuite`: name and contents, sorted by name.
#[cfg(not(target_arch = "wasm32"))]
fn suite_all() -> Vec<(String, Vec<u8>)> {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/pngsuite");
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(&p).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

/// wasm32 has no file system: the fixtures are embedded in the test.
#[cfg(target_arch = "wasm32")]
fn suite_all() -> Vec<(String, Vec<u8>)> {
    iron_wasm_test::embed_dir!("tests/data/pngsuite")
        .iter()
        .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
        .collect()
}

/// The images of the suite.
fn suite_files() -> Vec<(String, Vec<u8>)> {
    suite_all()
        .into_iter()
        .filter(|(name, _)| name.ends_with(".png"))
        .collect()
}

fn suite_file(wanted: &str) -> Vec<u8> {
    suite_all()
        .into_iter()
        .find(|(name, _)| name == wanted)
        .map(|(_, bytes)| bytes)
        .unwrap_or_else(|| panic!("{wanted}: missing"))
}

/// Reference RGBA8 from the `png` crate: expand palette/low depths/tRNS,
/// keep the high byte of 16-bit samples, add opaque alpha.
fn reference(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), png::DecodingError> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(
        png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut buf)?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::GrayscaleAlpha => buf
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Rgb => buf
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => panic!("EXPAND left an indexed image"),
    };
    Ok((info.width, info.height, rgba))
}

#[test]
fn provenance_lists_every_vendored_file_with_its_hash() {
    let provenance = String::from_utf8(suite_file("provenance.json")).unwrap();
    let files = suite_files();
    assert!(files.len() >= 170, "PngSuite has 175 images");
    for (name, _) in files {
        assert!(
            provenance.contains(&format!("\"file\": \"{name}\"")),
            "{name} missing from provenance.json"
        );
    }
}

#[test]
fn pngsuite_decodes_without_pixel_differences() {
    let mut compared = 0;
    let mut rejected = 0;
    for (name, bytes) in suite_files() {
        let ours = decode_png(&bytes, &DecodeLimits::default());
        if name.starts_with('x') {
            // Deliberately corrupt files: signature, CRC, header or data errors.
            assert!(ours.is_err(), "{name}: corrupt file decoded");
            rejected += 1;
            continue;
        }
        let ours = ours.unwrap_or_else(|e| panic!("{name}: {e}"));
        let (w, h, expected) = reference(&bytes).unwrap_or_else(|e| panic!("{name}: png: {e}"));
        assert_eq!((ours.width, ours.height), (w, h), "{name}: size");
        if let Some(i) = ours.pixels.iter().zip(&expected).position(|(a, b)| a != b) {
            panic!(
                "{name}: pixel {} differs: ours {:?}, png {:?}",
                i / 4,
                &ours.pixels[i / 4 * 4..i / 4 * 4 + 4],
                &expected[i / 4 * 4..i / 4 * 4 + 4]
            );
        }
        assert_eq!(ours.pixels.len(), expected.len(), "{name}: length");
        compared += 1;
    }
    assert!(compared >= 150, "compared {compared}");
    assert_eq!(rejected, 14);
}

#[test]
fn truncated_and_mutated_files_return_errors_without_panicking() {
    let mut seed = 0x9e37_79b9u32;
    for (_, bytes) in suite_files().into_iter().step_by(7) {
        for cut in [0, 7, 8, 20, 33, bytes.len() / 2, bytes.len() - 1] {
            assert!(decode_png(&bytes[..cut.min(bytes.len())], &DecodeLimits::default()).is_err());
        }
        for _ in 0..40 {
            let mut copy = bytes.clone();
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = seed as usize % copy.len();
            copy[at] ^= (seed >> 24) as u8 | 1;
            let _ = decode_png(&copy, &DecodeLimits::default());
        }
    }
}

#[test]
fn header_limits_stop_decompression_bombs() {
    let bytes = suite_file("basn6a08.png");
    let limits = DecodeLimits {
        max_width: 31,
        max_height: 31,
        max_pixels: 1 << 20,
    };
    assert_eq!(decode_png(&bytes, &limits), Err(ImageError::TooLarge));
}
