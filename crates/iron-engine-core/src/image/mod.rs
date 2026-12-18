//! # Raster images
//!
//! Own decoding, no crates: PNG (`decode_png`), BMP
//! (`decode_bmp`), JPEG (`decode_jpeg`, baseline and progressive), WebP
//! (`decode_webp`: lossy, lossless, alpha, first frame of an animation) and
//! raw RGBA ([`RgbaImage::from_rgba`]). Output is "straight"
//! (not premultiplied) RGBA8, converted for the texture by
//! [`RgbaImage::premultiplied`]: alpha premultiplied in linear light and
//! re-encoded to sRGB, which is what the renderer's `Rgba8UnormSrgb` texture
//! expects (sampling returns premultiplied linear color and the
//! bilinear filter creates no halos).
//!
//! Errors are typed ([`ImageError`]) and no input causes a panic.
//! [`DecodeLimits`] rejects dimensions and pixel counts before allocating.
//! `decode_cached` decodes each content once (hash-keyed cache).
//!
//! GIF is in the backlog (P-27).
// Decoder inner loops; lengths are validated against the header before the loops, and per-byte get() is measurably slower.
#![allow(clippy::indexing_slicing)]

#[cfg(feature = "image-png")]
mod bmp;
#[cfg(feature = "image-png")]
mod codecs;
#[cfg(feature = "image-png")]
mod jpeg;
#[cfg(feature = "image-png")]
mod png;
#[cfg(feature = "image-png")]
mod webp;

#[cfg(feature = "image-png")]
pub use crate::archive::zlib_compress;
#[cfg(feature = "image-png")]
pub use bmp::{decode_bmp, encode_bmp, is_bmp};
#[cfg(feature = "image-png")]
pub use codecs::*;

/// Decompresses a zlib stream into at most `limit` bytes (the codec
/// lives in [`crate::archive`]; this keeps the image error type).
#[cfg(feature = "image-png")]
pub fn zlib_decompress(data: &[u8], limit: usize) -> Result<Vec<u8>, ImageError> {
    crate::archive::zlib_decompress(data, limit).map_err(|e| ImageError::Inflate(e.0))
}
#[cfg(feature = "image-png")]
pub use jpeg::{decode_jpeg, is_jpeg};
#[cfg(feature = "image-png")]
pub use png::{decode_png, encode_png_rgba, encode_png_rgba_level, is_png, PNG_DEFAULT_LEVEL};
#[cfg(feature = "image-png")]
pub use webp::{decode_webp, is_webp, webp_dimensions};

use std::sync::OnceLock;

/// Why an image could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageError {
    /// Not a known signature (PNG, BMP, JPEG or WebP).
    BadSignature,
    /// The file ends before a complete structure.
    Truncated,
    /// A chunk CRC does not match its contents.
    BadChecksum,
    /// Invalid header field.
    BadHeader(&'static str),
    /// Invalid image data.
    BadData(&'static str),
    /// Valid but not supported by this decoder.
    Unsupported(&'static str),
    /// Over [`DecodeLimits`] or `usize`.
    TooLarge,
    /// Invalid zlib/DEFLATE stream.
    Inflate(&'static str),
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadSignature => f.write_str("unknown image signature"),
            Self::Truncated => f.write_str("truncated image"),
            Self::BadChecksum => f.write_str("chunk checksum mismatch"),
            Self::BadHeader(what) => write!(f, "invalid image header: {what}"),
            Self::BadData(what) => write!(f, "invalid image data: {what}"),
            Self::Unsupported(what) => write!(f, "unsupported image: {what}"),
            Self::TooLarge => f.write_str("image exceeds the decode limits"),
            Self::Inflate(what) => write!(f, "invalid compressed data: {what}"),
        }
    }
}

impl std::error::Error for ImageError {}

/// Size limits checked from the header, before any allocation.
///
/// They bound the pixel count, not the decoder's working memory: on top of
/// the RGBA8 output (4 bytes per pixel), a decoder keeps its own planes. A
/// JPEG with three full-resolution components peaks at about 7 bytes per
/// pixel (its coefficients, 2 bytes per sample, are freed component by
/// component as the planes are built).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeLimits {
    /// Maximum width in pixels.
    pub max_width: u32,
    /// Maximum height in pixels.
    pub max_height: u32,
    /// Maximum `width * height`.
    pub max_pixels: u64,
}

