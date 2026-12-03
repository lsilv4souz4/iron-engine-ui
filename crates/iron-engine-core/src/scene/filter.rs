//! # Canvas filters
//!
//! [`ColorMatrix`] (equivalent to `feColorMatrix` and the CSS color filters) and
//! separable Gaussian blur over **premultiplied** RGBA8 buffers, in the
//! same format as [`Canvas2D`](super::canvas::Canvas2D).
//!
//! * The blur uses an exact Gaussian kernel for `sigma < 2` and three box
//!   passes (W3C) for `sigma >= 2`, with a running sum: O(pixels) cost.
//! * Outside the clipped region the pixels are treated as transparent and are
//!   not written.
// Canvas: hot raster loops (blur/sample); indices come from loops bounded by the buffer dimensions.
#![allow(clippy::indexing_slicing)]

use std::f32::consts::TAU;

/// 4x5 color matrix (rows R,G,B,A; columns r,g,b,a,offset), applied to NON-premultiplied colors in 0..=1 (offset in 0..=1), like feColorMatrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorMatrix(pub [f32; 20]);

/// Builds a matrix from the four rows (R, G, B, A) of five values.
fn rows(r: [f32; 5], g: [f32; 5], b: [f32; 5], a: [f32; 5]) -> ColorMatrix {
    let mut m = [0.0f32; 20];
    for (i, row) in [r, g, b, a].iter().enumerate() {
        m[i * 5..i * 5 + 5].copy_from_slice(row);
    }
    ColorMatrix(m)
}

impl ColorMatrix {
    /// Identity matrix (does not change the color).
    pub const IDENTITY: ColorMatrix = ColorMatrix([
        1.0, 0.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 0.0, 1.0, 0.0,
    ]);

    /// Grayscale using the CSS `grayscale()` matrix (`amount` in 0..=1).
    pub fn grayscale(amount: f32) -> Self {
        let t = 1.0 - amount.clamp(0.0, 1.0);
        rows(
            [
                0.2126 + 0.7874 * t,
                0.7152 - 0.7152 * t,
                0.0722 - 0.0722 * t,
                0.0,
                0.0,
            ],
            [
                0.2126 - 0.2126 * t,
                0.7152 + 0.2848 * t,
                0.0722 - 0.0722 * t,
                0.0,
                0.0,
            ],
            [
                0.2126 - 0.2126 * t,
                0.7152 - 0.7152 * t,
                0.0722 + 0.9278 * t,
                0.0,
                0.0,
            ],
            [0.0, 0.0, 0.0, 1.0, 0.0],
        )
    }

    /// Sepia using the CSS `sepia()` matrix (`amount` in 0..=1).
    pub fn sepia(amount: f32) -> Self {
        let t = 1.0 - amount.clamp(0.0, 1.0);
        rows(
            [
                0.393 + 0.607 * t,
                0.769 - 0.769 * t,
                0.189 - 0.189 * t,
                0.0,
                0.0,
            ],
            [
                0.349 - 0.349 * t,
                0.686 + 0.314 * t,
                0.168 - 0.168 * t,
                0.0,
                0.0,
            ],
            [
                0.272 - 0.272 * t,
                0.534 - 0.534 * t,
                0.131 + 0.869 * t,
                0.0,
                0.0,
            ],
            [0.0, 0.0, 0.0, 1.0, 0.0],
        )
    }

    /// Saturation in the style of `feColorMatrix type="saturate"` (`s` = 1 keeps the color).
    pub fn saturate(s: f32) -> Self {
        let s = s.max(0.0);
        rows(
            [
                0.213 + 0.787 * s,
                0.715 - 0.715 * s,
                0.072 - 0.072 * s,
                0.0,
                0.0,
            ],
            [
                0.213 - 0.213 * s,
                0.715 + 0.285 * s,
                0.072 - 0.072 * s,
                0.0,
                0.0,
            ],
            [
                0.213 - 0.213 * s,
                0.715 - 0.715 * s,
                0.072 + 0.928 * s,
                0.0,
                0.0,
            ],
            [0.0, 0.0, 0.0, 1.0, 0.0],
        )
    }

