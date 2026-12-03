//! Deterministic mutation fuzzing of the in-house decoders (JPEG,
//! WebP, PNG, BMP) on stable Rust.
//!
//! Every valid fixture is a seed. Each iteration applies a few seeded
//! mutations (bit flips, interesting bytes, truncation, inserted and deleted
//! runs, and format-aware tampering with chunk / segment lengths and image
//! dimensions; PNG CRCs are recomputed half of the time so the mutation
//! reaches the decoder past the checksum), then decodes under tight limits.
//! A panic, an output that does not match its declared size or a decode
//! slower than [`SLOW`] fails the test, printing the seed and iteration so
//! the case can be replayed.
//!
//! Memory is bounded by construction: decoders allocate pixel buffers only
//! after [`DecodeLimits::check`], which these limits keep at 1 Mpx.
//!
//! The normal run does a few thousand iterations; the ignored
//! `fuzz_many` runs `IRON_FUZZ_ITERS` (default 200 000):
//! `cargo test -p iron-engine-core --features image-png --release --test image_fuzz -- --ignored`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::image::{decode, encode_bmp, encode_png_rgba, DecodeLimits};
use iron_engine_core::time::{Duration, Instant};

/// One decode slower than this is a failure (debug builds included).
const SLOW: Duration = Duration::from_secs(3);

const LIMITS: DecodeLimits = DecodeLimits {
    max_width: 2048,
    max_height: 2048,
    max_pixels: 1 << 20,
};

/// splitmix64: small, seedable, good enough for mutation choices.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Png,
    Jpeg,
    WebP,
    Bmp,
}

