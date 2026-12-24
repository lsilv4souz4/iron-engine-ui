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

/// Transform of the plane seen in perspective: the rows of a 3x3 matrix.
/// `(x, y)` goes to `(X / W, Y / W)`, with `[X, Y, W] = matrix * [x, y, 1]`.
/// Points with `W <= 0` are behind the viewer and have no place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projective2(pub [[f32; 3]; 3]);
impl Default for Projective2 {
    fn default() -> Self {
        Affine2::IDENTITY.into()
    }
}
impl From<Affine2> for Projective2 {
    fn from(Affine2([a, b, c, d, x, y]): Affine2) -> Self {
        Self([[a, c, x], [b, d, y], [0.0, 0.0, 1.0]])
    }
}
impl Projective2 {
    /// Where `(x, y)` goes; `None` behind the viewer.
    pub fn point(self, x: f32, y: f32) -> Option<[f32; 2]> {
        let [px, py, w] = self.0.map(|[a, b, c]| a * x + b * y + c);
        (w > 1e-6).then(|| [px / w, py / w])
    }
    /// Apply self, then next.
    pub fn then(self, next: impl Into<Self>) -> Self {
        let [[ax, bx, cx], [ay, by, cy], [aw, bw, cw]] = self.0;
        Self(next.into().0.map(|[a, b, c]| {
            [
                a * ax + b * ay + c * aw,
                a * bx + b * by + c * bw,
                a * cx + b * cy + c * cw,
            ]
        }))
    }
    /// The inverse, or `None` when the plane is seen edge-on.
    pub fn inverse(self) -> Option<Self> {
        let [[a, b, c], [d, e, f], [g, h, i]] = self.0.map(|row| row.map(f64::from));
        let (p, q, r) = (e * i - f * h, f * g - d * i, d * h - e * g);
        let det = a * p + b * q + c * r;
        if !det.is_finite() || det.abs() < 1e-8 {
            return None;
        }
        let rows = [
            [p, c * h - b * i, b * f - c * e],
            [q, a * i - c * g, c * d - a * f],
            [r, b * g - a * h, a * e - b * d],
        ]
        .map(|row| row.map(|v| (v / det) as f32));
        rows.iter()
            .flatten()
            .all(|v| v.is_finite())
            .then_some(Self(rows))
    }
    /// The same transform without perspective, when it has none.
    pub fn affine(self) -> Option<Affine2> {
        let [[a, c, x], [b, d, y], w] = self.0;
        (w == [0.0, 0.0, 1.0]).then_some(Affine2([a, b, c, d, x, y]))
    }
    /// The affine transform closest to this one around the middle of `rect`
    /// (the transform itself when it has no perspective).
    pub fn affine_near(self, rect: LayoutRect) -> Affine2 {
        if let Some(exact) = self.affine() {
            return exact;
        }
        let (x, y) = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
        let Some([u, v]) = self.point(x, y) else {
            return Affine2::scale(0.0, 0.0);
        };
        let [[a, b, _], [d, e, _], [g, h, i]] = self.0;
        let w = g * x + h * y + i;
        let [a, b, d, e] = [a - u * g, b - u * h, d - v * g, e - v * h].map(|k| k / w);
        Affine2([a, d, b, e, u - a * x - b * y, v - d * x - e * y])
    }
    /// The corners of `rect` in their new place, clockwise from the top left;
    /// `None` when one of them is behind the viewer.
    pub fn corners(self, rect: LayoutRect) -> Option<[[f32; 2]; 4]> {
        let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
        Some([
            self.point(rect.x, rect.y)?,
            self.point(right, rect.y)?,
            self.point(right, bottom)?,
            self.point(rect.x, bottom)?,
        ])
    }
    /// The bounding rectangle of `rect` in its new place.
    pub fn bounds(self, rect: LayoutRect) -> Option<LayoutRect> {
        let [first, rest @ ..] = self.corners(rect)?;
        let (mut low, mut high) = (first, first);
        for [x, y] in rest {
            low = [low[0].min(x), low[1].min(y)];
            high = [high[0].max(x), high[1].max(y)];
        }
        Some(LayoutRect::new(
            low[0],
            low[1],
            high[0] - low[0],
            high[1] - low[1],
        ))
    }
}

