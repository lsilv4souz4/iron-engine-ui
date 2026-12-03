//! BMP decoder: uncompressed 24-bit and 32-bit (`BI_RGB`, or `BI_BITFIELDS`
//! with 8-bit masks), bottom-up or top-down, to straight RGBA8.
//!
//! A 32-bit `BI_RGB` file whose alpha bytes are all zero is opaque (the common
//! convention: those bytes are padding). Palettes, RLE and 16-bit files are
//! not supported and return [`ImageError::Unsupported`].
// Decoder inner loops; lengths are validated against the header before the loops, and per-byte get() is measurably slower.
#![allow(clippy::indexing_slicing)]
use super::{DecodeLimits, ImageError, RgbaImage};

fn u16_at(b: &[u8], at: usize) -> Result<u16, ImageError> {
    b.get(at..at + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or(ImageError::Truncated)
}
fn u32_at(b: &[u8], at: usize) -> Result<u32, ImageError> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or(ImageError::Truncated)
}

/// `true` when `bytes` start with `BM`.
pub fn is_bmp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"BM")
}

/// Shift of a contiguous 8-bit mask, `None` for any other mask.
fn mask_shift(mask: u32) -> Option<u32> {
    if mask == 0 {
        return None;
    }
    let shift = mask.trailing_zeros();
    (mask >> shift == 0xff).then_some(shift)
}

/// Decodes a BMP file into straight RGBA8.
pub fn decode_bmp(bytes: &[u8], limits: &DecodeLimits) -> Result<RgbaImage, ImageError> {
    if !is_bmp(bytes) {
        return Err(ImageError::BadSignature);
    }
    let offset = u32_at(bytes, 10)? as usize;
    let info = u32_at(bytes, 14)?;
    if info < 40 {
        return Err(ImageError::Unsupported("BMP core header"));
    }
    let width = u32_at(bytes, 18)? as i32;
    let raw_height = u32_at(bytes, 22)? as i32;
    let planes = u16_at(bytes, 26)?;
    let bpp = u16_at(bytes, 28)?;
    let compression = u32_at(bytes, 30)?;
    if planes != 1 {
        return Err(ImageError::BadHeader("planes"));
    }
    if width <= 0 || raw_height == 0 || raw_height == i32::MIN {
        return Err(ImageError::BadHeader("dimensions"));
    }
    let top_down = raw_height < 0;
    let (width, height) = (width as u32, raw_height.unsigned_abs());
    limits.check(width, height)?;
    let masks = match (bpp, compression) {
        (24, 0) => None,
        (32, 0) => Some([0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000]),
        (32, 3) | (32, 6) => {
            // Masks follow a 40-byte header, or live inside V2+ headers.
            let base = 14 + 40;
            // A 40-byte header may still carry a fourth (alpha) mask when the
            // pixel data starts after it.
            let alpha = if info >= 56 || compression == 6 || offset >= base + 16 {
                u32_at(bytes, base + 12).unwrap_or(0)
            } else {
                0
            };
            Some([
                u32_at(bytes, base)?,
                u32_at(bytes, base + 4)?,
                u32_at(bytes, base + 8)?,
                alpha,
            ])
        }
        (24 | 32, _) => return Err(ImageError::Unsupported("BMP compression")),
        _ => return Err(ImageError::Unsupported("BMP bit depth")),
    };
    let shifts = match masks {
        Some([r, g, b, a]) => {
            let (Some(rs), Some(gs), Some(bs)) = (mask_shift(r), mask_shift(g), mask_shift(b))
            else {
                return Err(ImageError::Unsupported("BMP channel masks"));
            };
            Some((rs, gs, bs, mask_shift(a)))
        }
        None => None,
    };
    let (w, h) = (width as usize, height as usize);
    let stride = (w * usize::from(bpp) / 8).div_ceil(4) * 4;
    let data = bytes
        .get(offset..)
        .filter(|d| d.len() >= stride * h)
        .ok_or(ImageError::Truncated)?;
    let mut pixels = vec![0u8; w * h * 4];
    let mut any_alpha = false;
    for y in 0..h {
        let src_row = if top_down { y } else { h - 1 - y };
        let row = &data[src_row * stride..src_row * stride + stride];
        let dst = &mut pixels[y * w * 4..(y + 1) * w * 4];
        match shifts {
            None => {
                for (d, s) in dst
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(row.as_chunks::<3>().0)
                {
                    d.copy_from_slice(&[s[2], s[1], s[0], 255]);
                }
            }
            Some((rs, gs, bs, alpha)) => {
                for (d, s) in dst
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(row.as_chunks::<4>().0)
                {
                    let v = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
                    let a = alpha.map_or(255, |s| (v >> s) as u8);
                    any_alpha |= a != 0;
                    d.copy_from_slice(&[(v >> rs) as u8, (v >> gs) as u8, (v >> bs) as u8, a]);
                }
            }
        }
    }
    if shifts.is_some_and(|s| s.3.is_some()) && !any_alpha {
        for px in pixels.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
    }
    Ok(RgbaImage {
        width,
        height,
        pixels,
        premultiplied: false,
    })
}

/// Minimal BMP encoder (32-bit `BI_BITFIELDS` with alpha, or 24-bit when
/// `alpha` is false), bottom-up. Builds test and gallery assets in-repo.
pub fn encode_bmp(width: u32, height: u32, rgba: &[u8], alpha: bool) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let bpp: usize = if alpha { 32 } else { 24 };
    let stride = (w * bpp / 8).div_ceil(4) * 4;
    let header = 14 + 40 + if alpha { 16 } else { 0 };
    let size = header + stride * h;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(header as u32).to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(bpp as u16).to_le_bytes());
    out.extend_from_slice(&(if alpha { 3u32 } else { 0 }).to_le_bytes());
    out.extend_from_slice(&((stride * h) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    if alpha {
        for mask in [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff, 0xff00_0000] {
            out.extend_from_slice(&mask.to_le_bytes());
        }
    }
    for y in (0..h).rev() {
        let start = out.len();
        for x in 0..w {
            let at = (y * w + x) * 4;
            let p = rgba.get(at..at + 4).unwrap_or(&[0, 0, 0, 0]);
            out.extend_from_slice(&[p[2], p[1], p[0]]);
            if alpha {
                out.push(p[3]);
            }
        }
        out.resize(start + stride, 0);
    }
    out
}
