//! # Images and sampling
//!
//! [`ImageData`] holds RGBA8 pixels that are **not** premultiplied (like HTML's
//! `ImageData`). [`Bitmap`] holds premultiplied pixels with an optional mipmap
//! chain and samples with [`ImageFilter`] filters and [`Wrap`] repetition.
//! Sampling coordinates are in level-0 texels; texel `i` covers `[i, i+1)` and
//! its center is `i + 0.5`.
// Canvas: hot raster loops (blur/sample); indices come from loops bounded by the buffer dimensions.
#![allow(clippy::indexing_slicing)]

/// RGBA8 pixels that are NOT premultiplied (like HTML's ImageData).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImageData {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// RGBA bytes, row by row (`width * height * 4`).
    pub data: Vec<u8>,
}

/// Number of bytes of a `width x height` RGBA image, or `None` on overflow.
fn byte_len(width: u32, height: u32) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)
}

impl ImageData {
    /// Transparent image of `width x height`.
    pub fn new(width: u32, height: u32) -> Self {
        let len = byte_len(width, height).unwrap_or(0);
        Self {
            width,
            height,
            data: vec![0; len],
        }
    }

    /// Creates from non-premultiplied RGBA bytes; `None` if the size does not match.
    pub fn from_rgba(width: u32, height: u32, data: Vec<u8>) -> Option<Self> {
        if byte_len(width, height)? != data.len() {
            return None;
        }
        Some(Self {
            width,
            height,
            data,
        })
    }

    /// Creates from premultiplied bytes, undoing the premultiplication with rounding.
    pub fn from_premultiplied(width: u32, height: u32, premul: &[u8]) -> Option<Self> {
        if byte_len(width, height)? != premul.len() {
            return None;
        }
        let mut data = vec![0u8; premul.len()];
        for i in 0..premul.len() / 4 {
            let p = &premul[i * 4..i * 4 + 4];
            let o = &mut data[i * 4..i * 4 + 4];
            let a = p[3];
            if a == 0 {
                continue;
            }
            for c in 0..3 {
                let v = (p[c] as u32 * 255 + a as u32 / 2) / a as u32;
                o[c] = v.min(255) as u8;
            }
            o[3] = a;
        }
        Some(Self {
            width,
            height,
            data,
        })
    }

    /// Premultiplied bytes (`data.len()` bytes; incomplete bytes are zeroed).
    pub fn to_premultiplied(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.data.len()];
        for i in 0..self.data.len() / 4 {
            let p = &self.data[i * 4..i * 4 + 4];
            let o = &mut out[i * 4..i * 4 + 4];
            let a = p[3] as u32;
            for c in 0..3 {
                o[c] = ((p[c] as u32 * a + 127) / 255) as u8;
            }
            o[3] = p[3];
        }
        out
    }

    /// Pixel `(x, y)` or `None` outside the image.
    pub fn get(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        let p = self.data.get(i..i + 4)?;
        Some([p[0], p[1], p[2], p[3]])
    }

    /// Writes pixel `(x, y)`; does nothing outside the image.
    pub fn set(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x >= self.width || y >= self.height {
            return;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        if let Some(p) = self.data.get_mut(i..i + 4) {
            p.copy_from_slice(&rgba);
        }
    }
}

/// Image scaling filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ImageFilter {
    /// Texel that contains the point.
    Nearest,
    /// Linear interpolation of 4 texels.
    #[default]
    Bilinear,
    /// Catmull-Rom of 16 texels.
    Bicubic,
}

/// Repetition outside the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Wrap {
    /// Repeats the nearest edge.
    #[default]
    Clamp,
    /// Tiles the image.
    Repeat,
    /// Mirrors the image at each edge.
    Mirror,
    /// Transparent outside the image.
    Decal,
}

/// One mipmap level: premultiplied RGBA8 pixels.
#[derive(Debug, Clone, PartialEq)]
struct Level {
    /// Width of the level.
    width: u32,
    /// Height of the level.
    height: u32,
    /// Premultiplied RGBA bytes.
    pixels: Vec<u8>,
}

/// Premultiplied image with an optional mipmap chain (2x2 box levels, down to 1x1).
#[derive(Debug, Clone, PartialEq)]
pub struct Bitmap {
    /// Level 0 first; always at least one level.
    levels: Vec<Level>,
}

/// Texel index after applying `wrap`; `None` if the texel is transparent (Decal outside).
fn wrap_index(i: i64, n: usize, wrap: Wrap) -> Option<usize> {
    let n = n as i64;
    if n == 0 {
        return None;
    }
    let idx = match wrap {
        Wrap::Clamp => i.clamp(0, n - 1),
        Wrap::Repeat => i.rem_euclid(n),
        Wrap::Mirror => {
            let m = i.rem_euclid(2 * n);
            if m >= n {
                2 * n - 1 - m
            } else {
                m
            }
        }
        Wrap::Decal => {
            if i < 0 || i >= n {
                return None;
            }
            i
        }
    };
    Some(idx as usize)
}

