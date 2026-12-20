//! # Component box style
//!
//! CSS Backgrounds/Borders, box shadows, filters, blend modes and masks for
//! **any** widget, not only the Canvas.
//!
//! [`BoxStyle`] has two halves:
//!
//! * **The box** — layered backgrounds (solid colors and linear / radial /
//!   conic [`Gradient`]s), a [`Border`] with a [`BorderStyle`], per-corner
//!   radii and a list of [`BoxShadow`]s (outer and `inset`). These become
//!   plain [`GpuPrimitiveInstance`]s ([`BoxStyle::paint`]) and take the fast,
//!   damage-aware path of the renderer: no off-screen texture, no extra pass.
//!   A gradient with `n` stops is drawn as `n - 1` *bands* of the same
//!   rounded box; each pixel belongs to exactly one band, so there is no seam.
//! * **The subtree** — [`GroupEffects`]: a [`BoxFilter`] chain (color-matrix
//!   presets and blur), a [`BlendMode`], a [`BoxMask`] and an opacity, applied to
//!   the widget *and everything it contains*. A widget reports them through
//!   [`Widget::paint_effects`](crate::core::widget::Widget::paint_effects);
//!   the paint walk wraps its subtree in a
//!   [`PaintCommand::Effects`](super::PaintCommand::Effects) and the ordered
//!   executor composites it through an isolated off-screen layer.
//!
//! Colors follow the Canvas: gradient stops are sRGB [`Argb`] values and are
//! interpolated in sRGB, **premultiplied** (as CSS does; with opaque stops this
//! is exactly the Canvas's straight interpolation). Filters and blend modes
//! work in sRGB too, like the Canvas and the browsers.
//!
//! A [`BoxStyle::default`] changes nothing: [`BoxStyle::paint`] then pushes
//! the widget's own instance untouched, so unstyled widgets keep their pixels
//! (MD3 elevation shadows included).
use super::blend::BlendMode;
use super::canvas::Path2D;
use super::filter::{CanvasFilter, ColorMatrix};
use super::instance::GpuPrimitiveInstance;
use md3_design::color::Argb;
use md3_design::tokens::CornerRadius4;
use std::sync::Arc;

/// Most stops of one [`Gradient`]; later stops are ignored. Each pair of
/// neighbouring stops is one instance.
pub const MAX_GRADIENT_STOPS: usize = 16;

/// Most vertices of a [`BoxMask::path`] (the path is sampled down to this).
pub const MAX_MASK_POINTS: usize = super::vector::MAX_CLIP_POINTS;

/// One color stop of a [`Gradient`]: a position along the gradient (0 at its
/// start, 1 at its end) and an sRGB color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorStop {
    /// Position along the gradient; stops are kept in order (a stop before
    /// the previous one moves to it, as in CSS).
    pub offset: f32,
    /// Color at the position (sRGB, not premultiplied).
    pub color: Argb,
}

impl ColorStop {
    /// A stop of `color` at `offset`.
    pub const fn new(offset: f32, color: Argb) -> Self {
        Self { offset, color }
    }
}

impl From<(f32, Argb)> for ColorStop {
    fn from((offset, color): (f32, Argb)) -> Self {
        Self { offset, color }
    }
}

/// Ending shape of a radial gradient (CSS `circle` / `ellipse`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RadialShape {
    /// Same radius in x and y.
    Circle,
    /// Independent radii (default, as in CSS).
    #[default]
    Ellipse,
}

/// Size of a radial gradient's ending shape (CSS `<radial-size>`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum RadialExtent {
    /// Touches the side of the box closest to the center.
    ClosestSide,
    /// Passes through the corner of the box closest to the center.
    ClosestCorner,
    /// Touches the side of the box farthest from the center.
    FarthestSide,
    /// Passes through the corner farthest from the center (default).
    #[default]
    FarthestCorner,
    /// Explicit radii in dp (`x`, `y`); a circle uses `x`.
    Size(f32, f32),
}

/// A gradient that fills the box (CSS `linear-gradient`, `radial-gradient`,
/// `conic-gradient`). Geometry is relative to the box, so the same gradient
/// fits any widget size.
#[derive(Debug, Clone, PartialEq)]
pub enum Gradient {
    /// Along a line through the center of the box.
    Linear {
        /// CSS angle in degrees: 0 points up ("to top"), 90 to the right; the
        /// line is as long as CSS makes it, so the corners get the end colors.
        angle: f32,
        /// Color stops.
        stops: Vec<ColorStop>,
    },
    /// Around a center, out to an ending shape.
    Radial {
        /// Center as a fraction of the box (`[0.5, 0.5]` is the middle).
        center: [f32; 2],
        /// Circle or ellipse.
        shape: RadialShape,
        /// Size of the ending shape.
        extent: RadialExtent,
        /// Color stops.
        stops: Vec<ColorStop>,
    },
    /// Around a center, sweeping clockwise one full turn.
    Conic {
        /// Center as a fraction of the box.
        center: [f32; 2],
        /// Start angle in degrees, clockwise from the top (CSS `from`).
        from: f32,
        /// Color stops (positions are fractions of the turn).
        stops: Vec<ColorStop>,
    },
}

fn collect_stops(stops: impl IntoIterator<Item = impl Into<ColorStop>>) -> Vec<ColorStop> {
    stops.into_iter().map(Into::into).collect()
}

