//! `GlyphAtlas` rasters for text effects: blurred glyph masks for text
//! shadows and the tiles of decoration lines (solid, double, dotted, dashed,
//! wavy), all in the R8 mask atlas.

use super::*;
use crate::text::effects::DecorationStyle;

/// Cache key of an effect raster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum EffectKey {
    /// Blurred mask of a glyph: face key, glyph id, size key, blur key.
    Shadow(u64, u16, u32, u32),
    /// Outline of a glyph: face key, glyph id, size key, width key.
    Stroke(u64, u16, u32, u32),
    /// Decoration tile: style, thickness in px, blur key.
    Tile(u8, u32, u32),
}

/// Blur radius in physical px as a key (1/16 px).
fn blur_key(blur_px: f32) -> u32 {
    (blur_px.max(0.0) * 16.0).round().min(65_535.0) as u32
}

/// Tile of a decoration line in the mask atlas.
#[derive(Debug, Clone, Copy)]
pub struct DecorationTile {
    /// The raster (`left` and `top` unused, `advance` = period).
    pub glyph: CachedGlyph,
    /// Horizontal period in physical px: the tile repeats every `period`
    /// pixels. `0` means a constant profile, stretched over the whole line
    /// by sampling its middle column.
    pub period: u32,
    /// Distance in physical px from the top of the tile to the middle of the
    /// line (the line's vertical center).
    pub center: f32,
}

/// Box sizes of three box blurs that approximate a Gaussian of `sigma`.
fn box_sizes(sigma: f32) -> [usize; 3] {
    let ideal = (12.0 * sigma * sigma / 3.0 + 1.0).sqrt();
    let mut lower = ideal.floor() as usize;
    if lower.is_multiple_of(2) {
        lower = lower.saturating_sub(1);
    }
    let lower = lower.max(1);
    let upper = lower + 2;
    let wl = lower as f32;
    let m = ((12.0 * sigma * sigma - 3.0 * wl * wl - 12.0 * wl - 9.0) / (-4.0 * wl - 4.0))
        .round()
        .clamp(0.0, 3.0) as usize;
    [0, 1, 2].map(|i| if i < m { lower } else { upper })
}

/// One box blur pass of radius `r` along a line of `n` samples read with
/// `stride`, written into `out`; `wrap` treats the line as periodic.
fn box_line(
    src: &[f32],
    out: &mut [f32],
    (start, n, stride): (usize, usize, usize),
    r: usize,
    wrap: bool,
) {
    if n == 0 {
        return;
    }
    let at = |i: isize| -> f32 {
        if wrap {
            let i = i.rem_euclid(n as isize) as usize;
            src.get(start + i * stride).copied().unwrap_or(0.0)
        } else if i < 0 || i as usize >= n {
            0.0
        } else {
            src.get(start + i as usize * stride).copied().unwrap_or(0.0)
        }
    };
    let r = r as isize;
    let scale = 1.0 / (2 * r + 1) as f32;
    let mut sum: f32 = (-r..=r).map(at).sum();
    for i in 0..n as isize {
        if let Some(slot) = out.get_mut(start + i as usize * stride) {
            *slot = sum * scale;
        }
        sum += at(i + r + 1) - at(i - r);
    }
}

/// Gaussian blur (three box passes each way) of a `w`×`h` mask already
/// padded by the caller; `wrap_x` blurs horizontally as a periodic tile.
pub(super) fn gaussian_blur(data: &mut [u8], w: usize, h: usize, sigma: f32, wrap_x: bool) {
    if sigma <= 0.0 || w == 0 || h == 0 {
        return;
    }
    let mut a: Vec<f32> = data.iter().map(|v| f32::from(*v)).collect();
    let mut b = vec![0.0f32; a.len()];
    for size in box_sizes(sigma) {
        let r = size / 2;
        for y in 0..h {
            box_line(&a, &mut b, (y * w, w, 1), r, wrap_x);
        }
        for x in 0..w {
            box_line(&b, &mut a, (x, h, w), r, false);
        }
    }
    for (dst, src) in data.iter_mut().zip(&a) {
        *dst = src.round().clamp(0.0, 255.0) as u8;
    }
}

/// Padding in px a blur of `blur_px` needs on each side (3 sigma).
fn blur_pad(blur_px: f32) -> u32 {
    (blur_px.max(0.0) * 1.5).ceil() as u32
}