/// Reads a premultiplied texel as f32 0..=255 with the chosen repetition.
fn texel(level: &Level, x: i64, y: i64, wrap: Wrap) -> [f32; 4] {
    let (w, h) = (level.width as usize, level.height as usize);
    let (Some(xi), Some(yi)) = (wrap_index(x, w, wrap), wrap_index(y, h, wrap)) else {
        return [0.0; 4];
    };
    let i = (yi * w + xi) * 4;
    let Some(p) = level.pixels.get(i..i + 4) else {
        return [0.0; 4];
    };
    [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]
}

/// Catmull-Rom weights (with `t` in 0..1, between texels 0 and 1 of 4 neighbors).
fn cubic_weights(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    ]
}

/// Neighborhood along one axis for the filter: initial offset, weights and count.
fn taps(filter: ImageFilter, t: f32) -> (i64, [f32; 4], usize) {
    match filter {
        ImageFilter::Bicubic => (-1, cubic_weights(t), 4),
        _ => (0, [1.0 - t, t, 0.0, 0.0], 2),
    }
}

/// Samples a level in that level's coordinates; premultiplied result 0..=255.
fn sample_level(level: &Level, x: f32, y: f32, filter: ImageFilter, wrap: Wrap) -> [f32; 4] {
    let mut out = match filter {
        ImageFilter::Nearest => texel(level, x.floor() as i64, y.floor() as i64, wrap),
        _ => {
            let (px, py) = (x - 0.5, y - 0.5);
            let (fx, fy) = (px.floor(), py.floor());
            let (ox, wx, nx) = taps(filter, px - fx);
            let (oy, wy, ny) = taps(filter, py - fy);
            let (bx, by) = (fx as i64, fy as i64);
            let mut acc = [0.0f32; 4];
            for (j, wyj) in wy.iter().enumerate().take(ny) {
                for (i, wxi) in wx.iter().enumerate().take(nx) {
                    let w = wxi * wyj;
                    if w == 0.0 {
                        continue;
                    }
                    let t = texel(level, bx + ox + i as i64, by + oy + j as i64, wrap);
                    for c in 0..4 {
                        acc[c] += w * t[c];
                    }
                }
            }
            acc
        }
    };
    for v in out.iter_mut() {
        *v = v.clamp(0.0, 255.0);
    }
    for c in 0..3 {
        out[c] = out[c].min(out[3]);
    }
    out
}

/// Halves a level (rounding up); each texel is the average of the available sources.
fn downsample(src: &Level) -> Level {
    let (w, h) = (src.width as usize, src.height as usize);
    let (nw, nh) = (w.div_ceil(2), h.div_ceil(2));
    let mut pixels = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        for x in 0..nw {
            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for sy in (2 * y)..(2 * y + 2).min(h) {
                for sx in (2 * x)..(2 * x + 2).min(w) {
                    let i = (sy * w + sx) * 4;
                    for (s, p) in sum.iter_mut().zip(&src.pixels[i..i + 4]) {
                        *s += *p as u32;
                    }
                    count += 1;
                }
            }
            let o = (y * nw + x) * 4;
            for c in 0..4 {
                pixels[o + c] = ((sum[c] + count / 2) / count) as u8;
            }
        }
    }
    Level {
        width: nw as u32,
        height: nh as u32,
        pixels,
    }
}

impl Bitmap {
    /// Bitmap from premultiplied pixels; `None` if the size does not match or any dimension is zero.
    pub fn from_premultiplied(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        if width == 0 || height == 0 || byte_len(width, height)? != pixels.len() {
            return None;
        }
        Some(Self {
            levels: vec![Level {
                width,
                height,
                pixels,
            }],
        })
    }

    /// Bitmap from a non-premultiplied [`ImageData`] (converts the color).
    pub fn from_image_data(img: &ImageData) -> Self {
        let expected = byte_len(img.width, img.height).unwrap_or(0);
        let mut pixels = img.to_premultiplied();
        pixels.resize(expected, 0);
        Self {
            levels: vec![Level {
                width: img.width,
                height: img.height,
                pixels,
            }],
        }
    }

    /// Width of level 0.
    pub fn width(&self) -> u32 {
        self.levels[0].width
    }

    /// Height of level 0.
    pub fn height(&self) -> u32 {
        self.levels[0].height
    }

    /// Premultiplied pixels of level 0.
    pub fn pixels(&self) -> &[u8] {
        &self.levels[0].pixels
    }