impl Gradient {
    /// Linear gradient at the CSS `angle` (degrees; 180 is top to bottom).
    pub fn linear(angle: f32, stops: impl IntoIterator<Item = impl Into<ColorStop>>) -> Self {
        Self::Linear {
            angle,
            stops: collect_stops(stops),
        }
    }
    /// Elliptical radial gradient from the center to the farthest corner.
    pub fn radial(stops: impl IntoIterator<Item = impl Into<ColorStop>>) -> Self {
        Self::Radial {
            center: [0.5, 0.5],
            shape: RadialShape::Ellipse,
            extent: RadialExtent::FarthestCorner,
            stops: collect_stops(stops),
        }
    }
    /// Conic gradient starting at `from` degrees (clockwise from the top).
    pub fn conic(from: f32, stops: impl IntoIterator<Item = impl Into<ColorStop>>) -> Self {
        Self::Conic {
            center: [0.5, 0.5],
            from,
            stops: collect_stops(stops),
        }
    }
    /// Moves the center of a radial or conic gradient (fractions of the box).
    pub fn with_center(mut self, x: f32, y: f32) -> Self {
        if let Self::Radial { center, .. } | Self::Conic { center, .. } = &mut self {
            *center = [x, y];
        }
        self
    }
    /// Shape of a radial gradient.
    pub fn with_shape(mut self, value: RadialShape) -> Self {
        if let Self::Radial { shape, .. } = &mut self {
            *shape = value;
        }
        self
    }
    /// Size of a radial gradient's ending shape.
    pub fn with_extent(mut self, value: RadialExtent) -> Self {
        if let Self::Radial { extent, .. } = &mut self {
            *extent = value;
        }
        self
    }
    /// The color stops.
    pub fn stops(&self) -> &[ColorStop] {
        match self {
            Self::Linear { stops, .. } | Self::Radial { stops, .. } | Self::Conic { stops, .. } => {
                stops
            }
        }
    }

    /// Shader mode and geometry (`GpuPrimitiveInstance::paint`, relative to
    /// the box origin) for a box of `width` × `height` dp. `None` when the
    /// gradient has no extent (empty box).
    pub fn geometry(&self, width: f32, height: f32) -> Option<(u32, [f32; 4])> {
        let (w, h) = (width.max(0.0), height.max(0.0));
        if !(w.is_finite() && h.is_finite()) {
            return None;
        }
        match self {
            Self::Linear { angle, .. } => {
                let (sin, cos) = finite_or(*angle, 180.0).to_radians().sin_cos();
                let length = (w * sin).abs() + (h * cos).abs();
                if length <= 1e-6 {
                    return None;
                }
                let (dx, dy) = (sin * length * 0.5, -cos * length * 0.5);
                let (cx, cy) = (w * 0.5, h * 0.5);
                Some((
                    GpuPrimitiveInstance::MODE_LINEAR,
                    [cx - dx, cy - dy, cx + dx, cy + dy],
                ))
            }
            Self::Radial {
                center,
                shape,
                extent,
                ..
            } => {
                let (cx, cy) = (finite_or(center[0], 0.5) * w, finite_or(center[1], 0.5) * h);
                let (left, right, top, bottom) =
                    (cx.abs(), (w - cx).abs(), cy.abs(), (h - cy).abs());
                let (near_x, far_x) = (left.min(right), left.max(right));
                let (near_y, far_y) = (top.min(bottom), top.max(bottom));
                let [rx, ry] = match (shape, extent) {
                    (_, RadialExtent::Size(x, y)) => {
                        let x = finite_or(*x, 0.0).max(0.0);
                        match shape {
                            RadialShape::Circle => [x, x],
                            RadialShape::Ellipse => [x, finite_or(*y, 0.0).max(0.0)],
                        }
                    }
                    (RadialShape::Circle, RadialExtent::ClosestSide) => {
                        let r = near_x.min(near_y);
                        [r, r]
                    }
                    (RadialShape::Circle, RadialExtent::FarthestSide) => {
                        let r = far_x.max(far_y);
                        [r, r]
                    }
                    (RadialShape::Circle, RadialExtent::ClosestCorner) => {
                        let r = near_x.hypot(near_y);
                        [r, r]
                    }
                    (RadialShape::Circle, RadialExtent::FarthestCorner) => {
                        let r = far_x.hypot(far_y);
                        [r, r]
                    }
                    (RadialShape::Ellipse, RadialExtent::ClosestSide) => [near_x, near_y],
                    (RadialShape::Ellipse, RadialExtent::FarthestSide) => [far_x, far_y],
                    // CSS: the corner variants keep the aspect ratio of the
                    // matching side variant and pass through the corner.
                    (RadialShape::Ellipse, RadialExtent::ClosestCorner) => [
                        near_x * std::f32::consts::SQRT_2,
                        near_y * std::f32::consts::SQRT_2,
                    ],
                    (RadialShape::Ellipse, RadialExtent::FarthestCorner) => [
                        far_x * std::f32::consts::SQRT_2,
                        far_y * std::f32::consts::SQRT_2,
                    ],
                };
                Some((GpuPrimitiveInstance::MODE_RADIAL, [cx, cy, rx, ry]))
            }
            Self::Conic { center, from, .. } => Some((
                GpuPrimitiveInstance::MODE_CONIC,
                [
                    finite_or(center[0], 0.5) * w,
                    finite_or(center[1], 0.5) * h,
                    finite_or(*from, 0.0).to_radians(),
                    0.0,
                ],
            )),
        }
    }

    /// The colors of this gradient over a box of `width` × `height` dp, to be
    /// read point by point. `None` for an empty box or no stops.
    pub fn sampler(&self, width: f32, height: f32) -> Option<GradientSampler> {
        let (mode, geometry) = self.geometry(width, height)?;
        let mut stops = [ColorStop::new(0.0, Argb(0)); MAX_GRADIENT_STOPS];
        let len = self.resolved_stops(&mut stops);
        (len > 0).then_some(GradientSampler {
            mode,
            geometry,
            stops,
            len,
        })
    }

