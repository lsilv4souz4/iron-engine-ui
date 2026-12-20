//! # Vector scene
//!
//! [`VectorScene`] is the list of vector commands that a [`Canvas2D`] records
//! in recording mode ([`Canvas2D::recording`]): fills and strokes of
//! [`Path2D`] (with joins, caps, dashes and gradients), points,
//! instanced rectangles and segments, each with the clip (rectangle and
//! path) that was active. The scene reaches the screen as a
//! [`PaintCommand::Vector`] (a [`VectorHandle`] plus an affine
//! transform, a clip and an opacity); the wgpu renderer (native and WebGPU,
//! the same WGSL shaders) keeps the vertex and instance buffers by
//! [`VectorScene::id`] and only re-sends them when the [`VectorScene::generation`]
//! changes. Zoom, pan and entrance animations change only the transform, the
//! clip and the opacity: no new raster and no geometry upload.
//!
//! The CPU path remains: [`Canvas2D::replay`] draws the scene to pixels
//! (test reference, PNG export and no-GPU fallback) with the same
//! distance functions from [`sdf`] that the shaders use.
//!
//! Units: the geometry is in the scene's local space (canvas dp). The
//! stroke width, the point radius and the segment width are in screen
//! dp, **not scaled** by the command's transform (the stroke stays
//! 2 dp when zooming); the dash is in local space (as in the HTML canvas).
//!
//! [`Canvas2D`]: super::Canvas2D
//! [`Canvas2D::recording`]: super::Canvas2D::recording
//! [`Canvas2D::replay`]: super::Canvas2D::replay
// Hot per-frame path (tessellation, glyph shaping/atlas, layout); indices are produced by the same loop over the same buffers.
#![allow(clippy::indexing_slicing)]

use super::bitmap::{Bitmap, ImageFilter};
use super::blend::BlendMode;
use super::canvas::{CanvasColor, Path2D, Pattern, Shadow};
use super::filter::CanvasFilter;
use super::paint::PaintCommand;
use super::transform::Affine2;
use crate::layout::LayoutRect;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

/// Maximum entries of a dash pattern.
pub const MAX_DASH: usize = 8;
/// Maximum stops of a gradient.
pub const MAX_STOPS: usize = 8;
/// Maximum vertices of a path clip (reduced by sampling).
pub const MAX_CLIP_POINTS: usize = 64;

/// Stroke cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LineCap {
    /// Ends at the point.
    #[default]
    Butt,
    /// Half the width beyond the point.
    Square,
    /// Semicircle.
    Round,
}

impl LineCap {
    /// Code used by the shaders.
    pub fn code(self) -> u32 {
        match self {
            Self::Butt => 0,
            Self::Square => 1,
            Self::Round => 2,
        }
    }
}

/// Join between the segments of a stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LineJoin {
    /// Miter, limited by [`StrokeStyle::miter_limit`] (becomes a bevel).
    #[default]
    Miter,
    /// Round.
    Round,
    /// Bevel.
    Bevel,
}

impl LineJoin {
    /// Code used by the shaders.
    pub fn code(self) -> u32 {
        match self {
            Self::Miter => 0,
            Self::Round => 1,
            Self::Bevel => 2,
        }
    }
}

/// Shape of [`PointInstance`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PointShape {
    #[default]
    /// Circle.
    Circle,
    /// Square.
    Square,
    /// Diamond.
    Diamond,
}

impl PointShape {
    /// Code used by the shaders.
    pub fn code(self) -> u32 {
        match self {
            Self::Circle => 0,
            Self::Square => 1,
            Self::Diamond => 2,
        }
    }
}

/// Stroke style of [`super::Canvas2D::stroke_path`].
#[derive(Debug, Clone, PartialEq)]
pub struct StrokeStyle {
    /// Width in dp (not scaled by the command's transform).
    pub width: f32,
    /// Stroke cap (`cap`).
    pub cap: LineCap,
    /// Join of the stroke segments (`join`).
    pub join: LineJoin,
    /// Maximum miter/half-width ratio before beveling (default 4).
    pub miter_limit: f32,
    /// Dash pattern (on, off, ...) in local units; empty means
    /// continuous. An odd-length pattern is repeated (as in the HTML
    /// canvas); only the first [`MAX_DASH`] entries count.
    pub dash: Vec<f32>,
    /// Initial dash offset.
    pub dash_offset: f32,
}

impl StrokeStyle {
    /// Continuous stroke of `width` dp, butt caps and miter join.
    pub fn new(width: f32) -> Self {
        Self {
            width,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 4.0,
            dash: Vec::new(),
            dash_offset: 0.0,
        }
    }

    /// The recorded stroke of [`super::Canvas2D::stroke_polyline`]: square
    /// caps and round joins.
    pub fn legacy(width: f32) -> Self {
        Self {
            cap: LineCap::Square,
            join: LineJoin::Round,
            ..Self::new(width)
        }
    }

    /// Sets the stroke cap.
    pub fn with_cap(mut self, cap: LineCap) -> Self {
        self.cap = cap;
        self
    }

    /// Sets the stroke join.
    pub fn with_join(mut self, join: LineJoin) -> Self {
        self.join = join;
        self
    }

    /// Sets the miter join limit.
    pub fn with_miter_limit(mut self, limit: f32) -> Self {
        self.miter_limit = limit;
        self
    }

    /// Sets the dash and the initial offset.
    pub fn with_dash(mut self, dash: Vec<f32>, offset: f32) -> Self {
        self.dash = dash;
        self.dash_offset = offset;
        self
    }

    /// Half width in pixels for the scale `scale` (minimum 0.5 px).
    pub fn half_width_px(&self, scale: f32) -> f32 {
        if self.width.is_finite() && self.width > 0.0 {
            (self.width * scale * 0.5).max(0.5)
        } else {
            0.0
        }
    }

    /// Valid miter limit (≥ 1).
    pub fn miter(&self) -> f32 {
        if self.miter_limit.is_finite() {
            self.miter_limit.max(1.0)
        } else {
            4.0
        }
    }

    /// Normalized pattern: finite, non-negative entries, even length and
    /// at most [`MAX_DASH`], positive sum. `None` for a continuous stroke.
    pub fn dash_pattern(&self) -> Option<DashPattern> {
        if self.dash.is_empty() || self.dash.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return None;
        }
        let mut pattern = [0.0f32; MAX_DASH];
        let mut len = 0usize;
        let source: Vec<f32> = if self.dash.len() % 2 == 1 {
            self.dash.iter().chain(self.dash.iter()).copied().collect()
        } else {
            self.dash.clone()
        };
        for (dst, v) in pattern.iter_mut().zip(source.iter()) {
            *dst = *v;
            len += 1;
        }
        if len % 2 == 1 {
            len -= 1;
        }
        let total: f32 = pattern[..len].iter().sum();
        if len == 0 || total <= 1e-6 {
            return None;
        }
        let offset = if self.dash_offset.is_finite() {
            self.dash_offset
        } else {
            0.0
        };
        Some(DashPattern {
            pattern,
            len,
            total,
            offset,
        })
    }
}