impl Slot {
    /// A glyph known to have nothing to draw.
    #[cfg_attr(feature = "inspector", track_caller)]
    fn nothing(frame: u64) -> Self {
        Self {
            glyph: CachedGlyph {
                uv_bounds: [0.0; 4],
                width: 0.0,
                height: 0.0,
                left: 0.0,
                top: 0.0,
                advance: 0.0,
                color: false,
            },
            rect: [0; 4],
            used: frame,
        }
    }
}

impl GlyphAtlas {
    /// Stores a mask of `(w, h)` px with its `(left, top, advance)`.
    fn store_effect(
        &mut self,
        key: EffectKey,
        data: &[u8],
        (w, h): (u32, u32),
        (left, top, advance): (f32, f32, f32),
    ) -> Option<CachedGlyph> {
        let frame = self.frame;
        let (x, y) = self.allocate(w, h)?;
        self.blit(x, y, w, h, data);
        let cached = CachedGlyph {
            uv_bounds: self.uv(x, y, w, h),
            width: w as f32,
            height: h as f32,
            left,
            top,
            advance,
            color: false,
        };
        self.effects.insert(
            key,
            Slot {
                glyph: cached,
                rect: [x, y, w, h],
                used: frame,
            },
        );
        Some(cached)
    }

    /// Mask of the line that follows the outline of a glyph at the physical
    /// size `px`, reaching `width` physical pixels to each side of it. `None`
    /// for an empty glyph, a glyph without an outline or a full atlas.
    pub fn get_or_rasterize_stroke_px(
        &mut self,
        glyph: &ShapedGlyph,
        px: f32,
        width: f32,
    ) -> Option<CachedGlyph> {
        if !px.is_finite() || px <= 0.0 || glyph.font.external.is_some() {
            return None;
        }
        let face = glyph.font.clone();
        let key = EffectKey::Stroke(face.key, glyph.glyph_id, size_key(px), blur_key(width));
        let frame = self.frame;
        if let Some(slot) = self.effects.get_mut(&key) {
            return (slot.rect[2] > 0).then(|| slot.touch(frame));
        }
        let mut scaler = self
            .scale_context
            .builder(face.font_ref())
            .size(px)
            .hint(true)
            .normalized_coords(&face.coords)
            .build();
        let mut line = swash::zeno::Stroke::new(width * 2.0);
        line.join(swash::zeno::Join::Round);
        let image = Render::new(&[Source::Outline])
            .format(Format::Alpha)
            .style(line)
            .transform(face.oblique.then(super::raster::oblique_transform))
            .render(&mut scaler, glyph.glyph_id)
            .filter(|img| img.placement.width > 0 && img.placement.height > 0);
        let Some(image) = image else {
            self.effects.insert(key, Slot::nothing(frame));
            return None;
        };
        let placed = image.placement;
        self.store_effect(
            key,
            &image.data,
            (placed.width, placed.height),
            (placed.left as f32, placed.top as f32, 0.0),
        )
    }