    /// Stops ready for the bands: finite, at most [`MAX_GRADIENT_STOPS`],
    /// each at or after the previous one (CSS fix-up), written into `out`.
    fn resolved_stops(&self, out: &mut [ColorStop; MAX_GRADIENT_STOPS]) -> usize {
        let mut n = 0;
        let mut last = f32::NEG_INFINITY;
        for stop in self.stops().iter().filter(|s| s.offset.is_finite()) {
            let Some(slot) = out.get_mut(n) else { break };
            last = stop.offset.max(last);
            *slot = ColorStop::new(last, stop.color);
            n += 1;
        }
        n
    }
}

/// The colors of a [`Gradient`] over one box ([`Gradient::sampler`]).
#[derive(Debug, Clone, Copy)]
pub struct GradientSampler {
    mode: u32,
    geometry: [f32; 4],
    stops: [ColorStop; MAX_GRADIENT_STOPS],
    len: usize,
}

impl GradientSampler {
    /// Where `(x, y)`, in dp from the box origin, falls along the gradient.
    fn position(&self, x: f32, y: f32) -> f32 {
        let [a, b, c, d] = self.geometry;
        match self.mode {
            GpuPrimitiveInstance::MODE_RADIAL => {
                let (dx, dy) = ((x - a) / c.max(1e-6), (y - b) / d.max(1e-6));
                dx.hypot(dy)
            }
            GpuPrimitiveInstance::MODE_CONIC => {
                let turn = (x - a).atan2(b - y) - c;
                (turn / std::f32::consts::TAU).rem_euclid(1.0)
            }
            _ => {
                let (vx, vy) = (c - a, d - b);
                ((x - a) * vx + (y - b) * vy) / (vx * vx + vy * vy).max(1e-12)
            }
        }
    }

    /// Linear RGBA color (straight alpha) at `(x, y)`, in dp from the box
    /// origin; mixed as the box gradients are (premultiplied sRGB).
    pub fn color_at(&self, x: f32, y: f32) -> [f32; 4] {
        let t = self.position(x, y);
        let stops = self.stops.get(..self.len).unwrap_or_default();
        let next = stops.partition_point(|stop| stop.offset <= t);
        let of = |index: usize| stops.get(index).map(|s| (s.offset, s.color.to_f32_rgba()));
        let before = next.checked_sub(1).and_then(of);
        let mixed = match (before, of(next)) {
            (Some((from, [r0, g0, b0, a0])), Some((to, [r1, g1, b1, a1]))) => {
                let k = ((t - from) / (to - from).max(1e-6)).clamp(0.0, 1.0);
                let alpha = a0 + (a1 - a0) * k;
                let channel = |from: f32, to: f32| {
                    let (a, b) = (from * a0, to * a1);
                    (a + (b - a) * k) / alpha.max(1e-6)
                };
                [channel(r0, r1), channel(g0, g1), channel(b0, b1), alpha]
            }
            (Some((_, color)), None) | (None, Some((_, color))) => color,
            (None, None) => [0.0; 4],
        };
        let [r, g, b, a] = mixed;
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let mut color = Argb::from_rgb(byte(r), byte(g), byte(b)).to_linear_f32_rgba();
        color[3] = a;
        color
    }

    /// Whether the color changes along x and along y.
    pub(crate) fn axes(&self) -> [bool; 2] {
        if self.mode != GpuPrimitiveInstance::MODE_LINEAR {
            return [true; 2];
        }
        let [a, b, c, d] = self.geometry;
        let (dx, dy) = ((c - a).abs(), (d - b).abs());
        [dx > dy * 1e-3, dy > dx * 1e-3]
    }

    /// The dp the gradient takes to go through its stops.
    pub(crate) fn extent(&self) -> f32 {
        let [a, b, c, d] = self.geometry;
        match self.mode {
            GpuPrimitiveInstance::MODE_LINEAR => (c - a).hypot(d - b),
            GpuPrimitiveInstance::MODE_RADIAL => c.min(d),
            _ => 0.0,
        }
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

/// One background layer.
#[derive(Debug, Clone, PartialEq)]
pub enum Background {
    /// Solid color.
    Color(Argb),
    /// Gradient.
    Gradient(Gradient),
}

impl From<Argb> for Background {
    fn from(color: Argb) -> Self {
        Self::Color(color)
    }
}

impl From<Gradient> for Background {
    fn from(gradient: Gradient) -> Self {
        Self::Gradient(gradient)
    }
}

/// Line style of a [`Border`] (CSS `border-style`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BorderStyle {
    /// One continuous line (default).
    #[default]
    Solid,
    /// Dashes three widths long with gaps of three widths, fitted so the
    /// pattern closes evenly around the perimeter.
    Dashed,
    /// Round dots one width across, one width apart, fitted to the perimeter.
    Dotted,
    /// Two lines, each a third of the width, with a third of the width
    /// between them.
    Double,
}

impl BorderStyle {
    /// The style flag of [`GpuPrimitiveInstance::with_paint_mode`].
    pub fn shader_flag(self) -> u32 {
        match self {
            Self::Solid => 0,
            Self::Dashed => GpuPrimitiveInstance::BORDER_DASHED,
            Self::Dotted => GpuPrimitiveInstance::BORDER_DOTTED,
            Self::Double => GpuPrimitiveInstance::BORDER_DOUBLE,
        }
    }
}

/// Border drawn inside the box edge (CSS `border`, with `box-sizing:
/// border-box`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Border {
    /// Width in dp.
    pub width: f32,
    /// Color (sRGB).
    pub color: Argb,
    /// Line style.
    pub style: BorderStyle,
}

impl Border {
    /// A solid border.
    pub const fn new(width: f32, color: Argb) -> Self {
        Self {
            width,
            color,
            style: BorderStyle::Solid,
        }
    }
    /// Same border with another line style.
    pub const fn with_style(mut self, style: BorderStyle) -> Self {
        self.style = style;
        self
    }
}