/// Normalized dash (see [`StrokeStyle::dash_pattern`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DashPattern {
    /// Dash values, up to `MAX_DASH` entries.
    pub pattern: [f32; MAX_DASH],
    /// Number of valid entries in `pattern`.
    pub len: usize,
    /// Sum of all the dash entries.
    pub total: f32,
    /// Initial dash offset.
    pub offset: f32,
}

/// Gradient stop: position `0..=1` and color (non-premultiplied).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    /// Position of the stop, from 0 to 1.
    pub offset: f32,
    /// Color of the stop.
    pub color: CanvasColor,
}

impl GradientStop {
    /// Creates a gradient stop.
    pub fn new(offset: f32, color: CanvasColor) -> Self {
        Self { offset, color }
    }
}

/// Paint of a fill or stroke. Colors are interpolated in non-premultiplied
/// sRGB (like the HTML canvas); only the first [`MAX_STOPS`]
/// stops count.
#[derive(Debug, Clone, PartialEq)]
pub enum VectorPaint {
    /// Solid color.
    Solid(CanvasColor),
    /// Linear gradient from `from` to `to` (local space).
    Linear {
        /// Start point of the linear gradient, in local space.
        from: (f32, f32),
        /// End point of the linear gradient, in local space.
        to: (f32, f32),
        /// Stops of the linear gradient.
        stops: Vec<GradientStop>,
    },
    /// Radial gradient with center `center` and radius `radius` (local space).
    Radial {
        /// Center of the radial gradient, in local space.
        center: (f32, f32),
        /// Radius of the radial gradient, in local space.
        radius: f32,
        /// Stops of the radial gradient.
        stops: Vec<GradientStop>,
    },
    /// Canvas: conic (sweep) gradient around `center`, starting
    /// at angle `angle` (radians, clockwise on screen) and making one
    /// full turn.
    Conic {
        /// Center of the conic gradient, in local space.
        center: (f32, f32),
        /// Start angle in radians.
        angle: f32,
        /// Stops of the conic gradient.
        stops: Vec<GradientStop>,
    },
}

impl From<CanvasColor> for VectorPaint {
    fn from(c: CanvasColor) -> Self {
        Self::Solid(c)
    }
}

impl VectorPaint {
    /// Type code used by the shaders (0 solid, 1 linear, 2 radial).
    pub fn code(&self) -> u32 {
        match self {
            Self::Solid(_) => 0,
            Self::Linear { .. } => 1,
            Self::Radial { .. } => 2,
            Self::Conic { .. } => 3,
        }
    }

    /// Stops sorted and clamped to `0..=1` (a solid color becomes one stop).
    pub fn stops(&self) -> Vec<GradientStop> {
        let mut stops: Vec<GradientStop> = match self {
            Self::Solid(c) => vec![GradientStop::new(0.0, *c)],
            Self::Linear { stops, .. } | Self::Radial { stops, .. } | Self::Conic { stops, .. } => {
                stops
                    .iter()
                    .filter(|s| s.offset.is_finite())
                    .take(MAX_STOPS)
                    .map(|s| GradientStop::new(s.offset.clamp(0.0, 1.0), s.color))
                    .collect()
            }
        };
        stops.sort_by(|a, b| a.offset.total_cmp(&b.offset));
        if stops.is_empty() {
            stops.push(GradientStop::new(0.0, CanvasColor::TRANSPARENT));
        }
        stops
    }

    /// Geometry `[x0, y0, x1, y1]` (linear) or `[cx, cy, r, 0]` (radial).
    pub fn geometry(&self) -> [f32; 4] {
        match self {
            Self::Solid(_) => [0.0; 4],
            Self::Linear { from, to, .. } => [from.0, from.1, to.0, to.1],
            Self::Radial { center, radius, .. } => [center.0, center.1, *radius, 0.0],
            Self::Conic { center, angle, .. } => [center.0, center.1, *angle, 0.0],
        }
    }

    /// Something visible can come out of this paint.
    pub fn is_visible(&self) -> bool {
        self.stops().iter().any(|s| s.color.a > 0)
    }

    /// Non-premultiplied color (0..=255) at the local point `(x, y)`.
    pub fn color_at(&self, x: f32, y: f32) -> [f32; 4] {
        gradient_at(&self.stops(), self.gradient_t(x, y))
    }

    /// Gradient parameter (`0..=1` before clamping) at the local point.
    pub fn gradient_t(&self, x: f32, y: f32) -> f32 {
        match self {
            Self::Solid(_) => 0.0,
            Self::Linear { from, to, .. } => {
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let l2 = dx * dx + dy * dy;
                if l2 > 1e-12 {
                    ((x - from.0) * dx + (y - from.1) * dy) / l2
                } else {
                    0.0
                }
            }
            Self::Radial { center, radius, .. } => {
                let d = ((x - center.0).powi(2) + (y - center.1).powi(2)).sqrt();
                if *radius > 1e-6 {
                    d / radius
                } else {
                    1.0
                }
            }
            Self::Conic { center, angle, .. } => {
                let a = (y - center.1).atan2(x - center.0) - angle;
                let t = a / std::f32::consts::TAU;
                t - t.floor()
            }
        }
    }
}

/// Color (0..=255, non-premultiplied) at `t` of sorted stops.
pub fn gradient_at(stops: &[GradientStop], t: f32) -> [f32; 4] {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let rgba = |c: CanvasColor| [c.r, c.g, c.b, c.a].map(f32::from);
    let Some(first) = stops.first() else {
        return [0.0; 4];
    };
    if t <= first.offset {
        return rgba(first.color);
    }
    for pair in stops.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if t <= b.offset {
            let span = b.offset - a.offset;
            let k = if span > 1e-6 {
                (t - a.offset) / span
            } else {
                1.0
            };
            let (ca, cb) = (rgba(a.color), rgba(b.color));
            return [0, 1, 2, 3].map(|i| ca[i] + (cb[i] - ca[i]) * k);
        }
    }
    stops.last().map_or([0.0; 4], |s| rgba(s.color))
}

/// Instanced point: local center, radius in dp (unscaled) and color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointInstance {
    /// X coordinate of the center, in local space.
    pub x: f32,
    /// Y coordinate of the center, in local space.
    pub y: f32,
    /// Radius in dp, unscaled.
    pub radius: f32,
    /// Color of the point.
    pub color: CanvasColor,
}

/// Corner of a triangle of a [`VectorItem::Mesh`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshVertex {
    /// X coordinate, in local space.
    pub x: f32,
    /// Y coordinate, in local space.
    pub y: f32,
    /// Color there; sRGB between the corners.
    pub color: CanvasColor,
}

/// Instanced rectangle (local, scales with the transform) with a local
/// corner radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectInstance {
    /// Rectangle, in local space.
    pub rect: LayoutRect,
    /// Color of the rectangle.
    pub color: CanvasColor,
    /// Corner radius, in local space.
    pub radius: f32,
}

/// Instanced segment from `a` to `b` (local).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmentInstance {
    /// Start point of the segment, in local space.
    pub a: (f32, f32),
    /// End point of the segment, in local space.
    pub b: (f32, f32),
    /// Color of the segment.
    pub color: CanvasColor,
}

