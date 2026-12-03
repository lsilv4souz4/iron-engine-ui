//! # Text on the canvas
//!
//! [`Canvas2D::fill_text`], [`Canvas2D::stroke_text`],
//! [`Canvas2D::measure_text`] and [`Canvas2D::fill_text_on_path`] use the
//! existing text engine: shaping (bidi, scripts, fallback, weight axes)
//! is that of the [`GlyphAtlas`]; the glyph outlines come from the same
//! `swash` and go through the canvas's analytic rasterizer.
//!
//! * **Vector** (recording, rotation/scale, gradients, patterns, stroke, text
//!   on a path): the outlines become a [`Path2D`] and follow the path of
//!   [`Canvas2D::fill`]/[`Canvas2D::stroke`] — on the GPU, the same fill
//!   as the other shapes.
//! * **Per-phase cache** (CPU, translation only, solid color): each glyph is
//!   rasterized once per horizontal phase of 1/4 px
//!   ([`SUBPIXEL_PHASES`]) and reused; the vertical position is rounded
//!   to the pixel (crisp baseline).
//! * **LCD** ([`LcdOrder`]): with `state.lcd`, no effects, no rotation and
//!   on an opaque background, the glyph is rasterized at 3× horizontal resolution and
//!   filtered (FIR 1-2-3-2-1) into per-channel coverage; otherwise it falls back
//!   to grayscale on its own.
// Canvas: hot raster loops (glyph masks); indices come from loops bounded by the mask dimensions.
#![allow(clippy::indexing_slicing)]

use super::ext::{CanvasPaint, FillRule};
use super::{premul, Canvas2D, CanvasColor, Path2D};
use crate::scene::vector::VectorPaint;
use crate::text::atlas::{GlyphAtlas, ShapedFont, ShapedGlyph};
use std::collections::HashMap;
use std::sync::Arc;
use swash::scale::ScaleContext;
use swash::zeno::{Command, PathData};

/// Horizontal sub-pixel positioning phases (1/4 px).
pub const SUBPIXEL_PHASES: u32 = 4;

/// Maximum entries of the mask cache before it is emptied.
const CACHE_LIMIT: usize = 8192;

/// Font of the canvas text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasFont {
    /// Size in dp (local space).
    pub size: f32,
    /// Style weight (`0` is the theme's weight).
    pub weight: u16,
}

impl Default for CanvasFont {
    fn default() -> Self {
        Self {
            size: 14.0,
            weight: 0,
        }
    }
}

/// Horizontal alignment relative to `x`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextAlign {
    /// `x` is the start (left).
    #[default]
    Start,
    /// `x` is the center.
    Center,
    /// `x` is the end (right).
    End,
}

/// Vertical reference line relative to `y`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextBaseline {
    /// Alphabetic baseline.
    #[default]
    Alphabetic,
    /// Top (ascender).
    Top,
    /// Middle between ascender and descender.
    Middle,
    /// Bottom (descender).
    Bottom,
}

/// Order of the monitor's subpixels for LCD text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LcdOrder {
    /// Red, green, blue from left to right.
    Rgb,
    /// Blue, green, red.
    Bgr,
}

/// Measurements of a text (dp).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextMetrics {
    /// Total advance.
    pub width: f32,
    /// Font ascent (positive, above the baseline).
    pub ascent: f32,
    /// Font descent (positive, below the baseline).
    pub descent: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct MaskKey {
    font: u64,
    glyph: u16,
    size: u32,
    phase: u8,
    lcd: Option<bool>,
}

#[derive(Debug, Clone)]
struct GlyphMask {
    left: i32,
    top: i32,
    width: usize,
    height: usize,
    /// 1 byte per pixel (gray) or 3 (LCD, in the monitor order already resolved
    /// to R, G, B).
    cov: Vec<u8>,
}

/// Text context of the canvas: swash scaler and per-sub-pixel-phase mask
/// cache. Keep one per canvas/screen and reuse it across frames.
pub struct CanvasText {
    scaler: ScaleContext,
    cache: HashMap<MaskKey, Arc<GlyphMask>>,
    hits: u64,
    misses: u64,
}

impl std::fmt::Debug for CanvasText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CanvasText")
            .field("entries", &self.cache.len())
            .field("hits", &self.hits)
            .field("misses", &self.misses)
            .finish()
    }
}

impl Default for CanvasText {
    fn default() -> Self {
        Self::new()
    }
}

