//! `Path2D` extensions with transforms and shapes (ellipse, SVG arc, rounded rectangle).
#![allow(clippy::indexing_slicing)]

use super::*;

impl Path2D {
    /// Canvas: copy with all points carried by `m`.
    pub fn transformed(&self, m: Affine2) -> Path2D {
        let mut out = self.clone();
        for p in &mut out.points {
            let v = m.point(p.0, p.1);
            *p = (v[0], v[1]);
        }
        out
    }

    /// Canvas: appends the contours of `other`.
    pub fn extend_path(&mut self, other: &Path2D) -> &mut Self {
        let base = self.points.len();
        self.points.extend_from_slice(&other.points);
        self.starts.extend(other.starts.iter().map(|s| s + base));
        self.closed.extend_from_slice(&other.closed);
        self
    }

    /// Canvas: ellipse arc with center `(cx, cy)`, radii `rx`/`ry`, axis
    /// rotated by `rotation` radians, from `start` to `end` (counterclockwise on screen
    /// if `anticlockwise`), flattened with error < 0.1 dp. Connects to the current point.
    #[allow(clippy::too_many_arguments)]
    pub fn ellipse(
        &mut self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        rotation: f32,
        start: f32,
        end: f32,
        anticlockwise: bool,
    ) -> &mut Self {
        use std::f32::consts::TAU;
        if !(rx.is_finite() && ry.is_finite() && rx > 0.0 && ry > 0.0) {
            return self;
        }
        let mut sweep = end - start;
        if !sweep.is_finite() || !start.is_finite() {
            return self;
        }
        // HTML normalization: sweep in (−2π, 2π] in the requested direction.
        if !anticlockwise {
            if sweep >= TAU {
                sweep = TAU;
            } else {
                sweep = sweep.rem_euclid(TAU);
            }
        } else if sweep <= -TAU {
            sweep = -TAU;
        } else {
            sweep = -((-sweep).rem_euclid(TAU));
        }
        let r = rx.max(ry);
        let step = 2.0 * (1.0 - (0.1 / r).min(1.0)).acos().max(0.02);
        let n = ((sweep.abs() / step).ceil() as usize).clamp(1, 4096);
        let (sr, cr) = rotation.sin_cos();
        for i in 0..=n {
            let a = start + sweep * i as f32 / n as f32;
            let (x, y) = (rx * a.cos(), ry * a.sin());
            self.line_to(cx + x * cr - y * sr, cy + x * sr + y * cr);
        }
        self
    }

    /// Canvas: SVG elliptical arc (`A rx ry rot large sweep x y`) from the
    /// current point to `(x, y)`; radii that are too small are scaled up (SVG rule).
    #[allow(clippy::too_many_arguments)]
    pub fn arc_to_svg(
        &mut self,
        rx: f32,
        ry: f32,
        rotation: f32,
        large_arc: bool,
        sweep: bool,
        x: f32,
        y: f32,
    ) -> &mut Self {
        let Some(&(x0, y0)) = self.points.last() else {
            return self.move_to(x, y);
        };
        let (mut rx, mut ry) = (rx.abs(), ry.abs());
        if rx < 1e-6 || ry < 1e-6 || ((x - x0).abs() < 1e-6 && (y - y0).abs() < 1e-6) {
            return self.line_to(x, y);
        }
        let (s, c) = rotation.sin_cos();
        let (dx, dy) = ((x0 - x) / 2.0, (y0 - y) / 2.0);
        let (x1, y1) = (c * dx + s * dy, -s * dx + c * dy);
        let l = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
        if l > 1.0 {
            let k = l.sqrt();
            rx *= k;
            ry *= k;
        }
        let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
        let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
        let mut co = if den > 0.0 {
            (num / den).max(0.0).sqrt()
        } else {
            0.0
        };
        if large_arc == sweep {
            co = -co;
        }
        let (cx1, cy1) = (co * rx * y1 / ry, -co * ry * x1 / rx);
        let cx = c * cx1 - s * cy1 + (x0 + x) / 2.0;
        let cy = s * cx1 + c * cy1 + (y0 + y) / 2.0;
        let angle = |ux: f32, uy: f32| uy.atan2(ux);
        let t1 = angle((x1 - cx1) / rx, (y1 - cy1) / ry);
        let t2 = angle((-x1 - cx1) / rx, (-y1 - cy1) / ry);
        let mut d = t2 - t1;
        use std::f32::consts::TAU;
        if sweep && d < 0.0 {
            d += TAU;
        } else if !sweep && d > 0.0 {
            d -= TAU;
        }
        self.ellipse(cx, cy, rx, ry, rotation, t1, t1 + d, !sweep);
        // Closes exactly at the point asked for.
        if let Some(last) = self.points.last_mut() {
            *last = (x, y);
        }
        self
    }

    /// Canvas: rounded-corner rectangle with radius `r` (dp), closed.
    pub fn round_rect(&mut self, rect: LayoutRect, r: f32) -> &mut Self {
        use std::f32::consts::{FRAC_PI_2, PI};
        let r = r.max(0.0).min(rect.width / 2.0).min(rect.height / 2.0);
        if r <= 0.0 {
            return self.rect(rect).close();
        }
        let (x0, y0, x1, y1) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
        self.move_to(x0 + r, y0);
        self.ellipse(x1 - r, y0 + r, r, r, 0.0, -FRAC_PI_2, 0.0, false);
        self.ellipse(x1 - r, y1 - r, r, r, 0.0, 0.0, FRAC_PI_2, false);
        self.ellipse(x0 + r, y1 - r, r, r, 0.0, FRAC_PI_2, PI, false);
        self.ellipse(x0 + r, y0 + r, r, r, 0.0, PI, PI + FRAC_PI_2, false);
        self.close()
    }
}