/// CanvasGPU: effects of a recorded layer ([`VectorItem::PushLayer`]).
///
/// The drawings until the [`VectorItem::PopLayer`] go to a separate
/// (transparent) layer; when it closes it receives the `filters` (blur in dp) and the
/// alpha mask, and is composited with `blend` and `opacity` (the shadow, if any,
/// is composited first, underneath): the same order as the CPU [`super::Canvas2D`].
#[derive(Debug, Clone, PartialEq)]
pub struct LayerEffects {
    /// Opacity of the composition (0..=1).
    pub opacity: f32,
    /// Blend mode of the composition.
    pub blend: BlendMode,
    /// Filters applied to the layer before the composition (blur in dp).
    pub filters: Vec<CanvasFilter>,
    /// Alpha mask: bitmap stretched over the rectangle (canvas dp).
    pub mask: Option<(Arc<Bitmap>, LayoutRect)>,
    /// Shadow of the layer (offset, blurred and tinted alpha).
    pub shadow: Option<Shadow>,
}

impl LayerEffects {
    /// Group layer (`save_layer`): opacity, blending and filters.
    pub fn group(opacity: f32, blend: BlendMode, filters: Vec<CanvasFilter>) -> Self {
        Self {
            opacity: if opacity.is_finite() {
                opacity.clamp(0.0, 1.0)
            } else {
                1.0
            },
            blend,
            filters,
            mask: None,
            shadow: None,
        }
    }
}

/// CanvasGPU: recorded image ([`VectorItem::Image`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ImageDraw {
    /// Image (premultiplied, with optional mipmaps).
    pub bitmap: Arc<Bitmap>,
    /// Source rectangle, in texels.
    pub src: LayoutRect,
    /// Destination rectangle, in the local space of `transform`.
    pub dest: LayoutRect,
    /// Local space → scene dp.
    pub transform: Affine2,
    /// Sampling filter.
    pub filter: ImageFilter,
    /// Pixel-aligned edges (9-slice pieces), without anti-aliasing.
    pub snap: bool,
}

/// A command of the scene.
#[derive(Debug, Clone, PartialEq)]
pub enum VectorItem {
    /// "Non-zero" fill of all the contours.
    Fill {
        /// Path to fill.
        path: Path2D,
        /// Paint of the fill.
        paint: VectorPaint,
    },
    /// Canvas: fill with the even-odd rule.
    FillEvenOdd {
        /// Path to fill.
        path: Path2D,
        /// Paint of the fill.
        paint: VectorPaint,
    },
    /// Stroke of each contour (closed ones with a join at the start).
    Stroke {
        /// Path to stroke.
        path: Path2D,
        /// Stroke style (width, caps and dash).
        style: StrokeStyle,
        /// Paint of the stroke.
        paint: VectorPaint,
    },
    /// Points (scatter, bubbles).
    Points {
        /// Shape used for each point.
        shape: PointShape,
        /// Points to draw.
        points: Vec<PointInstance>,
    },
    /// Rectangles (bars, heatmap cells, candlestick bodies).
    Rects {
        /// Rectangles to draw.
        rects: Vec<RectInstance>,
    },
    /// Independent segments of common width in dp (grids, wicks).
    Segments {
        /// Common width of the segments, in dp.
        width: f32,
        /// Cap of the segments.
        cap: LineCap,
        /// Segments to draw.
        segments: Vec<SegmentInstance>,
    },
    /// Triangles with a color at each corner, three vertices each, without
    /// anti-aliasing at the edges (see [`super::MeshGradient`]).
    Mesh {
        /// The vertices, three per triangle.
        vertices: Vec<MeshVertex>,
    },
    /// CanvasGPU: opens a layer with effects (until the [`VectorItem::PopLayer`]).
    /// The command's rectangular clip applies to the composition.
    PushLayer(Box<LayerEffects>),
    /// CanvasGPU: closes the last open layer and composites it.
    PopLayer,
    /// CanvasGPU: anti-aliased clip (path coverage, scene space,
    /// no vertex limit) until the [`VectorItem::PopClip`].
    PushClip {
        /// Path of the clip.
        path: Path2D,
        /// Even-odd rule (otherwise "non-zero").
        even_odd: bool,
    },
    /// CanvasGPU: closes the last [`VectorItem::PushClip`].
    PopClip,
    /// CanvasGPU: image (source clip, filter, mipmaps).
    Image(Box<ImageDraw>),
    /// CanvasGPU: fill with a pattern (repeated bitmap).
    FillPattern {
        /// Path to fill (scene space).
        path: Path2D,
        /// Even-odd rule (otherwise "non-zero").
        even_odd: bool,
        /// Pattern; the transform already takes texels to scene dp.
        pattern: Box<Pattern>,
    },
    /// CanvasGPU: stroke with a pattern.
    StrokePattern {
        /// Path to stroke (scene space).
        path: Path2D,
        /// Stroke style.
        style: StrokeStyle,
        /// Pattern; the transform already takes texels to scene dp.
        pattern: Box<Pattern>,
    },
}

impl VectorItem {
    /// Instances or vertices that the item sends to the GPU.
    pub fn primitive_count(&self) -> usize {
        match self {
            Self::Fill { path, .. }
            | Self::FillEvenOdd { path, .. }
            | Self::Stroke { path, .. } => path.len(),
            Self::Points { points, .. } => points.len(),
            Self::Rects { rects } => rects.len(),
            Self::Segments { segments, .. } => segments.len(),
            Self::Mesh { vertices } => vertices.len(),
            Self::FillPattern { path, .. } | Self::StrokePattern { path, .. } => path.len(),
            Self::Image(_) => 1,
            Self::PushLayer(_) | Self::PopLayer | Self::PushClip { .. } | Self::PopClip => 0,
        }
    }

    /// CanvasGPU: the item needs the effects path (layers, AA clip,
    /// images or patterns), not just the vector pipelines.
    pub fn is_effect(&self) -> bool {
        matches!(
            self,
            Self::PushLayer(_)
                | Self::PopLayer
                | Self::PushClip { .. }
                | Self::PopClip
                | Self::Image(_)
                | Self::FillPattern { .. }
                | Self::StrokePattern { .. }
        )
    }
}

/// A command with the clip that was active when it was recorded (local).
#[derive(Debug, Clone, PartialEq)]
pub struct VectorDraw {
    /// Draw command of the scene.
    pub item: VectorItem,
    /// Clip active when the command was recorded, if any.
    pub clip: Option<LayoutRect>,
    /// Optional clip path, in local space.
    pub clip_path: Option<Arc<Path2D>>,
}

impl VectorDraw {
    /// Creates a command with the given item and no clip.
    pub fn new(item: VectorItem) -> Self {
        Self {
            item,
            clip: None,
            clip_path: None,
        }
    }
}

static NEXT_SCENE_ID: AtomicU64 = AtomicU64::new(1);

/// Vector scene (see the module).
#[derive(Debug, Clone, PartialEq)]
pub struct VectorScene {
    id: u64,
    generation: u64,
    width: f32,
    height: f32,
    draws: Vec<VectorDraw>,
}

