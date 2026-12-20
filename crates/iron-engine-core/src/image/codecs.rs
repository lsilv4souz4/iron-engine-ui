//! Format detection, decode by signature and the decode cache (feature `image-png`).
use super::{
    content_hash, decode_bmp, decode_jpeg, decode_png, decode_webp, is_bmp, is_jpeg, is_png,
    is_webp, DecodeLimits, ImageError, RgbaImage,
};
use iron_engine_runtime::guardian::{Cache, CacheUsage};
use std::sync::{Arc, Mutex, OnceLock};

/// Supported encoded formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageFormat {
    /// PNG image.
    Png,
    /// BMP image.
    Bmp,
    /// JPEG image (baseline or progressive).
    Jpeg,
    /// WebP image (lossy, lossless or animated).
    WebP,
}

/// Detects the format from the signature.
pub fn detect_format(bytes: &[u8]) -> Option<ImageFormat> {
    if is_png(bytes) {
        Some(ImageFormat::Png)
    } else if is_jpeg(bytes) {
        Some(ImageFormat::Jpeg)
    } else if is_webp(bytes) {
        Some(ImageFormat::WebP)
    } else if is_bmp(bytes) {
        Some(ImageFormat::Bmp)
    } else {
        None
    }
}

/// Decodes PNG, BMP, JPEG or WebP (by signature) into straight RGBA8.
pub fn decode(bytes: &[u8], limits: &DecodeLimits) -> Result<RgbaImage, ImageError> {
    match detect_format(bytes) {
        Some(ImageFormat::Png) => decode_png(bytes, limits),
        Some(ImageFormat::Bmp) => decode_bmp(bytes, limits),
        Some(ImageFormat::Jpeg) => decode_jpeg(bytes, limits),
        Some(ImageFormat::WebP) => decode_webp(bytes, limits),
        None => Err(ImageError::BadSignature),
    }
}

/// Pixel size read from the header of any format [`decode`] knows,
/// without decoding (`None` for unknown or truncated headers). Cheap: it
/// reads a few bytes (JPEG: walks the marker segments up to the frame
/// header).
pub fn probe_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let be32 = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    };
    let le32 = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]).unsigned_abs())
    };
    match detect_format(bytes)? {
        ImageFormat::Png => Some((be32(16)?, be32(20)?)),
        ImageFormat::Bmp => Some((le32(18)?, le32(22)?)),
        ImageFormat::WebP => super::webp_dimensions(bytes),
        ImageFormat::Jpeg => jpeg_dimensions(bytes),
    }
}

/// Width and height from the first SOF segment.
fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        // Markers may be preceded by any number of 0xFF fill bytes.
        while *bytes.get(at)? == 0xff && *bytes.get(at + 1)? == 0xff {
            at += 1;
        }
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        let len = usize::from(u16::from_be_bytes([
            *bytes.get(at + 2)?,
            *bytes.get(at + 3)?,
        ]));
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let h = u16::from_be_bytes([*bytes.get(at + 5)?, *bytes.get(at + 6)?]);
            let w = u16::from_be_bytes([*bytes.get(at + 7)?, *bytes.get(at + 8)?]);
            return Some((u32::from(w), u32::from(h)));
        }
        if marker == 0xd9 || marker == 0xda || len < 2 {
            return None;
        }
        at += 2 + len;
    }
}

/// Bytes of decoded pixels kept by [`decode_cached`] (LRU beyond this).
pub const DECODE_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// A decoded, premultiplied image whose pixels are shared (cheap to clone;
/// `TextureHandle::create_shared` takes the same `Arc` without copying).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// RGBA8 pixel data, shared without copying.
    pub pixels: Arc<Vec<u8>>,
}

#[derive(Default)]
struct DecodeCache {
    entries: Vec<(u64, usize, SharedImage)>,
    decodes: u64,
    hits: u64,
    evictions: u64,
}

fn cache() -> &'static Mutex<DecodeCache> {
    static CACHE: OnceLock<Mutex<DecodeCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        iron_engine_runtime::guardian::register_cache(&INVENTORY);
        Mutex::new(DecodeCache::default())
    })
}

/// The decoded images in the guardian's inventory.
static INVENTORY: Cache = Cache::new(
    "image.decode",
    || {
        let s = decode_cache_stats();
        CacheUsage {
            bytes: s.bytes as u64,
            budget_bytes: Some(DECODE_CACHE_BYTES as u64),
            entries: s.entries as u64,
            hits: Some(s.hits),
            misses: Some(s.decodes),
            evictions: Some(s.evictions),
        }
    },
    |_| {
        // Dropping pixels something still shows frees nothing and would cost a
        // second copy when it is asked for again.
        let mut freed = 0;
        let mut c = cache().lock().unwrap_or_else(|p| p.into_inner());
        c.entries.retain(|(_, _, image)| {
            let shown = Arc::strong_count(&image.pixels) > 1;
            if !shown {
                freed += image.pixels.len();
            }
            shown
        });
        c.entries.shrink_to_fit();
        freed
    },
);

/// Counters of [`decode_cached`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DecodeCacheStats {
    /// Real decodes (cache misses that decoded successfully).
    pub decodes: u64,
    /// Number of decodes that were served from the cache.
    pub hits: u64,
    /// Number of cached entries.
    pub entries: usize,
    /// Total bytes held by the cache.
    pub bytes: usize,
    /// Images dropped to stay inside [`DECODE_CACHE_BYTES`].
    pub evictions: u64,
}

/// Empties the decode cache (the counters stay). Images already on
/// screen keep their pixels; the next [`decode_cached`] of any content
/// decodes again, as on a first visit.
pub fn clear_decode_cache() {
    cache()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .entries
        .clear();
}

/// Snapshot of the decode cache counters (process-wide).
pub fn decode_cache_stats() -> DecodeCacheStats {
    let c = cache().lock().unwrap_or_else(|p| p.into_inner());
    DecodeCacheStats {
        decodes: c.decodes,
        hits: c.hits,
        entries: c.entries.len(),
        bytes: c.entries.iter().map(|e| e.2.pixels.len()).sum(),
        evictions: c.evictions,
    }
}

/// Decodes (any format of [`decode`]) once per content and returns the shared,
/// **premultiplied** image. Same bytes → the same pixel `Arc`, no second decode.
pub fn decode_cached(bytes: &[u8]) -> Result<SharedImage, ImageError> {
    let key = content_hash(bytes);
    {
        let mut c = cache().lock().unwrap_or_else(|p| p.into_inner());
        if let Some(i) = c
            .entries
            .iter()
            .position(|e| e.0 == key && e.1 == bytes.len())
        {
            let entry = c.entries.remove(i);
            let image = entry.2.clone();
            c.entries.push(entry);
            c.hits += 1;
            return Ok(image);
        }
    }
    let decoded = decode(bytes, &DecodeLimits::default())?.premultiplied();
    let image = SharedImage {
        width: decoded.width,
        height: decoded.height,
        pixels: Arc::new(decoded.pixels),
    };
    let mut c = cache().lock().unwrap_or_else(|p| p.into_inner());
    c.decodes += 1;
    c.entries.push((key, bytes.len(), image.clone()));
    let mut total: usize = c.entries.iter().map(|e| e.2.pixels.len()).sum();
    while total > DECODE_CACHE_BYTES && c.entries.len() > 1 {
        let old = c.entries.remove(0);
        total -= old.2.pixels.len();
        c.evictions += 1;
    }
    Ok(image)
}
