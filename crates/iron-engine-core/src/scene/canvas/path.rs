//! 2D path (`Path2D`): flattened contours, curves and constructors.
#![allow(clippy::indexing_slicing)]

use super::*;

/// Path flattened into straight segments (arcs become polylines).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Path2D {
    pub(super) points: Vec<(f32, f32)>,
    /// Index of the first point of each contour.
    pub(super) starts: Vec<usize>,
    /// Contour closed by [`Path2D::close`] (applies to the stroke).
    pub(super) closed: Vec<bool>,
}

/// Maximum curve flattening error (dp).
const CURVE_TOLERANCE: f32 = 0.1;

fn curve_steps(v: f32) -> usize {
    if v.is_finite() {
        (v.ceil() as usize).clamp(1, 1024)
    } else {
        1
    }
}

impl Path2D {
    /// Creates an empty path.
    pub fn new() -> Self {
        Self::default()
    }

    /// The path of SVG path data (the `d` attribute), curves flattened.
    /// `None` when the data is malformed or too long for an icon.
    pub fn from_svg_data(data: &str) -> Option<Self> {
        use swash::zeno::{Command, PathData};
        if data.len() > 16_384 || swash::zeno::validate_svg(data).is_err() {
            return None;
        }
        let mut path = Self::new();
        for command in data.commands() {
            match command {
                Command::MoveTo(p) => path.move_to(p.x, p.y),
                Command::LineTo(p) => path.line_to(p.x, p.y),
                Command::QuadTo(c, p) => path.quad_to(c.x, c.y, p.x, p.y),
                Command::CurveTo(a, b, p) => path.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y),
                Command::Close => path.close(),
            };
        }
        Some(path)
    }

    /// Starts a new contour at `(x, y)`.
    pub fn move_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.starts.push(self.points.len());
        self.closed.push(false);
        self.points.push((x, y));
        self
    }

    /// Straight line to `(x, y)` (an implicit `move_to` if the path is empty).
    pub fn line_to(&mut self, x: f32, y: f32) -> &mut Self {
        if self.starts.is_empty() {
            self.starts.push(0);
            self.closed.push(false);
        }
        self.points.push((x, y));
        self
    }

    /// Quadratic curve from the current point to `(x, y)` with control
    /// `(cx, cy)`, flattened with error less than 0.1 dp.
    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) -> &mut Self {
        let Some(&(x0, y0)) = self.points.last() else {
            return self.move_to(x, y);
        };
        let dd = ((x0 - 2.0 * cx + x).powi(2) + (y0 - 2.0 * cy + y).powi(2)).sqrt();
        let n = curve_steps((dd / (8.0 * CURVE_TOLERANCE)).sqrt());
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let m = 1.0 - t;
            self.line_to(
                m * m * x0 + 2.0 * m * t * cx + t * t * x,
                m * m * y0 + 2.0 * m * t * cy + t * t * y,
            );
        }
        self
    }

    /// Cubic curve from the current point to `(x, y)` with controls
    /// `(c1x, c1y)` and `(c2x, c2y)`, flattened with error less than 0.1 dp.
    pub fn cubic_to(
        &mut self,
        c1x: f32,
        c1y: f32,
        c2x: f32,
        c2y: f32,
        x: f32,
        y: f32,
    ) -> &mut Self {
        let Some(&(x0, y0)) = self.points.last() else {
            return self.move_to(x, y);
        };
        let d1 = ((x0 - 2.0 * c1x + c2x).powi(2) + (y0 - 2.0 * c1y + c2y).powi(2)).sqrt();
        let d2 = ((c1x - 2.0 * c2x + x).powi(2) + (c1y - 2.0 * c2y + y).powi(2)).sqrt();
        let n = curve_steps((0.75 * d1.max(d2) / CURVE_TOLERANCE).sqrt());
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let m = 1.0 - t;
            let (a, b, c, d) = (m * m * m, 3.0 * m * m * t, 3.0 * m * t * t, t * t * t);
            self.line_to(
                a * x0 + b * c1x + c * c2x + d * x,
                a * y0 + b * c1y + c * c2y + d * y,
            );
        }
        self
    }

    /// Circular arc with center `(cx, cy)` and radius `r`, from `start` to
    /// `end` radians (clockwise on screen, y down), flattened with
    /// error less than 0.1 dp. Connects to the current point with a straight line.
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, start: f32, end: f32) -> &mut Self {
        let sweep = end - start;
        if !(sweep.is_finite() && r.is_finite() && r > 0.0) {
            return self;
        }
        // Chord error e = r (1 - cos(θ/2)) ≤ 0.1.
        let step = 2.0 * (1.0 - (0.1 / r).min(1.0)).acos().max(0.02);
        let n = ((sweep.abs() / step).ceil() as usize).clamp(1, 4096);
        for i in 0..=n {
            let a = start + sweep * i as f32 / n as f32;
            self.line_to(cx + r * a.cos(), cy + r * a.sin());
        }
        self
    }

    /// Closed rectangle.
    pub fn rect(&mut self, r: LayoutRect) -> &mut Self {
        self.move_to(r.x, r.y)
            .line_to(r.x + r.width, r.y)
            .line_to(r.x + r.width, r.y + r.height)
            .line_to(r.x, r.y + r.height)
    }

    /// Closes the current contour (fill closes all of them anyway;
    /// the stroke of [`Canvas2D::stroke_path`] joins the end to the start with a join).
    pub fn close(&mut self) -> &mut Self {
        if let Some(c) = self.closed.last_mut() {
            *c = true;
        }
        self
    }

    /// Number of points (after flattening).
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Flattened points of all contours.
    pub fn points(&self) -> &[(f32, f32)] {
        &self.points
    }

    /// Contours and whether each one was closed.
    pub fn contours_closed(&self) -> impl Iterator<Item = (&[(f32, f32)], bool)> {
        self.contours()
            .zip(self.closed.iter().copied().chain(std::iter::repeat(false)))
    }

    /// Whether the path has fewer than two points.
    pub fn is_empty(&self) -> bool {
        self.points.len() < 2
    }

    /// Empties the path keeping its memory (reuse across shapes).
    pub fn clear(&mut self) {
        self.points.clear();
        self.starts.clear();
        self.closed.clear();
    }

    pub(super) fn contours(&self) -> impl Iterator<Item = &[(f32, f32)]> {
        self.starts.iter().enumerate().map(move |(i, &s)| {
            let e = self.starts.get(i + 1).copied().unwrap_or(self.points.len());
            &self.points[s..e]
        })
    }
}