    /// Hue rotation in degrees, like `feColorMatrix type="hueRotate"`.
    pub fn hue_rotate(degrees: f32) -> Self {
        let rad = degrees.to_radians();
        let (s, c) = (rad.sin(), rad.cos());
        rows(
            [
                0.213 + c * 0.787 - s * 0.213,
                0.715 - c * 0.715 - s * 0.715,
                0.072 - c * 0.072 + s * 0.928,
                0.0,
                0.0,
            ],
            [
                0.213 - c * 0.213 + s * 0.143,
                0.715 + c * 0.285 + s * 0.140,
                0.072 - c * 0.072 - s * 0.283,
                0.0,
                0.0,
            ],
            [
                0.213 - c * 0.213 - s * 0.787,
                0.715 - c * 0.715 + s * 0.715,
                0.072 + c * 0.928 + s * 0.072,
                0.0,
                0.0,
            ],
            [0.0, 0.0, 0.0, 1.0, 0.0],
        )
    }

    /// Brightness: multiplies the RGB channels by `k`.
    pub fn brightness(k: f32) -> Self {
        let k = k.max(0.0);
        rows(
            [k, 0.0, 0.0, 0.0, 0.0],
            [0.0, k, 0.0, 0.0, 0.0],
            [0.0, 0.0, k, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0, 0.0],
        )
    }

    /// Contrast around 0.5: `(c - 0.5) * k + 0.5`.
    pub fn contrast(k: f32) -> Self {
        let k = k.max(0.0);
        let o = 0.5 - 0.5 * k;
        rows(
            [k, 0.0, 0.0, 0.0, o],
            [0.0, k, 0.0, 0.0, o],
            [0.0, 0.0, k, 0.0, o],
            [0.0, 0.0, 0.0, 1.0, 0.0],
        )
    }

    /// Color inversion using the CSS `invert()` matrix (`amount` in 0..=1).
    pub fn invert(amount: f32) -> Self {
        let a = amount.clamp(0.0, 1.0);
        let d = 1.0 - 2.0 * a;
        rows(
            [d, 0.0, 0.0, 0.0, a],
            [0.0, d, 0.0, 0.0, a],
            [0.0, 0.0, d, 0.0, a],
            [0.0, 0.0, 0.0, 1.0, 0.0],
        )
    }

    /// Opacity: multiplies the alpha channel by `k` (in 0..=1).
    pub fn opacity(k: f32) -> Self {
        let k = k.clamp(0.0, 1.0);
        rows(
            [1.0, 0.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, k, 0.0],
        )
    }

    /// Composition: applies `self` first and then `next`. Intermediate values are not clamped.
    pub fn then(self, next: ColorMatrix) -> Self {
        let (m, n) = (&self.0, &next.0);
        let mut out = [0.0f32; 20];
        for i in 0..4 {
            for j in 0..4 {
                out[i * 5 + j] = (0..4).map(|k| n[i * 5 + k] * m[k * 5 + j]).sum();
            }
            out[i * 5 + 4] =
                (0..4).map(|k| n[i * 5 + k] * m[k * 5 + 4]).sum::<f32>() + n[i * 5 + 4];
        }
        ColorMatrix(out)
    }

    /// Applies the matrix to a non-premultiplied color in 0..=1, clamping to 0..=1.
    pub fn apply(&self, rgba: [f32; 4]) -> [f32; 4] {
        let m = &self.0;
        let mut out = [0.0f32; 4];
        for (i, o) in out.iter_mut().enumerate() {
            let v: f32 = (0..4).map(|j| m[i * 5 + j] * rgba[j]).sum::<f32>() + m[i * 5 + 4];
            *o = v.clamp(0.0, 1.0);
        }
        out
    }
}

/// Canvas filter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CanvasFilter {
    /// Gaussian blur with standard deviation in px.
    Blur(f32),
    /// Color matrix.
    Color(ColorMatrix),
}

/// 1D blur pass: normalized (centered) kernel or box with `left` and `right` neighbors.
#[derive(Debug, Clone)]
enum Pass {
    /// Weight kernel (odd length, center in the middle).
    Kernel(Vec<f32>),
    /// Box average over `[i - left, i + right]`.
    Box { left: usize, right: usize },
}

