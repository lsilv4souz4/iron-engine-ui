//! PNG decoder (ISO/IEC 15948) to straight RGBA8, no external crate.
//!
//! Every chunk's CRC is checked. Supported: bit depths 1, 2, 4, 8 and 16;
//! color types gray, RGB, palette, gray + alpha and RGBA; `tRNS`; Adam7
//! interlacing; the five scanline filters. 16-bit samples keep their high
//! byte (as `png`'s `STRIP_16`). Ancillary chunks other than `tRNS` (gamma,
//! color profiles, text, time) are skipped; an unknown critical chunk is an
//! error. Size limits ([`DecodeLimits`]) are checked from the header before
//! anything is allocated, and the inflater never writes more than the image
//! needs.
// Decoder inner loops; lengths are validated against the header before the loops, and per-byte get() is measurably slower.
#![allow(clippy::indexing_slicing)]
use super::{zlib_decompress, DecodeLimits, ImageError, RgbaImage};

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

use crate::archive::crc32;

/// `true` when `bytes` start with the PNG signature.
pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(&SIGNATURE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColorType {
    Gray,
    Rgb,
    Palette,
    GrayAlpha,
    Rgba,
}

impl ColorType {
    fn channels(self) -> usize {
        match self {
            Self::Gray | Self::Palette => 1,
            Self::GrayAlpha => 2,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Header {
    width: u32,
    height: u32,
    depth: u8,
    color: ColorType,
    interlaced: bool,
}

impl Header {
    fn parse(data: &[u8], limits: &DecodeLimits) -> Result<Self, ImageError> {
        if data.len() != 13 {
            return Err(ImageError::BadHeader("IHDR length"));
        }
        let width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        let height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
        let depth = data[8];
        let color = match data[9] {
            0 => ColorType::Gray,
            2 => ColorType::Rgb,
            3 => ColorType::Palette,
            4 => ColorType::GrayAlpha,
            6 => ColorType::Rgba,
            _ => return Err(ImageError::BadHeader("color type")),
        };
        let depth_ok = match color {
            ColorType::Gray => matches!(depth, 1 | 2 | 4 | 8 | 16),
            ColorType::Palette => matches!(depth, 1 | 2 | 4 | 8),
            _ => matches!(depth, 8 | 16),
        };
        if !depth_ok {
            return Err(ImageError::BadHeader("bit depth"));
        }
        if data[10] != 0 || data[11] != 0 {
            return Err(ImageError::BadHeader("compression or filter method"));
        }
        let interlaced = match data[12] {
            0 => false,
            1 => true,
            _ => return Err(ImageError::BadHeader("interlace method")),
        };
        if width == 0 || height == 0 || width > 0x7fff_ffff || height > 0x7fff_ffff {
            return Err(ImageError::BadHeader("dimensions"));
        }
        limits.check(width, height)?;
        Ok(Self {
            width,
            height,
            depth,
            color,
            interlaced,
        })
    }

    fn bits_per_pixel(&self) -> usize {
        self.color.channels() * usize::from(self.depth)
    }

    /// Bytes of one unfiltered scanline of `width` pixels (no filter byte).
    fn row_bytes(&self, width: usize) -> usize {
        (width * self.bits_per_pixel()).div_ceil(8)
    }

    /// Filter distance: bytes per complete pixel, at least 1.
    fn filter_bpp(&self) -> usize {
        self.bits_per_pixel().div_ceil(8).max(1)
    }
}

/// Adam7 passes: (x0, y0, dx, dy).
const ADAM7: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

fn passes(header: &Header) -> Vec<(usize, usize, usize, usize, usize, usize)> {
    let (w, h) = (header.width as usize, header.height as usize);
    if !header.interlaced {
        return vec![(0, 0, 1, 1, w, h)];
    }
    ADAM7
        .iter()
        .map(|&(x0, y0, dx, dy)| {
            let pw = if w > x0 { (w - x0).div_ceil(dx) } else { 0 };
            let ph = if h > y0 { (h - y0).div_ceil(dy) } else { 0 };
            (x0, y0, dx, dy, pw, ph)
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum Transparency {
    None,
    /// Gray sample value (at the image's bit depth) that is transparent.
    Gray(u16),
    Rgb(u16, u16, u16),
}

fn unfilter(
    filter: u8,
    row: &mut [u8],
    previous: Option<&[u8]>,
    bpp: usize,
) -> Result<(), ImageError> {
    let n = row.len();
    match filter {
        0 => {}
        1 => {
            for i in bpp..n {
                row[i] = row[i].wrapping_add(row[i - bpp]);
            }
        }
        2 => {
            if let Some(up) = previous {
                for (a, b) in row.iter_mut().zip(up) {
                    *a = a.wrapping_add(*b);
                }
            }
        }
        3 => {
            for i in 0..n {
                let left = if i >= bpp { u16::from(row[i - bpp]) } else { 0 };
                let up = previous.and_then(|p| p.get(i)).map_or(0, |v| u16::from(*v));
                row[i] = row[i].wrapping_add(((left + up) / 2) as u8);
            }
        }
        4 => {
            for i in 0..n {
                let a = if i >= bpp { i16::from(row[i - bpp]) } else { 0 };
                let b = previous.and_then(|p| p.get(i)).map_or(0, |v| i16::from(*v));
                let c = if i >= bpp {
                    previous
                        .and_then(|p| p.get(i - bpp))
                        .map_or(0, |v| i16::from(*v))
                } else {
                    0
                };
                let p = a + b - c;
                let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                let pred = if pa <= pb && pa <= pc {
                    a
                } else if pb <= pc {
                    b
                } else {
                    c
                };
                row[i] = row[i].wrapping_add(pred as u8);
            }
        }
        _ => return Err(ImageError::BadData("unknown filter type")),
    }
    Ok(())
}

/// Sample `index` of an unfiltered row at `depth` bits.
#[inline]
fn sample(row: &[u8], index: usize, depth: u8) -> u16 {
    match depth {
        8 => row.get(index).map_or(0, |v| u16::from(*v)),
        16 => {
            let i = index * 2;
            match (row.get(i), row.get(i + 1)) {
                (Some(a), Some(b)) => u16::from_be_bytes([*a, *b]),
                _ => 0,
            }
        }
        d => {
            let bits = usize::from(d);
            let bit = index * bits;
            let byte = row.get(bit / 8).copied().unwrap_or(0);
            let shift = 8 - bits - bit % 8;
            u16::from((byte >> shift) & ((1u8 << bits) - 1))
        }
    }
}

/// Scales a sample to 8 bits: low depths by replication, 16 bits by its high byte.
#[inline]
fn to8(value: u16, depth: u8) -> u8 {
    match depth {
        1 => (value * 255) as u8,
        2 => (value * 85) as u8,
        4 => (value * 17) as u8,
        8 => value as u8,
        _ => (value >> 8) as u8,
    }
}

struct Palette<'a> {
    rgb: &'a [u8],
    alpha: &'a [u8],
}

fn write_row(
    header: &Header,
    row: &[u8],
    palette: &Palette<'_>,
    trns: Transparency,
    out: &mut [u8],
    (y, x0, dx, pw): (usize, usize, usize, usize),
) -> Result<(), ImageError> {
    let depth = header.depth;
    let width = header.width as usize;
    // Fast paths: whole 8-bit RGBA/RGB rows of a non-interlaced image.
    if depth == 8 && dx == 1 && x0 == 0 && pw == width {
        let start = y * width * 4;
        if let Some(dst) = out.get_mut(start..start + width * 4) {
            match header.color {
                ColorType::Rgba if row.len() == width * 4 => {
                    dst.copy_from_slice(row);
                    return Ok(());
                }
                ColorType::Rgb if row.len() == width * 3 && matches!(trns, Transparency::None) => {
                    for (d, s) in dst
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(row.as_chunks::<3>().0)
                    {
                        d[..3].copy_from_slice(s);
                        d[3] = 255;
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
    }
    for i in 0..pw {
        let x = x0 + i * dx;
        let px = match header.color {
            ColorType::Gray => {
                let g = sample(row, i, depth);
                let a = match trns {
                    Transparency::Gray(t) if t == g => 0,
                    _ => 255,
                };
                let g = to8(g, depth);
                [g, g, g, a]
            }
            ColorType::GrayAlpha => {
                let g = to8(sample(row, i * 2, depth), depth);
                [g, g, g, to8(sample(row, i * 2 + 1, depth), depth)]
            }
            ColorType::Rgb => {
                let (r, g, b) = (
                    sample(row, i * 3, depth),
                    sample(row, i * 3 + 1, depth),
                    sample(row, i * 3 + 2, depth),
                );
                let a = match trns {
                    Transparency::Rgb(tr, tg, tb) if (tr, tg, tb) == (r, g, b) => 0,
                    _ => 255,
                };
                [to8(r, depth), to8(g, depth), to8(b, depth), a]
            }
            ColorType::Rgba => [
                to8(sample(row, i * 4, depth), depth),
                to8(sample(row, i * 4 + 1, depth), depth),
                to8(sample(row, i * 4 + 2, depth), depth),
                to8(sample(row, i * 4 + 3, depth), depth),
            ],
            ColorType::Palette => {
                let index = usize::from(sample(row, i, depth));
                let rgb = palette
                    .rgb
                    .get(index * 3..index * 3 + 3)
                    .ok_or(ImageError::BadData("palette index out of range"))?;
                let a = palette.alpha.get(index).copied().unwrap_or(255);
                [rgb[0], rgb[1], rgb[2], a]
            }
        };
        let at = (y * width + x) * 4;
        if let Some(dst) = out.get_mut(at..at + 4) {
            dst.copy_from_slice(&px);
        }
    }
    Ok(())
}

/// Decodes a PNG file into straight (not premultiplied) RGBA8.
pub fn decode_png(bytes: &[u8], limits: &DecodeLimits) -> Result<RgbaImage, ImageError> {
    if !is_png(bytes) {
        return Err(ImageError::BadSignature);
    }
    let mut pos = 8;
    let mut header: Option<Header> = None;
    let mut palette: &[u8] = &[];
    let mut trns_bytes: &[u8] = &[];
    let mut idat: Vec<u8> = Vec::new();
    let mut ended = false;
    let mut idat_done = false;
    while pos < bytes.len() {
        let head = bytes.get(pos..pos + 8).ok_or(ImageError::Truncated)?;
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        if len > 0x7fff_ffff {
            return Err(ImageError::BadData("chunk length"));
        }
        let len = len as usize;
        let kind = &head[4..8];
        let data = bytes
            .get(pos + 8..pos + 8 + len)
            .ok_or(ImageError::Truncated)?;
        let crc = bytes
            .get(pos + 8 + len..pos + 12 + len)
            .ok_or(ImageError::Truncated)?;
        let stored = u32::from_be_bytes([crc[0], crc[1], crc[2], crc[3]]);
        if crc32(&[kind, data]) != stored {
            return Err(ImageError::BadChecksum);
        }
        pos += 12 + len;
        if header.is_none() && kind != b"IHDR" {
            return Err(ImageError::BadHeader("IHDR must come first"));
        }
        if kind != b"IDAT" && !idat.is_empty() {
            idat_done = true;
        }
        match kind {
            b"IHDR" => {
                if header.is_some() {
                    return Err(ImageError::BadHeader("duplicate IHDR"));
                }
                header = Some(Header::parse(data, limits)?);
            }
            b"PLTE" => {
                if data.is_empty() || data.len() % 3 != 0 || data.len() > 768 {
                    return Err(ImageError::BadData("palette length"));
                }
                palette = data;
            }
            b"tRNS" => trns_bytes = data,
            b"IDAT" => {
                if idat_done {
                    return Err(ImageError::BadData("IDAT chunks are not consecutive"));
                }
                idat.extend_from_slice(data);
            }
            b"IEND" => {
                ended = true;
                break;
            }
            _ => {
                // Bit 5 of the first byte clear = critical chunk we cannot skip.
                if kind[0] & 0x20 == 0 {
                    return Err(ImageError::Unsupported("unknown critical chunk"));
                }
            }
        }
    }
    let Some(header) = header else {
        return Err(ImageError::BadHeader("missing IHDR"));
    };
    if !ended {
        return Err(ImageError::Truncated);
    }
    if idat.is_empty() {
        return Err(ImageError::BadData("missing IDAT"));
    }
    if header.color == ColorType::Palette && palette.is_empty() {
        return Err(ImageError::BadData("missing palette"));
    }
    let trns = match header.color {
        ColorType::Gray if trns_bytes.len() >= 2 => {
            Transparency::Gray(u16::from_be_bytes([trns_bytes[0], trns_bytes[1]]))
        }
        ColorType::Rgb if trns_bytes.len() >= 6 => Transparency::Rgb(
            u16::from_be_bytes([trns_bytes[0], trns_bytes[1]]),
            u16::from_be_bytes([trns_bytes[2], trns_bytes[3]]),
            u16::from_be_bytes([trns_bytes[4], trns_bytes[5]]),
        ),
        _ => Transparency::None,
    };
    let palette = Palette {
        rgb: palette,
        alpha: if header.color == ColorType::Palette {
            trns_bytes
        } else {
            &[]
        },
    };
    let passes = passes(&header);
    let expected = passes
        .iter()
        .filter(|p| p.4 > 0 && p.5 > 0)
        .try_fold(0usize, |acc, p| {
            (header.row_bytes(p.4) + 1)
                .checked_mul(p.5)
                .and_then(|v| v.checked_add(acc))
        })
        .ok_or(ImageError::TooLarge)?;
    let raw = zlib_decompress(&idat, expected)?;
    drop(idat);
    if raw.len() < expected {
        return Err(ImageError::BadData("image data is shorter than the image"));
    }
    let (width, height) = (header.width as usize, header.height as usize);
    let mut out = vec![0u8; width * height * 4];
    let bpp = header.filter_bpp();
    let mut offset = 0;
    let mut current: Vec<u8> = Vec::new();
    let mut previous: Vec<u8> = Vec::new();
    for &(x0, y0, dx, dy, pw, ph) in &passes {
        if pw == 0 || ph == 0 {
            continue;
        }
        let row_bytes = header.row_bytes(pw);
        previous.clear();
        for r in 0..ph {
            let line = raw
                .get(offset..offset + 1 + row_bytes)
                .ok_or(ImageError::Truncated)?;
            offset += 1 + row_bytes;
            current.clear();
            current.extend_from_slice(&line[1..]);
            let up = if r == 0 {
                None
            } else {
                Some(previous.as_slice())
            };
            unfilter(line[0], &mut current, up, bpp)?;
            write_row(
                &header,
                &current,
                &palette,
                trns,
                &mut out,
                (y0 + r * dy, x0, dx, pw),
            )?;
            std::mem::swap(&mut current, &mut previous);
        }
    }
    Ok(RgbaImage {
        width: header.width,
        height: header.height,
        pixels: out,
        premultiplied: false,
    })
}

/// Compression level of [`encode_png_rgba`]. Measured
/// (`benches/png_encode.rs`, release, median of 5) on a 1920x1080 window
/// capture: stored 8.3 MB in 24 ms, level 1 217 KB in 30 ms, level 6
/// 209 KB in 36 ms, level 9 205 KB in 173 ms; on a 1024x1024 photo with
/// alpha: level 1 726 KB in 30 ms, level 6 671 KB in 90 ms, level 9 649 KB in
/// 318 ms. Level 6 is the knee: past it each percent costs several times the
/// encode time.
pub const PNG_DEFAULT_LEVEL: u8 = 6;

/// Encodes straight RGBA8 pixels as a PNG at [`PNG_DEFAULT_LEVEL`]: per-row
/// adaptive filters and real DEFLATE compression. An image whose alpha is
/// 255 everywhere is written as RGB (a quarter fewer bytes to compress); it
/// decodes to the same RGBA.
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, ImageError> {
    encode_png_rgba_level(width, height, rgba, PNG_DEFAULT_LEVEL)
}

/// [`encode_png_rgba`] at a chosen DEFLATE `level`: 0 stores RGBA rows with
/// no filter (fastest, largest), 1 is the fastest compression and 9 the
/// smallest (values above 9 count as 9).
pub fn encode_png_rgba_level(
    width: u32,
    height: u32,
    rgba: &[u8],
    level: u8,
) -> Result<Vec<u8>, ImageError> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or(ImageError::TooLarge)?;
    if rgba.len() != expected || width == 0 || height == 0 {
        return Err(ImageError::BadData("pixel buffer size"));
    }
    let opaque = level > 0 && rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let channels = if opaque { 3 } else { 4 };
    let row = width as usize * channels;
    let mut raw = Vec::with_capacity((row + 1) * height as usize);
    let mut previous = vec![0u8; row];
    let mut current = vec![0u8; row];
    let mut filtered = vec![0u8; row];
    let mut candidate = vec![0u8; row];
    for line in rgba.chunks_exact(width as usize * 4) {
        if opaque {
            for (d, s) in current
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .zip(line.as_chunks::<4>().0)
            {
                d.copy_from_slice(&s[..3]);
            }
        } else {
            current.copy_from_slice(line);
        }
        if level == 0 {
            raw.push(0);
            raw.extend_from_slice(&current);
        } else {
            let filter = best_filter(&current, &previous, channels, &mut filtered, &mut candidate);
            raw.push(filter);
            raw.extend_from_slice(&filtered);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    let z = crate::archive::zlib_compress(&raw, level);
    drop(raw);
    let mut out = Vec::with_capacity(z.len() + 64 + z.len() / IDAT_CHUNK * 12);
    out.extend_from_slice(&SIGNATURE);
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
    };
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, if opaque { 2 } else { 6 }, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    for part in z.chunks(IDAT_CHUNK) {
        chunk(b"IDAT", part);
    }
    chunk(b"IEND", &[]);
    Ok(out)
}

/// Largest IDAT chunk written (a decoder holds a chunk whole for its CRC).
const IDAT_CHUNK: usize = 1 << 20;

/// Filters `row` with each of the five PNG filters and keeps in `out` the one
/// with the smallest sum of absolute signed bytes (the heuristic the PNG
/// specification recommends, section 12.8). Returns the filter type.
fn best_filter(row: &[u8], up: &[u8], bpp: usize, out: &mut [u8], scratch: &mut [u8]) -> u8 {
    let cost = |bytes: &[u8]| -> u64 {
        bytes
            .iter()
            .map(|b| u64::from((*b as i8).unsigned_abs()))
            .sum()
    };
    let mut best = (u64::MAX, 0u8);
    for filter in 0..5u8 {
        apply_filter(filter, row, up, bpp, scratch);
        let c = cost(scratch);
        if c < best.0 {
            best = (c, filter);
            out.copy_from_slice(scratch);
            if c == 0 {
                break;
            }
        }
    }
    best.1
}

/// PNG filter `filter` (0 none, 1 sub, 2 up, 3 average, 4 Paeth) of `row`
/// over the previous row `up`, into `out`.
fn apply_filter(filter: u8, row: &[u8], up: &[u8], bpp: usize, out: &mut [u8]) {
    let n = row.len();
    let head = bpp.min(n);
    match filter {
        0 => out.copy_from_slice(row),
        1 => {
            out[..head].copy_from_slice(&row[..head]);
            for i in bpp..n {
                out[i] = row[i].wrapping_sub(row[i - bpp]);
            }
        }
        2 => {
            for i in 0..n {
                out[i] = row[i].wrapping_sub(up[i]);
            }
        }
        3 => {
            for i in 0..n {
                let left = if i >= bpp { u16::from(row[i - bpp]) } else { 0 };
                out[i] = row[i].wrapping_sub(((left + u16::from(up[i])) / 2) as u8);
            }
        }
        _ => {
            for i in 0..n {
                let (a, c) = if i >= bpp {
                    (i16::from(row[i - bpp]), i16::from(up[i - bpp]))
                } else {
                    (0, 0)
                };
                let b = i16::from(up[i]);
                let p = a + b - c;
                let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                let pred = if pa <= pb && pa <= pc {
                    a
                } else if pb <= pc {
                    b
                } else {
                    c
                };
                out[i] = row[i].wrapping_sub(pred as u8);
            }
        }
    }
}