    /// Shadow mask of a shaped glyph at the physical size `px`, blurred by
    /// `blur_px` physical pixels (CSS radius: Gaussian of sigma `blur / 2`).
    /// Color glyphs (emoji) cast the shadow of their coverage. `None` for an
    /// empty glyph or a full atlas; host-drawn clusters cast no shadow.
    pub fn get_or_rasterize_shadow_px(
        &mut self,
        glyph: &ShapedGlyph,
        px: f32,
        blur_px: f32,
    ) -> Option<CachedGlyph> {
        if !px.is_finite() || px <= 0.0 || glyph.font.external.is_some() {
            return None;
        }
        let face = glyph.font.clone();
        let key = EffectKey::Shadow(face.key, glyph.glyph_id, size_key(px), blur_key(blur_px));
        let frame = self.frame;
        if let Some(slot) = self.effects.get_mut(&key) {
            return (slot.rect[2] > 0).then(|| slot.touch(frame));
        }
        let mut scaler = self
            .scale_context
            .builder(face.font_ref())
            .size(px)
            .hint(true)
            .normalized_coords(&face.coords)
            .build();
        let image = Render::new(&[
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::Outline,
        ])
        .format(Format::Alpha)
        .transform(face.oblique.then(super::raster::oblique_transform))
        .render(&mut scaler, glyph.glyph_id)
        .filter(|img| img.placement.width > 0 && img.placement.height > 0);
        let Some(image) = image else {
            self.effects.insert(key, Slot::nothing(frame));
            return None;
        };
        let (w, h) = (image.placement.width, image.placement.height);
        let alpha: Vec<u8> = match image.content {
            swash::scale::image::Content::Mask => image.data,
            swash::scale::image::Content::Color => {
                image.data.as_chunks::<4>().0.iter().map(|p| p[3]).collect()
            }
            swash::scale::image::Content::SubpixelMask => image
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[0].max(p[1]).max(p[2]))
                .collect(),
        };
        let pad = blur_pad(blur_px);
        let (pw, ph) = (w + 2 * pad, h + 2 * pad);
        let mut padded = vec![0u8; (pw * ph) as usize];
        for row in 0..h {
            let src = (row * w) as usize;
            let dst = ((row + pad) * pw + pad) as usize;
            if let (Some(src), Some(dst)) = (
                alpha.get(src..src + w as usize),
                padded.get_mut(dst..dst + w as usize),
            ) {
                dst.copy_from_slice(src);
            }
        }
        gaussian_blur(&mut padded, pw as usize, ph as usize, blur_px * 0.5, false);
        self.store_effect(
            key,
            &padded,
            (pw, ph),
            (
                image.placement.left as f32 - pad as f32,
                image.placement.top as f32 + pad as f32,
                0.0,
            ),
        )
    }

    /// Tile of a decoration line of `style`, `thickness` physical pixels
    /// thick, optionally blurred by `blur_px` (shadows of decorations).
    pub fn get_or_rasterize_decoration(
        &mut self,
        style: DecorationStyle,
        thickness: u32,
        blur_px: f32,
    ) -> Option<DecorationTile> {
        let t = thickness.clamp(1, 64);
        let style_id = style as u8;
        let key = EffectKey::Tile(style_id, t, blur_key(blur_px));
        let period = match style {
            DecorationStyle::Solid | DecorationStyle::Double => 0,
            DecorationStyle::Dotted => 2 * t,
            DecorationStyle::Dashed => 5 * t,
            DecorationStyle::Wavy => (6 * t).max(6),
        };
        let pad = blur_pad(blur_px);
        let frame = self.frame;
        if let Some(slot) = self.effects.get_mut(&key) {
            let glyph = slot.touch(frame);
            return Some(DecorationTile {
                glyph,
                period,
                center: glyph.top,
            });
        }
        // Unblurred profile: (width, height, pixels, center from the top).
        let (w, h, mut data, center) = decoration_profile(style, t);
        let (pw, ph) = (w, h + 2 * pad);
        let mut padded = vec![0u8; (pw * ph) as usize];
        if let Some(dst) = padded.get_mut((pad * pw) as usize..((pad + h) * pw) as usize) {
            dst.copy_from_slice(&data);
        }
        data.clear();
        gaussian_blur(&mut padded, pw as usize, ph as usize, blur_px * 0.5, true);
        let center = center + pad as f32;
        let glyph = self.store_effect(key, &padded, (pw, ph), (0.0, center, period as f32))?;
        Some(DecorationTile {
            glyph,
            period,
            center,
        })
    }
}

