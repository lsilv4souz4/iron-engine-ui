//! Square PNG icons of the sizes each store asks for, from one source PNG,
//! with the in-house codecs of `iron_engine_core::image`.

use crate::ExportError;
use iron_engine_core::image::{decode_png, encode_png_rgba, DecodeLimits};

/// PNG file signature.
pub(crate) const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// `true` when `bytes` start with the PNG signature.
pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(PNG_SIGNATURE)
}

/// Resamples the PNG `png` into a `size` x `size` PNG. The image is scaled
/// to fit and centred; the uncovered part stays transparent. Each output
/// pixel averages the source area it covers (alpha-weighted), so a large
/// icon scales down without aliasing.
pub fn square_png(png: &[u8], size: u32) -> Result<Vec<u8>, ExportError> {
    if size == 0 || size > 4096 {
        return Err(ExportError::invalid(
            "icon size",
            format!("{size} (1 to 4096)"),
        ));
    }
    let image = decode_png(png, &DecodeLimits::default())
        .map_err(|e| ExportError::Image(format!("{e:?}")))?;
    let (w, h) = (image.width, image.height);
    if w == 0 || h == 0 {
        return Err(ExportError::Image("empty image".into()));
    }
    let src = Source {
        pixels: &image.pixels,
        width: w as usize,
        premultiplied: image.premultiplied,
    };
    // Fit: the longer side spans `size`.
    let scale = f64::from(size) / f64::from(w.max(h));
    let (dw, dh) = (f64::from(w) * scale, f64::from(h) * scale);
    let (ox, oy) = ((f64::from(size) - dw) / 2.0, (f64::from(size) - dh) / 2.0);
    // One output pixel, measured in source pixels.
    let area = 1.0 / (scale * scale);
    let n = size as usize;
    let mut out = vec![0u8; n * n * 4];
    for (index, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((index % n) as f64, (index / n) as f64);
        // The output pixel in source coordinates.
        let sx0 = ((x - ox) / scale).max(0.0);
        let sx1 = ((x + 1.0 - ox) / scale).min(f64::from(w));
        let sy0 = ((y - oy) / scale).max(0.0);
        let sy1 = ((y + 1.0 - oy) / scale).min(f64::from(h));
        if sx1 <= sx0 || sy1 <= sy0 {
            continue;
        }
        *px = src.average(sx0, sx1, sy0, sy1, area);
    }
    encode_png_rgba(size, size, &out).map_err(|e| ExportError::Image(format!("{e:?}")))
}

struct Source<'a> {
    pixels: &'a [u8],
    width: usize,
    premultiplied: bool,
}

impl Source<'_> {
    /// Straight RGBA8 average of the source rectangle `[x0, x1) x [y0, y1)`
    /// over the output pixel's whole `area` (so a pixel half off the image
    /// is half transparent).
    fn average(&self, x0: f64, x1: f64, y0: f64, y1: f64, area: f64) -> [u8; 4] {
        let mut sum = [0f64; 4];
        let mut y = y0.floor();
        while y < y1 {
            let cover_y = (y + 1.0).min(y1) - y.max(y0);
            let mut x = x0.floor();
            while x < x1 {
                let cover_x = (x + 1.0).min(x1) - x.max(x0);
                let weight = cover_x * cover_y;
                let at = (y as usize * self.width + x as usize) * 4;
                if let Some(p) = self.pixels.get(at..at + 4) {
                    let a = f64::from(p.get(3).copied().unwrap_or(0)) / 255.0;
                    let k = if self.premultiplied { 1.0 } else { a };
                    for (s, c) in sum.iter_mut().zip(p.iter().take(3)) {
                        *s += f64::from(*c) * k * weight;
                    }
                    sum[3] += a * weight;
                }
                x += 1.0;
            }
            y += 1.0;
        }
        let alpha = sum[3] / area;
        if alpha <= 0.0 {
            return [0; 4];
        }
        let channel = |v: f64| (v / (alpha * area)).round().clamp(0.0, 255.0) as u8;
        [
            channel(sum[0]),
            channel(sum[1]),
            channel(sum[2]),
            (alpha * 255.0).round().clamp(0.0, 255.0) as u8,
        ]
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let pixels: Vec<u8> = (0..w * h).flat_map(|_| rgba).collect();
        encode_png_rgba(w, h, &pixels).unwrap()
    }

    fn pixels(png: &[u8]) -> (u32, u32, Vec<u8>) {
        let image = decode_png(png, &DecodeLimits::default()).unwrap();
        (image.width, image.height, image.pixels)
    }

    #[test]
    fn a_solid_square_keeps_its_colour_at_every_size() {
        let source = png(64, 64, [200, 40, 10, 255]);
        for size in [1, 44, 50, 150, 192] {
            let (w, h, px) = pixels(&square_png(&source, size).unwrap());
            assert_eq!((w, h), (size, size));
            assert!(px.chunks(4).all(|p| p == [200, 40, 10, 255]), "size {size}");
        }
    }

    #[test]
    fn a_wide_image_is_centred_with_transparent_bands() {
        let source = png(40, 20, [0, 0, 255, 255]);
        let (_, _, px) = pixels(&square_png(&source, 20).unwrap());
        let at = |x: usize, y: usize| &px[(y * 20 + x) * 4..(y * 20 + x) * 4 + 4];
        assert_eq!(at(10, 0)[3], 0, "top band");
        assert_eq!(at(10, 19)[3], 0, "bottom band");
        assert_eq!(at(10, 10), [0, 0, 255, 255]);
    }

    #[test]
    fn transparent_pixels_do_not_darken_the_average() {
        // Left half red and opaque, right half black and fully transparent.
        let pixels_in: Vec<u8> = (0..4 * 2)
            .flat_map(|i| {
                if i % 4 < 2 {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 0, 0]
                }
            })
            .collect();
        let source = encode_png_rgba(4, 2, &pixels_in).unwrap();
        let (_, _, px) = pixels(&square_png(&source, 1).unwrap());
        assert_eq!(px[0], 255, "red stays red");
        assert!((px[3] as i32 - 64).abs() <= 1, "alpha {}", px[3]);
    }

    #[test]
    fn bad_input_is_an_error() {
        assert!(square_png(b"not a png", 10).is_err());
        assert!(square_png(&png(2, 2, [0; 4]), 0).is_err());
    }
}
