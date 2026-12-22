//! # Canvas 2D
//!
//! [`Canvas2D`] draws stroked lines, polylines, rectangles, filled paths,
//! images and clips into an RGBA8 sRGB **premultiplied** buffer, the same
//! format as [`TextureHandle`]. The result reaches the screen as a
//! [`PaintCommand::ExternalTexture`] ([`Canvas2D::upload`] and
//! [`Canvas2D::paint_command`]): the wgpu renderer (native and web) reuses
//! the texture and only rewrites the pixels when the generation changes, so the
//! backend and web parity are those of the external texture, with no new pipeline.
//!
//! * **Coordinates** in dp from the top-left corner of the canvas; the
//!   scale (`scale`, pixels per dp) multiplies everything, including the
//!   stroke width.
//! * **Analytic anti-aliasing**: each edge accumulates the area covered per
//!   pixel (accumulation with a per-row prefix sum); the coverage is
//!   `min(|sum|, 1)`. Overlapping contours with the same orientation saturate
//!   (the "non-zero" rule without cancellation), which allows drawing an entire
//!   polyline, with 10,000 segments, in a single pass.
//! * **Cost proportional to the touched area**: each operation only walks the
//!   box of what it draws, intersected with the clip.
//! * **Clip**: stackable rectangular ([`Canvas2D::clip_rect`],
//!   [`Canvas2D::save`]/[`Canvas2D::restore`]).
//!
//! Text is not drawn on the canvas: whoever uses the canvas emits a
//! `TextDrawCommand` on top (the glyph atlas already has its own anti-aliasing and
//! hinting).
// Hot per-frame path (tessellation, glyph shaping/atlas, layout); indices are produced by the same loop over the same buffers.
#![allow(clippy::indexing_slicing)]

use super::paint::{PaintCommand, TextureFilter};
use super::texture::{TextureError, TextureHandle};
use super::vector::{
    clip_polygon, gradient_at, polygon_contains, sdf, stroke_runs, GradientStop, LineCap,
    MeshVertex, PointInstance, PointShape, RectInstance, SegmentInstance, StrokeStyle,
    StrokeVertex, VectorDraw, VectorItem, VectorPaint, VectorScene,
};
use crate::layout::LayoutRect;
use std::sync::Arc;

mod ext;
mod image;
mod path;
mod raster;
mod replay;
mod text;
pub use ext::{CanvasPaint, CanvasState, FillRule, NineSlice, Pattern, Shadow};
pub use path::Path2D;
use raster::{blend, premul, round4, round_u8, EMPTY_SPAN};
pub use text::{CanvasFont, CanvasText, LcdOrder, TextAlign, TextBaseline, TextMetrics};

/// State of the vector recording of a [`Canvas2D`].
#[derive(Debug, Clone)]
struct Recorder {
    scene: VectorScene,
    clip: Option<LayoutRect>,
    clip_path: Option<Arc<Path2D>>,
    stack: Vec<(Option<LayoutRect>, Option<Arc<Path2D>>, u32)>,
    /// CanvasGPU: [`VectorItem::PushClip`] left open at this `save` level.
    aa_clips: u32,
}

impl Recorder {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(scene: VectorScene) -> Self {
        Self {
            scene,
            clip: None,
            clip_path: None,
            stack: Vec::new(),
            aa_clips: 0,
        }
    }

    fn reset(&mut self) {
        self.clip = None;
        self.clip_path = None;
        self.stack.clear();
        self.aa_clips = 0;
    }

    /// Records `item`; consecutive instances of the same kind and clip go into the
    /// same command (a heatmap of 10,000 cells is a single draw).
    fn push(&mut self, item: VectorItem) {
        let same_clip = |d: &VectorDraw| {
            d.clip == self.clip
                && match (&d.clip_path, &self.clip_path) {
                    (None, None) => true,
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    _ => false,
                }
        };
        let draws = self.scene.draws_mut();
        let item = match draws.last_mut().filter(|d| same_clip(d)) {
            Some(last) => match merge(&mut last.item, item) {
                Some(rest) => rest,
                None => return,
            },
            None => item,
        };
        draws.push(VectorDraw {
            item,
            clip: self.clip,
            clip_path: self.clip_path.clone(),
        });
    }
}

