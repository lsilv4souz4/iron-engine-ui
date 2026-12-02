#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! Curves and point reduction.

use super::*;

/// `[lo, hi)` of the points with x inside the window (with one neighbor on each side so the
/// line leaves through the edge). With `sorted` false (x out of order) it returns everything.
pub(super) fn visible_range(
    points: &[(f64, f64)],
    x0: f64,
    x1: f64,
    sorted: bool,
) -> (usize, usize) {
    if !sorted {
        return (0, points.len());
    }
    let lo = points.partition_point(|p| p.0 < x0).saturating_sub(1);
    let hi = (points.partition_point(|p| p.0 <= x1) + 1).min(points.len());
    (lo, hi.max(lo))
}

/// x in non-decreasing order across the whole series (NaN counts as out of order).
pub(super) fn x_sorted(points: &[(f64, f64)]) -> bool {
    points.windows(2).all(|w| matches!(w, [a, b] if a.0 <= b.0))
}

/// Index of the point with x closest to `x` (ascending x).
pub(super) fn nearest_x(points: &[(f64, f64)], x: f64) -> Option<usize> {
    if points.is_empty() {
        return None;
    }
    let i = points.partition_point(|p| p.0 < x);
    let candidates = [i.saturating_sub(1), i.min(points.len() - 1)];
    candidates.into_iter().min_by(|a, b| {
        let da = (points[*a].0 - x).abs();
        let db = (points[*b].0 - x).abs();
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    })
}

/// Applies the interpolation to a polyline already in dp. `Linear` returns
/// the same list. The smooth curve is only used up to one point per pixel column
/// (above that there is no visible difference anymore).
pub(crate) fn apply_curve(line: Vec<(f32, f32)>, curve: Curve, px_width: usize) -> Vec<(f32, f32)> {
    match curve {
        Curve::Linear => line,
        Curve::Step => {
            let mut out = Vec::with_capacity(line.len() * 2);
            for w in line.windows(2) {
                out.push(w[0]);
                out.push((w[1].0, w[0].1));
            }
            if let Some(last) = line.last() {
                out.push(*last);
            }
            out
        }
        Curve::Smooth if line.len() > 2 && line.len() <= px_width.max(3) => monotone_cubic(&line),
        Curve::Smooth => line,
    }
}

/// Monotone Hermite cubic (Fritsch–Carlson) sampled at
/// [`SMOOTH_STEPS`] segments per interval. With non-increasing x it returns the
/// original polyline.
pub(crate) fn monotone_cubic(p: &[(f32, f32)]) -> Vec<(f32, f32)> {
    // A line drawn from the right (right to left) has decreasing x:
    // the same curve, mirrored. It came out as the straight polyline.
    if p.len() >= 3 && p.windows(2).all(|w| matches!(w, [a, b] if b.0 < a.0)) {
        let flipped: Vec<(f32, f32)> = p.iter().map(|(x, y)| (-x, *y)).collect();
        return monotone_cubic(&flipped)
            .into_iter()
            .map(|(x, y)| (-x, y))
            .collect();
    }
    let n = p.len();
    if n < 3 || p.windows(2).any(|w| w[1].0 <= w[0].0) {
        return p.to_vec();
    }
    let dx: Vec<f32> = p.windows(2).map(|w| w[1].0 - w[0].0).collect();
    let m: Vec<f32> = p
        .windows(2)
        .zip(&dx)
        .map(|(w, d)| (w[1].1 - w[0].1) / d)
        .collect();
    let mut t = vec![0.0f32; n];
    t[0] = m[0];
    t[n - 1] = m[n - 2];
    for k in 1..n - 1 {
        t[k] = if m[k - 1] * m[k] <= 0.0 {
            0.0
        } else {
            (m[k - 1] + m[k]) * 0.5
        };
    }
    for k in 0..n - 1 {
        if m[k] == 0.0 {
            t[k] = 0.0;
            t[k + 1] = 0.0;
            continue;
        }
        let a = t[k] / m[k];
        let b = t[k + 1] / m[k];
        let s = a * a + b * b;
        if s > 9.0 {
            let tau = 3.0 / s.sqrt();
            t[k] = tau * a * m[k];
            t[k + 1] = tau * b * m[k];
        }
    }
    let mut out = Vec::with_capacity((n - 1) * SMOOTH_STEPS + 1);
    for k in 0..n - 1 {
        let (x0, y0) = p[k];
        let (_, y1) = p[k + 1];
        let h = dx[k];
        for j in 0..SMOOTH_STEPS {
            let u = j as f32 / SMOOTH_STEPS as f32;
            let (u2, u3) = (u * u, u * u * u);
            let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
            let h10 = u3 - 2.0 * u2 + u;
            let h01 = -2.0 * u3 + 3.0 * u2;
            let h11 = u3 - u2;
            out.push((
                x0 + u * h,
                h00 * y0 + h10 * h * t[k] + h01 * y1 + h11 * h * t[k + 1],
            ));
        }
    }
    out.push(p[n - 1]);
    out
}

/// Points mapped to dp; with more than 4 points per pixel column, each
/// column becomes (first, minimum, maximum, last), in x order.
pub(crate) fn decimate(
    points: &[(f64, f64)],
    xs: &LinearScale,
    ys: &LinearScale,
    px_width: usize,
) -> Vec<(f32, f32)> {
    let map = |p: &(f64, f64)| (xs.map(p.0), ys.map(p.1));
    if points.len() <= px_width.saturating_mul(4) {
        return points.iter().map(map).collect();
    }
    let mut out = Vec::with_capacity(px_width * 4 + 4);
    // Signed, so a range that runs from the right (right to left)
    // keeps its columns.
    let span = xs.range.1 - xs.range.0;
    let span = if span.abs() < 1e-3 { 1e-3 } else { span };
    let col_of = |x: f32| (((x - xs.range.0) / span) * px_width as f32).floor() as i64;
    let mut i = 0;
    while i < points.len() {
        let first = map(&points[i]);
        let col = col_of(first.0);
        let (mut lo, mut hi, mut last) = (first, first, first);
        let mut j = i + 1;
        while j < points.len() {
            let p = map(&points[j]);
            if col_of(p.0) != col {
                break;
            }
            if p.1 < lo.1 {
                lo = p;
            }
            if p.1 > hi.1 {
                hi = p;
            }
            last = p;
            j += 1;
        }
        out.push(first);
        let (a, b) = if lo.0 <= hi.0 { (lo, hi) } else { (hi, lo) };
        out.push(a);
        out.push(b);
        out.push(last);
        i = j;
    }
    out
}