/// One box shadow (CSS `box-shadow`): an offset, blurred and spread copy of
/// the rounded box, drawn outside it (or inside it, with `inset`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    /// Horizontal offset in dp.
    pub offset_x: f32,
    /// Vertical offset in dp.
    pub offset_y: f32,
    /// Blur radius in dp (CSS: the Gaussian σ is half of it).
    pub blur: f32,
    /// Spread in dp: grows (outer) or shrinks the hole of (inset) the shape.
    pub spread: f32,
    /// Shadow color (sRGB, its alpha is the shadow's opacity).
    pub color: Argb,
    /// Drawn inside the box, above the background and below the border.
    pub inset: bool,
    /// Adds its color to what is below, as light does, instead of covering
    /// it. Only an outer shadow reads it.
    pub additive: bool,
}

impl BoxShadow {
    /// An outer shadow without spread.
    pub const fn new(offset_x: f32, offset_y: f32, blur: f32, color: Argb) -> Self {
        Self {
            offset_x,
            offset_y,
            blur,
            spread: 0.0,
            color,
            inset: false,
            additive: false,
        }
    }
    /// Light of `color` that spreads `radius` dp around the box.
    pub const fn glow(radius: f32, color: Argb) -> Self {
        let mut glow = Self::new(0.0, 0.0, radius, color);
        glow.additive = true;
        glow
    }
    /// Same shadow with `spread` dp.
    pub const fn with_spread(mut self, spread: f32) -> Self {
        self.spread = spread;
        self
    }
    /// Same shadow, drawn inside the box.
    pub const fn inset(mut self) -> Self {
        self.inset = true;
        self
    }
    fn params(&self) -> [f32; 4] {
        [
            finite_or(self.offset_x, 0.0),
            finite_or(self.offset_y, 0.0),
            finite_or(self.blur, 0.0).max(0.0),
            finite_or(self.spread, 0.0),
        ]
    }
}

/// One filter function (CSS `filter`). Color filters work on straight sRGB
/// colors, like [`ColorMatrix`] in the Canvas; amounts follow CSS (1 is the
/// full effect for the 0..=1 ones).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BoxFilter {
    /// Gaussian blur; the value is the standard deviation in dp.
    Blur(f32),
    /// `grayscale(amount)`.
    Grayscale(f32),
    /// `sepia(amount)`.
    Sepia(f32),
    /// `saturate(amount)` (1 leaves the color unchanged).
    Saturate(f32),
    /// `brightness(amount)` (1 leaves the color unchanged).
    Brightness(f32),
    /// `contrast(amount)` (1 leaves the color unchanged).
    Contrast(f32),
    /// `invert(amount)`.
    Invert(f32),
    /// `opacity(amount)`.
    Opacity(f32),
    /// `hue-rotate(degrees)`.
    HueRotate(f32),
    /// Any 4×5 color matrix (`feColorMatrix`).
    Matrix(ColorMatrix),
}

impl BoxFilter {
    /// The color matrix of a color filter; `None` for [`BoxFilter::Blur`].
    pub fn color_matrix(&self) -> Option<ColorMatrix> {
        Some(match *self {
            Self::Blur(_) => return None,
            Self::Grayscale(v) => ColorMatrix::grayscale(v),
            Self::Sepia(v) => ColorMatrix::sepia(v),
            Self::Saturate(v) => ColorMatrix::saturate(v),
            Self::Brightness(v) => ColorMatrix::brightness(v),
            Self::Contrast(v) => ColorMatrix::contrast(v),
            Self::Invert(v) => ColorMatrix::invert(v),
            Self::Opacity(v) => ColorMatrix::opacity(v),
            Self::HueRotate(v) => ColorMatrix::hue_rotate(v),
            Self::Matrix(m) => m,
        })
    }
    /// The same filter as a Canvas filter (blur in dp).
    pub fn to_canvas_filter(&self) -> CanvasFilter {
        match (self, self.color_matrix()) {
            (_, Some(m)) => CanvasFilter::Color(m),
            (Self::Blur(sigma), None) => CanvasFilter::Blur(finite_or(*sigma, 0.0).max(0.0)),
            (_, None) => CanvasFilter::Color(ColorMatrix::IDENTITY),
        }
    }
    /// Blur σ in dp (0 for color filters).
    pub fn blur_sigma(&self) -> f32 {
        match *self {
            Self::Blur(sigma) => finite_or(sigma, 0.0).max(0.0),
            _ => 0.0,
        }
    }
}

/// Shape that clips a widget and its subtree (CSS `clip-path` / an alpha
/// mask), in the widget's own box: anti-aliased, transform-aware.
#[derive(Debug, Clone, PartialEq)]
pub enum BoxMask {
    /// The box with these corner radii (dp).
    RoundedRect(CornerRadius4),
    /// The ellipse inscribed in the box.
    Ellipse,
    /// A polygon in box-local dp (origin at the box's top-left corner),
    /// "non-zero" rule; build it with [`BoxMask::path`].
    Path(Arc<[[f32; 2]]>),
}

impl BoxMask {
    /// Mask by the first contour of `path` (box-local dp), sampled down to
    /// [`MAX_MASK_POINTS`] vertices once, here, not per frame.
    pub fn path(path: &Path2D) -> Self {
        Self::Path(super::vector::clip_polygon(path).into())
    }
    /// Shader code of the shape (1 rounded rect, 2 ellipse, 3 polygon).
    pub fn shader_kind(&self) -> u32 {
        match self {
            Self::RoundedRect(_) => 1,
            Self::Ellipse => 2,
            Self::Path(_) => 3,
        }
    }
}