impl Pass {
    /// Applies the pass to a row; outside the row the value is zero.
    fn apply(&self, input: &[f32], out: &mut [f32]) {
        let n = input.len();
        match self {
            Pass::Kernel(w) => {
                let r = (w.len() / 2) as isize;
                for (i, o) in out.iter_mut().enumerate() {
                    let mut s = 0.0f32;
                    for (k, wk) in w.iter().enumerate() {
                        let j = i as isize + k as isize - r;
                        if j >= 0 && (j as usize) < n {
                            s += wk * input[j as usize];
                        }
                    }
                    *o = s;
                }
            }
            Pass::Box { left, right } => {
                let n_i = n as isize;
                let (l, r) = (*left as isize, *right as isize);
                let inv = 1.0 / (left + right + 1) as f32;
                let get = |j: isize| -> f32 {
                    if j >= 0 && j < n_i {
                        input[j as usize]
                    } else {
                        0.0
                    }
                };
                let mut acc = 0.0f32;
                for j in (-l).max(0)..=r.min(n_i - 1) {
                    acc += input[j as usize];
                }
                for (i, o) in out.iter_mut().enumerate() {
                    let i = i as isize;
                    *o = acc * inv;
                    acc += get(i + 1 + r) - get(i - l);
                }
            }
        }
    }
}

/// Blur passes for one axis: exact kernel for `sigma < 2`, otherwise three W3C boxes.
fn blur_passes(sigma: f32) -> Vec<Pass> {
    if sigma < 2.0 {
        let r = (3.0 * sigma).ceil() as usize;
        let mut k: Vec<f32> = (0..=2 * r)
            .map(|i| {
                let d = i as f32 - r as f32;
                (-(d * d) / (2.0 * sigma * sigma)).exp()
            })
            .collect();
        let total: f32 = k.iter().sum();
        for v in k.iter_mut() {
            *v /= total;
        }
        vec![Pass::Kernel(k)]
    } else {
        let d = ((sigma * 3.0 * TAU.sqrt() / 4.0 + 0.5).floor() as usize).min(1 << 30);
        if d % 2 == 1 {
            let h = (d - 1) / 2;
            vec![Pass::Box { left: h, right: h }; 3]
        } else {
            let h = d / 2;
            vec![
                Pass::Box {
                    left: h,
                    right: h - 1,
                },
                Pass::Box {
                    left: h - 1,
                    right: h,
                },
                Pass::Box { left: h, right: h },
            ]
        }
    }
}

/// Dimensions of a working region in f32 with `ch` channels per pixel.
struct Grid {
    /// Width of the region.
    w: usize,
    /// Height of the region.
    h: usize,
    /// Channels per pixel.
    ch: usize,
}

/// Applies a pass to all rows of an axis (horizontal or vertical).
fn run_axis(
    buf: &mut [f32],
    g: &Grid,
    horizontal: bool,
    pass: &Pass,
    scratch: &mut (Vec<f32>, Vec<f32>),
) {
    let (n, lines) = if horizontal { (g.w, g.h) } else { (g.h, g.w) };
    let (lin, lout) = scratch;
    for line in 0..lines {
        for c in 0..g.ch {
            let idx = |i: usize| -> usize {
                if horizontal {
                    (line * g.w + i) * g.ch + c
                } else {
                    (i * g.w + line) * g.ch + c
                }
            };
            lin.clear();
            lin.extend((0..n).map(|i| buf[idx(i)]));
            lout.clear();
            lout.resize(n, 0.0);
            pass.apply(lin, lout);
            for (i, v) in lout.iter().enumerate() {
                buf[idx(i)] = *v;
            }
        }
    }
}