impl Default for DecodeLimits {
    /// 16 384 px per side and 64 Mpx (256 MiB of RGBA8).
    fn default() -> Self {
        Self {
            max_width: 16_384,
            max_height: 16_384,
            max_pixels: 64 * 1024 * 1024,
        }
    }
}

impl DecodeLimits {
    /// `Err(TooLarge)` when `width` x `height` is over the limits.
    pub fn check(&self, width: u32, height: u32) -> Result<(), ImageError> {
        if width > self.max_width
            || height > self.max_height
            || u64::from(width) * u64::from(height) > self.max_pixels
        {
            return Err(ImageError::TooLarge);
        }
        Ok(())
    }
}

/// A decoded RGBA8 image, rows top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub pixels: Vec<u8>,
    /// `true` after [`RgbaImage::premultiplied`].
    pub premultiplied: bool,
}

fn srgb_to_linear() -> &'static [f32; 256] {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0.0; 256];
        for (i, v) in t.iter_mut().enumerate() {
            let c = i as f32 / 255.0;
            *v = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
        }
        t
    })
}

/// Linear (12 bits) to sRGB8, rounded.
fn linear_to_srgb() -> &'static [u8; 4096] {
    static TABLE: OnceLock<[u8; 4096]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u8; 4096];
        for (i, v) in t.iter_mut().enumerate() {
            let l = i as f32 / 4095.0;
            let c = if l <= 0.003_130_8 {
                l * 12.92
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            };
            *v = (c * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
        t
    })
}

impl RgbaImage {
    /// Wraps raw straight RGBA8; `bytes.len()` must be `width * height * 4`.
    pub fn from_rgba(width: u32, height: u32, bytes: Vec<u8>) -> Result<Self, ImageError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or(ImageError::TooLarge)?;
        if width == 0 || height == 0 {
            return Err(ImageError::BadHeader("dimensions"));
        }
        if bytes.len() != expected {
            return Err(ImageError::BadData("pixel buffer size"));
        }
        Ok(Self {
            width,
            height,
            pixels: bytes,
            premultiplied: false,
        })
    }

    /// Premultiplied copy for the GPU: each color is converted to linear
    /// light, multiplied by alpha and encoded back to sRGB. Already
    /// premultiplied images are returned unchanged.
    pub fn premultiplied(mut self) -> Self {
        if self.premultiplied {
            return self;
        }
        premultiply_srgb_in_place(&mut self.pixels);
        self.premultiplied = true;
        self
    }

    /// Number of pixels.
    pub fn pixel_count(&self) -> usize {
        self.width as usize * self.height as usize
    }
}

/// In-place sRGB-correct premultiplication of straight RGBA8 (see
/// [`RgbaImage::premultiplied`]). Opaque pixels are untouched.
pub fn premultiply_srgb_in_place(pixels: &mut [u8]) {
    let to_linear = srgb_to_linear();
    let to_srgb = linear_to_srgb();
    for px in pixels.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a == 255 {
            continue;
        }
        if a == 0 {
            px[..3].fill(0);
            continue;
        }
        let alpha = f32::from(a) / 255.0;
        for c in &mut px[..3] {
            let l = to_linear[usize::from(*c)] * alpha;
            *c = to_srgb[((l * 4095.0 + 0.5) as usize).min(4095)];
        }
    }
}

/// 64-bit content hash (word-at-a-time multiply-rotate; not cryptographic).
pub fn content_hash(bytes: &[u8]) -> u64 {
    const K: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut h = (bytes.len() as u64).wrapping_mul(K);
    let (words, rest) = bytes.as_chunks::<8>();
    for w in words {
        h = (h.rotate_left(23) ^ u64::from_le_bytes(*w)).wrapping_mul(K);
    }
    let mut tail = [0u8; 8];
    tail[..rest.len()].copy_from_slice(rest);
    h = (h.rotate_left(23) ^ u64::from_le_bytes(tail)).wrapping_mul(K);
    h ^ (h >> 29)
}

// ------------------------------------------------- background decode jobs

