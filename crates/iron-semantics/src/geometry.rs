//! Geometry shared by the core, the scene and the platforms: the layout
//! rectangle and the 2D affine transform with its polygon clipping (the core
//! re-exports them from here).

/// Rectangle in absolute screen coordinates with width and height.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LayoutRect {
    /// Left edge in absolute screen coordinates.
    pub x: f32,
    /// Top edge in absolute screen coordinates.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl LayoutRect {
    /// Creates a rectangle from its origin and size.
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns true when the point (`px`, `py`) lies inside the rectangle.
    pub fn contains_point(self, px: f32, py: f32) -> bool {
        !self.is_empty()
            && px >= self.x
            && px < self.x + self.width
            && py >= self.y
            && py < self.y + self.height
    }

    /// Returns true when the width or height is not positive.
    pub fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// Returns the overlapping area with `other`, or an empty rectangle when they do not overlap.
    pub fn intersect(self, other: LayoutRect) -> LayoutRect {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = (self.x + self.width).min(other.x + other.width);
        let y1 = (self.y + self.height).min(other.y + other.height);
        let w = (x1 - x0).max(0.0);
        let h = (y1 - y0).max(0.0);
        LayoutRect::new(x0, y0, w, h)
    }

    /// Shrinks the rectangle by `dx` on each side horizontally and `dy` on each side vertically.
    pub fn inset(self, dx: f32, dy: f32) -> LayoutRect {
        LayoutRect::new(
            self.x + dx,
            self.y + dy,
            (self.width - 2.0 * dx).max(0.0),
            (self.height - 2.0 * dy).max(0.0),
        )
    }

    /// Returns the rectangle as `[x, y, width, height]`.
    pub fn to_array(self) -> [f32; 4] {
        [self.x, self.y, self.width, self.height]
    }
    /// Disjoint visible rectangles after subtracting an axis-aligned occluder.
    pub fn subtract(self, cover: Self) -> Vec<Self> {
        let i = self.intersect(cover);
        if self.is_empty() {
            return Vec::new();
        }
        if i.is_empty() {
            return vec![self];
        }
        [
            Self::new(self.x, self.y, self.width, i.y - self.y),
            Self::new(
                self.x,
                i.y + i.height,
                self.width,
                self.y + self.height - i.y - i.height,
            ),
            Self::new(self.x, i.y, i.x - self.x, i.height),
            Self::new(
                i.x + i.width,
                i.y,
                self.x + self.width - i.x - i.width,
                i.height,
            ),
        ]
        .into_iter()
        .filter(|r| !r.is_empty())
        .collect()
    }
}

// Affine geometry in logical pixels, shared by painting and inverse hit testing.