/// Unblurred raster of one tile of a decoration: width, height, pixels and
/// the distance from its top to the middle of the line, in px.
fn decoration_profile(style: DecorationStyle, t: u32) -> (u32, u32, Vec<u8>, f32) {
    let tf = t as f32;
    match style {
        DecorationStyle::Solid => (4, t, vec![255; (4 * t) as usize], tf * 0.5),
        DecorationStyle::Double => {
            let h = 3 * t;
            let mut data = vec![0u8; (4 * h) as usize];
            for row in (0..t).chain(2 * t..3 * t) {
                if let Some(line) = data.get_mut((row * 4) as usize..(row * 4 + 4) as usize) {
                    line.fill(255);
                }
            }
            (4, h, data, h as f32 * 0.5)
        }
        DecorationStyle::Dashed => {
            let w = 5 * t;
            let mut data = vec![0u8; (w * t) as usize];
            for row in 0..t {
                let start = (row * w) as usize;
                if let Some(dash) = data.get_mut(start..start + (3 * t) as usize) {
                    dash.fill(255);
                }
            }
            (w, t, data, tf * 0.5)
        }
        DecorationStyle::Dotted => {
            let w = 2 * t;
            let mut data = vec![0u8; (w * t) as usize];
            if t < 3 {
                // Too small to be round: square dots, crisp.
                for row in 0..t {
                    let start = (row * w) as usize;
                    if let Some(dot) = data.get_mut(start..start + t as usize) {
                        dot.fill(255);
                    }
                }
            } else {
                let r = tf * 0.5;
                let path = format!(
                    "M{x0} {r}A{r} {r} 0 1 0 {x1} {r}A{r} {r} 0 1 0 {x0} {r}Z",
                    x0 = 0.0,
                    x1 = tf,
                );
                swash::zeno::Mask::new(path.as_str())
                    .size(w, t)
                    .format(Format::Alpha)
                    .render_into(&mut data, None);
            }
            (w, t, data, tf * 0.5)
        }
        DecorationStyle::Wavy => {
            let period = (6 * t).max(6);
            let p = period as f32;
            // Peak-to-peak height of the wave's center line.
            let amplitude = 2.0 * tf + 1.0;
            let h = (amplitude + tf).ceil() as u32 + 2;
            let mid = h as f32 * 0.5;
            // Quadratic halves whose control points sit at twice the peak:
            // three periods, so the stroke is seamless when clipped to one.
            let mut path = format!("M{} {mid}", -p);
            for k in -1..2 {
                let x = k as f32 * p;
                path.push_str(&format!(
                    "Q{} {} {} {mid}Q{} {} {} {mid}",
                    x + p * 0.25,
                    mid - amplitude,
                    x + p * 0.5,
                    x + p * 0.75,
                    mid + amplitude,
                    x + p,
                ));
            }
            let mut data = vec![0u8; (period * h) as usize];
            swash::zeno::Mask::new(path.as_str())
                .size(period, h)
                .style(swash::zeno::Stroke::new(tf))
                .format(Format::Alpha)
                .render_into(&mut data, None);
            (period, h, data, mid)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_spreads_and_keeps_mass() {
        let (w, h) = (21usize, 21usize);
        let mut data = vec![0u8; w * h];
        if let Some(px) = data.get_mut(10 * w + 10) {
            *px = 255;
        }
        let mut wide = vec![0u8; w * h];
        for (i, v) in wide.iter_mut().enumerate() {
            let (x, y) = (i % w, i / w);
            if (7..14).contains(&x) && (7..14).contains(&y) {
                *v = 255;
            }
        }
        let before: u32 = wide.iter().map(|v| u32::from(*v)).sum();
        gaussian_blur(&mut wide, w, h, 2.0, false);
        let after: u32 = wide.iter().map(|v| u32::from(*v)).sum();
        assert!(before.abs_diff(after) < before / 20, "{before} vs {after}");
        assert!(wide.first().is_some_and(|v| *v == 0));
        assert!(wide.get(10 * w + 4).is_some_and(|v| *v > 0), "spread");
        assert!(wide.get(10 * w + 10).is_some_and(|v| *v < 255), "softened");
    }

    #[test]
    fn tiles_have_their_period_and_profile() {
        let (w, h, data, _) = decoration_profile(DecorationStyle::Wavy, 2);
        assert_eq!(w, 12);
        // The wave touches both the upper and the lower half of the tile.
        let ink = |rows: std::ops::Range<u32>| {
            rows.flat_map(|r| (0..w).map(move |c| (r * w + c) as usize))
                .filter_map(|i| data.get(i))
                .any(|v| *v > 128)
        };
        assert!(ink(0..h / 2) && ink(h / 2..h));
        // Seamless: crossing from the last column to the first changes the
        // coverage no more than any step between neighbor columns inside.
        let column = |c: u32| -> Vec<u8> {
            (0..h)
                .filter_map(|r| data.get((r * w + c) as usize).copied())
                .collect()
        };
        let step = |a: u32, b: u32| -> i32 {
            column(a)
                .iter()
                .zip(&column(b))
                .map(|(x, y)| (i32::from(*x) - i32::from(*y)).abs())
                .max()
                .unwrap_or(0)
        };
        let inside = (0..w - 1).map(|c| step(c, c + 1)).max().unwrap_or(0);
        assert!(
            step(w - 1, 0) <= inside + 8,
            "{} > {inside}",
            step(w - 1, 0)
        );
        let (w, h, data, center) = decoration_profile(DecorationStyle::Double, 2);
        assert_eq!((w, h, center), (4, 6, 3.0));
        assert_eq!(data.iter().filter(|v| **v == 255).count(), 16);
        let (w, _, data, _) = decoration_profile(DecorationStyle::Dashed, 1);
        assert_eq!(w, 5);
        assert_eq!(data, vec![255, 255, 255, 0, 0]);
    }
}