impl VectorScene {
    /// Empty scene of `width` × `height` dp with a new id.
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            id: NEXT_SCENE_ID.fetch_add(1, Ordering::Relaxed),
            generation: 1,
            width: if width.is_finite() {
                width.max(0.0)
            } else {
                0.0
            },
            height: if height.is_finite() {
                height.max(0.0)
            } else {
                0.0
            },
            draws: Vec::new(),
        }
    }

    /// Empty scene that replaces `previous`: same id and next generation, so
    /// the renderer reuses the GPU buffers.
    pub fn next_of(previous: &VectorScene, width: f32, height: f32) -> Self {
        Self {
            id: previous.id,
            generation: previous.generation.wrapping_add(1),
            ..Self::new(width, height)
        }
    }

    /// Unique identifier of the scene.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Generation of the scene; changes on every content change.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Size in dp.
    pub fn size(&self) -> (f32, f32) {
        (self.width, self.height)
    }

    /// Local area `(0, 0, width, height)`.
    pub fn bounds(&self) -> LayoutRect {
        LayoutRect::new(0.0, 0.0, self.width, self.height)
    }

    /// Draw commands of the scene, in order.
    pub fn draws(&self) -> &[VectorDraw] {
        &self.draws
    }

    /// Whether the scene has no commands.
    pub fn is_empty(&self) -> bool {
        self.draws.is_empty()
    }

    /// Appends a command (the generation changes).
    pub fn push(&mut self, draw: VectorDraw) {
        self.draws.push(draw);
        self.generation = self.generation.wrapping_add(1);
    }

    pub(crate) fn draws_mut(&mut self) -> &mut Vec<VectorDraw> {
        &mut self.draws
    }

    /// CanvasGPU: some item uses layers, AA clip, images or patterns.
    pub fn has_effects(&self) -> bool {
        self.draws.iter().any(|d| d.item.is_effect())
    }

    /// Sum of [`VectorItem::primitive_count`].
    pub fn primitive_count(&self) -> usize {
        self.draws.iter().map(|d| d.item.primitive_count()).sum()
    }

    /// Freezes the scene for the screen.
    pub fn into_handle(self) -> VectorHandle {
        VectorHandle(Arc::new(self))
    }
}

/// Shared, immutable scene of [`PaintCommand::Vector`]. Equality is
/// by the identity `(id, generation)`: comparing and hashing does not walk the
/// data (1 million points cost the same as 10).
#[derive(Clone)]
pub struct VectorHandle(Arc<VectorScene>);

impl VectorHandle {
    /// Referenced vector scene.
    pub fn scene(&self) -> &VectorScene {
        &self.0
    }

    /// Unique identifier of the scene.
    pub fn id(&self) -> u64 {
        self.0.id
    }

    /// Generation of the scene.
    pub fn generation(&self) -> u64 {
        self.0.generation
    }

    /// Weak reference (the renderer drops the buffers when the scene goes away).
    pub fn downgrade(&self) -> std::sync::Weak<VectorScene> {
        Arc::downgrade(&self.0)
    }

    /// Command that draws the whole scene into `rect`, clipped by `clip`.
    pub fn paint_command(&self, rect: LayoutRect, clip: LayoutRect) -> Option<PaintCommand> {
        self.paint_command_uv(rect, clip, [0.0, 0.0, 1.0, 1.0], 1.0)
    }

    /// Like [`super::Canvas2D::paint_command_uv`]: the part `uv` (normalized `[u, v, w,
    /// h]`) of the scene stretched into `rect`, with `opacity`. Stretching
    /// is a transform: the stroke width and the point radius do not
    /// change. `None` if nothing is visible.
    pub fn paint_command_uv(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        uv: [f32; 4],
        opacity: f32,
    ) -> Option<PaintCommand> {
        let uv = if uv.iter().all(|v| v.is_finite()) {
            uv
        } else {
            [0.0, 0.0, 1.0, 1.0]
        };
        let u = uv[0].clamp(0.0, 1.0);
        let v = uv[1].clamp(0.0, 1.0);
        let (uw, vh) = (uv[2].clamp(0.0, 1.0 - u), uv[3].clamp(0.0, 1.0 - v));
        let opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let (w, h) = self.0.size();
        let clip = clip.intersect(rect);
        if uw <= 0.0 || vh <= 0.0 || w <= 0.0 || h <= 0.0 || opacity <= 0.0 || clip.is_empty() {
            return None;
        }
        let transform = Affine2::translation(-u * w, -v * h)
            .then(Affine2::scale(
                rect.width / (uw * w),
                rect.height / (vh * h),
            ))
            .then(Affine2::translation(rect.x, rect.y));
        Some(PaintCommand::Vector {
            scene: self.clone(),
            transform,
            clip,
            opacity,
        })
    }
}

impl PartialEq for VectorHandle {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id && self.0.generation == other.0.generation
    }
}

impl std::fmt::Debug for VectorHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VectorHandle")
            .field("id", &self.0.id)
            .field("generation", &self.0.generation)
            .field("draws", &self.0.draws.len())
            .field("primitives", &self.0.primitive_count())
            .finish()
    }
}

/// Where the graphics [`super::Canvas2D`] is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CanvasBackend {
    /// Rasterized on the CPU and sent as a texture (default; PNG export).
    #[default]
    Cpu,
    /// Recorded as a [`PaintCommand::Vector`] and drawn on the GPU.
    Gpu,
}

/// 0 = not chosen (CPU), 1 = CPU, 2 = GPU.
static BACKEND: AtomicU8 = AtomicU8::new(0);

/// Chooses the canvas backend (the wgpu host sets `Gpu` when it obtains the
/// device, see [`request_gpu_canvas`]; the gallery toggles it).
pub fn set_canvas_backend(backend: CanvasBackend) {
    BACKEND.store(
        match backend {
            CanvasBackend::Cpu => 1,
            CanvasBackend::Gpu => 2,
        },
        Ordering::Relaxed,
    );
}

/// Turns the GPU on if nobody chose the backend: the wgpu host calls this when it obtains the
/// device; an explicit choice (including `Cpu`) is kept.
pub fn request_gpu_canvas() {
    let _ = BACKEND.compare_exchange(0, 2, Ordering::Relaxed, Ordering::Relaxed);
}

/// Current backend (see [`set_canvas_backend`]).
pub fn canvas_backend() -> CanvasBackend {
    if BACKEND.load(Ordering::Relaxed) == 2 {
        CanvasBackend::Gpu
    } else {
        CanvasBackend::Cpu
    }
}

// ------------------------------------------------------------- geometria

/// Stroke vertex: local position and accumulated length (local).
pub type StrokeVertex = [f32; 3];

/// Prepares the stroke of `path`: one sequence per contour with a guard
/// vertex at each end (`[previous, p0, …, pn, next]`). Open contours
/// repeat the ends (degenerate guard = cap end); closed ones
/// use the neighbors from the other side (join at the start). Repeated points are
/// removed and non-finite points break the contour. Segment `i` reads the
/// vertices `i..i+4`.
pub fn stroke_runs(path: &Path2D) -> Vec<Vec<StrokeVertex>> {
    let mut runs = Vec::new();
    for (contour, closed) in path.contours_closed() {
        let mut part: Vec<(f32, f32)> = Vec::with_capacity(contour.len());
        let mut flush = |part: &mut Vec<(f32, f32)>, closed: bool| {
            // A single point draws nothing (as in the HTML canvas).
            if part.len() >= 2 {
                runs.push(stroke_run(part, closed));
            }
            part.clear();
        };
        let mut broken = false;
        for &p in contour {
            if !(p.0.is_finite() && p.1.is_finite()) {
                broken = true;
                flush(&mut part, false);
                continue;
            }
            if part
                .last()
                .is_some_and(|l| (l.0 - p.0).abs() < 1e-6 && (l.1 - p.1).abs() < 1e-6)
            {
                continue;
            }
            part.push(p);
        }
        flush(&mut part, closed && !broken);
    }
    runs
}