static DECODE_JOBS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static DECODE_CANCELLED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// An image widget's decode ran on the compute executor. Counted
/// here so the telemetry (`caches.image_decode_jobs`) reports it.
pub fn note_decode_job() {
    DECODE_JOBS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// A queued decode was dropped because no widget wanted it any more.
pub fn note_decode_cancelled() {
    DECODE_CANCELLED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// `(decodes run on the compute executor, decodes cancelled before
/// running)`, process-wide.
pub fn decode_job_stats() -> (u64, u64) {
    (
        DECODE_JOBS.load(std::sync::atomic::Ordering::Relaxed),
        DECODE_CANCELLED.load(std::sync::atomic::Ordering::Relaxed),
    )
}

// ------------------------------------------------- image widgets on screen

/// What an image widget showed at its last visible paint.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImageShown {
    /// Not painted visibly yet, or dropped.
    #[default]
    Nothing,
    /// The placeholder, while the image loads.
    Waiting,
    /// The placeholder, because the load failed.
    Failed,
    /// The image.
    Image,
}

static IMAGES_WAITING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static IMAGES_FAILED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static IMAGES_SHOWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn shown_gauge(shown: ImageShown) -> Option<&'static std::sync::atomic::AtomicU64> {
    match shown {
        ImageShown::Nothing => None,
        ImageShown::Waiting => Some(&IMAGES_WAITING),
        ImageShown::Failed => Some(&IMAGES_FAILED),
        ImageShown::Image => Some(&IMAGES_SHOWN),
    }
}

/// One image widget went from showing `from` to showing `to`. The
/// widget calls it when what it shows changes and with `to` =
/// [`ImageShown::Nothing`] when dropped, so the gauges count the widgets alive.
pub fn note_image_shown(from: ImageShown, to: ImageShown) {
    use std::sync::atomic::Ordering::Relaxed;
    if from == to {
        return;
    }
    if let Some(gauge) = shown_gauge(from) {
        // Never below zero, even if a caller pairs the calls wrongly.
        let mut n = gauge.load(Relaxed);
        while n > 0 {
            match gauge.compare_exchange_weak(n, n - 1, Relaxed, Relaxed) {
                Ok(_) => break,
                Err(now) => n = now,
            }
        }
    }
    if let Some(gauge) = shown_gauge(to) {
        gauge.fetch_add(1, Relaxed);
    }
}

/// Image widgets alive, by what their last visible paint showed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImageWidgets {
    /// On the placeholder while loading. Above zero on a screen at rest, with
    /// no decode running, an image is stuck.
    pub waiting: u64,
    /// On the placeholder because the load failed.
    pub failed: u64,
    /// Showing their image.
    pub shown: u64,
}

/// The gauges of [`note_image_shown`], process-wide.
pub fn image_widgets() -> ImageWidgets {
    use std::sync::atomic::Ordering::Relaxed;
    ImageWidgets {
        waiting: IMAGES_WAITING.load(Relaxed),
        failed: IMAGES_FAILED.load(Relaxed),
        shown: IMAGES_SHOWN.load(Relaxed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "image-png")]
    #[test]
    fn png_and_bmp_round_trip_through_the_in_repo_encoders() {
        let (w, h) = (5u32, 3u32);
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 256) as u8).collect();
        let png = encode_png_rgba(w, h, &rgba).unwrap_or_default();
        let decoded = decode(&png, &DecodeLimits::default());
        assert_eq!(decoded.as_ref().map(|i| &i.pixels), Ok(&rgba));
        let bmp = encode_bmp(w, h, &rgba, true);
        assert_eq!(
            decode(&bmp, &DecodeLimits::default()).map(|i| i.pixels),
            Ok(rgba.clone())
        );
        let opaque: Vec<u8> = rgba
            .chunks(4)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
        let bmp24 = encode_bmp(w, h, &opaque, false);
        assert_eq!(
            decode(&bmp24, &DecodeLimits::default()).map(|i| i.pixels),
            Ok(opaque)
        );
    }

    #[test]
    fn premultiplication_is_linear_light() {
        let mut px = vec![255, 128, 0, 128, 10, 20, 30, 255, 99, 99, 99, 0];
        premultiply_srgb_in_place(&mut px);
        // White at 50 % → linear 0.5 → sRGB ≈ 188.
        assert!((187..=189).contains(&px[0]), "{}", px[0]);
        assert_eq!(&px[4..8], &[10, 20, 30, 255]);
        assert_eq!(&px[8..12], &[0, 0, 0, 0]);
    }

    #[cfg(feature = "image-png")]
    #[test]
    fn limits_reject_before_allocating() {
        let png = encode_png_rgba(4, 4, &[0; 64]).unwrap_or_default();
        let tiny = DecodeLimits {
            max_width: 2,
            max_height: 2,
            max_pixels: 4,
        };
        assert_eq!(decode(&png, &tiny), Err(ImageError::TooLarge));
        assert_eq!(decode(b"GIF89a", &tiny), Err(ImageError::BadSignature));
    }
}