impl CanvasText {
    /// Empty context.
    pub fn new() -> Self {
        Self {
            scaler: ScaleContext::new(),
            cache: HashMap::new(),
            hits: 0,
            misses: 0,
        }
    }

    /// `(hits, misses, entries)` of the mask cache.
    pub fn cache_stats(&self) -> (u64, u64, usize) {
        (self.hits, self.misses, self.cache.len())
    }

    /// Glyph outline at `px`, passed through `map` (swash coordinates:
    /// y up), appended to `out`.
    fn outline(
        &mut self,
        font: &ShapedFont,
        glyph: u16,
        px: f32,
        out: &mut Path2D,
        map: impl Fn(f32, f32) -> (f32, f32),
    ) {
        let mut scaler = self
            .scaler
            .builder(font.font_ref())
            .size(px)
            .normalized_coords(font.coords())
            .build();
        let Some(outline) = scaler.scale_outline(glyph) else {
            return;
        };
        let mut open = false;
        for cmd in outline.path().commands() {
            match cmd {
                Command::MoveTo(p) => {
                    let q = map(p.x, p.y);
                    out.move_to(q.0, q.1);
                    open = true;
                }
                Command::LineTo(p) if open => {
                    let q = map(p.x, p.y);
                    out.line_to(q.0, q.1);
                }
                Command::QuadTo(c, p) if open => {
                    let (c, q) = (map(c.x, c.y), map(p.x, p.y));
                    out.quad_to(c.0, c.1, q.0, q.1);
                }
                Command::CurveTo(c1, c2, p) if open => {
                    let (c1, c2, q) = (map(c1.x, c1.y), map(c2.x, c2.y), map(p.x, p.y));
                    out.cubic_to(c1.0, c1.1, c2.0, c2.1, q.0, q.1);
                }
                Command::Close => {
                    out.close();
                    open = false;
                }
                _ => {}
            }
        }
    }

    /// Glyph mask at `px` (canvas pixels) at phase `phase`.
    fn mask(
        &mut self,
        font: &ShapedFont,
        glyph: u16,
        px: f32,
        phase: u8,
        lcd: Option<LcdOrder>,
    ) -> Option<Arc<GlyphMask>> {
        let key = MaskKey {
            font: font_key(font),
            glyph,
            size: px.to_bits(),
            phase,
            lcd: lcd.map(|o| o == LcdOrder::Bgr),
        };
        if let Some(m) = self.cache.get(&key) {
            self.hits += 1;
            return Some(m.clone());
        }
        self.misses += 1;
        let ox = f32::from(phase) / SUBPIXEL_PHASES as f32;
        let mut path = Path2D::new();
        self.outline(font, glyph, px, &mut path, |x, y| (x + ox, -y));
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in path.points() {
            x0 = x0.min(p.0);
            y0 = y0.min(p.1);
            x1 = x1.max(p.0);
            y1 = y1.max(p.1);
        }
        let mask = if x0 > x1 {
            GlyphMask {
                left: 0,
                top: 0,
                width: 0,
                height: 0,
                cov: Vec::new(),
            }
        } else {
            // One extra column on each side for the LCD filter.
            let left = x0.floor() as i32 - 1;
            let top = y0.floor() as i32;
            let width = (x1.ceil() as i32 - left + 1).max(1) as usize;
            let height = (y1.ceil() as i32 - top).max(1) as usize;
            let k = if lcd.is_some() { 3.0 } else { 1.0 };
            let local = path.transformed(crate::scene::transform::Affine2([
                k,
                0.0,
                0.0,
                1.0,
                -(left as f32) * k,
                -(top as f32),
            ]));
            let mut c = Canvas2D::new(width as f32 * k, height as f32, 1.0);
            c.fill_path(&local, CanvasColor::rgba(255, 255, 255, 255));
            let alpha: Vec<u8> = c.pixels().as_chunks::<4>().0.iter().map(|p| p[3]).collect();
            let cov = match lcd {
                None => alpha,
                Some(order) => lcd_filter(&alpha, width, height, order),
            };
            GlyphMask {
                left,
                top,
                width,
                height,
                cov,
            }
        };
        if self.cache.len() >= CACHE_LIMIT {
            self.cache.clear();
        }
        let mask = Arc::new(mask);
        self.cache.insert(key, mask.clone());
        Some(mask)
    }
}