    /// Rebuilds the mipmaps down to level 1x1 (inclusive). E.g. 5x3 yields 5x3, 3x2, 2x1 and 1x1 (4 levels).
    pub fn with_mipmaps(mut self) -> Self {
        self.levels.truncate(1);
        loop {
            let next = match self.levels.last() {
                Some(l) if l.width > 0 && l.height > 0 && (l.width > 1 || l.height > 1) => {
                    downsample(l)
                }
                _ => break,
            };
            self.levels.push(next);
        }
        self
    }

    /// Number of levels (1 without mipmaps).
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// CanvasGPU: width, height and premultiplied pixels of level `i`
    /// (to send the mipmap chain to the GPU).
    pub fn level(&self, i: usize) -> Option<(u32, u32, &[u8])> {
        self.levels
            .get(i)
            .map(|l| (l.width, l.height, l.pixels.as_slice()))
    }

    /// Samples at point `(x, y)` of level 0 with `filter` and `wrap`; premultiplied result 0..=255.
    pub fn sample(&self, x: f32, y: f32, filter: ImageFilter, wrap: Wrap) -> [f32; 4] {
        if !(x.is_finite() && y.is_finite()) {
            return [0.0; 4];
        }
        sample_level(&self.levels[0], x, y, filter, wrap)
    }