/// Every file of `tests/data/jpeg`: name and contents, sorted by name.
#[cfg(not(target_arch = "wasm32"))]
fn jpeg_files() -> Vec<(String, Vec<u8>)> {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/jpeg");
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
fn jpeg_files() -> Vec<(String, Vec<u8>)> {
    iron_wasm_test::embed_dir!("tests/data/jpeg")
        .iter()
        .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
        .collect()
}

/// Every file of `tests/data/webp`: name and contents, sorted by name.
#[cfg(not(target_arch = "wasm32"))]
fn webp_files() -> Vec<(String, Vec<u8>)> {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/webp");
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
fn webp_files() -> Vec<(String, Vec<u8>)> {
    iron_wasm_test::embed_dir!("tests/data/webp")
        .iter()
        .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
        .collect()
}

/// Every file of `tests/data/pngsuite`: name and contents, sorted by name.
#[cfg(not(target_arch = "wasm32"))]
fn pngsuite_files() -> Vec<(String, Vec<u8>)> {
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
fn pngsuite_files() -> Vec<(String, Vec<u8>)> {
    iron_wasm_test::embed_dir!("tests/data/pngsuite")
        .iter()
        .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
        .collect()
}

fn seeds() -> Vec<(String, Kind, Vec<u8>)> {
    let mut out = Vec::new();
    for (files, ext, kind) in [
        (jpeg_files(), ".jpg", Kind::Jpeg),
        (webp_files(), ".webp", Kind::WebP),
    ] {
        for (name, bytes) in files {
            if name.ends_with(ext) {
                out.push((name, kind, bytes));
            }
        }
    }
    let pngsuite = pngsuite_files();
    // A few PngSuite files (palette, 16-bit, interlaced, alpha) and an
    // in-repo PNG / BMP.
    for name in [
        "basn3p08.png",
        "basi6a16.png",
        "basn2c16.png",
        "basi0g04.png",
        "tbbn3p08.png",
    ] {
        if let Some((_, bytes)) = pngsuite.iter().find(|(file, _)| file == name) {
            out.push((name.to_owned(), Kind::Png, bytes.clone()));
        }
    }
    let rgba: Vec<u8> = (0..23 * 9 * 4).map(|i| (i * 37 % 251) as u8).collect();
    out.push((
        "encoded.png".into(),
        Kind::Png,
        encode_png_rgba(23, 9, &rgba).unwrap(),
    ));
    out.push((
        "encoded.bmp".into(),
        Kind::Bmp,
        encode_bmp(23, 9, &rgba, true),
    ));
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Offsets of the length fields of the format's chunks / segments, and of
/// its dimension fields `(offset, size in bytes)`.
fn structure(kind: Kind, b: &[u8]) -> (Vec<usize>, Vec<(usize, usize)>) {
    let mut lengths = Vec::new();
    let mut dims = Vec::new();
    match kind {
        Kind::Png => {
            let mut at = 8usize;
            while at.saturating_add(8) <= b.len() {
                lengths.push(at);
                if &b[at + 4..at + 8] == b"IHDR" {
                    dims.push((at + 8, 4));
                    dims.push((at + 12, 4));
                }
                let len = u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
                at = at.saturating_add(12).saturating_add(len);
            }
        }
        Kind::Jpeg => {
            let mut at = 2usize;
            while at.saturating_add(4) <= b.len() && b[at] == 0xff {
                let marker = b[at + 1];
                if marker == 0xda || marker == 0xd9 {
                    lengths.push(at + 2);
                    break;
                }
                lengths.push(at + 2);
                if matches!(marker, 0xc0..=0xc2) {
                    dims.push((at + 5, 2));
                    dims.push((at + 7, 2));
                }
                let len = usize::from(u16::from_be_bytes([b[at + 2], b[at + 3]]));
                at += 2 + len;
            }
        }
        Kind::WebP => {
            lengths.push(4);
            let mut stack = vec![(12usize, b.len())];
            while let Some((mut at, end)) = stack.pop() {
                while at.saturating_add(8) <= end {
                    lengths.push(at + 4);
                    let id = &b[at..at + 4];
                    let len =
                        u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
                    let data = at + 8;
                    match id {
                        b"VP8X" => {
                            dims.push((data + 4, 3));
                            dims.push((data + 7, 3));
                        }
                        b"VP8 " => {
                            dims.push((data + 6, 2));
                            dims.push((data + 8, 2));
                            dims.push((data, 3)); // frame tag: partition size
                        }
                        b"VP8L" => dims.push((data + 1, 4)),
                        b"ANMF" => {
                            dims.push((data, 3));
                            dims.push((data + 6, 3));
                            dims.push((data + 9, 3));
                            stack.push((data + 16, data.saturating_add(len).min(end)));
                        }
                        _ => {}
                    }
                    at = data.saturating_add(len).saturating_add(len & 1);
                }
            }
        }
        Kind::Bmp => {
            lengths.push(2);
            lengths.push(10);
            dims.push((18, 4));
            dims.push((22, 4));
        }
    }
    (lengths, dims)
}

fn write_le(b: &mut [u8], at: usize, size: usize, value: u64, big_endian: bool) {
    for i in 0..size {
        let byte = (value >> (8 * i)) as u8;
        let pos = if big_endian {
            at + size - 1 - i
        } else {
            at + i
        };
        if let Some(slot) = b.get_mut(pos) {
            *slot = byte;
        }
    }
}

fn interesting(rng: &mut Rng, size: usize) -> u64 {
    let max = if size >= 8 {
        u64::MAX
    } else {
        (1u64 << (8 * size)) - 1
    };
    match rng.below(8) {
        0 => 0,
        1 => 1,
        2 => max,
        3 => max >> 1,
        4 => max / 2 + 1,
        5 => rng.next() & max,
        6 => (rng.below(64) as u64) & max,
        _ => (rng.below(5000) as u64) & max,
    }
}

fn mutate(rng: &mut Rng, kind: Kind, seed: &[u8]) -> Vec<u8> {
    let mut b = seed.to_vec();
    let rounds = 1 + rng.below(4);
    for _ in 0..rounds {
        if b.is_empty() {
            break;
        }
        let (lengths, dims) = structure(kind, &b);
        let big_endian = matches!(kind, Kind::Png | Kind::Jpeg);
        match rng.below(10) {
            0 | 1 => {
                for _ in 0..1 + rng.below(8) {
                    let at = rng.below(b.len());
                    b[at] ^= 1 << rng.below(8);
                }
            }
            2 => {
                let at = rng.below(b.len());
                b[at] = [0, 0xff, 0x7f, 0x80, 1, 0xfe][rng.below(6)];
            }
            3 => {
                let cut = rng.below(b.len());
                b.truncate(cut);
            }
            4 => {
                let at = rng.below(b.len());
                let n = 1 + rng.below(16);
                let end = (at + n).min(b.len());
                b.drain(at..end);
            }
            5 => {
                let at = rng.below(b.len());
                let n = 1 + rng.below(16);
                let fill = rng.next() as u8;
                b.splice(at..at, std::iter::repeat_n(fill, n));
            }
            6 | 7 => {
                if !lengths.is_empty() {
                    let at = lengths[rng.below(lengths.len())];
                    let size = if kind == Kind::Jpeg { 2 } else { 4 };
                    let v = interesting(rng, size);
                    write_le(&mut b, at, size, v, big_endian);
                }
            }
            _ => {
                if !dims.is_empty() {
                    let (at, size) = dims[rng.below(dims.len())];
                    let v = interesting(rng, size);
                    write_le(&mut b, at, size, v, big_endian);
                }
            }
        }
    }
    if kind == Kind::Png && rng.below(2) == 0 {
        // Fix the CRCs so the mutation reaches the decoder.
        let mut at = 8;
        while at + 12 <= b.len() {
            let len = u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
            let Some(end) = (at + 8).checked_add(len) else {
                break;
            };
            if end + 4 > b.len() {
                break;
            }
            let crc = crc32(&b[at + 4..end]);
            b[end..end + 4].copy_from_slice(&crc.to_be_bytes());
            at = end + 4;
        }
    }
    b
}

/// Runs `iterations` mutations per seed; returns (decodes, ok decodes).
fn run(seed: u64, iterations: usize) -> (usize, usize) {
    let seeds = seeds();
    assert!(seeds.len() > 20, "fixtures missing");
    let mut rng = Rng(seed);
    let (mut total, mut ok) = (0, 0);
    let mut slowest = Duration::ZERO;
    for i in 0..iterations {
        let (name, kind, bytes) = &seeds[i % seeds.len()];
        let input = mutate(&mut rng, *kind, bytes);
        let start = Instant::now();
        let result = std::panic::catch_unwind(|| decode(&input, &LIMITS));
        let elapsed = start.elapsed();
        slowest = slowest.max(elapsed);
        let Ok(result) = result else {
            panic!("decoder panicked: seed {seed:#x}, iteration {i}, file {name}");
        };
        assert!(
            elapsed < SLOW,
            "decode took {elapsed:?}: seed {seed:#x}, iteration {i}, file {name}"
        );
        total += 1;
        if let Ok(img) = result {
            ok += 1;
            assert_eq!(
                img.pixels.len(),
                img.width as usize * img.height as usize * 4,
                "seed {seed:#x}, iteration {i}, file {name}"
            );
            LIMITS.check(img.width, img.height).unwrap();
        }
    }
    eprintln!("{total} decodes, {ok} still decoded, slowest {slowest:?}");
    (total, ok)
}

#[test]
fn mutated_images_never_panic_or_hang() {
    // 20 000 decodes: about 3 s in a debug build.
    let (total, ok) = run(0x5eed_2931, 20_000);
    assert_eq!(total, 20_000);
    // The mutations are not all fatal: some inputs still decode.
    assert!(ok > 0);
}

#[test]
#[ignore = "long fuzz run; set IRON_FUZZ_ITERS and IRON_FUZZ_SEED"]
fn fuzz_many() {
    let iterations = std::env::var("IRON_FUZZ_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200_000);
    let seed = std::env::var("IRON_FUZZ_SEED")
        .ok()
        .and_then(|v| u64::from_str_radix(v.trim_start_matches("0x"), 16).ok())
        .unwrap_or(0x1234_5678);
    run(seed, iterations);
}