/// FIR 1-2-3-2-1 (/9) filter over subpixels and grouping into R, G, B.
fn lcd_filter(sub: &[u8], width: usize, height: usize, order: LcdOrder) -> Vec<u8> {
    const W: [u32; 5] = [1, 2, 3, 2, 1];
    let sw = width * 3;
    let mut out = vec![0u8; width * height * 3];
    for y in 0..height {
        let row = &sub[y * sw..(y + 1) * sw];
        for x in 0..sw {
            let mut acc = 0u32;
            for (k, w) in W.iter().enumerate() {
                let i = x as isize + k as isize - 2;
                if i >= 0 && (i as usize) < sw {
                    acc += u32::from(row[i as usize]) * w;
                }
            }
            let v = ((acc + 4) / 9).min(255) as u8;
            let (px, ch) = (x / 3, x % 3);
            let ch = match order {
                LcdOrder::Rgb => ch,
                LcdOrder::Bgr => 2 - ch,
            };
            out[(y * width + px) * 3 + ch] = v;
        }
    }
    out
}

fn font_key(font: &ShapedFont) -> u64 {
    font.coords().iter().fold(font.base_key(), |h, c| {
        h.wrapping_mul(31).wrapping_add(*c as u64)
    })
}

/// Positioned glyph (local dp, baseline at y).
struct Placed {
    font: Arc<ShapedFont>,
    glyph: u16,
    x: f32,
    y: f32,
    advance: f32,
}

impl Canvas2D {
    /// Shapes `text` in the state's font: glyphs relative to the anchor (with
    /// alignment and baseline applied) and the measurements.
    fn layout_text(
        &self,
        atlas: &mut GlyphAtlas,
        text: &str,
        align: bool,
    ) -> (Vec<Placed>, TextMetrics) {
        let font = self.state.font;
        let size = if font.size.is_finite() && font.size > 0.0 {
            font.size
        } else {
            return (Vec::new(), TextMetrics::default());
        };
        let pt = size.round().max(1.0);
        let k = size / pt;
        let glyphs: Vec<ShapedGlyph> = atlas.shape_text_weighted(text, pt as u32, font.weight);
        let mut metrics = TextMetrics::default();
        if let Some(g) = glyphs.first() {
            let m = g.font.font_ref().metrics(g.font.coords());
            if m.units_per_em > 0 {
                let u = size / f32::from(m.units_per_em);
                metrics.ascent = m.ascent.abs() * u;
                metrics.descent = m.descent.abs() * u;
            }
        }
        let mut pen = 0.0f32;
        let mut placed = Vec::with_capacity(glyphs.len());
        for g in glyphs {
            placed.push(Placed {
                x: pen + g.x_offset * k,
                y: -g.y_offset * k,
                advance: g.advance * k,
                glyph: g.glyph_id,
                font: g.font,
            });
            pen += g.advance * k;
        }
        metrics.width = pen;
        if align {
            let dx = match self.state.text_align {
                TextAlign::Start => 0.0,
                TextAlign::Center => -pen / 2.0,
                TextAlign::End => -pen,
            };
            let dy = match self.state.text_baseline {
                TextBaseline::Alphabetic => 0.0,
                TextBaseline::Top => metrics.ascent,
                TextBaseline::Middle => (metrics.ascent - metrics.descent) / 2.0,
                TextBaseline::Bottom => -metrics.descent,
            };
            for p in &mut placed {
                p.x += dx;
                p.y += dy;
            }
        }
        (placed, metrics)
    }

    /// Canvas: measurements of `text` in the state's font (local dp).
    pub fn measure_text(&self, atlas: &mut GlyphAtlas, text: &str) -> TextMetrics {
        self.layout_text(atlas, text, false).1
    }

    /// Glyph outlines in local dp, starting from `(x, y)`.
    fn glyph_path(&self, ctx: &mut CanvasText, placed: &[Placed], x: f32, y: f32) -> Path2D {
        let size = self.state.font.size;
        let mut path = Path2D::new();
        for p in placed {
            let (gx, gy) = (x + p.x, y + p.y);
            ctx.outline(&p.font, p.glyph, size, &mut path, |u, v| (gx + u, gy - v));
        }
        path
    }