/// Converts a 0..=255 value to u8 with rounding.
fn to_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// Separable Gaussian blur with `channels` channels (4 = premultiplied RGBA, 1 = mask).
fn blur_channels(
    data: &mut [u8],
    width: u32,
    height: u32,
    channels: usize,
    region: [i32; 4],
    sigma: f32,
) {
    if !(sigma.is_finite() && sigma > 0.0) {
        return;
    }
    let (w, h) = (width as usize, height as usize);
    let Some(len) = w.checked_mul(h).and_then(|n| n.checked_mul(channels)) else {
        return;
    };
    if data.len() < len {
        return;
    }
    let x0 = region[0].clamp(0, width as i32) as usize;
    let y0 = region[1].clamp(0, height as i32) as usize;
    let x1 = region[2].clamp(0, width as i32) as usize;
    let y1 = region[3].clamp(0, height as i32) as usize;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (rw, rh) = (x1 - x0, y1 - y0);
    let g = Grid {
        w: rw,
        h: rh,
        ch: channels,
    };

    let mut buf = vec![0.0f32; rw * rh * channels];
    for y in 0..rh {
        for x in 0..rw {
            let src = ((y0 + y) * w + (x0 + x)) * channels;
            let dst = (y * rw + x) * channels;
            for c in 0..channels {
                buf[dst + c] = data[src + c] as f32;
            }
        }
    }

    let passes = blur_passes(sigma);
    let mut scratch = (Vec::new(), Vec::new());
    for pass in &passes {
        run_axis(&mut buf, &g, true, pass, &mut scratch);
    }
    for pass in &passes {
        run_axis(&mut buf, &g, false, pass, &mut scratch);
    }

    for y in 0..rh {
        for x in 0..rw {
            let src = (y * rw + x) * channels;
            let dst = ((y0 + y) * w + (x0 + x)) * channels;
            if channels == 4 {
                let a = to_u8(buf[src + 3]);
                data[dst + 3] = a;
                for c in 0..3 {
                    data[dst + c] = to_u8(buf[src + c]).min(a);
                }
            } else {
                for c in 0..channels {
                    data[dst + c] = to_u8(buf[src + c]);
                }
            }
        }
    }
}

/// Gaussian blur of a premultiplied RGBA8 buffer, restricted to the rectangle `region` = [x0,y0,x1,y1) in pixels (clamped to the buffer); pixels outside the region are treated as transparent and are not written. sigma <= 0 or not finite: no-op. Separable. For sigma < 2.0 use an exact normalized gaussian kernel of radius ceil(3*sigma); for sigma >= 2.0 use three successive box blurs per axis with the W3C box size d = floor(sigma*3*sqrt(2*pi)/4 + 0.5), with a running sum. Round to nearest; color stays <= alpha.
pub fn gaussian_blur(pixels: &mut [u8], width: u32, height: u32, region: [i32; 4], sigma: f32) {
    blur_channels(pixels, width, height, 4, region, sigma);
}

/// Same for a single 8-bit channel (alpha masks used by shadows).
pub fn gaussian_blur_a8(mask: &mut [u8], width: u32, height: u32, region: [i32; 4], sigma: f32) {
    blur_channels(mask, width, height, 1, region, sigma);
}

/// How far (px) a blur of `sigma` spreads: ceil(3*sigma) (0 for sigma<=0). Used to grow bounding boxes.
pub fn blur_extent(sigma: f32) -> i32 {
    if sigma.is_finite() && sigma > 0.0 {
        (3.0 * sigma).ceil() as i32
    } else {
        0
    }
}

/// Applies the matrix to a premultiplied RGBA8 pixel (undoes the premultiplication, applies, and premultiplies again).
fn color_matrix_pixel(px: &mut [u8], m: &ColorMatrix) {
    let alpha = px[3];
    let ua = alpha as f32 / 255.0;
    let color = |c: usize| -> f32 {
        if alpha == 0 {
            0.0
        } else {
            (px[c] as f32 / alpha as f32).min(1.0)
        }
    };
    let out = m.apply([color(0), color(1), color(2), ua]);
    let a = to_u8(out[3] * 255.0);
    px[3] = a;
    for c in 0..3 {
        px[c] = to_u8(out[c] * out[3] * 255.0).min(a);
    }
}

/// Apply the matrix to every pixel of a premultiplied RGBA8 buffer (unpremultiply, apply, premultiply).
pub fn apply_color_matrix(pixels: &mut [u8], m: &ColorMatrix) {
    for i in 0..pixels.len() / 4 {
        color_matrix_pixel(&mut pixels[i * 4..i * 4 + 4], m);
    }
}