/// Merges `item` into `last` if they are compatible instances; otherwise returns it.
fn merge(last: &mut VectorItem, item: VectorItem) -> Option<VectorItem> {
    match (last, item) {
        (VectorItem::Rects { rects }, VectorItem::Rects { rects: more }) => {
            rects.extend(more);
            None
        }
        (
            VectorItem::Points { shape, points },
            VectorItem::Points {
                shape: s2,
                points: more,
            },
        ) if *shape == s2 => {
            points.extend(more);
            None
        }
        (
            VectorItem::Segments {
                width,
                cap,
                segments,
            },
            VectorItem::Segments {
                width: w2,
                cap: c2,
                segments: more,
            },
        ) if *width == w2 && *cap == c2 => {
            segments.extend(more);
            None
        }
        (_, item) => Some(item),
    }
}

/// Non-premultiplied RGBA color (sRGB, 0..=255).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CanvasColor {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel (0 is transparent, 255 is opaque).
    pub a: u8,
}

impl CanvasColor {
    /// Fully transparent black.
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);

    /// Creates a color from the red, green, blue and alpha channels.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// From a packed ARGB (`0xAARRGGBB`).
    pub const fn from_argb(argb: u32) -> Self {
        Self {
            a: (argb >> 24) as u8,
            r: (argb >> 16) as u8,
            g: (argb >> 8) as u8,
            b: argb as u8,
        }
    }

    /// The same color with its opacity multiplied by `alpha` (0..=1).
    pub fn with_alpha(self, alpha: f32) -> Self {
        let a = (self.a as f32 * alpha.clamp(0.0, 1.0)).round() as u8;
        Self { a, ..self }
    }
}