    /// Canvas: fills `text` with anchor `(x, y)` (local space), the state's paint,
    /// font, alignment and effects.
    pub fn fill_text(
        &mut self,
        ctx: &mut CanvasText,
        atlas: &mut GlyphAtlas,
        text: &str,
        x: f32,
        y: f32,
    ) {
        let (placed, _) = self.layout_text(atlas, text, true);
        if placed.is_empty() {
            return;
        }
        let solid = match &self.state.fill {
            CanvasPaint::Paint(VectorPaint::Solid(c)) => Some(*c),
            _ => None,
        };
        match solid {
            Some(color) if self.rec.is_none() && self.state.is_translation() => {
                self.fill_text_cached(ctx, &placed, x, y, color);
            }
            _ => {
                let path = self.glyph_path(ctx, &placed, x, y);
                let rule = std::mem::replace(&mut self.state.fill_rule, FillRule::NonZero);
                self.fill(&path);
                self.state.fill_rule = rule;
            }
        }
    }

    fn fill_text_cached(
        &mut self,
        ctx: &mut CanvasText,
        placed: &[Placed],
        x: f32,
        y: f32,
        color: CanvasColor,
    ) {
        let s = self.scale;
        let [.., tx, ty] = self.state.transform.0;
        let px = self.state.font.size * s;
        let lcd = self.state.lcd.filter(|_| !self.state.has_effects());
        let src = premul(color, 1.0).map(f32::from);
        let mut jobs = Vec::with_capacity(placed.len());
        for p in placed {
            let dx = (x + p.x + tx) * s;
            let dy = (y + p.y + ty) * s;
            if !(dx.is_finite() && dy.is_finite()) {
                continue;
            }
            let ix = dx.floor();
            let phase = (((dx - ix) * SUBPIXEL_PHASES as f32) as u8).min(SUBPIXEL_PHASES as u8 - 1);
            jobs.push((p, ix as i32, dy.round() as i32, phase));
        }
        self.with_effects(|c| {
            for (p, ix, iy, phase) in jobs {
                let lcd_here = lcd.and_then(|order| {
                    let m = ctx.mask(&p.font, p.glyph, px, phase, Some(order))?;
                    c.region_opaque(ix + m.left, iy + m.top, m.width, m.height)
                        .then_some(m)
                });
                if let Some(m) = lcd_here {
                    c.blit_lcd(&m, ix, iy, color);
                } else if let Some(m) = ctx.mask(&p.font, p.glyph, px, phase, None) {
                    for my in 0..m.height {
                        for mx in 0..m.width {
                            let a = m.cov[my * m.width + mx];
                            if a > 0 {
                                c.blend_at(
                                    ix + m.left + mx as i32,
                                    iy + m.top + my as i32,
                                    src,
                                    f32::from(a) / 255.0,
                                );
                            }
                        }
                    }
                }
            }
        });
        self.stats.fills += placed.len();
    }

    /// All pixels of the area are opaque (background for LCD text).
    fn region_opaque(&self, x: i32, y: i32, w: usize, h: usize) -> bool {
        for j in 0..h as i32 {
            for i in 0..w as i32 {
                let (px, py) = (x + i, y + j);
                if px < 0 || py < 0 {
                    continue;
                }
                match self.pixel(px as u32, py as u32) {
                    Some(p) if p[3] < 255 => return false,
                    _ => {}
                }
            }
        }
        true
    }

    fn blit_lcd(&mut self, m: &GlyphMask, ix: i32, iy: i32, color: CanvasColor) {
        let clip = self.clip.intersect(self.full());
        let w = self.width as usize;
        let alpha = f32::from(color.a) / 255.0;
        let rgb = [color.r, color.g, color.b].map(f32::from);
        for my in 0..m.height {
            for mx in 0..m.width {
                let (x, y) = (ix + m.left + mx as i32, iy + m.top + my as i32);
                if x < clip.x0 || x >= clip.x1 || y < clip.y0 || y >= clip.y1 {
                    continue;
                }
                let i = y as usize * w + x as usize;
                let mk = self
                    .mask
                    .as_ref()
                    .map_or(1.0, |mm| f32::from(mm[i]) / 255.0);
                let o = (my * m.width + mx) * 3;
                let cov = [m.cov[o], m.cov[o + 1], m.cov[o + 2]];
                if cov == [0, 0, 0] || mk <= 0.0 {
                    continue;
                }
                let dst = &mut self.pixels[i * 4..i * 4 + 4];
                for ch in 0..3 {
                    let k = f32::from(cov[ch]) / 255.0 * alpha * mk;
                    dst[ch] = super::round_u8(rgb[ch] * k + f32::from(dst[ch]) * (1.0 - k));
                }
            }
        }
    }

