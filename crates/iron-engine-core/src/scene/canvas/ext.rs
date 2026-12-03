//! # Full canvas: state, effects and bitmap
//!
//! "Stateful" layer of [`Canvas2D`], in the style of the HTML Canvas 2D:
//!
//! * **State stack** ([`CanvasState`]): transform, fill and stroke
//!   paints ([`CanvasPaint`], including [`Pattern`]), stroke style,
//!   global opacity, blend mode ([`BlendMode`]), shadow
//!   ([`Shadow`]), filters ([`CanvasFilter`]), fill rule
//!   ([`FillRule`]), text font and alignment, image filter, alpha
//!   mask, pixel alignment and LCD text. [`Canvas2D::save`] saves everything
//!   (and the clip); [`Canvas2D::restore`] goes back.
//! * **Layers** ([`Canvas2D::save_layer`]): drawings until the `restore` go
//!   to a separate buffer, composited with opacity, blending and filters.
//! * **Per-draw effects**: with a blend other than `SrcOver`, global
//!   opacity < 1, shadow, filters or mask, the drawing is made in a
//!   temporary layer and composited (shadow underneath, blurred and offset).
//! * **Bitmap**: [`Canvas2D::draw_bitmap`] (source clip, filters
//!   nearest/bilinear/bicubic, mipmaps when shrinking, anti-aliasing of the
//!   edges at fractional coordinates), 9-slice, repeated patterns and
//!   `ImageData` ([`Canvas2D::get_image_data`]/[`Canvas2D::put_image_data`]).
//! * **Anti-aliased clip** ([`Canvas2D::clip`]): analytic coverage
//!   of the whole path (no vertex limit), with the fill rule
//!   of the state.
//!
//! When recorded ([`Canvas2D::recording`]), the state applies to the geometry
//! (transform, rule, gradients, global opacity folded into the paint,
//! pixel alignment); layers, blending, shadows, filters, masks,
//! patterns and images are CPU-only (the GPU receives the result as a texture).
// Canvas: hot raster loops (compositing, sampling); indices come from loops bounded by the buffer dimensions.
#![allow(clippy::indexing_slicing)]

use super::{premul, Canvas2D, CanvasColor, Path2D, PxRect};
use crate::layout::LayoutRect;
use crate::scene::bitmap::{Bitmap, ImageData, ImageFilter, Wrap};
use crate::scene::blend::{self as bm, BlendMode};
use crate::scene::filter::{apply_filters, gaussian_blur_a8, CanvasFilter};
use crate::scene::transform::Affine2;
use crate::scene::vector::{
    sdf, GradientStop, ImageDraw, LayerEffects, StrokeStyle, VectorItem, VectorPaint,
};
use std::sync::Arc;

use super::text::{CanvasFont, LcdOrder, TextAlign, TextBaseline};

mod bitmap;
mod layers;
mod paint;
mod path;

/// Fill rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FillRule {
    /// "Non-zero" (default).
    #[default]
    NonZero,
    /// Even-odd.
    EvenOdd,
}

/// Shadow of the drawings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    /// Shadow color (the alpha multiplies the coverage).
    pub color: CanvasColor,
    /// Offset in dp (does not follow the transform, as in HTML).
    pub offset: (f32, f32),
    /// Standard deviation of the Gaussian blur, in dp (HTML's `shadowBlur`
    /// is equivalent to `blur * 2`).
    pub blur: f32,
}

impl Shadow {
    /// Shadow of `color` offset by `(dx, dy)` dp with blur `blur` dp.
    pub fn new(color: CanvasColor, dx: f32, dy: f32, blur: f32) -> Self {
        Self {
            color,
            offset: (dx, dy),
            blur,
        }
    }

    fn visible(&self) -> bool {
        self.color.a > 0
            && self.offset.0.is_finite()
            && self.offset.1.is_finite()
            && self.blur.is_finite()
    }
}

/// Pattern: a bitmap repeated as paint.
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    /// Pattern image.
    pub bitmap: Arc<Bitmap>,
    /// Horizontal repetition.
    pub wrap_x: Wrap,
    /// Vertical repetition.
    pub wrap_y: Wrap,
    /// Pattern space (texels) → local space (dp).
    pub transform: Affine2,
    /// Sampling filter.
    pub filter: ImageFilter,
}