/// Effects applied to a widget **and its subtree** as one isolated group:
/// the group is drawn into its own transparent layer, then the [`BoxFilter`]s
/// run in order, then the app's shader, the [`BoxMask`] clips it, the opacity
/// scales it and the result is blended onto what is below with `blend` (CSS order: filter →
/// clip-path/mask → opacity → mix-blend-mode).
#[derive(Debug, Clone, PartialEq)]
pub struct GroupEffects {
    /// Filters, in order.
    pub filters: Vec<BoxFilter>,
    /// An effect the app wrote, after the filters.
    pub shader: Option<super::ShaderEffect>,
    /// How the group combines with what is below it.
    pub blend: BlendMode,
    /// Shape the group is clipped to.
    pub mask: Option<BoxMask>,
    /// Opacity of the whole group (0..=1).
    pub opacity: f32,
    /// Perspective the finished group is seen in, in the space of its
    /// commands. The paint walk fills it from
    /// [`Widget::paint_projection`](crate::core::widget::Widget::paint_projection).
    pub projection: Option<super::Projective2>,
}

impl Default for GroupEffects {
    fn default() -> Self {
        Self {
            filters: Vec::new(),
            shader: None,
            blend: BlendMode::SrcOver,
            mask: None,
            opacity: 1.0,
            projection: None,
        }
    }
}

impl GroupEffects {
    /// The [`projection`](Self::projection) between physical pixels, for a
    /// group drawn with `matrix` at `scale`.
    pub fn pixel_projection(
        &self,
        matrix: super::Affine2,
        scale: f32,
    ) -> Option<super::Projective2> {
        let projection = self.projection?;
        let to_pixels = matrix.then(super::Affine2::scale(scale, scale));
        let back = super::Projective2::from(to_pixels.inverse()?);
        Some(back.then(projection).then(to_pixels))
    }
    /// Nothing of the group shows: transparent, or seen edge-on.
    pub fn is_hidden(&self) -> bool {
        (self.clamped_opacity() == 0.0 && self.blend.code() == BlendMode::SrcOver.code())
            || self.projection.is_some_and(|p| p.inverse().is_none())
    }
    /// The group of text or an icon drawn with a vibrant color role
    /// ([`md3_design::ColorRole::is_vibrant`]); `None` for any other role.
    /// Shared: it is the same group for every widget.
    pub fn for_role(role: Option<md3_design::ColorRole>) -> Option<&'static std::sync::Arc<Self>> {
        static VIBRANT: std::sync::OnceLock<std::sync::Arc<GroupEffects>> =
            std::sync::OnceLock::new();
        role.filter(|role| role.is_vibrant()).map(|_| {
            VIBRANT.get_or_init(|| {
                std::sync::Arc::new(Self {
                    blend: BlendMode::Vibrant,
                    ..Self::default()
                })
            })
        })
    }
    /// No effect at all: the subtree is drawn as if the group did not exist.
    pub fn is_identity(&self) -> bool {
        self.filters.is_empty()
            && self.shader.is_none()
            && self.blend == BlendMode::SrcOver
            && self.mask.is_none()
            && self.projection.is_none()
            && self.opacity >= 1.0
    }
    /// Opacity clamped to 0..=1 (NaN is 0).
    pub fn clamped_opacity(&self) -> f32 {
        if self.opacity.is_nan() {
            0.0
        } else {
            self.opacity.clamp(0.0, 1.0)
        }
    }
    /// How far (dp) the effects draw past the group's content.
    pub fn extent(&self) -> f32 {
        let shader = self.shader.as_ref().map_or(0.0, |s| s.safe_reach());
        self.blur_extent() + shader
    }
    /// How far (dp) the filters spread the group past its content: three
    /// standard deviations of the blurs added up.
    pub fn blur_extent(&self) -> f32 {
        self.filters.iter().map(|f| 3.0 * f.blur_sigma()).sum()
    }
}

/// Style of a widget's box — backgrounds, border, corner radii, shadows —
/// plus [`GroupEffects`] for its subtree. See the [module docs](self).
///
/// Every field left at its default keeps what the widget paints on its own.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BoxStyle {
    /// Background layers, **in paint order** (the first is at the bottom;
    /// CSS lists them the other way round). Empty: the widget's own fill.
    pub backgrounds: Vec<Background>,
    /// Border; `None` keeps the widget's own.
    pub border: Option<Border>,
    /// Corner radii; `None` keeps the widget's own.
    pub corner_radii: Option<CornerRadius4>,
    /// Box shadows, in CSS order (the first is on top). `None` keeps the
    /// widget's MD3 elevation shadows; `Some(vec![])` removes them.
    pub shadows: Option<Vec<BoxShadow>>,
    /// Effects on the widget and its subtree; `None` is no effect.
    pub effects: Option<Arc<GroupEffects>>,
}