fn stroke_run(points: &[(f32, f32)], closed: bool) -> Vec<StrokeVertex> {
    let mut pts: Vec<(f32, f32)> = points.to_vec();
    let closed = closed && pts.len() >= 3;
    if closed {
        if let (Some(f), Some(l)) = (pts.first().copied(), pts.last().copied()) {
            if (f.0 - l.0).abs() > 1e-6 || (f.1 - l.1).abs() > 1e-6 {
                pts.push(f);
            }
        }
    }
    let mut out = Vec::with_capacity(pts.len() + 3);
    let mut s = 0.0f32;
    let mut with_s = Vec::with_capacity(pts.len());
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            let q = pts[i - 1];
            s += ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt();
        }
        with_s.push([p.0, p.1, s]);
    }
    let n = with_s.len();
    let (first, last) = (with_s[0], with_s[n - 1]);
    if n == 1 {
        return vec![first; 4];
    }
    if closed {
        let prev = with_s[n - 2];
        out.push([prev[0], prev[1], first[2]]);
        out.extend_from_slice(&with_s);
        let next = with_s[1];
        out.push([next[0], next[1], last[2]]);
    } else {
        out.push(first);
        out.extend_from_slice(&with_s);
        out.push(last);
    }
    out
}

/// Fill vertex: local position, local extrusion (in screen px
/// after the transform), alpha and the lower and upper lines of the trapezoid
/// (`[nx, ny, c]`, `n·p + c > 0` inside, local units) whose distance gives the
/// anti-aliasing at the fragment.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FillVertex {
    /// Position of the vertex, in local space.
    pub pos: [f32; 2],
    /// Extrusion offset for the anti-aliasing.
    pub extrude: [f32; 2],
    /// Opacity of the vertex, from 0 to 1.
    pub alpha: f32,
    /// Low color of the vertex, linear RGB.
    pub lo: [f32; 3],
    /// High color of the vertex, linear RGB.
    pub hi: [f32; 3],
}

/// "Always inside" line (no anti-aliasing from it).
pub const FILL_NO_EDGE: [f32; 3] = [0.0, 0.0, 1.0e6];

/// Line through `a` and `b` with the `+y` side (if `below`) or `-y` as the interior, and the
/// vertical extrusion in px that reaches 1 px perpendicular to it.
fn edge_line(a: (f32, f32), b: (f32, f32), below: bool) -> ([f32; 3], f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = (dx * dx + dy * dy).sqrt();
    if l < 1e-12 {
        return (FILL_NO_EDGE, 1.0);
    }
    let (mut nx, mut ny) = (-dy / l, dx / l);
    if (ny > 0.0) != below {
        nx = -nx;
        ny = -ny;
    }
    let c = -(nx * a.0 + ny * a.1);
    ([nx, ny, c], (1.0 / ny.abs().max(0.25)).min(4.0))
}

#[derive(Clone, Copy)]
struct FillEdge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    w: i32,
}

impl FillEdge {
    fn y_at(&self, x: f32) -> f32 {
        let dx = self.x1 - self.x0;
        if dx.abs() < 1e-12 {
            return self.y0;
        }
        self.y0 + (self.y1 - self.y0) * ((x - self.x0) / dx)
    }
}

/// Tessellates the "non-zero" fill of `path` into triangles (plain list):
/// trapezoids in vertical strips (sweep in x, which is linear on the
/// x-sorted series of charts; strips with crossing edges are
/// subdivided at the crossing) plus a 1 px fringe outward from each
/// contour (alpha 0.5 → 0) for the anti-aliasing.
pub fn tessellate_fill(path: &Path2D) -> Vec<FillVertex> {
    tessellate_fill_rule(path, false)
}

/// Canvas: like [`tessellate_fill`], with the even-odd rule if `even_odd`.
pub fn tessellate_fill_rule(path: &Path2D, even_odd: bool) -> Vec<FillVertex> {
    let mut edges = Vec::new();
    let mut out = Vec::new();
    for (contour, _) in path.contours_closed() {
        let pts: Vec<(f32, f32)> = contour
            .iter()
            .copied()
            .filter(|p| p.0.is_finite() && p.1.is_finite())
            .collect();
        let n = pts.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            if a.0 < b.0 {
                edges.push(FillEdge {
                    x0: a.0,
                    y0: a.1,
                    x1: b.0,
                    y1: b.1,
                    w: 1,
                });
            } else if a.0 > b.0 {
                edges.push(FillEdge {
                    x0: b.0,
                    y0: b.1,
                    x1: a.0,
                    y1: a.1,
                    w: -1,
                });
            }
        }
        fringe(&pts, &mut out);
    }
    if edges.is_empty() {
        return Vec::new();
    }
    edges.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut xs: Vec<f32> = edges.iter().flat_map(|e| [e.x0, e.x1]).collect();
    xs.sort_by(f32::total_cmp);
    xs.dedup();
    let mut active: Vec<usize> = Vec::new();
    let mut next = 0usize;
    let mut order = Vec::new();
    let mut interior = Vec::new();
    for k in 0..xs.len().saturating_sub(1) {
        let (xa, xb) = (xs[k], xs[k + 1]);
        active.retain(|&e| edges[e].x1 > xa);
        while next < edges.len() && edges[next].x0 <= xa {
            if edges[next].x1 > xa {
                active.push(next);
            }
            next += 1;
        }
        if xb > xa {
            band(
                &edges,
                &active,
                xa,
                xb,
                0,
                even_odd,
                &mut order,
                &mut interior,
            );
        }
    }
    interior.extend_from_slice(&out);
    interior
}