impl Pattern {
    /// Pattern that repeats `bitmap` on both axes, one texel per dp.
    pub fn repeat(bitmap: Arc<Bitmap>) -> Self {
        Self {
            bitmap,
            wrap_x: Wrap::Repeat,
            wrap_y: Wrap::Repeat,
            transform: Affine2::IDENTITY,
            filter: ImageFilter::Bilinear,
        }
    }

    /// With the transform `t` (texels → dp).
    pub fn with_transform(mut self, t: Affine2) -> Self {
        self.transform = t;
        self
    }

    /// Premultiplied color (0..=255) at texel `(u, v)`.
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let (w, h) = (self.bitmap.width() as f32, self.bitmap.height() as f32);
        let wrap1 = |t: f32, n: f32, wrap: Wrap| -> Option<f32> {
            match wrap {
                Wrap::Repeat => Some(t.rem_euclid(n)),
                Wrap::Decal if t < 0.0 || t >= n => None,
                _ => Some(t),
            }
        };
        let (Some(u), Some(v)) = (wrap1(u, w, self.wrap_x), wrap1(v, h, self.wrap_y)) else {
            return [0.0; 4];
        };
        let wrap = if self.wrap_x == Wrap::Repeat && self.wrap_y == Wrap::Repeat {
            Wrap::Repeat
        } else {
            Wrap::Clamp
        };
        self.bitmap.sample(u, v, self.filter, wrap)
    }
}

/// State paint: color/gradient or pattern.
#[derive(Debug, Clone, PartialEq)]
pub enum CanvasPaint {
    /// Solid color or gradient.
    Paint(VectorPaint),
    /// Repeated bitmap.
    Pattern(Pattern),
}

impl From<CanvasColor> for CanvasPaint {
    fn from(c: CanvasColor) -> Self {
        Self::Paint(VectorPaint::Solid(c))
    }
}

impl From<VectorPaint> for CanvasPaint {
    fn from(p: VectorPaint) -> Self {
        Self::Paint(p)
    }
}

impl From<Pattern> for CanvasPaint {
    fn from(p: Pattern) -> Self {
        Self::Pattern(p)
    }
}

/// Borders of a 9-slice, in source texels (the corners do not scale).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NineSlice {
    /// Left border.
    pub left: f32,
    /// Top border.
    pub top: f32,
    /// Right border.
    pub right: f32,
    /// Bottom border.
    pub bottom: f32,
}

impl NineSlice {
    /// Same border on all four sides.
    pub fn uniform(v: f32) -> Self {
        Self {
            left: v,
            top: v,
            right: v,
            bottom: v,
        }
    }
}

/// Canvas state saved by [`Canvas2D::save`].
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasState {
    /// Local space (dp) → canvas dp.
    pub transform: Affine2,
    /// Paint of [`Canvas2D::fill`] and of filled text.
    pub fill: CanvasPaint,
    /// Paint of [`Canvas2D::stroke`] and of stroked text.
    pub stroke: CanvasPaint,
    /// Width (local dp), caps, joins and dash of the stroke.
    pub stroke_style: StrokeStyle,
    /// Global opacity (0..=1).
    pub global_alpha: f32,
    /// Blend/compositing mode.
    pub blend: BlendMode,
    /// Shadow of the drawings.
    pub shadow: Option<Shadow>,
    /// Filters applied to each drawing (blur in dp).
    pub filters: Vec<CanvasFilter>,
    /// Rule of [`Canvas2D::fill`] and [`Canvas2D::clip`].
    pub fill_rule: FillRule,
    /// Text font.
    pub font: CanvasFont,
    /// Horizontal text alignment.
    pub text_align: TextAlign,
    /// Text baseline.
    pub text_baseline: TextBaseline,
    /// Scaling filter of the images.
    pub image_filter: ImageFilter,
    /// Aligns strokes to the physical pixel (crisp thin lines).
    pub pixel_snap: bool,
    /// LCD text (RGB/BGR subpixel) when the background is opaque and there is no
    /// rotation, transparency or effects.
    pub lcd: Option<LcdOrder>,
    /// Alpha mask: bitmap stretched over the rectangle (canvas dp).
    pub mask: Option<(Arc<Bitmap>, LayoutRect)>,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            transform: Affine2::IDENTITY,
            fill: CanvasColor::rgba(0, 0, 0, 255).into(),
            stroke: CanvasColor::rgba(0, 0, 0, 255).into(),
            stroke_style: StrokeStyle::new(1.0),
            global_alpha: 1.0,
            blend: BlendMode::SrcOver,
            shadow: None,
            filters: Vec::new(),
            fill_rule: FillRule::NonZero,
            font: CanvasFont::default(),
            text_align: TextAlign::default(),
            text_baseline: TextBaseline::default(),
            image_filter: ImageFilter::Bilinear,
            pixel_snap: false,
            lcd: None,
            mask: None,
        }
    }
}