impl BoxStyle {
    /// A style that changes nothing.
    pub fn new() -> Self {
        Self::default()
    }
    /// Adds a background layer above the ones already added.
    pub fn background(mut self, layer: impl Into<Background>) -> Self {
        self.backgrounds.push(layer.into());
        self
    }
    /// Replaces the border.
    pub fn border(mut self, border: Border) -> Self {
        self.border = Some(border);
        self
    }
    /// Same radius on every corner.
    pub fn corner_radius(mut self, radius: f32) -> Self {
        self.corner_radii = Some(CornerRadius4::all(radius));
        self
    }
    /// Per-corner radii.
    pub fn corner_radii(mut self, radii: CornerRadius4) -> Self {
        self.corner_radii = Some(radii);
        self
    }
    /// Adds a box shadow below the ones already added (CSS order). The first
    /// call replaces the MD3 elevation shadows.
    pub fn shadow(mut self, shadow: BoxShadow) -> Self {
        self.shadows.get_or_insert_with(Vec::new).push(shadow);
        self
    }
    /// A glow of `color` that spreads `radius` dp around the box and lights
    /// what is below it. It is a box shadow: the first one replaces the MD3
    /// elevation.
    pub fn glow(self, radius: f32, color: Argb) -> Self {
        self.shadow(BoxShadow::glow(radius, color))
    }
    /// No shadow at all, not even the MD3 elevation.
    pub fn no_shadow(mut self) -> Self {
        self.shadows = Some(Vec::new());
        self
    }
    fn effects_mut(&mut self) -> &mut GroupEffects {
        Arc::make_mut(self.effects.get_or_insert_with(Default::default))
    }
    /// Adds a filter after the ones already added (subtree effect).
    pub fn filter(mut self, filter: BoxFilter) -> Self {
        self.effects_mut().filters.push(filter);
        self
    }
    /// An effect the app wrote, over the whole subtree and after the filters
    /// (see [`ShaderEffect`](super::ShaderEffect)).
    pub fn shader(mut self, effect: super::ShaderEffect) -> Self {
        self.effects_mut().shader = Some(effect);
        self
    }
    /// Blend mode of the subtree onto what is below it.
    pub fn blend(mut self, mode: BlendMode) -> Self {
        self.effects_mut().blend = mode;
        self
    }
    /// Clips the widget and its subtree to `mask`.
    pub fn mask(mut self, mask: BoxMask) -> Self {
        self.effects_mut().mask = Some(mask);
        self
    }
    /// Opacity of the widget and its subtree as one group.
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.effects_mut().opacity = opacity;
        self
    }
    /// The subtree effects, unless they are the identity.
    pub fn group_effects(&self) -> Option<&Arc<GroupEffects>> {
        self.effects.as_ref().filter(|e| !e.is_identity())
    }
    /// Nothing about the box itself is changed (effects may still be set).
    pub fn is_plain_box(&self) -> bool {
        self.backgrounds.is_empty()
            && self.border.is_none()
            && self.corner_radii.is_none()
            && self.shadows.is_none()
    }

    /// Paints the box: `base` is the instance the widget would draw on its
    /// own (bounds, clip, radii, fill, border, state layer, ripple, MD3
    /// shadows, corner geometry); the style overrides what it sets and the
    /// result is appended to `out` in paint order:
    ///
    /// 1. outer shadows (or the MD3 elevation of `base`),
    /// 2. background layers,
    /// 3. inset shadows (inside the border),
    /// 4. the border and the state layer.
    ///
    /// With a plain box this pushes `base` untouched. A single solid
    /// background without inset shadows stays **one** instance, exactly
    /// like an unstyled widget; gradients add one instance per stop pair.
    /// Allocation-free once `out` has room.
    pub fn paint(&self, base: GpuPrimitiveInstance, out: &mut Vec<GpuPrimitiveInstance>) {
        if self.is_plain_box() {
            out.push(base);
            return;
        }
        let mut base = base;
        if let Some(radii) = self.corner_radii {
            base.corner_radii = radii.to_array().map(|r| finite_or(r, 0.0).max(0.0));
        }
        let mut border_flag = base.style_flags() & 3;
        if let Some(border) = self.border {
            base.notch_data[0] = 0.0;
            base.notch_data[1] = 0.0;
            base.notch_data[2] = finite_or(border.width, 0.0).max(0.0);
            base.border_color = border.color.to_linear_f32_rgba();
            border_flag = border.style.shader_flag();
        }
        // A tinted ripple keeps its flag in the primitive that draws it.
        let ripple_flag = if base.ripple_tinted() {
            GpuPrimitiveInstance::RIPPLE_TINTED
        } else {
            0
        };
        let shell = GpuPrimitiveInstance {
            bounds: base.bounds,
            clip_bounds: base.clip_bounds,
            corner_radii: base.corner_radii,
            notch_data: [0.0, 0.0, 0.0, base.corner_geometry_flag()],
            ..Default::default()
        };
        let inset = || {
            self.shadows
                .iter()
                .flatten()
                .rev()
                .filter(|s| s.inset && s.color.a() > 0)
        };
        // 1. Outer shadows, last in the list first (CSS: the first is on top).
        if let Some(shadows) = &self.shadows {
            base.shadow_data = [0.0; 4];
            base.shadow_key = [0.0; 4];
            for shadow in shadows.iter().rev().filter(|s| !s.inset && s.color.a() > 0) {
                out.push(
                    GpuPrimitiveInstance {
                        bg_color: shadow.color.to_linear_f32_rgba(),
                        ripple_data: shadow.params(),
                        ..shell
                    }
                    .with_paint_mode(
                        GpuPrimitiveInstance::MODE_SHADOW,
                        if shadow.additive {
                            GpuPrimitiveInstance::SHADOW_GLOW
                        } else {
                            0
                        },
                    ),
                );
            }
        }
        let single_solid = match self.backgrounds.as_slice() {
            [] => Some(None),
            [Background::Color(color)] => Some(Some(*color)),
            _ => None,
        };
        // A single solid fill without inset shadows: one classic instance,
        // the same an unstyled widget draws.
        if let (Some(fill), None) = (single_solid, inset().next()) {
            if let Some(color) = fill {
                base.bg_color = color.to_linear_f32_rgba();
            }
            out.push(base.with_paint_mode(
                GpuPrimitiveInstance::MODE_CLASSIC,
                border_flag | ripple_flag,
            ));
            return;
        }
        // MD3 elevation of the widget, on its own below the layers.
        if base.shadow_data[3] > 0.0 || base.shadow_key[3] > 0.0 {
            out.push(GpuPrimitiveInstance {
                shadow_data: base.shadow_data,
                shadow_key: base.shadow_key,
                ..shell
            });
        }
        // 2. Background layers, bottom first.
        if self.backgrounds.is_empty() {
            out.push(GpuPrimitiveInstance {
                bg_color: base.bg_color,
                ..shell
            });
        }
        for layer in &self.backgrounds {
            match layer {
                Background::Color(color) => out.push(GpuPrimitiveInstance {
                    bg_color: color.to_linear_f32_rgba(),
                    ..shell
                }),
                Background::Gradient(gradient) => push_bands(gradient, &shell, out),
            }
        }
        // 3. Inset shadows inside the border (the padding box).
        let width = base.notch_data[2];
        let [x, y, w, h] = base.bounds;
        let padding = GpuPrimitiveInstance {
            bounds: [
                x + width,
                y + width,
                (w - 2.0 * width).max(0.0),
                (h - 2.0 * width).max(0.0),
            ],
            corner_radii: base.corner_radii.map(|r| (r - width).max(0.0)),
            ..shell
        };
        for shadow in inset() {
            out.push(
                GpuPrimitiveInstance {
                    bg_color: shadow.color.to_linear_f32_rgba(),
                    ripple_data: shadow.params(),
                    ..padding
                }
                .with_paint_mode(GpuPrimitiveInstance::MODE_INSET_SHADOW, 0),
            );
        }
        // 4. Border and state layer on top.
        let border = width > 0.0 && base.border_color[3] > 0.0;
        let state = base.state_color[3] > 0.0 || base.ripple_data[2] > 0.0;
        if border || state {
            let s = base.state_color;
            out.push(
                GpuPrimitiveInstance {
                    bg_color: [s[0], s[1], s[2], s[3]],
                    border_color: base.border_color,
                    // The tint of a tinted ripple stays where the shader
                    // reads it; its alpha is zero, the layer being the fill.
                    state_color: [s[0], s[1], s[2], 0.0],
                    ripple_data: base.ripple_data,
                    notch_data: base.notch_data,
                    ..shell
                }
                .with_paint_mode(
                    GpuPrimitiveInstance::MODE_CLASSIC,
                    border_flag | ripple_flag,
                ),
            );
        }
    }
}