#[allow(clippy::too_many_arguments)]
fn band(
    edges: &[FillEdge],
    active: &[usize],
    xa: f32,
    xb: f32,
    depth: u32,
    even_odd: bool,
    order: &mut Vec<(f32, f32, f32, i32)>,
    out: &mut Vec<FillVertex>,
) {
    order.clear();
    let xm = (xa + xb) * 0.5;
    for &e in active {
        let edge = &edges[e];
        order.push((edge.y_at(xm), edge.y_at(xa), edge.y_at(xb), edge.w));
    }
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Edges that swap order within the span: subdivide at the crossing.
    if depth < 8 {
        for pair in order.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let tol = 1e-4 * (1.0 + a.1.abs().max(b.1.abs()));
            if a.1 > b.1 + tol || a.2 > b.2 + tol {
                // Crossing of the lines: a.1 + (a.2-a.1)t = b.1 + (b.2-b.1)t.
                let den = (a.2 - a.1) - (b.2 - b.1);
                let t = if den.abs() > 1e-12 {
                    ((b.1 - a.1) / den).clamp(0.05, 0.95)
                } else {
                    0.5
                };
                let xs = xa + (xb - xa) * t;
                if xs > xa && xs < xb {
                    band(edges, active, xa, xs, depth + 1, even_odd, order, out);
                    band(edges, active, xs, xb, depth + 1, even_odd, order, out);
                    return;
                }
            }
        }
    }
    let mut wind = 0i32;
    let mut lo = (0.0f32, 0.0f32);
    let inside = |w: i32| if even_odd { w & 1 != 0 } else { w != 0 };
    for &(_, ya, yb, w) in order.iter() {
        let prev = wind;
        wind += w;
        if !inside(prev) && inside(wind) {
            lo = (ya, yb);
        } else if inside(prev) && !inside(wind) {
            // Expands the trapezoid outward along the lower and upper lines; the
            // fragment covers by the distance to them (symmetric antialiasing).
            let (lo_line, kl) = edge_line((xa, lo.0), (xb, lo.1), true);
            let (hi_line, kh) = edge_line((xa, ya), (xb, yb), false);
            let v = |x: f32, y: f32, e: f32| FillVertex {
                pos: [x, y],
                extrude: [0.0, e],
                alpha: 1.0,
                lo: lo_line,
                hi: hi_line,
            };
            out.extend_from_slice(&[
                v(xa, lo.0, -kl),
                v(xb, lo.1, -kl),
                v(xb, yb, kh),
                v(xa, lo.0, -kl),
                v(xb, yb, kh),
                v(xa, ya, kh),
            ]);
        }
    }
}

/// Anti-aliasing fringe of a closed contour: a ring of quads with
/// miter vectors pointing outward (by the contour's orientation).
fn fringe(pts: &[(f32, f32)], out: &mut Vec<FillVertex>) {
    let n = pts.len();
    let mut area = 0.0f32;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        area += a.0 * b.1 - b.0 * a.1;
    }
    if area.abs() < 1e-12 {
        return;
    }
    let sign = if area > 0.0 { 1.0 } else { -1.0 };
    let normal = |a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt();
        if l < 1e-12 {
            None
        } else {
            Some((sign * dy / l, -sign * dx / l))
        }
    };
    // Normal of each edge (degenerate ones inherit the previous one).
    let mut normals = Vec::with_capacity(n);
    let mut last = (0.0, 0.0);
    for i in 0..n {
        if let Some(nv) = normal(pts[i], pts[(i + 1) % n]) {
            last = nv;
        }
        normals.push(last);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = (pts[i], pts[j]);
        if a.0 != b.0 || a.1 == b.1 {
            continue;
        }
        let (ma, mb) = (normals[i], normals[i]);
        let inner = |p: (f32, f32)| FillVertex {
            pos: [p.0, p.1],
            extrude: [0.0, 0.0],
            alpha: 0.5,
            lo: FILL_NO_EDGE,
            hi: FILL_NO_EDGE,
        };
        let outer = |p: (f32, f32), m: (f32, f32)| FillVertex {
            pos: [p.0, p.1],
            extrude: [m.0, m.1],
            alpha: 0.0,
            lo: FILL_NO_EDGE,
            hi: FILL_NO_EDGE,
        };
        out.extend_from_slice(&[
            inner(a),
            inner(b),
            outer(b, mb),
            inner(a),
            outer(b, mb),
            outer(a, ma),
        ]);
    }
}

/// Path clip polygon: the finite points of all contours,
/// reduced by sampling to [`MAX_CLIP_POINTS`] (only the first contour,
/// if there are several; the test is "non-zero").
pub fn clip_polygon(path: &Path2D) -> Vec<[f32; 2]> {
    let Some((contour, _)) = path.contours_closed().next() else {
        return Vec::new();
    };
    let pts: Vec<[f32; 2]> = contour
        .iter()
        .filter(|p| p.0.is_finite() && p.1.is_finite())
        .map(|p| [p.0, p.1])
        .collect();
    if pts.len() <= MAX_CLIP_POINTS {
        return pts;
    }
    let n = pts.len();
    (0..MAX_CLIP_POINTS)
        .filter_map(|i| pts.get(i * n / MAX_CLIP_POINTS).copied())
        .collect()
}

/// "Non-zero" rule of `poly` at the point `(x, y)` (the same as the shader's).
pub fn polygon_contains(poly: &[[f32; 2]], x: f32, y: f32) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut wind = 0i32;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let side = (b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1]);
        if a[1] <= y {
            if b[1] > y && side > 0.0 {
                wind += 1;
            }
        } else if b[1] <= y && side < 0.0 {
            wind -= 1;
        }
    }
    wind != 0
}

/// Signed distance functions (in pixels) of the stroke, the points and the
/// rectangles. The WGSL shaders of `iron-gpu-wgpu` repeat these formulas,
/// so CPU and GPU cover the same pixels.
pub mod sdf {
    use super::DashPattern;

    /// "Far" (no coverage).
    pub const FAR: f32 = 1.0e9;

    /// How far past the cut between two segments (pixels) the stroke still
    /// counts as inside, so rounding leaves no gap between them.
    const CUT_SLACK: f32 = 0.01;

    /// Distance `e` past the cut where a segment meets the next one, or its
    /// join. The cut is not an edge of the stroke, so being before it says
    /// nothing about the distance to the outline: smoothing it would leave a
    /// lighter dot at every vertex.
    #[inline]
    pub(crate) fn past_cut(e: f32) -> f32 {
        if e > CUT_SLACK {
            e
        } else {
            -FAR
        }
    }

    /// Anti-aliasing coverage of a distance in pixels.
    #[inline]
    pub fn coverage(d: f32) -> f32 {
        (0.5 - d).clamp(0.0, 1.0)
    }

    /// Distance to a box given by the per-axis distances.
    #[inline]
    pub fn box2(x: f32, y: f32) -> f32 {
        let (mx, my) = (x.max(0.0), y.max(0.0));
        (mx * mx + my * my).sqrt() + x.max(y).min(0.0)
    }

    /// Signed distance (in units of `s`) from `s` to the edge of the
    /// "on" dash segment: positive in an "off" segment, negative (up to the
    /// nearest edge) inside an "on" one.
    pub fn dash_gap(s: f32, dash: &DashPattern) -> f32 {
        let total = dash.total;
        let mut phase = (s + dash.offset) % total;
        if phase < 0.0 {
            phase += total;
        }
        let mut start = 0.0f32;
        for i in 0..dash.len {
            let end = start + dash.pattern[i];
            if phase < end || i + 1 == dash.len {
                let edge = (phase - start).min(end - phase).max(0.0);
                return if i % 2 == 0 { -edge } else { edge };
            }
            start = end;
        }
        0.0
    }

    /// Distance to the segment `a → b` (pixels) with half width `hw`.
    /// `sa`/`sb` are the local accumulated lengths of the ends (for the
    /// dash); `start_cap`/`end_cap` say whether the end is an end of the
    /// contour (internal ones are butt and the join covers the rest).
    #[allow(clippy::too_many_arguments)]
    pub fn segment(
        p: [f32; 2],
        a: [f32; 2],
        b: [f32; 2],
        sa: f32,
        sb: f32,
        hw: f32,
        cap: u32,
        start_cap: bool,
        end_cap: bool,
        dash: Option<&DashPattern>,
    ) -> f32 {
        SegmentShape::new(a, b, sa, sb, hw, cap, start_cap, end_cap, dash).distance(p)
    }