impl CanvasState {
    /// Some effect requires drawing in a temporary layer.
    pub fn has_effects(&self) -> bool {
        self.blend != BlendMode::SrcOver
            || self.global_alpha < 1.0
            || self.shadow.as_ref().is_some_and(Shadow::visible)
            || !self.filters.is_empty()
            || self.mask.is_some()
    }

    /// The transform only translates.
    pub fn is_translation(&self) -> bool {
        let [a, b, c, d, _, _] = self.transform.0;
        a == 1.0 && b == 0.0 && c == 0.0 && d == 1.0
    }
}

/// Layer opened by [`Canvas2D::save_layer`].
#[derive(Debug, Clone)]
pub(super) struct Layer {
    below: Vec<u8>,
    opacity: f32,
    blend: BlendMode,
    filters: Vec<CanvasFilter>,
    /// CanvasGPU (replay of [`VectorItem::PushLayer`]): alpha mask and shadow.
    mask: Option<(Arc<Bitmap>, LayoutRect)>,
    shadow: Option<Shadow>,
    /// CanvasGPU (replay): clip of the composition (that of the recorded command).
    clip: Option<(PxRect, Option<Vec<u8>>)>,
}

/// Entry of the state stack.
#[derive(Debug, Clone)]
pub(super) struct Saved {
    state: CanvasState,
    layer: Option<Layer>,
    /// CanvasGPU: recorded with [`VectorItem::PushLayer`] (the restore records the
    /// [`VectorItem::PopLayer`]).
    rec_layer: bool,
}

impl Saved {
    pub(super) fn plain(state: &CanvasState) -> Self {
        Self {
            state: state.clone(),
            layer: None,
            rec_layer: false,
        }
    }
}

impl CanvasState {
    /// CanvasGPU: effects that, when recorded, call for a layer (global opacity
    /// alone is folded into the paint).
    fn layer_effects(&self) -> bool {
        self.blend != BlendMode::SrcOver
            || self.shadow.as_ref().is_some_and(Shadow::visible)
            || !self.filters.is_empty()
            || self.mask.is_some()
    }
}