    /// Canvas: strokes the outline of `text` with the stroke's paint and style.
    pub fn stroke_text(
        &mut self,
        ctx: &mut CanvasText,
        atlas: &mut GlyphAtlas,
        text: &str,
        x: f32,
        y: f32,
    ) {
        let (placed, _) = self.layout_text(atlas, text, true);
        if placed.is_empty() {
            return;
        }
        let path = self.glyph_path(ctx, &placed, x, y);
        self.stroke(&path);
    }

    /// Canvas: text along the first contour of `path` (local space),
    /// starting `offset` dp after the start; each glyph rotates with the tangent
    /// at its center and the baseline (from the state) sits on the path.
    /// Glyphs that go past the end of the path are not drawn.
    pub fn fill_text_on_path(
        &mut self,
        ctx: &mut CanvasText,
        atlas: &mut GlyphAtlas,
        text: &str,
        path: &Path2D,
        offset: f32,
    ) {
        let (placed, metrics) = self.layout_text(atlas, text, false);
        let Some((pts, _)) = path.contours_closed().next() else {
            return;
        };
        let mut lengths = Vec::with_capacity(pts.len());
        let mut total = 0.0f32;
        lengths.push(0.0);
        for w in pts.windows(2) {
            total += ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
            lengths.push(total);
        }
        let start = offset
            + match self.state.text_align {
                TextAlign::Start => 0.0,
                TextAlign::Center => (total - metrics.width) / 2.0,
                TextAlign::End => total - metrics.width,
            };
        let shift = match self.state.text_baseline {
            TextBaseline::Alphabetic => 0.0,
            TextBaseline::Top => metrics.ascent,
            TextBaseline::Middle => (metrics.ascent - metrics.descent) / 2.0,
            TextBaseline::Bottom => -metrics.descent,
        };
        let size = self.state.font.size;
        let mut out = Path2D::new();
        for p in &placed {
            let d = start + p.x + p.advance / 2.0;
            if d < 0.0 || d > total {
                continue;
            }
            let seg = lengths
                .partition_point(|l| *l < d)
                .clamp(1, pts.len().saturating_sub(1).max(1));
            let (Some(a), Some(b)) = (pts.get(seg - 1), pts.get(seg)) else {
                continue;
            };
            let (la, lb) = (lengths[seg - 1], lengths[seg]);
            let t = if lb > la { (d - la) / (lb - la) } else { 0.0 };
            let (px, py) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            let ang = (b.1 - a.1).atan2(b.0 - a.0);
            let (sn, cs) = ang.sin_cos();
            let (half, gy) = (p.advance / 2.0, p.y + shift);
            ctx.outline(&p.font, p.glyph, size, &mut out, |u, v| {
                let (lx, ly) = (u - half, gy - v);
                (px + lx * cs - ly * sn, py + lx * sn + ly * cs)
            });
        }
        let rule = std::mem::replace(&mut self.state.fill_rule, FillRule::NonZero);
        self.fill(&out);
        self.state.fill_rule = rule;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::transform::Affine2;

    fn atlas() -> Option<GlyphAtlas> {
        let mut a = GlyphAtlas::new(512);
        let roboto: &[u8] =
            include_bytes!("../../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        // Without the font the test fails (it does not skip silently).
        assert!(a.set_primary_font(Arc::from(roboto), 0).is_ok());
        Some(a)
    }

    fn ink(c: &Canvas2D) -> (u64, f32) {
        let (mut sum, mut sx) = (0u64, 0.0f64);
        for (i, p) in c.pixels().as_chunks::<4>().0.iter().enumerate() {
            sum += u64::from(p[3]);
            sx += f64::from(p[3]) * (i % c.size_px().0 as usize) as f64;
        }
        (
            sum,
            if sum > 0 {
                (sx / sum as f64) as f32
            } else {
                0.0
            },
        )
    }

    #[test]
    fn measure_and_fill_text() {
        let Some(mut atlas) = atlas() else { return };
        let mut ctx = CanvasText::new();
        let mut c = Canvas2D::new(120.0, 40.0, 1.0);
        c.state_mut().font.size = 20.0;
        let m = c.measure_text(&mut atlas, "Hello");
        assert!(
            m.width > 30.0 && m.ascent > 10.0 && m.descent > 2.0,
            "{m:?}"
        );
        c.fill_text(&mut ctx, &mut atlas, "Hello", 4.0, 28.0);
        let (sum, _) = ink(&c);
        assert!(sum > 255 * 40, "ink {sum}");
        let misses = ctx.cache_stats().1;
        c.fill_text(&mut ctx, &mut atlas, "Hello", 4.0, 28.0);
        assert_eq!(ctx.cache_stats().1, misses, "second draw fully cached");
    }

    #[test]
    fn subpixel_phases_shift_ink_by_quarter_pixels() {
        let Some(mut atlas) = atlas() else { return };
        let mut ctx = CanvasText::new();
        let mut centers = Vec::new();
        for k in 0..4 {
            let mut c = Canvas2D::new(60.0, 30.0, 1.0);
            c.state_mut().font.size = 16.0;
            c.fill_text(&mut ctx, &mut atlas, "l", 10.0 + k as f32 * 0.25, 20.0);
            centers.push(ink(&c).1);
        }
        for w in centers.windows(2) {
            let d = w[1] - w[0];
            assert!((d - 0.25).abs() < 0.12, "{centers:?}");
        }
    }

    #[test]
    fn cached_text_matches_vector_text() {
        let Some(mut atlas) = atlas() else { return };
        let mut ctx = CanvasText::new();
        let mut a = Canvas2D::new(100.0, 30.0, 1.0);
        a.state_mut().font.size = 18.0;
        a.fill_text(&mut ctx, &mut atlas, "Iron", 3.0, 22.0);
        // A tiny shear forces the outline path.
        let mut b = Canvas2D::new(100.0, 30.0, 1.0);
        b.state_mut().font.size = 18.0;
        b.set_transform(Affine2([1.0, 0.0, 1e-7, 1.0, 0.0, 0.0]));
        b.fill_text(&mut ctx, &mut atlas, "Iron", 3.0, 22.0);
        let (sa, ca) = ink(&a);
        let (sb, cb) = ink(&b);
        assert!((sa as f64 / sb as f64 - 1.0).abs() < 0.03, "{sa} {sb}");
        assert!((ca - cb).abs() < 0.2, "{ca} {cb}");
    }

    #[test]
    fn lcd_on_opaque_and_off_on_transparent() {
        let Some(mut atlas) = atlas() else { return };
        let mut ctx = CanvasText::new();
        let colored = |c: &Canvas2D| {
            c.pixels()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] != p[1] || p[1] != p[2])
                .count()
        };
        let mut c = Canvas2D::new(80.0, 30.0, 1.0);
        c.clear(CanvasColor::rgba(255, 255, 255, 255));
        c.state_mut().font.size = 16.0;
        c.state_mut().lcd = Some(LcdOrder::Rgb);
        c.fill_text(&mut ctx, &mut atlas, "Wm", 4.0, 20.0);
        assert!(colored(&c) > 5, "LCD fringes");
        let mut t = Canvas2D::new(80.0, 30.0, 1.0);
        t.state_mut().font.size = 16.0;
        t.state_mut().lcd = Some(LcdOrder::Rgb);
        t.set_fill(CanvasColor::rgba(255, 255, 255, 255));
        t.fill_text(&mut ctx, &mut atlas, "Wm", 4.0, 20.0);
        assert_eq!(colored(&t), 0, "grayscale on transparent");
    }