    /// What [`segment`] needs that does not depend on the pixel: the length
    /// and direction of the segment and the dash scale. A rasterizer builds
    /// it once per segment and asks [`SegmentShape::distance`] for each pixel
    /// (the same arithmetic as [`segment`], so the same distances).
    #[derive(Debug, Clone, Copy)]
    pub struct SegmentShape<'a> {
        a: [f32; 2],
        len: f32,
        u: [f32; 2],
        sa: f32,
        /// The dash pattern and the dash length per unit of segment length.
        dash: Option<(&'a DashPattern, f32)>,
        hw: f32,
        cap: u32,
        start_cap: bool,
        end_cap: bool,
    }

    impl<'a> SegmentShape<'a> {
        /// The segment `a → b`; the arguments are those of [`segment`].
        #[allow(clippy::too_many_arguments)]
        pub fn new(
            a: [f32; 2],
            b: [f32; 2],
            sa: f32,
            sb: f32,
            hw: f32,
            cap: u32,
            start_cap: bool,
            end_cap: bool,
            dash: Option<&'a DashPattern>,
        ) -> Self {
            let (abx, aby) = (b[0] - a[0], b[1] - a[1]);
            let len = (abx * abx + aby * aby).sqrt();
            let u = if len < 1e-6 {
                [0.0, 0.0]
            } else {
                [abx / len, aby / len]
            };
            let dash = match dash {
                Some(d) if (sb - sa).abs() > 1e-9 => Some((d, (sb - sa) / len)),
                _ => None,
            };
            Self {
                a,
                len,
                u,
                sa,
                dash,
                hw,
                cap,
                start_cap,
                end_cap,
            }
        }

        /// Distance from the pixel center `p` to the segment.
        #[inline]
        pub fn distance(&self, p: [f32; 2]) -> f32 {
            let (a, len, hw, cap) = (self.a, self.len, self.hw, self.cap);
            let (apx, apy) = (p[0] - a[0], p[1] - a[1]);
            if len < 1e-6 {
                if !(self.start_cap && self.end_cap) {
                    return FAR;
                }
                return match cap {
                    2 => (apx * apx + apy * apy).sqrt() - hw,
                    1 => box2(apx.abs() - hw, apy.abs() - hw),
                    _ => FAR,
                };
            }
            let (ux, uy) = (self.u[0], self.u[1]);
            let t = apx * ux + apy * uy;
            let n = (ux * apy - uy * apx).abs();
            // Signed distances along (negative inside).
            let edge = |e: f32, cap: bool| if cap { e } else { past_cut(e) };
            let e_start = edge(-t, self.start_cap);
            let e_stop = edge(t - len, self.end_cap);
            let (e_end, capped_end) = if e_start > e_stop {
                (e_start, self.start_cap)
            } else {
                (e_stop, self.end_cap)
            };
            let e_dash = match self.dash {
                Some((d, k)) => {
                    let s = self.sa + t.clamp(0.0, len) * k;
                    dash_gap(s, d) / k.abs()
                }
                None => -FAR,
            };
            let (e, capped) = if e_dash > e_end {
                (e_dash, true)
            } else {
                (e_end, capped_end)
            };
            let y = n - hw;
            if !capped {
                return box2(e, y);
            }
            match cap {
                1 => box2(e - hw, y),
                2 => {
                    if e > 0.0 {
                        (e * e + n * n).sqrt() - hw
                    } else {
                        y
                    }
                }
                _ => box2(e, y),
            }
        }
    }

    /// Distance to the join at vertex `a` between `z → a` and `a → b`.
    pub fn join(
        p: [f32; 2],
        z: [f32; 2],
        a: [f32; 2],
        b: [f32; 2],
        hw: f32,
        join: u32,
        limit: f32,
    ) -> f32 {
        JoinShape::new(z, a, b, hw, join, limit).distance(p)
    }

    /// What [`join`] needs that does not depend on the pixel: the join
    /// polygon and the normal of each of its edges. Built once per vertex;
    /// [`JoinShape::distance`] is the same arithmetic as [`join`] and
    /// [`convex`], so the same distances.
    #[derive(Debug, Clone, Copy)]
    pub struct JoinShape {
        kind: JoinKind,
    }

    #[derive(Debug, Clone, Copy)]
    enum JoinKind {
        /// No join here (a straight continuation or a degenerate segment).
        Far,
        /// Round: the distance to the vertex, less the half width.
        Round { a: [f32; 2], hw: f32 },
        /// A convex polygon of `n` edges: the start of each and its outward
        /// normal; `a` is the vertex of the join and `radius` the distance
        /// from it to the farthest corner of the polygon. The first and the
        /// last edge touch `a`: they are the cuts with the two segments.
        Polygon {
            edges: [[f32; 4]; 4],
            n: usize,
            a: [f32; 2],
            radius: f32,
        },
    }

    impl JoinShape {
        /// The join at `a`; the arguments are those of [`join`].
        pub fn new(z: [f32; 2], a: [f32; 2], b: [f32; 2], hw: f32, join: u32, limit: f32) -> Self {
            let (d0x, d0y) = (a[0] - z[0], a[1] - z[1]);
            let (d1x, d1y) = (b[0] - a[0], b[1] - a[1]);
            let (l0, l1) = (
                (d0x * d0x + d0y * d0y).sqrt(),
                (d1x * d1x + d1y * d1y).sqrt(),
            );
            let far = Self {
                kind: JoinKind::Far,
            };
            if l0 < 1e-6 || l1 < 1e-6 {
                return far;
            }
            let (u0, u1) = ([d0x / l0, d0y / l0], [d1x / l1, d1y / l1]);
            let cr = u0[0] * u1[1] - u0[1] * u1[0];
            let dt = u0[0] * u1[0] + u0[1] * u1[1];
            if cr.abs() < 1e-4 && dt > 0.0 {
                return far;
            }
            if join == 1 {
                return Self {
                    kind: JoinKind::Round { a, hw },
                };
            }
            let s = if cr > 0.0 { -1.0 } else { 1.0 };
            let n0 = [-u0[1] * s, u0[0] * s];
            let n1 = [-u1[1] * s, u1[0] * s];
            let o0 = [a[0] + n0[0] * hw, a[1] + n0[1] * hw];
            let o1 = [a[0] + n1[0] * hw, a[1] + n1[1] * hw];
            if join == 0 {
                let (mx, my) = (n0[0] + n1[0], n0[1] + n1[1]);
                let ml = (mx * mx + my * my).sqrt();
                if ml > 1e-6 {
                    let cos_half = (n0[0] * mx + n0[1] * my) / ml;
                    if cos_half > 1e-6 && 1.0 / cos_half <= limit {
                        let k = hw / cos_half / ml;
                        let m = [a[0] + mx * k, a[1] + my * k];
                        return Self::polygon(&[a, o0, m, o1]);
                    }
                }
            }
            Self::polygon(&[a, o0, o1])
        }