/// Counters of what the canvas has drawn since the last [`Canvas2D::clear`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CanvasStats {
    /// Stroke segments drawn (polylines and lines).
    pub segments: usize,
    /// Fills (paths and rectangles).
    pub fills: usize,
    /// Images drawn.
    pub images: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PxRect {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl PxRect {
    fn intersect(self, o: Self) -> Self {
        Self {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        }
    }

    fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
}

/// CPU-rasterized 2D canvas (see the module).
#[derive(Debug, Clone)]
pub struct Canvas2D {
    width: u32,
    height: u32,
    scale: f32,
    pixels: Vec<u8>,
    clip: PxRect,
    stack: Vec<(PxRect, Option<Vec<u8>>)>,
    /// Path clip mask (1 byte per pixel, 0 = outside).
    mask: Option<Vec<u8>>,
    /// Coverage of the union of the distance-based stroke (zeroed between strokes).
    cov: Vec<f32>,
    /// Vector recording ([`Canvas2D::recording`]).
    rec: Option<Box<Recorder>>,
    /// Coverage accumulator of the path area being rasterized (`area width
    /// + 2` per row, starting from its corner); grows on demand and stays
    ///   zeroed between fills.
    acc: Vec<f32>,
    /// Per row: first and last column touched by the edges (outside them
    /// the coverage is constant along the row).
    spans: Vec<(i32, i32)>,
    scratch: Path2D,
    edges: Vec<[(f32, f32); 2]>,
    stats: CanvasStats,
    /// Canvas: even-odd rule on the next fill (otherwise "non-zero").
    even_odd: bool,
    /// Canvas: current state (transform, styles, effects).
    state: Box<ext::CanvasState>,
    /// Canvas: states saved by `save`/`save_layer`.
    states: Vec<ext::Saved>,
}

impl Canvas2D {
    /// Canvas of `width_dp` × `height_dp` with `scale` pixels per dp
    /// (transparent). Sizes are rounded up and limited to
    /// 8192 px per side.
    pub fn new(width_dp: f32, height_dp: f32, scale: f32) -> Self {
        Self::build(width_dp, height_dp, scale, true)
    }

    /// Raster canvas at the window scale factor of the current frame
    /// ([`frame_scale_factor`](crate::css::values::frame_scale_factor)), so it
    /// stays sharp on HiDPI. In `layout`, `CssContext::scale_factor` is the
    /// same value.
    pub fn for_frame(width_dp: f32, height_dp: f32) -> Self {
        Self::new(
            width_dp,
            height_dp,
            crate::css::values::frame_scale_factor(),
        )
    }

    /// Canvas in **recording mode**: the same API, but the drawings
    /// become a [`VectorScene`] (no pixel is allocated or rasterized;
    /// [`Canvas2D::pixels`] stays empty). [`Canvas2D::finish_recording`]
    /// hands over the scene, which goes to the GPU as a
    /// [`PaintCommand::Vector`] or returns to pixels with
    /// [`Canvas2D::replay`]. `draw_image` is not recorded.
    pub fn recording(width_dp: f32, height_dp: f32, scale: f32) -> Self {
        let mut c = Self::build(width_dp, height_dp, scale, false);
        c.rec = Some(Box::new(Recorder::new(VectorScene::new(
            width_dp, height_dp,
        ))));
        c
    }

    /// Like [`Canvas2D::recording`], replacing `previous` (same id, so the
    /// GPU reuses the buffers).
    pub fn recording_next(
        previous: &VectorScene,
        width_dp: f32,
        height_dp: f32,
        scale: f32,
    ) -> Self {
        let mut c = Self::build(width_dp, height_dp, scale, false);
        c.rec = Some(Box::new(Recorder::new(VectorScene::next_of(
            previous, width_dp, height_dp,
        ))));
        c
    }

    /// The canvas is recording.
    pub fn is_recording(&self) -> bool {
        self.rec.is_some()
    }

    /// The scene recorded so far (`None` outside recording mode).
    pub fn recorded(&self) -> Option<&VectorScene> {
        self.rec.as_deref().map(|r| &r.scene)
    }

    /// Ends the recording and hands over the scene; the canvas goes back to an
    /// empty recording canvas with a different id.
    pub fn finish_recording(&mut self) -> Option<VectorScene> {
        let rec = self.rec.as_deref_mut()?;
        let (w, h) = rec.scene.size();
        let done = std::mem::replace(&mut rec.scene, VectorScene::new(w, h));
        rec.reset();
        Some(done)
    }

    fn build(width_dp: f32, height_dp: f32, scale: f32, pixels: bool) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let px = |v: f32| {
            if v.is_finite() {
                ((v * scale).ceil().max(1.0) as u32).min(8192)
            } else {
                1
            }
        };
        let (width, height) = (px(width_dp), px(height_dp));
        let full = PxRect {
            x0: 0,
            y0: 0,
            x1: width as i32,
            y1: height as i32,
        };
        Self {
            width,
            height,
            scale,
            pixels: if pixels {
                vec![0; width as usize * height as usize * 4]
            } else {
                Vec::new()
            },
            clip: full,
            stack: Vec::new(),
            mask: None,
            cov: Vec::new(),
            rec: None,
            acc: Vec::new(),
            spans: if pixels {
                vec![EMPTY_SPAN; height as usize]
            } else {
                Vec::new()
            },
            scratch: Path2D::new(),
            edges: Vec::new(),
            stats: CanvasStats::default(),
            even_odd: false,
            state: Box::default(),
            states: Vec::new(),
        }
    }

    /// Size in pixels.
    pub fn size_px(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Returns the canvas scale factor.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Premultiplied sRGB RGBA8 pixels, row by row.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Pixel `(x, y)` in pixels (`None` outside the canvas).
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        let p = self.pixels.get(i..i + 4)?;
        Some([p[0], p[1], p[2], p[3]])
    }

    /// Returns the counters collected when the canvas was built.
    pub fn stats(&self) -> CanvasStats {
        self.stats
    }

    /// Fills everything with `color` (no clip) and zeroes the counters.
    pub fn clear(&mut self, color: CanvasColor) {
        if let Some(rec) = self.rec.as_deref_mut() {
            rec.scene.draws_mut().clear();
            rec.reset();
            if color.a > 0 {
                let rect = rec.scene.bounds();
                rec.push(VectorItem::Rects {
                    rects: vec![RectInstance {
                        rect,
                        color,
                        radius: 0.0,
                    }],
                });
            }
            self.stats = CanvasStats::default();
            return;
        }
        self.mask = None;
        let p = premul(color, 1.0);
        for px in self.pixels.as_chunks_mut::<4>().0 {
            *px = p;
        }
        self.stats = CanvasStats::default();
        self.stack.clear();
        self.clip = self.full();
    }

    fn full(&self) -> PxRect {
        PxRect {
            x0: 0,
            y0: 0,
            x1: self.width as i32,
            y1: self.height as i32,
        }
    }

    fn to_px(&self, r: LayoutRect) -> PxRect {
        let s = self.scale;
        PxRect {
            x0: (r.x * s).floor() as i32,
            y0: (r.y * s).floor() as i32,
            x1: ((r.x + r.width) * s).ceil() as i32,
            y1: ((r.y + r.height) * s).ceil() as i32,
        }
    }

    /// Saves the current clip and state ([`CanvasState`]: transform,
    /// styles and effects).
    pub fn save(&mut self) {
        self.states.push(ext::Saved::plain(&self.state));
        self.save_clip();
    }

    fn save_clip(&mut self) {
        if let Some(rec) = self.rec.as_deref_mut() {
            rec.stack
                .push((rec.clip, rec.clip_path.clone(), rec.aa_clips));
            rec.aa_clips = 0;
            return;
        }
        self.stack.push((self.clip, self.mask.clone()));
    }

    /// Returns to the clip and state saved by the last [`Canvas2D::save`]
    /// (or closes the [`Canvas2D::save_layer`] layer, compositing it).
    pub fn restore(&mut self) {
        self.restore_clip();
        if let Some(saved) = self.states.pop() {
            self.finish_saved(saved);
        }
    }

    fn restore_clip(&mut self) {
        if let Some(rec) = self.rec.as_deref_mut() {
            for _ in 0..rec.aa_clips {
                rec.push(VectorItem::PopClip);
            }
            let parent;
            (rec.clip, rec.clip_path, parent) = rec.stack.pop().unwrap_or((None, None, 0));
            rec.aa_clips = parent;
            return;
        }
        (self.clip, self.mask) = self.stack.pop().unwrap_or_else(|| (self.full(), None));
    }

    /// Intersects the current clip with `rect` (dp).
    pub fn clip_rect(&mut self, rect: LayoutRect) {
        if let Some(rec) = self.rec.as_deref_mut() {
            rec.clip = Some(rec.clip.map_or(rect, |c| c.intersect(rect)));
            return;
        }
        self.clip = self.clip.intersect(self.to_px(rect));
    }

    /// Also clips by the interior ("non-zero") of `path`, reduced to
    /// [`super::vector::MAX_CLIP_POINTS`] vertices (of the first contour),
    /// tested at the pixel center, without anti-aliasing (the same as the GPU). On the
    /// CPU successive clips intersect; when recorded, the last one wins.
    pub fn clip_path(&mut self, path: &Path2D) {
        if let Some(rec) = self.rec.as_deref_mut() {
            rec.clip_path = Some(Arc::new(path.clone()));
            return;
        }
        let poly = clip_polygon(path);
        let (w, h) = (self.width as usize, self.height as usize);
        let mut mask = self.mask.take().unwrap_or_else(|| vec![255; w * h]);
        let s = self.scale;
        for y in 0..h {
            let py = (y as f32 + 0.5) / s;
            for x in 0..w {
                let i = y * w + x;
                if mask[i] != 0 && !polygon_contains(&poly, (x as f32 + 0.5) / s, py) {
                    mask[i] = 0;
                }
            }
        }
        self.mask = Some(mask);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exact rectangle fill draws the pixels the edge
    /// accumulator draws for the same rectangle (fractional edges, partial
    /// alpha, overlaps, a clip), at most one step of a channel apart.
    #[test]
    fn an_exact_rectangle_matches_the_path_fill() {
        let rects: Vec<(LayoutRect, CanvasColor)> = (0..300)
            .map(|i| {
                let t = i as f32;
                let x = ((t * 7.37).sin() * 0.5 + 0.5) * 50.0 - 4.0;
                let y = ((t * 3.11).cos() * 0.5 + 0.5) * 30.0 - 3.0;
                let w = ((t * 1.93).sin() * 0.5 + 0.5) * 14.0 + 0.1;
                let h = ((t * 2.71).cos() * 0.5 + 0.5) * 9.0 + 0.1;
                let a = [255u8, 200, 90, 30][i % 4];
                (
                    LayoutRect::new(x, y, w, h),
                    CanvasColor::rgba((i * 37 % 256) as u8, (i * 91 % 256) as u8, 128, a),
                )
            })
            .collect();
        for scale in [1.0, 1.5, 2.0] {
            let mut exact = Canvas2D::new(48.0, 28.0, scale);
            let mut path = Canvas2D::new(48.0, 28.0, scale);
            for c in [&mut exact, &mut path] {
                c.clip_rect(LayoutRect::new(2.3, 1.7, 40.0, 22.5));
            }
            for (r, color) in &rects {
                exact.fill_rect(*r, *color);
                let mut p = Path2D::new();
                p.rect(*r);
                path.fill_path(&p, *color);
            }
            let worst = exact
                .pixels()
                .iter()
                .zip(path.pixels())
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            assert!(worst <= 1, "scale {scale}: a channel differs by {worst}");
        }
    }

    const RED: CanvasColor = CanvasColor::rgba(255, 0, 0, 255);

    #[test]
    fn rect_fill_has_exact_coverage() {
        let mut c = Canvas2D::new(10.0, 10.0, 1.0);
        c.fill_rect(LayoutRect::new(2.0, 2.0, 4.0, 4.0), RED);
        assert_eq!(c.pixel(3, 3), Some([255, 0, 0, 255]));
        assert_eq!(c.pixel(1, 1), Some([0, 0, 0, 0]));
        assert_eq!(c.pixel(6, 3), Some([0, 0, 0, 0]));
        // Half coverage on a fractional edge.
        let mut c = Canvas2D::new(10.0, 10.0, 1.0);
        c.fill_rect(LayoutRect::new(2.5, 2.0, 4.0, 4.0), RED);
        let p = c.pixel(2, 3).unwrap_or_default();
        assert!((p[3] as i32 - 128).abs() <= 1, "{p:?}");
    }

    #[test]
    fn clip_limits_drawing_and_restore_releases_it() {
        let mut c = Canvas2D::new(10.0, 10.0, 1.0);
        c.save();
        c.clip_rect(LayoutRect::new(0.0, 0.0, 5.0, 10.0));
        c.fill_rect(LayoutRect::new(0.0, 0.0, 10.0, 10.0), RED);
        assert_eq!(c.pixel(4, 4).map(|p| p[3]), Some(255));
        assert_eq!(c.pixel(5, 4).map(|p| p[3]), Some(0));
        c.restore();
        c.fill_rect(LayoutRect::new(8.0, 8.0, 2.0, 2.0), RED);
        assert_eq!(c.pixel(9, 9).map(|p| p[3]), Some(255));
    }

    #[test]
    fn ten_thousand_segments_in_one_pass() {
        let mut c = Canvas2D::new(400.0, 200.0, 1.0);
        let pts: Vec<(f32, f32)> = (0..=10_000)
            .map(|i| {
                let x = i as f32 * 0.04;
                (x, 100.0 + 60.0 * (x * 0.05).sin())
            })
            .collect();
        c.stroke_polyline(&pts, 2.0, RED);
        assert_eq!(c.stats().segments, 10_000);
        // The curve passes through y = 100 at x = 0 and the pixel is covered.
        assert!(c.pixel(1, 100).map(|p| p[3]).unwrap_or(0) > 200);
        // Far from the curve nothing was painted.
        assert_eq!(c.pixel(200, 5).map(|p| p[3]), Some(0));
        // The accumulation returns to zero (no remainder leaks into the next operation).
        assert!(c.acc.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn triangle_path_and_opposite_orientation() {
        let mut c = Canvas2D::new(20.0, 20.0, 1.0);
        let mut p = Path2D::new();
        p.move_to(0.0, 0.0)
            .line_to(20.0, 0.0)
            .line_to(0.0, 20.0)
            .close();
        c.fill_path(&p, RED);
        assert_eq!(c.pixel(2, 2).map(|p| p[3]), Some(255));
        assert_eq!(c.pixel(18, 18).map(|p| p[3]), Some(0));
        // The same triangle in reverse order also fills.
        let mut c = Canvas2D::new(20.0, 20.0, 1.0);
        let mut p = Path2D::new();
        p.move_to(0.0, 20.0).line_to(20.0, 0.0).line_to(0.0, 0.0);
        c.fill_path(&p, RED);
        assert_eq!(c.pixel(2, 2).map(|p| p[3]), Some(255));
    }

    #[test]
    fn shapes_outside_the_canvas_are_clamped() {
        let mut c = Canvas2D::new(10.0, 10.0, 2.0);
        c.fill_rect(LayoutRect::new(-50.0, -50.0, 55.0, 200.0), RED);
        assert_eq!(c.pixel(0, 0).map(|p| p[3]), Some(255));
        assert_eq!(c.pixel(9, 19).map(|p| p[3]), Some(255));
        assert_eq!(c.pixel(10, 0).map(|p| p[3]), Some(0));
        c.stroke_polyline(&[(f32::NAN, 0.0), (1.0, 1.0)], 1.0, RED);
        assert_eq!(c.stats().segments, 0);
    }

    #[test]
    fn paint_command_uv_clamps_and_keeps_defaults() -> Result<(), TextureError> {
        let c = Canvas2D::new(4.0, 2.0, 1.0);
        let t = c.upload(&mut None)?;
        let r = LayoutRect::new(0.0, 0.0, 4.0, 2.0);
        let uv_op = |cmd: Option<PaintCommand>| match cmd {
            Some(PaintCommand::ExternalTexture { uv, opacity, .. }) => Some((uv, opacity)),
            _ => None,
        };
        assert_eq!(
            uv_op(Canvas2D::paint_command_uv(
                t,
                r,
                r,
                [0.0, 0.0, 1.2, 1.0],
                0.5
            )),
            Some(([0.0, 0.0, 1.0, 1.0], 0.5))
        );
        assert_eq!(
            uv_op(Canvas2D::paint_command_uv(
                t,
                r,
                r,
                [f32::NAN, 0.0, 1.0, 1.0],
                f32::NAN
            )),
            Some(([0.0, 0.0, 1.0, 1.0], 1.0))
        );
        assert!(Canvas2D::paint_command_uv(t, r, r, [0.0, 0.0, 0.0, 1.0], 1.0).is_none());
        assert!(Canvas2D::paint_command_uv(t, r, r, [0.0, 0.0, 1.0, 1.0], 0.0).is_none());
        assert_eq!(
            Canvas2D::paint_command_uv(t, r, r, [0.0, 0.0, 1.0, 1.0], 1.0),
            Canvas2D::paint_command(t, r, r)
        );
        Ok(())
    }

    #[test]
    fn draw_image_and_upload_reuse_the_texture() -> Result<(), TextureError> {
        let img = TextureHandle::create(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255])?;
        let mut c = Canvas2D::new(4.0, 2.0, 1.0);
        c.draw_image(
            &img,
            LayoutRect::new(0.0, 0.0, 4.0, 2.0),
            [0.0, 0.0, 1.0, 1.0],
            1.0,
            TextureFilter::Nearest,
        );
        assert_eq!(c.pixel(0, 0), Some([255, 0, 0, 255]));
        assert_eq!(c.pixel(3, 1), Some([0, 0, 255, 255]));
        let mut slot = None;
        let t = c.upload(&mut slot)?;
        let g = t.generation();
        c.fill_rect(LayoutRect::new(0.0, 0.0, 1.0, 1.0), RED);
        let t2 = c.upload(&mut slot)?;
        assert_eq!(t.id(), t2.id());
        assert_ne!(g, t2.generation());
        assert!(Canvas2D::paint_command(
            t2,
            LayoutRect::new(0.0, 0.0, 4.0, 2.0),
            LayoutRect::new(0.0, 0.0, 9.0, 9.0)
        )
        .is_some());
        t2.release();
        img.release();
        Ok(())
    }

    #[test]
    fn arc_builds_a_closed_disc() {
        let mut c = Canvas2D::new(20.0, 20.0, 1.0);
        let mut p = Path2D::new();
        p.arc(10.0, 10.0, 8.0, 0.0, std::f32::consts::TAU);
        c.fill_path(&p, RED);
        assert_eq!(c.pixel(10, 10).map(|p| p[3]), Some(255));
        assert_eq!(c.pixel(0, 0).map(|p| p[3]), Some(0));
    }
}