    /// Like [`Bitmap::sample`], but with `footprint` source texels per destination pixel.
    /// With mipmaps and `footprint > 1`, interpolates (trilinear) between the two levels nearest to `log2(footprint)`.
    pub fn sample_lod(
        &self,
        x: f32,
        y: f32,
        footprint: f32,
        filter: ImageFilter,
        wrap: Wrap,
    ) -> [f32; 4] {
        if self.levels.len() <= 1 || !footprint.is_finite() || footprint <= 1.0 {
            return self.sample(x, y, filter, wrap);
        }
        if !(x.is_finite() && y.is_finite()) {
            return [0.0; 4];
        }
        let max_level = self.levels.len() - 1;
        let lod = footprint.log2().min(max_level as f32);
        let l0 = lod.floor() as usize;
        let l1 = (l0 + 1).min(max_level);
        let frac = lod - l0 as f32;
        let base = &self.levels[0];
        let at = |l: usize| -> [f32; 4] {
            let level = &self.levels[l];
            let sx = level.width as f32 / base.width as f32;
            let sy = level.height as f32 / base.height as f32;
            sample_level(level, x * sx, y * sy, filter, wrap)
        };
        let (a, b) = (at(l0), at(l1));
        let mut out = [0.0f32; 4];
        for c in 0..4 {
            out[c] = a[c] * (1.0 - frac) + b[c] * frac;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compares with absolute tolerance.
    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    /// Opaque gray image with one value per texel (1 row).
    fn gray_row(values: &[u8]) -> Bitmap {
        let mut px = Vec::new();
        for v in values {
            px.extend_from_slice(&[*v, *v, *v, 255]);
        }
        Bitmap::from_premultiplied(values.len() as u32, 1, px)
            .unwrap_or_else(|| Bitmap::from_image_data(&ImageData::default()))
    }

    #[test]
    fn premultiply_roundtrip_opaque_exact() {
        let data = vec![1, 2, 3, 255, 4, 5, 6, 255];
        let img = ImageData::from_rgba(2, 1, data.clone()).unwrap_or_default();
        let premul = img.to_premultiplied();
        assert_eq!(premul, data);
        let back = ImageData::from_premultiplied(2, 1, &premul).unwrap_or_default();
        assert_eq!(back, img);
        assert_eq!(img.get(1, 0), Some([4, 5, 6, 255]));
        assert_eq!(img.get(2, 0), None);
    }

    #[test]
    fn from_rgba_length_mismatch_is_none() {
        assert!(ImageData::from_rgba(2, 2, vec![0; 15]).is_none());
        assert!(ImageData::from_rgba(2, 2, vec![0; 16]).is_some());
        assert!(ImageData::from_premultiplied(1, 1, &[0; 3]).is_none());
    }

    #[test]
    fn set_and_get_pixel() {
        let mut img = ImageData::new(2, 2);
        img.set(1, 1, [9, 8, 7, 6]);
        assert_eq!(img.get(1, 1), Some([9, 8, 7, 6]));
        assert_eq!(img.get(0, 0), Some([0, 0, 0, 0]));
        img.set(5, 5, [1, 1, 1, 1]);
    }

    #[test]
    fn nearest_returns_exact_texels() {
        let mut px = Vec::new();
        px.extend_from_slice(&[10, 20, 30, 255]);
        px.extend_from_slice(&[40, 50, 60, 255]);
        px.extend_from_slice(&[70, 80, 90, 255]);
        px.extend_from_slice(&[100, 110, 120, 255]);
        let b = Bitmap::from_premultiplied(2, 2, px)
            .unwrap_or_else(|| Bitmap::from_image_data(&ImageData::default()));
        let s = |x, y| b.sample(x, y, ImageFilter::Nearest, Wrap::Clamp);
        assert_eq!(s(0.5, 0.5), [10.0, 20.0, 30.0, 255.0]);
        assert_eq!(s(1.5, 0.2), [40.0, 50.0, 60.0, 255.0]);
        assert_eq!(s(0.9, 1.9), [70.0, 80.0, 90.0, 255.0]);
        assert_eq!(s(1.99, 1.99), [100.0, 110.0, 120.0, 255.0]);
    }

    #[test]
    fn bilinear_at_centers_and_midpoints() {
        let b = gray_row(&[0, 255]);
        let s = |x| b.sample(x, 0.5, ImageFilter::Bilinear, Wrap::Clamp);
        assert!(close(s(0.5)[0], 0.0, 1e-3));
        assert!(close(s(1.5)[0], 255.0, 1e-3));
        assert!(close(s(1.0)[0], 127.5, 1e-3));
    }

    #[test]
    fn bicubic_interpolates_texels_and_constants() {
        let b = gray_row(&[0, 100, 200, 50]);
        let s = |x| b.sample(x, 0.5, ImageFilter::Bicubic, Wrap::Clamp);
        assert!(close(s(0.5)[0], 0.0, 1e-3));
        assert!(close(s(1.5)[0], 100.0, 1e-3));
        assert!(close(s(2.5)[0], 200.0, 1e-3));
        assert!(close(s(3.5)[0], 50.0, 1e-3));
        let flat = gray_row(&[77, 77, 77]);
        let v = flat.sample(0.3, 0.0, ImageFilter::Bicubic, Wrap::Clamp);
        assert!(close(v[0], 77.0, 1e-3));
        assert!(close(v[3], 255.0, 1e-3));
    }

    #[test]
    fn repeat_wraps_and_decal_is_transparent() {
        let b = gray_row(&[10, 200, 30]);
        let r = b.sample(3.5, 0.5, ImageFilter::Nearest, Wrap::Repeat);
        assert_eq!(r, b.sample(0.5, 0.5, ImageFilter::Nearest, Wrap::Clamp));
        let rb = b.sample(3.5, 0.5, ImageFilter::Bilinear, Wrap::Repeat);
        assert!(close(rb[0], 10.0, 1e-3));
        let d = b.sample(3.5, 0.5, ImageFilter::Nearest, Wrap::Decal);
        assert_eq!(d, [0.0; 4]);
        let m = b.sample(3.5, 0.5, ImageFilter::Nearest, Wrap::Mirror);
        assert_eq!(m[0], 30.0);
    }

    #[test]
    fn mipmap_levels_and_checkerboard_average() {
        let mut px = Vec::new();
        for y in 0..4 {
            for x in 0..4 {
                let v = if (x + y) % 2 == 0 { 0u8 } else { 255 };
                px.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let b = Bitmap::from_premultiplied(4, 4, px)
            .unwrap_or_else(|| Bitmap::from_image_data(&ImageData::default()))
            .with_mipmaps();
        assert_eq!(b.level_count(), 3);
        let l1 = &b.levels[1];
        assert_eq!((l1.width, l1.height), (2, 2));
        for p in l1.pixels.chunks(4) {
            assert!((127..=128).contains(&p[0]));
            assert_eq!(p[3], 255);
        }
        let g = b.sample_lod(2.0, 2.0, 4.0, ImageFilter::Bilinear, Wrap::Clamp);
        assert!(close(g[0], 128.0, 1.5), "gray {}", g[0]);
    }

    #[test]
    fn mipmap_count_for_odd_size() {
        let b = Bitmap::from_premultiplied(5, 3, vec![0; 5 * 3 * 4])
            .unwrap_or_else(|| Bitmap::from_image_data(&ImageData::default()))
            .with_mipmaps();
        // 5x3, 3x2, 2x1, 1x1.
        assert_eq!(b.level_count(), 4);
        assert_eq!(
            Bitmap::from_image_data(&ImageData::new(2, 2)).level_count(),
            1
        );
    }

    #[test]
    fn from_image_data_premultiplies() {
        let img = ImageData::from_rgba(1, 1, vec![200, 100, 0, 128]).unwrap_or_default();
        let b = Bitmap::from_image_data(&img);
        assert_eq!(b.width(), 1);
        assert_eq!(b.pixels(), &[100, 50, 0, 128]);
    }
}