        fn polygon(pts: &[[f32; 2]]) -> Self {
            let n = pts.len();
            let mut area = 0.0f32;
            for i in 0..n {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                area += a[0] * b[1] - b[0] * a[1];
            }
            if area.abs() < 1e-9 {
                return Self {
                    kind: JoinKind::Far,
                };
            }
            let sign = if area > 0.0 { 1.0 } else { -1.0 };
            let mut edges = [[0.0f32; 4]; 4];
            let mut count = 0;
            let a = pts[0];
            let mut radius = 0.0f32;
            for p in pts {
                radius = radius.max(((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt());
            }
            for i in 0..n {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
                let l = (ex * ex + ey * ey).sqrt();
                if l < 1e-9 {
                    continue;
                }
                edges[count] = [a[0], a[1], sign * ey / l, -sign * ex / l];
                count += 1;
            }
            Self {
                kind: JoinKind::Polygon {
                    edges,
                    n: count,
                    a,
                    radius,
                },
            }
        }

        /// How far from the vertex the join can have coverage, anti-aliasing
        /// aside: the radius of a polygon join; the half width of a round one;
        /// zero when there is no join.
        pub fn reach(&self) -> f32 {
            match self.kind {
                JoinKind::Far => 0.0,
                JoinKind::Round { hw, .. } => hw,
                JoinKind::Polygon { radius, .. } => radius,
            }
        }

        /// Distance from the pixel center `p` to the join.
        #[inline]
        pub fn distance(&self, p: [f32; 2]) -> f32 {
            match self.kind {
                JoinKind::Far => FAR,
                JoinKind::Round { a, hw } => {
                    ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt() - hw
                }
                JoinKind::Polygon {
                    edges,
                    n,
                    a,
                    radius,
                } => {
                    let mut d = -FAR;
                    for (i, e) in edges[..n].iter().enumerate() {
                        let v = (p[0] - e[0]) * e[2] + (p[1] - e[1]) * e[3];
                        d = d.max(if i == 0 || i + 1 == n { past_cut(v) } else { v });
                    }
                    // The largest half-plane distance is exact inside the
                    // polygon and next to an edge, but behind a flat polygon
                    // (a smooth curve's tiny turn) it stays near zero far
                    // away, and a "whisker" of ink ran out from every
                    // vertex. The polygon lies in the disk of `radius`
                    // around `a`, so no point outside the disk is closer to
                    // it than `|p - a| - radius`.
                    d.max(((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt() - radius)
                }
            }
        }
    }

    /// Approximate distance (maximum of the half-planes) to a convex polygon.
    pub fn convex(p: [f32; 2], pts: &[[f32; 2]]) -> f32 {
        let n = pts.len();
        let mut area = 0.0f32;
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            area += a[0] * b[1] - b[0] * a[1];
        }
        if area.abs() < 1e-9 {
            return FAR;
        }
        let sign = if area > 0.0 { 1.0 } else { -1.0 };
        let mut d = -FAR;
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
            let l = (ex * ex + ey * ey).sqrt();
            if l < 1e-9 {
                continue;
            }
            let (nx, ny) = (sign * ey / l, -sign * ex / l);
            d = d.max((p[0] - a[0]) * nx + (p[1] - a[1]) * ny);
        }
        d
    }

    /// Distance to a point of shape `shape` (0 circle, 1 square,
    /// 2 diamond) with radius `r` centered at `c`.
    pub fn point(p: [f32; 2], c: [f32; 2], r: f32, shape: u32) -> f32 {
        let (dx, dy) = ((p[0] - c[0]).abs(), (p[1] - c[1]).abs());
        match shape {
            1 => box2(dx - r, dy - r),
            2 => (dx + dy - r) * std::f32::consts::FRAC_1_SQRT_2,
            _ => (dx * dx + dy * dy).sqrt() - r,
        }
    }

    /// Distance to a rectangle `[x, y, w, h]` with corner radius `r`.
    pub fn rounded_rect(p: [f32; 2], rect: [f32; 4], r: f32) -> f32 {
        let (hw, hh) = (rect[2] * 0.5, rect[3] * 0.5);
        let r = r.clamp(0.0, hw.min(hh).max(0.0));
        let qx = (p[0] - rect[0] - hw).abs() - hw + r;
        let qy = (p[1] - rect[1] - hh).abs() - hh + r;
        box2(qx, qy) - r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dash_gap_on_and_off() {
        let d = StrokeStyle::new(1.0)
            .with_dash(vec![4.0, 2.0], 0.0)
            .dash_pattern();
        let Some(d) = d else {
            return;
        };
        assert!((sdf::dash_gap(1.0, &d) + 1.0).abs() < 1e-5);
        assert!((sdf::dash_gap(4.5, &d) - 0.5).abs() < 1e-5);
        assert!((sdf::dash_gap(5.5, &d) - 0.5).abs() < 1e-5);
        assert!((sdf::dash_gap(6.5, &d) + 0.5).abs() < 1e-5);
        // Body of a straight stroke: full coverage (negative distance).
        let d = sdf::segment(
            [5.0, 0.2],
            [0.0, 0.0],
            [10.0, 0.0],
            0.0,
            10.0,
            2.0,
            0,
            true,
            true,
            None,
        );
        assert!(d < -1.0, "{d}");
    }

    #[test]
    fn tessellated_square_has_area() {
        let mut p = Path2D::new();
        p.rect(LayoutRect::new(0.0, 0.0, 10.0, 5.0));
        let v = tessellate_fill(&p);
        let area: f32 = v
            .chunks(3)
            .filter(|t| t[0].alpha == 1.0)
            .map(|t| {
                let (a, b, c) = (t[0].pos, t[1].pos, t[2].pos);
                ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() * 0.5
            })
            .sum();
        assert!((area - 50.0).abs() < 1e-3, "{area}");
    }

    #[test]
    fn crossing_polygon_is_split() {
        // Loop (bow tie): two halves of equal area.
        let mut p = Path2D::new();
        p.move_to(0.0, 0.0)
            .line_to(10.0, 10.0)
            .line_to(10.0, 0.0)
            .line_to(0.0, 10.0);
        let v = tessellate_fill(&p);
        let area: f32 = v
            .chunks(3)
            .filter(|t| t[0].alpha == 1.0)
            .map(|t| {
                let (a, b, c) = (t[0].pos, t[1].pos, t[2].pos);
                ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() * 0.5
            })
            .sum();
        assert!((area - 50.0).abs() < 0.5, "{area}");
    }

    #[test]
    fn handle_equality_is_identity() {
        let a = VectorScene::new(10.0, 10.0).into_handle();
        let b = a.clone();
        assert_eq!(a, b);
        let c = VectorScene::next_of(a.scene(), 10.0, 10.0).into_handle();
        assert_ne!(a, c);
        assert_eq!(a.id(), c.id());
    }

    #[test]
    fn stroke_runs_pad_ends() {
        let mut p = Path2D::new();
        p.move_to(0.0, 0.0)
            .line_to(1.0, 0.0)
            .line_to(1.0, 0.0)
            .line_to(2.0, 0.0);
        let runs = stroke_runs(&p);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].len(), 5);
        assert_eq!(runs[0][0], runs[0][1]);
    }
}