    #[test]
    fn text_on_path_and_stroke_text() {
        let Some(mut atlas) = atlas() else { return };
        let mut ctx = CanvasText::new();
        let mut c = Canvas2D::new(200.0, 100.0, 1.0);
        c.state_mut().font.size = 14.0;
        let mut p = Path2D::new();
        p.move_to(10.0, 80.0);
        p.arc_to_svg(90.0, 60.0, 0.0, false, true, 190.0, 80.0);
        c.fill_text_on_path(&mut ctx, &mut atlas, "along the curve", &p, 10.0);
        assert!(ink(&c).0 > 255 * 30);
        let mut s = Canvas2D::new(120.0, 40.0, 1.0);
        s.state_mut().font.size = 24.0;
        s.stroke_text(&mut ctx, &mut atlas, "O", 10.0, 30.0);
        assert!(ink(&s).0 > 255 * 20);
    }

    #[test]
    fn text_is_recorded_as_paths() {
        let Some(mut atlas) = atlas() else { return };
        let mut ctx = CanvasText::new();
        let mut c = Canvas2D::recording(100.0, 30.0, 1.0);
        c.fill_text(&mut ctx, &mut atlas, "Hi", 2.0, 20.0);
        let scene = c.finish_recording();
        assert!(scene.is_some_and(|s| !s.is_empty()));
    }
}