/// One instance per pair of neighbouring stops; each owns the gradient
/// positions `[start, end)` (the first also everything before, the last
/// everything after), so every pixel is drawn by exactly one band.
fn push_bands(
    gradient: &Gradient,
    shell: &GpuPrimitiveInstance,
    out: &mut Vec<GpuPrimitiveInstance>,
) {
    let mut stops = [ColorStop::new(0.0, Argb::TRANSPARENT); MAX_GRADIENT_STOPS];
    let n = gradient.resolved_stops(&mut stops);
    let Some((mode, geometry)) = gradient.geometry(shell.bounds[2], shell.bounds[3]) else {
        return;
    };
    match stops.get(..n).unwrap_or_default() {
        [] => {}
        [only] => out.push(GpuPrimitiveInstance {
            bg_color: only.color.to_linear_f32_rgba(),
            ..*shell
        }),
        stops => {
            let last = stops.len() - 2;
            for (i, pair) in stops.windows(2).enumerate() {
                let (Some(&a), Some(&b)) = (pair.first(), pair.last()) else {
                    continue;
                };
                if a.color.a() == 0 && b.color.a() == 0 {
                    continue;
                }
                let mut flags = 0;
                if i == 0 {
                    flags |= GpuPrimitiveInstance::BAND_FROM_START;
                }
                if i == last {
                    flags |= GpuPrimitiveInstance::BAND_TO_END;
                }
                // The band range rides in the notch slots (a band draws no
                // border), the geometry in the ripple slot.
                out.push(
                    GpuPrimitiveInstance {
                        bg_color: a.color.to_f32_rgba(),
                        state_color: b.color.to_f32_rgba(),
                        ripple_data: geometry,
                        notch_data: [a.offset, b.offset, 0.0, shell.notch_data[3]],
                        ..*shell
                    }
                    .with_paint_mode(mode, flags),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Argb = Argb::from_rgb(255, 0, 0);
    const BLUE: Argb = Argb::from_rgb(0, 0, 255);

    fn base() -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            bounds: [10.0, 20.0, 100.0, 50.0],
            clip_bounds: [0.0, 0.0, 400.0, 400.0],
            corner_radii: [8.0; 4],
            bg_color: [1.0, 1.0, 1.0, 1.0],
            ..Default::default()
        }
        .with_elevation(md3_design::tokens::Elevation::Level2)
    }

    fn painted(style: &BoxStyle) -> Vec<GpuPrimitiveInstance> {
        let mut out = Vec::new();
        style.paint(base(), &mut out);
        out
    }

    #[test]
    fn a_plain_style_keeps_the_widget_instance_bit_for_bit() {
        assert_eq!(painted(&BoxStyle::new()), vec![base()]);
        let effects_only = BoxStyle::new().filter(BoxFilter::Grayscale(1.0));
        assert_eq!(painted(&effects_only), vec![base()]);
    }

    #[test]
    fn a_solid_background_stays_one_instance_with_the_md3_shadows() {
        let out = painted(&BoxStyle::new().background(RED));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].bg_color, RED.to_linear_f32_rgba());
        assert_eq!(out[0].shadow_data, base().shadow_data);
        assert_eq!(out[0].shadow_key, base().shadow_key);
    }

    #[test]
    fn a_gradient_is_one_band_per_stop_pair_owning_the_ends() {
        let g = Gradient::linear(90.0, [(0.0, RED), (0.5, BLUE), (1.0, RED)]);
        let out = painted(&BoxStyle::new().background(g));
        // MD3 shadow on its own, then two bands.
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].bg_color[3], 0.0);
        assert!(out[0].shadow_data[3] > 0.0);
        let bands = &out[1..];
        assert_eq!(bands[0].mode(), GpuPrimitiveInstance::MODE_LINEAR);
        assert_eq!(bands[0].notch_data[..2], [0.0, 0.5]);
        assert_eq!(bands[1].notch_data[..2], [0.5, 1.0]);
        assert_eq!(
            bands[0].style_flags(),
            GpuPrimitiveInstance::BAND_FROM_START
        );
        assert_eq!(bands[1].style_flags(), GpuPrimitiveInstance::BAND_TO_END);
        // 90deg: left to right across the 100 dp box, through its middle.
        let expected = [0.0, 25.0, 100.0, 25.0];
        assert!(
            bands[0]
                .ripple_data
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-3),
            "{:?}",
            bands[0].ripple_data
        );
        // sRGB, straight: the shader interpolates premultiplied in sRGB.
        assert_eq!(bands[0].bg_color, RED.to_f32_rgba());
        assert_eq!(bands[0].state_color, BLUE.to_f32_rgba());
    }

    #[test]
    fn stops_out_of_order_move_to_the_previous_one() {
        let g = Gradient::linear(0.0, [(0.6, RED), (0.2, BLUE), (f32::NAN, RED)]);
        let mut stops = [ColorStop::new(0.0, Argb::TRANSPARENT); MAX_GRADIENT_STOPS];
        assert_eq!(g.resolved_stops(&mut stops), 2);
        assert_eq!(stops[1].offset, 0.6);
    }

    #[test]
    fn radial_extents_follow_css() {
        let g = Gradient::radial([(0.0, RED), (1.0, BLUE)]).with_center(0.25, 0.5);
        let (mode, [cx, cy, rx, ry]) = g.geometry(100.0, 50.0).unwrap_or_default();
        assert_eq!(mode, GpuPrimitiveInstance::MODE_RADIAL);
        assert_eq!((cx, cy), (25.0, 25.0));
        assert!((rx - 75.0 * std::f32::consts::SQRT_2).abs() < 1e-3);
        assert!((ry - 25.0 * std::f32::consts::SQRT_2).abs() < 1e-3);
        let circle = g
            .clone()
            .with_shape(RadialShape::Circle)
            .with_extent(RadialExtent::ClosestSide);
        assert_eq!(circle.geometry(100.0, 50.0).map(|g| g.1[2]), Some(25.0));
    }

    #[test]
    fn custom_shadows_replace_the_elevation_and_keep_css_order() {
        let style = BoxStyle::new()
            .shadow(BoxShadow::new(0.0, 4.0, 8.0, RED))
            .shadow(BoxShadow::new(2.0, 2.0, 0.0, BLUE).with_spread(3.0))
            .shadow(BoxShadow::new(1.0, 1.0, 4.0, BLUE).inset());
        let out = painted(&style);
        let modes: Vec<u32> = out.iter().map(GpuPrimitiveInstance::mode).collect();
        assert_eq!(
            modes,
            [
                GpuPrimitiveInstance::MODE_SHADOW,
                GpuPrimitiveInstance::MODE_SHADOW,
                GpuPrimitiveInstance::MODE_CLASSIC,
                GpuPrimitiveInstance::MODE_INSET_SHADOW,
            ]
        );
        // The last listed is drawn first (CSS: the first is on top).
        assert_eq!(out[0].ripple_data, [2.0, 2.0, 0.0, 3.0]);
        assert_eq!(out[1].ripple_data, [0.0, 4.0, 8.0, 0.0]);
        assert!(out
            .iter()
            .all(|p| p.shadow_data[3] == 0.0 && p.shadow_key[3] == 0.0));
        // Outer shadows widen the damage bounds by offset + 3σ + spread.
        assert_eq!(out[0].shadow_margin(), 2.0 + 3.0 + 1.0);
        assert_eq!(out[1].shadow_margin(), 4.0 + 12.0 + 1.0);
    }

    #[test]
    fn inset_shadows_sit_inside_the_border_and_below_it() {
        let style = BoxStyle::new()
            .border(Border::new(2.0, BLUE).with_style(BorderStyle::Dashed))
            .shadow(BoxShadow::new(0.0, 2.0, 4.0, RED).inset());
        let out = painted(&style);
        let inset = &out[out.len() - 2];
        assert_eq!(inset.mode(), GpuPrimitiveInstance::MODE_INSET_SHADOW);
        assert_eq!(inset.bounds, [12.0, 22.0, 96.0, 46.0]);
        assert_eq!(inset.corner_radii, [6.0; 4]);
        let top = &out[out.len() - 1];
        assert_eq!(top.notch_data[2], 2.0);
        assert_eq!(top.style_flags(), GpuPrimitiveInstance::BORDER_DASHED);
        assert_eq!(top.bg_color[3], 0.0);
    }

    #[test]
    fn a_dashed_border_on_a_solid_box_is_still_one_instance() {
        let style = BoxStyle::new().border(Border::new(1.0, RED).with_style(BorderStyle::Dotted));
        let out = painted(&style);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].style_flags(), GpuPrimitiveInstance::BORDER_DOTTED);
    }

    #[test]
    fn effects_are_reported_only_when_they_do_something() {
        assert!(BoxStyle::new().opacity(1.0).group_effects().is_none());
        let style = BoxStyle::new()
            .filter(BoxFilter::Blur(2.0))
            .filter(BoxFilter::Blur(1.0))
            .mask(BoxMask::Ellipse);
        let fx = style.group_effects().cloned();
        assert_eq!(fx.as_deref().map(GroupEffects::blur_extent), Some(9.0));
        let mut path = Path2D::new();
        path.move_to(0.0, 0.0)
            .line_to(10.0, 0.0)
            .line_to(0.0, 10.0)
            .close();
        assert!(matches!(BoxMask::path(&path), BoxMask::Path(poly) if poly.len() >= 3));
    }
}