/// A component turned in space around its own axes, seen in perspective.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tilt {
    /// Turn around the horizontal axis, radians: positive moves the top edge
    /// away from the viewer.
    pub x: f32,
    /// Turn around the vertical axis, radians: positive moves the right edge
    /// away from the viewer.
    pub y: f32,
    /// Distance of the viewer, dp: the smaller, the stronger the perspective.
    pub distance: f32,
}
impl Default for Tilt {
    fn default() -> Self {
        Self::NONE
    }
}
impl Tilt {
    /// Facing the viewer.
    pub const NONE: Self = Self {
        x: 0.0,
        y: 0.0,
        distance: 800.0,
    };
    /// Turned by `x` and `y` radians, seen from 800 dp.
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y, ..Self::NONE }
    }
    /// Seen from `distance` dp.
    #[must_use]
    pub fn with_distance(mut self, distance: f32) -> Self {
        self.distance = distance;
        self
    }
    /// Not turned at all.
    pub fn is_flat(self) -> bool {
        self.x == 0.0 && self.y == 0.0
    }
    /// The transform of `rect` turned around the point at the fraction
    /// `pivot` of it; `None` when it faces the viewer. Seen edge-on (or with
    /// numbers that are not finite) it has no inverse: there is nothing to
    /// draw or touch. The viewer is kept outside of what turns.
    pub fn projection(self, rect: LayoutRect, pivot: [f32; 2]) -> Option<Projective2> {
        if self.is_flat() {
            return None;
        }
        let ((sx, cx), (sy, cy)) = (self.x.sin_cos(), self.y.sin_cos());
        let facing = (cx * cy).abs();
        if !facing.is_finite() || facing < 2e-3 {
            return Some(Projective2([[0.0; 3]; 3]));
        }
        let near = rect.width.hypot(rect.height) * 1.25;
        let far = if self.distance.is_finite() {
            self.distance.max(near).max(1.0)
        } else {
            f32::MAX
        };
        let turned = Projective2([
            [cy, sx * sy, 0.0],
            [0.0, cx, 0.0],
            [sy / far, -sx * cy / far, 1.0],
        ]);
        let (x, y) = (
            rect.x + rect.width * pivot[0],
            rect.y + rect.height * pivot[1],
        );
        Some(
            Projective2::from(Affine2::translation(-x, -y))
                .then(turned)
                .then(Affine2::translation(x, y)),
        )
    }
}

/// A clip in the coordinate system preceding a transform. Keeps rotated clips
/// exact; axis-aligned bounding boxes alone would accept invisible corners.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransformClip<M = Affine2> {
    /// Rectangle of the clip, in the coordinate system before the transform.
    pub rect: LayoutRect,
    /// Transform that maps the clip rectangle to the current space.
    pub transform: M,
}
impl<M: Into<Projective2>> TransformClip<M> {
    /// Returns true when `(x, y)` lies inside the clip, respecting rotation.
    pub fn contains(self, x: f32, y: f32) -> bool {
        self.transform
            .into()
            .inverse()
            .and_then(|m| m.point(x, y))
            .is_some_and(|[x, y]| self.rect.contains_point(x, y))
    }
}