/// Apply a filter chain in order (Blur sigma already in px) to the region.
pub fn apply_filters(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    region: [i32; 4],
    filters: &[CanvasFilter],
) {
    for f in filters {
        match *f {
            CanvasFilter::Blur(sigma) => gaussian_blur(pixels, width, height, region, sigma),
            CanvasFilter::Color(m) => {
                let x0 = region[0].clamp(0, width as i32) as usize;
                let y0 = region[1].clamp(0, height as i32) as usize;
                let x1 = region[2].clamp(0, width as i32) as usize;
                let y1 = region[3].clamp(0, height as i32) as usize;
                if x1 <= x0 || y1 <= y0 {
                    continue;
                }
                let w = width as usize;
                for y in y0..y1 {
                    let start = (y * w + x0) * 4;
                    let end = (y * w + x1) * 4;
                    if end > pixels.len() {
                        break;
                    }
                    for i in start / 4..end / 4 {
                        color_matrix_pixel(&mut pixels[i * 4..i * 4 + 4], &m);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compares with absolute tolerance.
    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    /// Sum of the alpha channels of an RGBA8 buffer.
    fn alpha_sum(buf: &[u8]) -> u64 {
        buf.chunks(4).map(|p| p[3] as u64).sum()
    }

    #[test]
    fn blur_single_pixel_matches_gaussian_weights() {
        let (w, h) = (21usize, 21usize);
        let mut buf = vec![0u8; w * h * 4];
        let c = (10 * w + 10) * 4;
        buf[c..c + 4].copy_from_slice(&[255, 255, 255, 255]);
        gaussian_blur(&mut buf, 21, 21, [0, 0, 21, 21], 1.0);
        let a = |x: usize, y: usize| buf[(y * w + x) * 4 + 3] as i32;
        // Pesos 1D normalizados (sigma 1): w0=0.39905, w1=0.24204, w2=0.05401; 2D = produto.
        assert!((a(10, 10) - 41).abs() <= 2, "centro {}", a(10, 10));
        assert!((a(11, 10) - 25).abs() <= 2, "vizinho {}", a(11, 10));
        assert!((a(11, 11) - 15).abs() <= 2, "diagonal {}", a(11, 11));
        assert!((a(12, 10) - 5).abs() <= 2, "second neighbor {}", a(12, 10));
        // Opaque white: color equal to the alpha.
        assert_eq!(buf[c], buf[c + 3]);
    }

    #[test]
    fn blur_preserves_alpha_mass() {
        for sigma in [1.0f32, 4.0] {
            let (w, h) = (81usize, 81usize);
            let mut buf = vec![0u8; w * h * 4];
            for y in 30..51 {
                for x in 30..51 {
                    let i = (y * w + x) * 4;
                    buf[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
            let before = alpha_sum(&buf) as f64;
            gaussian_blur(&mut buf, 81, 81, [0, 0, 81, 81], sigma);
            let after = alpha_sum(&buf) as f64;
            assert!(
                (after - before).abs() / before < 0.01,
                "sigma {sigma}: before {before}, after {after}"
            );
        }
    }

    #[test]
    fn blur_uniform_interior_unchanged() {
        let (w, h) = (40usize, 40usize);
        let mut buf = vec![0u8; w * h * 4];
        for p in buf.chunks_mut(4) {
            p.copy_from_slice(&[200, 100, 50, 255]);
        }
        gaussian_blur(&mut buf, 40, 40, [0, 0, 40, 40], 2.0);
        for y in 10..30 {
            for x in 10..30 {
                let i = (y * w + x) * 4;
                assert_eq!(&buf[i..i + 4], &[200, 100, 50, 255], "pixel {x},{y}");
            }
        }
    }

    #[test]
    fn blur_region_leaves_outside_untouched() {
        let (w, h) = (20usize, 20usize);
        let mut buf = vec![0u8; w * h * 4];
        for p in buf.chunks_mut(4) {
            p.copy_from_slice(&[255, 255, 255, 255]);
        }
        let original = buf.clone();
        gaussian_blur(&mut buf, 20, 20, [5, 5, 15, 15], 2.0);
        for y in 0..h {
            for x in 0..w {
                let inside = (5..15).contains(&x) && (5..15).contains(&y);
                let i = (y * w + x) * 4;
                if !inside {
                    assert_eq!(buf[i..i + 4], original[i..i + 4], "outside at {x},{y}");
                }
            }
        }
        // Inside the region, the edge falls off because of the outer zero.
        assert!(buf[(5 * w + 5) * 4 + 3] < 255);
    }

    #[test]
    fn blur_keeps_color_le_alpha() {
        let (w, h) = (32usize, 32usize);
        let mut buf = vec![0u8; w * h * 4];
        for i in 0..w * h {
            let a = ((i * 37) % 256) as u32;
            let c = ((i * 11) % 256) as u32;
            let p = &mut buf[i * 4..i * 4 + 4];
            p[3] = a as u8;
            p[0] = (a * c / 255) as u8;
            p[1] = (a * (255 - c) / 255) as u8;
            p[2] = (a / 2) as u8;
        }
        for sigma in [1.3f32, 2.5] {
            let mut b = buf.clone();
            gaussian_blur(&mut b, 32, 32, [0, 0, 32, 32], sigma);
            for p in b.chunks(4) {
                assert!(p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);
            }
        }
    }

    #[test]
    fn blur_extent_values() {
        assert_eq!(blur_extent(1.0), 3);
        assert_eq!(blur_extent(0.0), 0);
        assert_eq!(blur_extent(-2.0), 0);
        assert_eq!(blur_extent(f32::NAN), 0);
    }

    #[test]
    fn grayscale_red_is_luminance() {
        let mut px = [255u8, 0, 0, 255];
        apply_color_matrix(&mut px, &ColorMatrix::grayscale(1.0));
        assert_eq!(px, [54, 54, 54, 255]);
    }

    #[test]
    fn invert_matches_expected() {
        let mut px = [10u8, 20, 30, 255];
        apply_color_matrix(&mut px, &ColorMatrix::invert(1.0));
        assert_eq!(px, [245, 235, 225, 255]);
    }

    #[test]
    fn identity_and_neutral_matrices() {
        let mut px = [12u8, 150, 99, 180];
        let before = px;
        apply_color_matrix(&mut px, &ColorMatrix::IDENTITY);
        assert_eq!(px, before);
        let h0 = ColorMatrix::hue_rotate(0.0);
        for (a, b) in h0.0.iter().zip(ColorMatrix::IDENTITY.0.iter()) {
            assert!(close(*a, *b, 1e-6));
        }
        let s1 = ColorMatrix::saturate(1.0);
        for (a, b) in s1.0.iter().zip(ColorMatrix::IDENTITY.0.iter()) {
            assert!(close(*a, *b, 1e-6));
        }
    }

    #[test]
    fn then_equals_sequential_application() {
        let a = ColorMatrix::brightness(0.5);
        let b = ColorMatrix::invert(1.0);
        let c = a.then(b);
        let input = [0.8f32, 0.4, 0.2, 1.0];
        let seq = b.apply(a.apply(input));
        let comp = c.apply(input);
        for i in 0..4 {
            assert!(close(seq[i], comp[i], 1e-5), "canal {i}");
        }
        assert!(close(comp[0], 0.6, 1e-5));
        assert!(close(comp[1], 0.8, 1e-5));
        assert!(close(comp[2], 0.9, 1e-5));
    }

    #[test]
    fn half_transparent_pixel_stays_premultiplied() {
        // Pure red with alpha ~0.5, premultiplied.
        let mut px = [128u8, 0, 0, 128];
        apply_color_matrix(&mut px, &ColorMatrix::brightness(0.5));
        assert!((px[0] as i32 - 64).abs() <= 1, "r {}", px[0]);
        assert_eq!(px[3], 128);
        let mut px = [128u8, 0, 0, 128];
        apply_color_matrix(&mut px, &ColorMatrix::opacity(0.5));
        assert!((px[0] as i32 - 64).abs() <= 1, "r {}", px[0]);
        assert!((px[3] as i32 - 64).abs() <= 1, "a {}", px[3]);
        assert!(px[0] <= px[3]);
    }

    #[test]
    fn apply_filters_respects_region_for_color() {
        let mut buf = vec![0u8; 4 * 4 * 4];
        for p in buf.chunks_mut(4) {
            p.copy_from_slice(&[255, 255, 255, 255]);
        }
        apply_filters(
            &mut buf,
            4,
            4,
            [1, 1, 3, 3],
            &[CanvasFilter::Color(ColorMatrix::invert(1.0))],
        );
        assert_eq!(&buf[0..4], &[255, 255, 255, 255]);
        let inside = (4 + 1) * 4;
        assert_eq!(&buf[inside..inside + 4], &[0, 0, 0, 255]);
    }
}