#[derive(Debug, Clone, Copy, PartialEq)]
/// 2D affine transform stored as `[a, b, c, d, e, f]`, mapping `(x, y)` to `(a*x + c*y + e, b*x + d*y + f)`.
pub struct Affine2(pub [f32; 6]);
impl Default for Affine2 {
    fn default() -> Self {
        Self::IDENTITY
    }
}
impl Affine2 {
    /// Identity transform.
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    /// Translation by `x` and `y`.
    pub fn translation(x: f32, y: f32) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, x, y])
    }
    /// Scale by `x` and `y`.
    pub fn scale(x: f32, y: f32) -> Self {
        Self([x, 0.0, 0.0, y, 0.0, 0.0])
    }
    /// Rotation by `radians`.
    pub fn rotation(radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self([c, s, -s, c, 0.0, 0.0])
    }
    /// Applies the transform to the point `(x, y)`.
    pub fn point(self, x: f32, y: f32) -> [f32; 2] {
        let [a, b, c, d, tx, ty] = self.0;
        [a * x + c * y + tx, b * x + d * y + ty]
    }
    /// Apply self, then next (column vectors).
    pub fn then(self, next: Self) -> Self {
        let [a, b, c, d, x, y] = self.0;
        let [e, f, g, h, u, v] = next.0;
        Self([
            e * a + g * b,
            f * a + h * b,
            e * c + g * d,
            f * c + h * d,
            e * x + g * y + u,
            f * x + h * y + v,
        ])
    }
    /// Returns the inverse transform, or None when it is not invertible.
    pub fn inverse(self) -> Option<Self> {
        let [a, b, c, d, x, y] = self.0;
        let det = a * d - b * c;
        if !self.0.iter().all(|v| v.is_finite()) || !det.is_finite() || det.abs() < 1e-8 {
            return None;
        }
        let inv = Self([
            d / det,
            -b / det,
            -c / det,
            a / det,
            (c * y - d * x) / det,
            (b * x - a * y) / det,
        ]);
        inv.0.iter().all(|v| v.is_finite()).then_some(inv)
    }
    /// Returns this transform applied around the point `(x, y)`.
    pub fn around(self, x: f32, y: f32) -> Self {
        Self::translation(-x, -y)
            .then(self)
            .then(Self::translation(x, y))
    }
    /// Largest singular value; rotation/reflection do not change raster density.
    pub fn max_scale(self) -> f32 {
        let [a, b, c, d, _, _] = self.0.map(f64::from);
        let x = a * a + b * b;
        let z = c * c + d * d;
        let y = a * c + b * d;
        ((x + z + (x - z).hypot(2.0 * y)) * 0.5).sqrt() as f32
    }
    /// Returns the bounding rectangle of `r` after the transform.
    pub fn bounds(self, r: LayoutRect) -> LayoutRect {
        let corners = [
            self.point(r.x, r.y),
            self.point(r.x + r.width, r.y),
            self.point(r.x, r.y + r.height),
            self.point(r.x + r.width, r.y + r.height),
        ];
        let minx = corners.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let miny = corners.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        let maxx = corners
            .iter()
            .map(|p| p[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let maxy = corners
            .iter()
            .map(|p| p[1])
            .fold(f32::NEG_INFINITY, f32::max);
        LayoutRect::new(minx, miny, maxx - minx, maxy - miny)
    }
}

/// A clip in the coordinate system preceding a transform. Keeps rotated clips
/// exact; axis-aligned bounding boxes alone would accept invisible corners.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransformClip {
    /// Rectangle of the clip, in the coordinate system before the transform.
    pub rect: LayoutRect,
    /// Transform that maps the clip rectangle to the current space.
    pub transform: Affine2,
}
impl TransformClip {
    /// Returns true when `(x, y)` lies inside the clip, respecting rotation.
    pub fn contains(self, x: f32, y: f32) -> bool {
        self.transform.inverse().is_some_and(|m| {
            let p = m.point(x, y);
            self.rect.contains_point(p[0], p[1])
        })
    }
}