/// Returns the four corners of `rect` transformed by `matrix`; nothing when
/// it cannot be seen.
pub fn rect_polygon(rect: LayoutRect, matrix: impl Into<Projective2>) -> Vec<[f32; 2]> {
    let matrix = matrix.into();
    if rect.is_empty() || matrix.inverse().is_none() {
        return Vec::new();
    }
    matrix.corners(rect).map(Vec::from).unwrap_or_default()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn close(got: impl AsRef<[f32]>, want: impl AsRef<[f32]>) {
        let (got, want) = (got.as_ref(), want.as_ref());
        assert_eq!(got.len(), want.len(), "{got:?} is not {want:?}");
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 2e-3, "{got:?} is not {want:?}");
        }
    }
    fn close_points(got: &[[f32; 2]], want: &[[f32; 2]]) {
        close(got.as_flattened(), want.as_flattened());
    }
    fn close_rect(got: LayoutRect, want: [f32; 4]) {
        close(got.to_array(), want);
    }
    fn rect(x: f32, y: f32, width: f32, height: f32) -> LayoutRect {
        LayoutRect::new(x, y, width, height)
    }
    /// The axis-aligned box as a polygon, clockwise on screen.
    fn block(x0: f32, y0: f32, x1: f32, y1: f32) -> [[f32; 2]; 4] {
        [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    const SKEWED: Affine2 = Affine2([3.0, 1.0, 4.0, 2.0, 5.0, 6.0]);
    /// Perspective with every term in use; the depth at (100, 50) is 4.
    const DEEP: Projective2 =
        Projective2([[2.0, 2.0, 200.0], [1.0, 5.0, -50.0], [0.01, 0.04, 1.0]]);

    #[test]
    fn a_rectangle_contains_its_top_left_edges_but_not_the_bottom_right_ones() {
        let r = rect(10.0, 20.0, 30.0, 5.0);
        assert!(r.contains_point(10.0, 20.0));
        assert!(r.contains_point(39.5, 24.5));
        for (x, y) in [(40.0, 22.0), (15.0, 25.0), (9.5, 22.0), (15.0, 19.5)] {
            assert!(!r.contains_point(x, y), "({x}, {y})");
        }
    }

    #[test]
    fn a_rectangle_without_width_or_height_is_empty_and_contains_nothing() {
        for r in [
            rect(1.0, 2.0, 0.0, 5.0),
            rect(1.0, 2.0, 5.0, 0.0),
            rect(1.0, 2.0, -3.0, 5.0),
            rect(1.0, 2.0, 5.0, -3.0),
        ] {
            assert!(r.is_empty(), "{r:?}");
            assert!(!r.contains_point(1.0, 2.0), "{r:?}");
        }
        assert!(!rect(0.0, 0.0, 0.5, 0.5).is_empty());
    }

    #[test]
    fn the_intersection_keeps_only_the_shared_area() {
        let r = rect(1.0, 2.0, 10.0, 20.0);
        assert_eq!(
            r.intersect(rect(4.0, 6.0, 30.0, 3.0)),
            rect(4.0, 6.0, 7.0, 3.0)
        );
        assert_eq!(
            r.intersect(rect(-4.0, 6.0, 8.0, 90.0)),
            rect(1.0, 6.0, 3.0, 16.0)
        );
        let apart = r.intersect(rect(15.0, 30.0, 4.0, 4.0));
        assert_eq!((apart.width, apart.height), (0.0, 0.0));
    }

    #[test]
    fn an_inset_moves_every_side_in_and_stops_at_zero() {
        let r = rect(10.0, 20.0, 100.0, 60.0);
        assert_eq!(r.inset(3.0, 7.0), rect(13.0, 27.0, 94.0, 46.0));
        assert_eq!(r.inset(-5.0, -1.0), rect(5.0, 19.0, 110.0, 62.0));
        assert_eq!(r.inset(60.0, 40.0), rect(70.0, 60.0, 0.0, 0.0));
    }

    #[test]
    fn subtracting_a_cover_leaves_the_four_strips_around_it() {
        let r = rect(10.0, 20.0, 100.0, 60.0);
        assert_eq!(
            r.subtract(rect(30.0, 35.0, 40.0, 15.0)),
            vec![
                rect(10.0, 20.0, 100.0, 15.0),
                rect(10.0, 50.0, 100.0, 30.0),
                rect(10.0, 35.0, 20.0, 15.0),
                rect(70.0, 35.0, 40.0, 15.0),
            ]
        );
        assert_eq!(r.subtract(rect(200.0, 0.0, 5.0, 5.0)), vec![r]);
        assert_eq!(r.subtract(rect(0.0, 0.0, 500.0, 500.0)), vec![]);
        assert_eq!(rect(0.0, 0.0, 0.0, 4.0).subtract(r), vec![]);
    }

    #[test]
    fn an_affine_transform_maps_a_point_by_columns() {
        let m = Affine2([2.0, 3.0, 5.0, 7.0, 11.0, 13.0]);
        assert_eq!(m.point(1.0, 10.0), [63.0, 86.0]);
        assert_eq!(Affine2::default().point(4.0, 9.0), [4.0, 9.0]);
        assert_eq!(Affine2::translation(3.0, -2.0).point(4.0, 9.0), [7.0, 7.0]);
        assert_eq!(Affine2::scale(3.0, -2.0).point(4.0, 9.0), [12.0, -18.0]);
        // A quarter turn takes the x axis to the y axis (down on screen).
        let quarter = Affine2::rotation(std::f32::consts::FRAC_PI_2);
        close(quarter.point(4.0, 9.0), [-9.0, 4.0]);
    }

    #[test]
    fn then_applies_the_first_transform_before_the_second() {
        let first = Affine2([2.0, 3.0, 5.0, 7.0, 11.0, 13.0]);
        let second = Affine2([17.0, 19.0, 23.0, 29.0, 31.0, 37.0]);
        assert_eq!(
            first.then(second),
            Affine2([103.0, 125.0, 246.0, 298.0, 517.0, 623.0])
        );
    }

    #[test]
    fn the_affine_inverse_undoes_the_transform() {
        let inverse = SKEWED.inverse();
        assert_eq!(inverse, Some(Affine2([1.0, -0.5, -2.0, 1.5, 7.0, -6.5])));
        // Small on purpose: the determinant is 1e-6, still invertible.
        assert!(Affine2::scale(1e-3, 1e-3).inverse().is_some());
    }

    #[test]
    fn a_flattened_or_unbounded_affine_transform_has_no_inverse() {
        for m in [
            Affine2([2.0, 4.0, 1.0, 2.0, 0.0, 0.0]),
            Affine2::scale(1e-5, 1e-5),
            Affine2::translation(f32::NAN, 0.0),
            Affine2::translation(0.0, f32::INFINITY),
            // The determinant overflows.
            Affine2::scale(1e30, 1e30),
            // The inverse translation overflows.
            Affine2([1e-3, 0.0, 0.0, 1e-3, 3e38, 0.0]),
        ] {
            assert_eq!(m.inverse(), None, "{m:?}");
        }
    }

    #[test]
    fn a_transform_around_a_point_leaves_that_point_in_place() {
        let m = Affine2::scale(2.0, 3.0).around(10.0, 20.0);
        assert_eq!(m, Affine2([2.0, 0.0, 0.0, 3.0, -10.0, -40.0]));
        assert_eq!(m.point(10.0, 20.0), [10.0, 20.0]);
    }

    #[test]
    fn the_largest_scale_is_the_longest_stretch_in_any_direction() {
        let scale = |m: [f32; 6]| Affine2(m).max_scale();
        // sqrt(45): the squared lengths are 9 and 41, their product 12.
        close([scale([3.0, 0.0, 4.0, 5.0, 90.0, 80.0])], [6.7082]);
        close([scale([1.0, 2.0, 3.0, 4.0, 0.0, 0.0])], [5.46499]);
        close([scale([-2.0, 0.0, 0.0, 7.0, 0.0, 0.0])], [7.0]);
        let turned = Affine2::scale(3.0, 3.0).then(Affine2::rotation(0.7));
        close([turned.max_scale()], [3.0]);
    }

    #[test]
    fn affine_bounds_enclose_the_four_moved_corners() {
        let quarter_turn = Affine2([0.0, 1.0, -1.0, 0.0, 5.0, 7.0]);
        assert_eq!(
            quarter_turn.bounds(rect(1.0, 2.0, 3.0, 4.0)),
            rect(-1.0, 8.0, 4.0, 3.0)
        );
        let lean_x = Affine2([1.0, 0.0, 0.5, 1.0, 0.0, 0.0]);
        assert_eq!(
            lean_x.bounds(rect(2.0, 4.0, 10.0, 6.0)),
            rect(4.0, 4.0, 13.0, 6.0)
        );
        let lean_y = Affine2([1.0, 2.0, 0.0, 1.0, 0.0, 0.0]);
        assert_eq!(
            lean_y.bounds(rect(2.0, 4.0, 10.0, 6.0)),
            rect(2.0, 8.0, 10.0, 26.0)
        );
        // Each corner is the outermost one of some lean.
        let lean_back = Affine2([-1.0, -2.0, 0.5, 1.0, 0.0, 0.0]);
        assert_eq!(
            lean_back.bounds(rect(2.0, 4.0, 10.0, 6.0)),
            rect(-10.0, -20.0, 13.0, 26.0)
        );
    }

    #[test]
    fn a_projection_divides_by_the_depth_of_the_point() {
        let m = Projective2([[2.0, 3.0, 5.0], [7.0, 11.0, 14.0], [0.5, 0.25, 1.0]]);
        // Depth 3.
        assert_eq!(m.point(2.0, 4.0), Some([7.0, 24.0]));
        // On the viewer's plane and behind it there is no place.
        assert_eq!(m.point(-2.0, 0.0), None);
        assert_eq!(m.point(-4.0, 0.0), None);
        assert_eq!(Projective2::default().point(4.0, 9.0), Some([4.0, 9.0]));
    }

    #[test]
    fn projections_apply_in_the_order_they_are_chained() {
        let first = Projective2([[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 10.0]]);
        let second = Projective2([[2.0, 3.0, 5.0], [7.0, 11.0, 13.0], [17.0, 19.0, 23.0]]);
        assert_eq!(
            first.then(second),
            Projective2([
                [49.0, 59.0, 74.0],
                [142.0, 173.0, 217.0],
                [254.0, 313.0, 395.0]
            ])
        );
    }

    #[test]
    fn the_projective_inverse_undoes_the_projection() {
        let m = Projective2([[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 10.0]]);
        let third = 1.0 / 3.0;
        let got = m.inverse().map(|m| m.0.concat()).unwrap_or_default();
        close(
            got,
            [
                -2.0 * third,
                -4.0 * third,
                1.0,
                -2.0 * third,
                11.0 * third,
                -2.0,
                1.0,
                -2.0,
                1.0,
            ],
        );
        let back = DEEP.inverse().and_then(|m| m.point(125.0, 75.0));
        close(back.unwrap_or_default(), [100.0, 50.0]);
    }

    #[test]
    fn a_plane_seen_edge_on_has_no_inverse() {
        let flat = Projective2([[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 0.0, 1.0]]);
        assert_eq!(flat.inverse(), None);
        let broken = Projective2([[f32::NAN, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        assert_eq!(broken.inverse(), None);
        // The inverse is too large for the numbers it is kept in.
        let huge = Projective2([[1e-3, 0.0, 3e38], [0.0, 1e-3, 0.0], [0.0, 0.0, 1.0]]);
        assert_eq!(huge.inverse(), None);
    }

    #[test]
    fn only_a_projection_without_perspective_reads_back_as_affine() {
        let m = Affine2([2.0, 3.0, 5.0, 7.0, 11.0, 13.0]);
        let projective = Projective2::from(m);
        assert_eq!(
            projective.0,
            [[2.0, 5.0, 11.0], [3.0, 7.0, 13.0], [0.0, 0.0, 1.0]]
        );
        assert_eq!(projective.affine(), Some(m));
        assert_eq!(projective.affine_near(rect(3.0, 4.0, 5.0, 6.0)), m);
        assert_eq!(DEEP.affine(), None);
    }

    #[test]
    fn the_nearest_affine_follows_the_projection_around_the_middle() {
        // The middle is (100, 50), which goes to (125, 75).
        let near = DEEP.affine_near(rect(80.0, 40.0, 40.0, 20.0));
        close(near.0, [0.1875, 0.0625, -0.75, 0.5, 143.75, 43.75]);
        close(near.point(100.0, 50.0), [125.0, 75.0]);
        // A middle behind the viewer shrinks to nothing.
        let behind = DEEP.affine_near(rect(-400.0, 0.0, 10.0, 10.0));
        assert_eq!(behind, Affine2::scale(0.0, 0.0));
    }

    #[test]
    fn projected_corners_run_clockwise_from_the_top_left() {
        let m = Projective2::from(Affine2([2.0, 0.0, 0.0, 3.0, 1.0, 5.0]));
        let r = rect(10.0, 20.0, 4.0, 6.0);
        assert_eq!(
            m.corners(r),
            Some([[21.0, 65.0], [29.0, 65.0], [29.0, 83.0], [21.0, 83.0]])
        );
        assert_eq!(m.bounds(r), Some(rect(21.0, 65.0, 8.0, 18.0)));
        assert_eq!(rect_polygon(r, m), m.corners(r).unwrap_or_default());
    }

    #[test]
    fn projected_bounds_enclose_the_moved_corners_or_do_not_exist() {
        // The right edge is twice as deep as the left one.
        let m = Projective2([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.01, 0.0, 1.0]]);
        let bounds = m.bounds(rect(0.0, 10.0, 100.0, 20.0));
        close_rect(bounds.unwrap_or_default(), [0.0, 5.0, 50.0, 25.0]);
        // The left edge is behind the viewer.
        let crossing = rect(-150.0, 0.0, 200.0, 10.0);
        assert_eq!(m.corners(crossing), None);
        assert_eq!(m.bounds(crossing), None);
        assert_eq!(rect_polygon(crossing, m), Vec::<[f32; 2]>::new());
    }

    #[test]
    fn nothing_is_left_of_an_empty_rectangle_or_a_flat_transform() {
        let none = Vec::<[f32; 2]>::new();
        assert_eq!(
            rect_polygon(rect(1.0, 1.0, 0.0, 5.0), Affine2::IDENTITY),
            none
        );
        assert_eq!(
            rect_polygon(rect(1.0, 1.0, 5.0, 5.0), Affine2::scale(1.0, 0.0)),
            none
        );
    }

    #[test]
    fn a_component_that_faces_the_viewer_has_no_projection() {
        assert_eq!(Tilt::default(), Tilt::new(0.0, 0.0));
        assert_eq!(Tilt::NONE.distance, 800.0);
        assert!(Tilt::NONE.is_flat());
        assert!(!Tilt::new(0.1, 0.0).is_flat());
        assert!(!Tilt::new(0.0, 0.1).is_flat());
        let r = rect(0.0, 0.0, 10.0, 10.0);
        assert_eq!(Tilt::NONE.projection(r, [0.5, 0.5]), None);
    }

    #[test]
    fn a_tilt_shrinks_the_side_that_turns_away() {
        let r = rect(100.0, 50.0, 200.0, 100.0);
        let degrees = |x: f32, y: f32| {
            Tilt::new(x.to_radians(), y.to_radians())
                .with_distance(1000.0)
                .projection(r, [0.5, 0.5])
                .unwrap_or_default()
        };
        let at = |m: Projective2, x, y| m.point(x, y).unwrap_or_default();
        // Around the vertical axis: the right edge goes away.
        let sideways = degrees(0.0, 60.0);
        close(at(sideways, 200.0, 100.0), [200.0, 100.0]);
        close(at(sideways, 300.0, 50.0), [246.0151, 53.9849]);
        close(at(sideways, 100.0, 50.0), [145.2594, 45.2594]);
        // Around the horizontal axis: the top edge goes away.
        let back = degrees(30.0, 0.0);
        close(at(back, 300.0, 50.0), [297.561, 57.7548]);
        // Both at once.
        close(at(degrees(30.0, 60.0), 300.0, 150.0), [266.7074, 140.3139]);
    }

    #[test]
    fn a_tilt_turns_around_its_pivot() {
        let r = rect(100.0, 50.0, 200.0, 100.0);
        let m = Tilt::new(0.4, 0.9)
            .projection(r, [0.25, 0.8])
            .unwrap_or_default();
        close(m.point(150.0, 130.0).unwrap_or_default(), [150.0, 130.0]);
    }

    #[test]
    fn the_viewer_of_a_tilt_stays_outside_of_what_turns() {
        let r = rect(0.0, 0.0, 30.0, 40.0);
        let right_edge = |distance: f32| {
            Tilt::new(0.0, 60f32.to_radians())
                .with_distance(distance)
                .projection(r, [0.0, 0.0])
                .and_then(|m| m.point(30.0, 0.0))
                .unwrap_or_default()
        };
        // Too close: moved back to 1.25 times the diagonal, 62.5.
        close(right_edge(1.0), [10.5955, 0.0]);
        // Endlessly far: no perspective, only the turn.
        close(right_edge(f32::INFINITY), [15.0, 0.0]);
    }

    #[test]
    fn a_tilt_seen_edge_on_leaves_nothing_to_draw() {
        let r = rect(0.0, 0.0, 30.0, 40.0);
        for tilt in [
            Tilt::new(90f32.to_radians(), 0.0),
            Tilt::new(0.0, 90f32.to_radians()),
            Tilt::new(f32::NAN, 0.5),
        ] {
            let m = tilt.projection(r, [0.5, 0.5]);
            assert_eq!(m, Some(Projective2([[0.0; 3]; 3])), "{tilt:?}");
        }
        // Half a degree before the edge there is still something to see.
        let almost = Tilt::new(0.0, 89.5f32.to_radians()).projection(r, [0.5, 0.5]);
        assert!(almost.is_some_and(|m| m.inverse().is_some()));
    }

    #[test]
    fn a_turned_clip_tests_the_point_in_its_own_space() {
        // A quarter turn: x from -4 to 0, y from 0 to 10.
        let clip = TransformClip {
            rect: rect(0.0, 0.0, 10.0, 4.0),
            transform: Affine2([0.0, 1.0, -1.0, 0.0, 0.0, 0.0]),
        };
        assert!(clip.contains(-2.0, 8.0));
        assert!(!clip.contains(8.0, 2.0));
        let flat = TransformClip {
            rect: rect(0.0, 0.0, 10.0, 4.0),
            transform: Affine2::scale(1.0, 0.0),
        };
        assert!(!flat.contains(1.0, 0.0));
    }

    #[test]
    fn the_area_of_a_polygon_is_signed_by_its_winding() {
        assert_eq!(area(&[[1.0, 2.0], [5.0, 2.0], [5.0, 5.0]]), 6.0);
        assert_eq!(area(&[[5.0, 5.0], [5.0, 2.0], [1.0, 2.0]]), -6.0);
        assert_eq!(area(&block(1.0, 2.0, 5.0, 9.0)), 28.0);
    }

    #[test]
    fn a_half_plane_cuts_the_polygon_along_the_line() {
        let poly = block(2.0, 1.0, 8.0, 5.0);
        let (a, b) = ([4.0, 0.0], [4.0, 10.0]);
        let left = [[2.0, 1.0], [4.0, 1.0], [4.0, 5.0], [2.0, 5.0]];
        let right = [[4.0, 1.0], [8.0, 1.0], [8.0, 5.0], [4.0, 5.0]];
        close_points(&half_plane(&poly, a, b, 1.0, true), &left);
        close_points(&half_plane(&poly, a, b, 1.0, false), &right);
        // The other winding swaps the sides.
        close_points(&half_plane(&poly, a, b, -1.0, true), &right);
        close_points(&half_plane(&poly, a, b, -1.0, false), &left);
    }

    #[test]
    fn a_slanted_half_plane_cuts_where_the_line_crosses_the_sides() {
        // The line y = 2x + 1; below it on screen is inside.
        let poly = block(0.0, 0.0, 6.0, 11.0);
        close_points(
            &half_plane(&poly, [1.0, 3.0], [3.0, 7.0], 1.0, true),
            &[[5.0, 11.0], [0.0, 11.0], [0.0, 1.0]],
        );
    }

    #[test]
    fn a_half_plane_that_only_touches_an_edge_keeps_nothing() {
        let poly = block(2.0, 1.0, 8.0, 5.0);
        let (a, b) = ([2.0, 0.0], [2.0, 10.0]);
        assert_eq!(half_plane(&poly, a, b, 1.0, true), Vec::<[f32; 2]>::new());
        close_points(&half_plane(&poly, a, b, 1.0, false), &poly);
    }

    #[test]
    fn two_polygons_intersect_whatever_the_winding_of_the_clip() {
        let subject = block(0.0, 0.0, 10.0, 6.0);
        let mut clip = block(4.0, 2.0, 14.0, 9.0);
        for _ in 0..2 {
            let shared = intersect_polygon(&subject, &clip);
            assert_eq!(shared.len(), 4, "{shared:?}");
            for corner in block(4.0, 2.0, 10.0, 6.0) {
                assert!(shared.contains(&corner), "{corner:?} not in {shared:?}");
            }
            clip.reverse();
        }
        let none = Vec::<[f32; 2]>::new();
        assert_eq!(
            intersect_polygon(&subject, &block(20.0, 0.0, 30.0, 6.0)),
            none
        );
        assert_eq!(intersect_polygon(&subject, &clip[..2]), none);
        // A triangle is already a clip: half of the box is left.
        let half = intersect_polygon(&subject, &[[0.0, 0.0], [10.0, 0.0], [10.0, 6.0]]);
        close([area(&half)], [30.0]);
    }

    #[test]
    fn subtracting_a_polygon_leaves_disjoint_pieces_outside_it() {
        let subject = block(0.0, 0.0, 10.0, 6.0);
        let mut clip = block(4.0, 2.0, 14.0, 9.0);
        let pieces = subtract_polygon(&subject, &clip);
        // Above the clip, then left of it.
        assert_eq!(pieces.len(), 2);
        close([area(&pieces[0]), area(&pieces[1])], [20.0, 16.0]);
        clip.reverse();
        let pieces = subtract_polygon(&subject, &clip);
        close([pieces.iter().map(|p| area(p)).sum::<f32>()], [36.0]);
        for piece in &pieces {
            assert!(intersect_polygon(piece, &clip).is_empty(), "{piece:?}");
        }
    }

    #[test]
    fn subtracting_everything_or_nothing_is_exact() {
        let subject = block(0.0, 0.0, 10.0, 6.0);
        let whole = vec![subject.to_vec()];
        assert_eq!(subtract_polygon(&subject, &subject[..2]), whole);
        let around = block(-1.0, -1.0, 11.0, 7.0);
        assert!(subtract_polygon(&subject, &around).is_empty());
        let apart = subtract_polygon(&subject, &block(20.0, 0.0, 30.0, 6.0));
        close([apart.iter().map(|p| area(p)).sum::<f32>()], [60.0]);
        // A triangle takes its own half away.
        let half = subtract_polygon(&subject, &[[0.0, 0.0], [10.0, 0.0], [10.0, 6.0]]);
        close([half.iter().map(|p| area(p)).sum::<f32>()], [30.0]);
    }

    #[test]
    fn each_side_of_a_polygon_gives_one_strip_that_reaches_across_it() {
        let clips = polygon_clips(&[[0.0, 0.0], [8.0, 0.0], [0.0, 6.0]]);
        let want: [([f32; 4], [f32; 6]); 3] = [
            ([-1.0, 0.0, 10.0, 7.0], [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
            ([-1.0, 0.0, 12.0, 5.8], [-0.8, 0.6, -0.6, -0.8, 8.0, 0.0]),
            ([-1.0, 0.0, 8.0, 9.0], [0.0, -1.0, 1.0, 0.0, 0.0, 6.0]),
        ];
        assert_eq!(clips.len(), 3);
        for (clip, (rect, transform)) in clips.iter().zip(want) {
            close_rect(clip.rect, rect);
            close(clip.transform.0, transform);
        }
    }

    #[test]
    fn the_strips_of_a_polygon_meet_only_inside_it() {
        let mut poly = vec![[3.0, 2.0], [11.0, 2.0], [3.0, 8.0]];
        for _ in 0..2 {
            let clips = polygon_clips(&poly);
            let inside = |x, y| clips.iter().all(|c| c.contains(x, y));
            assert!(inside(4.0, 3.0) && inside(9.0, 3.0) && inside(3.5, 7.0));
            for (x, y) in [(10.0, 7.0), (2.5, 3.0), (4.0, 1.5), (11.5, 2.5)] {
                assert!(!inside(x, y), "({x}, {y})");
            }
            poly.reverse();
        }
    }

    #[test]
    fn a_repeated_corner_gives_no_strip() {
        let poly = [[0.0, 0.0], [8.0, 0.0], [8.0, 0.0], [0.0, 6.0]];
        assert_eq!(polygon_clips(&poly).len(), 3);
        assert_eq!(polygon_clips(&poly[..2]).len(), 0);
    }

    #[test]
    fn a_rectangle_blends_side_by_side_and_never_turns_inside_out() {
        let from = rect(0.0, 10.0, 100.0, 40.0);
        let to = rect(20.0, 50.0, 60.0, 0.0);
        close_rect(from.interpolate(&to, 0.25), [5.0, 20.0, 90.0, 30.0]);
        close_rect(from.interpolate(&to, 3.0), [60.0, 130.0, 0.0, 0.0]);
    }

    #[test]
    fn a_blended_rotation_stays_a_rotation_and_takes_the_short_way() {
        let turn = |degrees: f32| Affine2::rotation(degrees.to_radians());
        close(turn(0.0).interpolate(&turn(90.0), 0.5).0, turn(45.0).0);
        // Through 180 degrees, not back through 0.
        close(turn(170.0).interpolate(&turn(-160.0), 0.5).0, turn(185.0).0);
        close(turn(-160.0).interpolate(&turn(170.0), 0.5).0, turn(185.0).0);
        let moved =
            Affine2::translation(1.0, 2.0).interpolate(&Affine2::translation(5.0, 12.0), 0.25);
        close(moved.0, [1.0, 0.0, 0.0, 1.0, 2.0, 4.5]);
    }

    #[test]
    fn scale_and_shear_blend_apart_from_the_rotation() {
        // Scales 10 and 30 with shear 20, to scales 30 and 50 with shear 40 turned
        // by 90 degrees: half way is 20, 40 and 30 turned by 45.
        let from = Affine2([10.0, 0.0, 20.0, 30.0, 0.0, 0.0]);
        let to = Affine2([0.0, 30.0, -50.0, 40.0, 0.0, 0.0]);
        let half = from.interpolate(&to, 0.5);
        close(half.0, [14.1421, 14.1421, -7.0711, 49.4975, 0.0, 0.0]);
    }

    #[test]
    fn a_blend_starts_and_ends_on_the_given_transforms() {
        let from = Affine2([3.0, 4.0, -1.0, 7.0, 2.0, 9.0]);
        let to = Affine2([-6.0, 8.0, 5.0, 1.0, -4.0, 3.0]);
        close(from.interpolate(&to, 0.0).0, from.0);
        close(from.interpolate(&to, 1.0).0, to.0);
    }

    #[test]
    fn a_transform_without_a_direction_blends_number_by_number() {
        let nothing = Affine2::scale(0.0, 0.0);
        let to = Affine2([2.0, 6.0, -4.0, 8.0, 10.0, 0.0]);
        close(
            nothing.interpolate(&to, 0.5).0,
            [1.0, 3.0, -2.0, 4.0, 5.0, 0.0],
        );
        close(
            to.interpolate(&nothing, 0.25).0,
            [1.5, 4.5, -3.0, 6.0, 7.5, 0.0],
        );
    }
}
