#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]
//! The PNG encoder compresses for real. It used to write
//! stored deflate blocks with no filter, so a capture was as large as its
//! raw pixels. Each file here is checked three ways: our decoder gives the
//! same pixels back, the `png` reference decoder does too, and the
//! structure is walked by hand (signature, chunk CRCs, zlib header,
//! Adler-32 of the inflated data).

use iron_engine_core::image::{decode_png, encode_png_rgba, encode_png_rgba_level, DecodeLimits};

/// A synthetic UI screen: flat panels, rounded-ish cards, text-like strokes
/// and a soft gradient, as a window capture shows.
fn ui_like(w: u32, h: u32) -> Vec<u8> {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut c = [246u8, 242, 250, 255];
            if y < 64 {
                c = [103, 80, 164, 255];
            } else if x < 240 {
                c = [236, 230, 240, 255];
            }
            let (cx, cy) = (x % 320, y % 200);
            if x >= 240 && y >= 64 && (16..304).contains(&cx) && (16..184).contains(&cy) {
                c = [255, 255, 255, 255];
                // "Text": short dark strokes on lines.
                if ((40..56).contains(&cy) || (80..92).contains(&cy))
                    && (x / 7) % 3 != 0
                    && cx < 260
                {
                    c = [29, 27, 32, 255];
                }
                // A gradient chip.
                if (120..170).contains(&cy) && (32..200).contains(&cx) {
                    c = [(cx + 40) as u8, 120, (200 - cx / 2) as u8, 255];
                }
            }
            px.extend_from_slice(&c);
        }
    }
    px
}

/// Photo-like: smooth light with grain (a deterministic xorshift).
fn photo_like(w: u32, h: u32, alpha: bool) -> Vec<u8> {
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let grain = (s >> 59) as i32 - 16;
            let base = |v: i32| (v + grain).clamp(0, 255) as u8;
            let r = base((x * 255 / w) as i32);
            let g = base((y * 255 / h) as i32);
            let b = base(128 + ((x as i32 - y as i32) / 8) % 64);
            let a = if alpha { (x * 255 / w) as u8 } else { 255 };
            px.extend_from_slice(&[r, g, b, a]);
        }
    }
    px
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// Walks the file: signature, every chunk's CRC, IHDR first, IEND last,
/// consecutive IDATs, the zlib header check bits, and the Adler-32 of the
/// inflated stream. Returns the color type.
fn check_structure(png: &[u8], w: u32, h: u32) -> u8 {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let mut pos = 8;
    let mut kinds = Vec::new();
    let mut idat = Vec::new();
    let mut color = 0;
    while pos < png.len() {
        let len = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = &png[pos + 4..pos + 8];
        let data = &png[pos + 8..pos + 8 + len];
        let stored = u32::from_be_bytes(png[pos + 8 + len..pos + 12 + len].try_into().unwrap());
        assert_eq!(
            crc32(&png[pos + 4..pos + 8 + len]),
            stored,
            "CRC of {kind:?}"
        );
        if kind == b"IHDR" {
            assert_eq!(u32::from_be_bytes(data[0..4].try_into().unwrap()), w);
            assert_eq!(u32::from_be_bytes(data[4..8].try_into().unwrap()), h);
            assert_eq!(data[8], 8, "bit depth");
            color = data[9];
            assert_eq!(&data[10..13], &[0, 0, 0]);
        }
        if kind == b"IDAT" {
            idat.extend_from_slice(data);
        }
        kinds.push(kind.to_vec());
        pos += 12 + len;
    }
    assert_eq!(pos, png.len());
    assert_eq!(kinds.first().map(Vec::as_slice), Some(&b"IHDR"[..]));
    assert_eq!(kinds.last().map(Vec::as_slice), Some(&b"IEND"[..]));
    let first = kinds.iter().position(|k| k == b"IDAT").unwrap();
    let last = kinds.iter().rposition(|k| k == b"IDAT").unwrap();
    assert!(kinds[first..=last].iter().all(|k| k == b"IDAT"));
    assert_eq!(idat[0] & 0x0f, 8, "deflate");
    assert_eq!((u16::from(idat[0]) * 256 + u16::from(idat[1])) % 31, 0);
    let channels = if color == 2 { 3 } else { 4 };
    let raw_len = (w as usize * channels + 1) * h as usize;
    let raw = iron_engine_core::image::zlib_decompress(&idat, raw_len).unwrap();
    assert_eq!(raw.len(), raw_len);
    let sum = u32::from_be_bytes(idat[idat.len() - 4..].try_into().unwrap());
    assert_eq!(adler32(&raw), sum, "Adler-32");
    // Every row starts with one of the five filter types.
    assert!(raw.chunks(w as usize * channels + 1).all(|row| row[0] <= 4));
    color
}

/// Decodes with the reference decoder (dev-dependency only) to RGBA8.
fn reference_decode(png: &[u8]) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::Cursor::new(png));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        other => panic!("unexpected color type {other:?}"),
    };
    (info.width, info.height, rgba)
}

fn round_trip(w: u32, h: u32, rgba: &[u8], level: u8) -> Vec<u8> {
    let png = encode_png_rgba_level(w, h, rgba, level).unwrap();
    let opaque = rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let color = check_structure(&png, w, h);
    if level > 0 {
        assert_eq!(color, if opaque { 2 } else { 6 }, "level {level}");
    }
    let ours = decode_png(&png, &DecodeLimits::default()).unwrap();
    assert_eq!((ours.width, ours.height), (w, h));
    assert!(ours.pixels == rgba, "our decoder, level {level}");
    let (rw, rh, theirs) = reference_decode(&png);
    assert_eq!((rw, rh), (w, h));
    assert!(theirs == rgba, "reference decoder, level {level}");
    png
}

/// Failed before the encoder compressed: the encoder stored the pixels (about 4 bytes a
/// pixel), so a 640x360 UI capture took ~900 KiB.
#[test]
fn a_ui_capture_compresses_to_a_small_fraction_of_its_pixels() {
    let (w, h) = (640, 360);
    let rgba = ui_like(w, h);
    let png = encode_png_rgba(w, h, &rgba).unwrap();
    let raw = rgba.len();
    assert!(
        png.len() * 20 < raw,
        "{} bytes for {raw} bytes of pixels",
        png.len()
    );
    round_trip(w, h, &rgba, 6);
}

/// Photo-like content shrinks less, but never grows past the stored size,
/// and it decodes identically at every level.
#[test]
fn photo_like_content_round_trips_at_every_level() {
    let (w, h) = (257, 131);
    let rgba = photo_like(w, h, false);
    let mut sizes = Vec::new();
    for level in 0..=9 {
        sizes.push(round_trip(w, h, &rgba, level).len());
    }
    let stored = sizes[0];
    assert!(sizes[1..].iter().all(|s| *s < stored), "{sizes:?}");
    // With alpha the file stays RGBA and still round-trips.
    let with_alpha = photo_like(w, h, true);
    for level in [1, 6, 9] {
        round_trip(w, h, &with_alpha, level);
    }
}

/// Odd sizes: one pixel, one row, one column, widths that are not a
/// multiple of anything, rows longer than the deflate window.
#[test]
fn edge_sizes_round_trip() {
    for (w, h) in [(1, 1), (1, 300), (300, 1), (3, 5), (9000, 3), (33, 777)] {
        let rgba = photo_like(w, h, (w + h) % 2 == 0);
        for level in [0, 1, 4, 9] {
            round_trip(w, h, &rgba, level);
        }
        let flat = vec![200u8; (w * h * 4) as usize];
        round_trip(w, h, &flat, 6);
    }
}