/// Box (px) of the non-zero alphas grown by `grow` and clamped to the buffer: the
/// filters only walk the area with paint (blur cost proportional to the
/// drawing, not to the canvas).
fn ink_region(alpha: impl Iterator<Item = u8>, w: u32, h: u32, grow: i32) -> Option<[i32; 4]> {
    let (w, h) = (w as i32, h as i32);
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for (i, a) in alpha.enumerate() {
        if a != 0 {
            let (x, y) = (i as i32 % w.max(1), i as i32 / w.max(1));
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    (x0 <= x1).then(|| {
        [
            (x0 - grow).max(0),
            (y0 - grow).max(0),
            (x1 + 1 + grow).min(w),
            (y1 + 1 + grow).min(h),
        ]
    })
}

/// Paint with the opacity `k` folded into the stops.
fn fade(paint: &VectorPaint, k: f32) -> VectorPaint {
    if k >= 1.0 {
        return paint.clone();
    }
    let f = |c: CanvasColor| c.with_alpha(k);
    let fs = |s: &[GradientStop]| -> Vec<GradientStop> {
        s.iter()
            .map(|g| GradientStop::new(g.offset, f(g.color)))
            .collect()
    };
    match paint {
        VectorPaint::Solid(c) => VectorPaint::Solid(f(*c)),
        VectorPaint::Linear { from, to, stops } => VectorPaint::Linear {
            from: *from,
            to: *to,
            stops: fs(stops),
        },
        VectorPaint::Radial {
            center,
            radius,
            stops,
        } => VectorPaint::Radial {
            center: *center,
            radius: *radius,
            stops: fs(stops),
        },
        VectorPaint::Conic {
            center,
            angle,
            stops,
        } => VectorPaint::Conic {
            center: *center,
            angle: *angle,
            stops: fs(stops),
        },
    }
}

/// Gradient carried into canvas space by `m` (exact for similarities).
fn paint_through(paint: &VectorPaint, m: Affine2) -> VectorPaint {
    let p = |q: (f32, f32)| {
        let v = m.point(q.0, q.1);
        (v[0], v[1])
    };
    match paint {
        VectorPaint::Solid(_) => paint.clone(),
        VectorPaint::Linear { from, to, stops } => VectorPaint::Linear {
            from: p(*from),
            to: p(*to),
            stops: stops.clone(),
        },
        VectorPaint::Radial {
            center,
            radius,
            stops,
        } => VectorPaint::Radial {
            center: p(*center),
            radius: radius * m.max_scale(),
            stops: stops.clone(),
        },
        VectorPaint::Conic {
            center,
            angle,
            stops,
        } => {
            let [a, b, ..] = m.0;
            VectorPaint::Conic {
                center: p(*center),
                angle: angle + b.atan2(a),
                stops: stops.clone(),
            }
        }
    }
}

impl Canvas2D {
    /// Canvas: current state.
    pub fn state(&self) -> &CanvasState {
        &self.state
    }

    /// Canvas: current state, mutable (all fields are public).
    pub fn state_mut(&mut self) -> &mut CanvasState {
        &mut self.state
    }

    /// Depth of the `save`/`save_layer` stack.
    pub fn save_depth(&self) -> usize {
        self.states.len()
    }

    /// Replaces the transform.
    pub fn set_transform(&mut self, m: Affine2) {
        self.state.transform = m;
    }

    /// Goes back to the identity.
    pub fn reset_transform(&mut self) {
        self.state.transform = Affine2::IDENTITY;
    }

    /// Applies `m` before the current transform (like `ctx.transform`).
    pub fn transform(&mut self, m: Affine2) {
        self.state.transform = m.then(self.state.transform);
    }

    /// Translates the local space.
    pub fn translate(&mut self, x: f32, y: f32) {
        self.transform(Affine2::translation(x, y));
    }

    /// Scales the local space.
    pub fn scale_by(&mut self, x: f32, y: f32) {
        self.transform(Affine2::scale(x, y));
    }

    /// Rotates the local space (radians, clockwise on screen).
    pub fn rotate(&mut self, radians: f32) {
        self.transform(Affine2::rotation(radians));
    }

    /// Fill paint.
    pub fn set_fill(&mut self, paint: impl Into<CanvasPaint>) {
        self.state.fill = paint.into();
    }

    /// Stroke paint.
    pub fn set_stroke(&mut self, paint: impl Into<CanvasPaint>) {
        self.state.stroke = paint.into();
    }

    /// Stroke style.
    pub fn set_stroke_style(&mut self, style: StrokeStyle) {
        self.state.stroke_style = style;
    }

    /// Global opacity (clamped to 0..=1).
    pub fn set_global_alpha(&mut self, alpha: f32) {
        self.state.global_alpha = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
    }

    /// Blend mode.
    pub fn set_blend_mode(&mut self, mode: BlendMode) {
        self.state.blend = mode;
    }

    /// Shadow (or none).
    pub fn set_shadow(&mut self, shadow: Option<Shadow>) {
        self.state.shadow = shadow;
    }

    /// Per-draw filters.
    pub fn set_filters(&mut self, filters: Vec<CanvasFilter>) {
        self.state.filters = filters;
    }

    /// Fill rule.
    pub fn set_fill_rule(&mut self, rule: FillRule) {
        self.state.fill_rule = rule;
    }

    /// Scaling filter of the images.
    pub fn set_image_filter(&mut self, filter: ImageFilter) {
        self.state.image_filter = filter;
    }

    /// Alignment of the strokes to the physical pixel.
    pub fn set_pixel_snap(&mut self, snap: bool) {
        self.state.pixel_snap = snap;
    }

    /// Alpha mask `bitmap` stretched over `rect` (canvas dp).
    pub fn set_alpha_mask(&mut self, mask: Option<(Arc<Bitmap>, LayoutRect)>) {
        self.state.mask = mask;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::vector::VectorItem;

    const RED: CanvasColor = CanvasColor::rgba(255, 0, 0, 255);

    fn square(x: f32, y: f32, s: f32) -> Path2D {
        let mut p = Path2D::new();
        p.rect(LayoutRect::new(x, y, s, s));
        p
    }

    #[test]
    fn even_odd_leaves_a_hole() {
        let mut c = Canvas2D::new(40.0, 40.0, 1.0);
        let mut p = square(0.0, 0.0, 40.0);
        p.extend_path(&square(10.0, 10.0, 20.0));
        c.set_fill(RED);
        c.fill(&p);
        assert_eq!(c.pixel(20, 20).map(|p| p[3]), Some(255));
        let mut c = Canvas2D::new(40.0, 40.0, 1.0);
        c.set_fill(RED);
        c.set_fill_rule(FillRule::EvenOdd);
        c.fill(&p);
        assert_eq!(c.pixel(20, 20).map(|p| p[3]), Some(0));
        assert_eq!(c.pixel(5, 5).map(|p| p[3]), Some(255));
    }

    #[test]
    fn even_odd_is_recorded() {
        let mut c = Canvas2D::recording(10.0, 10.0, 1.0);
        c.set_fill_rule(FillRule::EvenOdd);
        c.fill(&square(0.0, 0.0, 5.0));
        let scene = c.finish_recording();
        assert!(matches!(
            scene
                .as_ref()
                .and_then(|s| s.draws().first())
                .map(|d| &d.item),
            Some(VectorItem::FillEvenOdd { .. })
        ));
    }

    #[test]
    fn save_restore_brings_back_state_and_clip() {
        let mut c = Canvas2D::new(20.0, 20.0, 1.0);
        c.set_fill(RED);
        c.save();
        c.translate(10.0, 0.0);
        c.set_global_alpha(0.5);
        c.clip_rect(LayoutRect::new(10.0, 0.0, 10.0, 10.0));
        c.restore();
        assert_eq!(c.state().transform, Affine2::IDENTITY);
        assert_eq!(c.state().global_alpha, 1.0);
        c.fill(&square(0.0, 0.0, 5.0));
        assert_eq!(c.pixel(2, 2), Some([255, 0, 0, 255]));
    }

    #[test]
    fn transform_moves_the_fill() {
        let mut c = Canvas2D::new(20.0, 20.0, 1.0);
        c.set_fill(RED);
        c.translate(10.0, 10.0);
        c.fill(&square(0.0, 0.0, 5.0));
        assert_eq!(c.pixel(2, 2).map(|p| p[3]), Some(0));
        assert_eq!(c.pixel(12, 12), Some([255, 0, 0, 255]));
    }

    #[test]
    fn global_alpha_and_layer_opacity() {
        let mut c = Canvas2D::new(10.0, 10.0, 1.0);
        c.set_fill(RED);
        c.set_global_alpha(0.5);
        c.fill(&square(0.0, 0.0, 10.0));
        assert_eq!(c.pixel(5, 5), Some([128, 0, 0, 128]));
        // Group: two overlapping opaque squares at 50% do not add up.
        let mut c = Canvas2D::new(10.0, 10.0, 1.0);
        c.set_fill(RED);
        c.save_layer(0.5, BlendMode::SrcOver, Vec::new());
        c.fill(&square(0.0, 0.0, 10.0));
        c.fill(&square(0.0, 0.0, 10.0));
        c.restore();
        assert_eq!(c.pixel(5, 5), Some([128, 0, 0, 128]));
    }

    #[test]
    fn multiply_blend() {
        let mut c = Canvas2D::new(4.0, 4.0, 1.0);
        c.clear(CanvasColor::rgba(128, 255, 255, 255));
        c.set_fill(CanvasColor::rgba(255, 128, 0, 255));
        c.set_blend_mode(BlendMode::Multiply);
        c.fill(&square(0.0, 0.0, 4.0));
        assert_eq!(c.pixel(1, 1), Some([128, 128, 0, 255]));
    }

    #[test]
    fn shadow_lands_offset_and_blurred() {
        let mut c = Canvas2D::new(40.0, 40.0, 1.0);
        c.set_fill(RED);
        c.set_shadow(Some(Shadow::new(
            CanvasColor::rgba(0, 0, 0, 255),
            10.0,
            10.0,
            2.0,
        )));
        c.fill(&square(5.0, 5.0, 10.0));
        assert_eq!(c.pixel(10, 10), Some([255, 0, 0, 255]));
        let sh = c.pixel(20, 20).unwrap_or_default();
        assert!(sh[3] > 200 && sh[0] < 10, "{sh:?}");
        let edge = c.pixel(25, 20).unwrap_or_default();
        assert!(edge[3] > 40 && edge[3] < 220, "{edge:?}");
    }

    #[test]
    fn aa_clip_has_partial_edge_and_no_vertex_limit() {
        let mut c = Canvas2D::new(40.0, 40.0, 1.0);
        let mut circle = Path2D::new();
        for i in 0..200 {
            let a = i as f32 / 200.0 * std::f32::consts::TAU;
            circle.line_to(20.0 + 15.5 * a.cos(), 20.0 + 15.5 * a.sin());
        }
        assert!(circle.len() > 64);
        c.clip(&circle);
        c.set_fill(RED);
        c.fill(&square(0.0, 0.0, 40.0));
        assert_eq!(c.pixel(20, 20), Some([255, 0, 0, 255]));
        assert_eq!(c.pixel(1, 1).map(|p| p[3]), Some(0));
        let edge = (0..40)
            .filter_map(|x| c.pixel(x, 20))
            .filter(|p| p[3] > 0 && p[3] < 255)
            .count();
        assert!(edge >= 1, "AA edge");
    }

    #[test]
    fn image_data_roundtrip() {
        let mut c = Canvas2D::new(4.0, 4.0, 1.0);
        let mut img = ImageData::new(2, 2);
        img.set(0, 0, [10, 20, 30, 255]);
        img.set(1, 1, [200, 100, 50, 128]);
        c.put_image_data(&img, 1, 1);
        let back = c.get_image_data(1, 1, 2, 2);
        assert_eq!(back.get(0, 0), Some([10, 20, 30, 255]));
        let p = back.get(1, 1).unwrap_or_default();
        assert!(p[3] == 128 && (i32::from(p[0]) - 200).abs() <= 2);
    }

    fn checker() -> Bitmap {
        let mut px = Vec::new();
        for y in 0..8 {
            for x in 0..8 {
                let on = (x + y) % 2 == 0;
                px.extend_from_slice(if on {
                    &[255, 255, 255, 255]
                } else {
                    &[0, 0, 0, 255]
                });
            }
        }
        Bitmap::from_premultiplied(8, 8, px).unwrap_or_else(panic_free)
    }

    fn panic_free() -> Bitmap {
        Bitmap::from_image_data(&ImageData::new(1, 1))
    }

    #[test]
    fn draw_bitmap_nearest_scales_exactly() {
        let mut c = Canvas2D::new(16.0, 16.0, 1.0);
        c.set_image_filter(ImageFilter::Nearest);
        c.draw_bitmap(
            &checker(),
            LayoutRect::new(0.0, 0.0, 8.0, 8.0),
            LayoutRect::new(0.0, 0.0, 16.0, 16.0),
        );
        assert_eq!(c.pixel(0, 0), Some([255, 255, 255, 255]));
        assert_eq!(c.pixel(1, 1), Some([255, 255, 255, 255]));
        assert_eq!(c.pixel(2, 0), Some([0, 0, 0, 255]));
    }

    #[test]
    fn mipmapped_downscale_is_gray() {
        let mut c = Canvas2D::new(2.0, 2.0, 1.0);
        let bmp = checker().with_mipmaps();
        c.draw_bitmap(
            &bmp,
            LayoutRect::new(0.0, 0.0, 8.0, 8.0),
            LayoutRect::new(0.0, 0.0, 2.0, 2.0),
        );
        let p = c.pixel(0, 0).unwrap_or_default();
        assert!((100..=160).contains(&p[0]), "{p:?}");
    }

    #[test]
    fn nine_slice_keeps_corners() {
        // 3x3: canto vermelho, resto azul.
        let mut px = vec![0u8; 36];
        for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            p.copy_from_slice(if i == 0 {
                &[255, 0, 0, 255]
            } else {
                &[0, 0, 255, 255]
            });
        }
        let bmp = Bitmap::from_premultiplied(3, 3, px).unwrap_or_else(panic_free);
        let mut c = Canvas2D::new(30.0, 20.0, 1.0);
        c.set_image_filter(ImageFilter::Nearest);
        c.draw_nine_slice(
            &bmp,
            NineSlice::uniform(1.0),
            LayoutRect::new(0.0, 0.0, 30.0, 20.0),
        );
        assert_eq!(c.pixel(0, 0), Some([255, 0, 0, 255]));
        assert_eq!(c.pixel(1, 1), Some([0, 0, 255, 255]));
        assert_eq!(c.pixel(29, 19), Some([0, 0, 255, 255]));
    }

    #[test]
    fn pattern_repeats() {
        let bmp = Arc::new(checker());
        let mut c = Canvas2D::new(16.0, 16.0, 1.0);
        let mut pat = Pattern::repeat(bmp);
        pat.filter = ImageFilter::Nearest;
        c.set_fill(pat);
        c.fill(&square(0.0, 0.0, 16.0));
        assert_eq!(c.pixel(0, 0), Some([255, 255, 255, 255]));
        assert_eq!(c.pixel(9, 8), Some([0, 0, 0, 255]));
        assert_eq!(c.pixel(8, 8), Some([255, 255, 255, 255]));
    }

    #[test]
    fn alpha_mask_cuts_drawing() {
        let mut m = ImageData::new(2, 1);
        m.set(0, 0, [0, 0, 0, 255]);
        let mask = Arc::new(Bitmap::from_image_data(&m));
        let mut c = Canvas2D::new(20.0, 10.0, 1.0);
        c.set_alpha_mask(Some((mask, LayoutRect::new(0.0, 0.0, 20.0, 10.0))));
        c.set_fill(RED);
        c.fill(&square(0.0, 0.0, 20.0));
        assert_eq!(c.pixel(2, 5).map(|p| p[3]), Some(255));
        assert_eq!(c.pixel(18, 5).map(|p| p[3]), Some(0));
    }

    #[test]
    fn conic_gradient_sweeps() {
        let mut c = Canvas2D::new(20.0, 20.0, 1.0);
        c.set_fill(VectorPaint::Conic {
            center: (10.0, 10.0),
            angle: 0.0,
            stops: vec![
                GradientStop::new(0.0, CanvasColor::rgba(0, 0, 0, 255)),
                GradientStop::new(1.0, CanvasColor::rgba(255, 255, 255, 255)),
            ],
        });
        c.fill(&square(0.0, 0.0, 20.0));
        let right = c.pixel(18, 10).unwrap_or_default()[0];
        let left = c.pixel(1, 10).unwrap_or_default()[0];
        let below = c.pixel(10, 18).unwrap_or_default()[0];
        assert!(!(20..=235).contains(&right), "{right}");
        assert!((110..=145).contains(&left), "{left}");
        assert!((50..=80).contains(&below), "{below}");
    }

    #[test]
    fn ellipse_and_svg_arc_reach_their_ends() {
        let mut p = Path2D::new();
        p.move_to(0.0, 0.0);
        p.arc_to_svg(10.0, 5.0, 0.0, false, true, 20.0, 0.0);
        assert_eq!(p.points().last().copied(), Some((20.0, 0.0)));
        // Arc on top (is negative y up? sweep=true goes along the +y side on screen).
        assert!(p.points().iter().any(|q| q.1.abs() > 4.0));
        let mut e = Path2D::new();
        e.ellipse(0.0, 0.0, 10.0, 5.0, 0.0, 0.0, std::f32::consts::TAU, false);
        let maxy = e.points().iter().map(|q| q.1).fold(0.0f32, f32::max);
        assert!((maxy - 5.0).abs() < 0.05);
    }

    #[test]
    fn pixel_snap_makes_hairline_crisp() {
        let mut p = Path2D::new();
        p.move_to(0.0, 5.3).line_to(20.0, 5.3);
        let mut c = Canvas2D::new(20.0, 10.0, 1.0);
        c.set_stroke(RED);
        c.set_pixel_snap(true);
        c.stroke(&p);
        assert_eq!(c.pixel(10, 5).map(|p| p[3]), Some(255));
        assert_eq!(c.pixel(10, 4).map(|p| p[3]), Some(0));
        let mut c = Canvas2D::new(20.0, 10.0, 1.0);
        c.set_stroke(RED);
        c.stroke(&p);
        let a = c.pixel(10, 5).map(|p| p[3]).unwrap_or(0);
        assert!(a < 255, "unsnapped spreads over two rows");
    }

    #[test]
    fn blur_filter_spreads() {
        let mut c = Canvas2D::new(30.0, 30.0, 1.0);
        c.set_fill(RED);
        c.set_filters(vec![CanvasFilter::Blur(2.0)]);
        c.fill(&square(10.0, 10.0, 10.0));
        let out = c.pixel(8, 15).map(|p| p[3]).unwrap_or(0);
        assert!(out > 10, "{out}");
    }
}