/// Returns the four corners of `rect` transformed by `matrix`.
pub fn rect_polygon(rect: LayoutRect, matrix: Affine2) -> Vec<[f32; 2]> {
    if rect.is_empty() || matrix.inverse().is_none() {
        return Vec::new();
    }
    vec![
        matrix.point(rect.x, rect.y),
        matrix.point(rect.x + rect.width, rect.y),
        matrix.point(rect.x + rect.width, rect.y + rect.height),
        matrix.point(rect.x, rect.y + rect.height),
    ]
}
fn area(poly: &[[f32; 2]]) -> f32 {
    poly.iter()
        .zip(poly.iter().cycle().skip(1))
        .take(poly.len())
        .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
        .sum::<f32>()
        * 0.5
}
fn half_plane(
    poly: &[[f32; 2]],
    a: [f32; 2],
    b: [f32; 2],
    sign: f32,
    inside: bool,
) -> Vec<[f32; 2]> {
    let side = |p: [f32; 2]| ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) * sign;
    let keep = |d: f32| if inside { d >= 0.0 } else { d <= 0.0 };
    let mut out = Vec::new();
    for (&p, &q) in poly
        .iter()
        .zip(poly.iter().cycle().skip(1))
        .take(poly.len())
    {
        let dp = side(p);
        let dq = side(q);
        if keep(dp) {
            out.push(p);
        }
        if keep(dp) != keep(dq) {
            let t = dp / (dp - dq);
            out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    if area(&out).abs() < 1e-4 {
        out.clear();
    }
    out
}
/// Intersects two convex polygons, returning the overlap.
pub fn intersect_polygon(subject: &[[f32; 2]], clip: &[[f32; 2]]) -> Vec<[f32; 2]> {
    if clip.len() < 3 {
        return Vec::new();
    }
    let sign = area(clip).signum();
    let mut out = subject.to_vec();
    for (&a, &b) in clip
        .iter()
        .zip(clip.iter().cycle().skip(1))
        .take(clip.len())
    {
        out = half_plane(&out, a, b, sign, true);
        if out.is_empty() {
            break;
        }
    }
    out
}
/// Subtracts `clip` from `subject`, returning the remaining pieces.
pub fn subtract_polygon(subject: &[[f32; 2]], clip: &[[f32; 2]]) -> Vec<Vec<[f32; 2]>> {
    if clip.len() < 3 {
        return vec![subject.to_vec()];
    }
    let sign = area(clip).signum();
    let mut rest = subject.to_vec();
    let mut out = Vec::new();
    for (&a, &b) in clip
        .iter()
        .zip(clip.iter().cycle().skip(1))
        .take(clip.len())
    {
        let outside = half_plane(&rest, a, b, sign, false);
        if !outside.is_empty() {
            out.push(outside);
        }
        rest = half_plane(&rest, a, b, sign, true);
        if rest.is_empty() {
            break;
        }
    }
    out
}
/// One bounded strip for each inward half-plane. Their intersection is the
/// convex polygon; projections derive finite extents without huge sentinels.
pub fn polygon_clips(poly: &[[f32; 2]]) -> Vec<TransformClip> {
    if poly.len() < 3 {
        return Vec::new();
    }
    let sign = area(poly).signum();
    let mut out = Vec::new();
    for (&a, &b) in poly
        .iter()
        .zip(poly.iter().cycle().skip(1))
        .take(poly.len())
    {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let length = dx.hypot(dy);
        if length < 1e-5 {
            continue;
        }
        let x = [dx / length, dy / length];
        let y = [-x[1] * sign, x[0] * sign];
        let project = |p: &[f32; 2]| {
            [
                (p[0] - a[0]) * x[0] + (p[1] - a[1]) * x[1],
                (p[0] - a[0]) * y[0] + (p[1] - a[1]) * y[1],
            ]
        };
        let points: Vec<_> = poly.iter().map(project).collect();
        let minx = points.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min) - 1.0;
        let maxx = points
            .iter()
            .map(|p| p[0])
            .fold(f32::NEG_INFINITY, f32::max)
            + 1.0;
        let maxy = points.iter().map(|p| p[1]).fold(0.0, f32::max) + 1.0;
        out.push(TransformClip {
            rect: LayoutRect::new(minx, 0.0, maxx - minx, maxy),
            transform: Affine2([x[0], x[1], y[0], y[1], a[0], a[1]]),
        });
    }
    out
}

// Animation of rectangles and transforms (moved with the types from the core).
use md3_design::motion::Interpolate;

impl Interpolate for LayoutRect {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        Self {
            x: self.x.interpolate(&to.x, t),
            y: self.y.interpolate(&to.y, t),
            width: self.width.interpolate(&to.width, t).max(0.0),
            height: self.height.interpolate(&to.height, t).max(0.0),
        }
    }
}

/// Rotation, scale and shear of an affine matrix: `[angle, scale_x, shear, scale_y]`.
fn decompose(matrix: Affine2) -> Option<[f32; 4]> {
    let [a, b, c, d, _, _] = matrix.0;
    let scale_x = a.hypot(b);
    if scale_x < 1e-6 || !scale_x.is_finite() {
        return None;
    }
    let angle = b.atan2(a);
    let (sin, cos) = angle.sin_cos();
    Some([angle, scale_x, c * cos + d * sin, d * cos - c * sin])
}

impl Interpolate for Affine2 {
    /// Blends translation, rotation (the short way), scale and shear apart, so a
    /// rotation stays a rotation. A matrix without a rotation to read blends by
    /// component.
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        let (Some(start), Some(end)) = (decompose(*self), decompose(*to)) else {
            return Self(self.0.interpolate(&to.0, t));
        };
        let [start_angle, start_rest @ ..] = start;
        let [end_angle, end_rest @ ..] = end;
        let turn = std::f32::consts::TAU;
        let delta = (end_angle - start_angle + turn * 0.5).rem_euclid(turn) - turn * 0.5;
        let (sin, cos) = (start_angle + delta * t).sin_cos();
        let [scale_x, shear, scale_y] = start_rest.interpolate(&end_rest, t);
        let [_, _, _, _, tx, ty] = self.0;
        let [_, _, _, _, to_x, to_y] = to.0;
        Self([
            cos * scale_x,
            sin * scale_x,
            cos * shear - sin * scale_y,
            sin * shear + cos * scale_y,
            tx.interpolate(&to_x, t),
            ty.interpolate(&to_y, t),
        ])
    }
}
