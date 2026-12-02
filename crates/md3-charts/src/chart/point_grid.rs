//! A uniform grid over the points of a scatter
//! chart, built once per data revision, for the nearest point under the
//! pointer. It replaced a 2-d tree, whose build copied and sorted
//! every point (about 43 ms for a million, on the UI thread, at the second
//! hit test). The grid is a counting sort over the series themselves: it
//! keeps only each point's series and index (8 bytes), and reads the
//! coordinates from the series when it is asked.
//!
//! The distance is measured on the screen: each axis has its own scale (dp
//! per data unit), so a query visits the cells within `max` dp of it on each
//! axis and weighs each axis by its scale.

/// Mean points per cell the grid aims at.
const PER_CELL: usize = 4;
/// Most cells (so the cell table of a huge set stays small).
const MAX_CELLS: usize = 1 << 20;

/// Points bucketed by cell, cell after cell (row-major), in input order
/// inside a cell.
#[derive(Debug, Default)]
pub(super) struct PointGrid {
    /// (series, index) of each point, grouped by cell.
    ids: Vec<(u32, u32)>,
    /// `starts[c]..starts[c + 1]` are the points of cell `c`.
    starts: Vec<u32>,
    cols: usize,
    rows: usize,
    /// Data origin and cells per data unit, per axis.
    x0: f64,
    y0: f64,
    per_x: f64,
    per_y: f64,
}

fn finite(p: &(f64, f64)) -> bool {
    p.0.is_finite() && p.1.is_finite()
}

impl PointGrid {
    /// The finite points of `series` (`series[s][i]`).
    pub(super) fn build(series: &[&[(f64, f64)]]) -> Self {
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        let mut count = 0usize;
        for p in series.iter().flat_map(|s| s.iter()).filter(|p| finite(p)) {
            x0 = x0.min(p.0);
            x1 = x1.max(p.0);
            y0 = y0.min(p.1);
            y1 = y1.max(p.1);
            count += 1;
        }
        if count == 0 {
            return Self::default();
        }
        let side = ((count / PER_CELL).clamp(1, MAX_CELLS) as f64)
            .sqrt()
            .ceil()
            .max(1.0) as usize;
        let span = |lo: f64, hi: f64| if hi > lo { hi - lo } else { 1.0 };
        let mut grid = Self {
            ids: Vec::new(),
            starts: Vec::new(),
            cols: side,
            rows: side,
            x0,
            y0,
            per_x: side as f64 / span(x0, x1),
            per_y: side as f64 / span(y0, y1),
        };
        // Pass 1: how many points each cell holds; `starts[c + 1]` counts
        // cell `c`, and the prefix sum turns the counts into offsets.
        let mut starts = vec![0u32; side * side + 1];
        for p in series.iter().flat_map(|s| s.iter()).filter(|p| finite(p)) {
            if let Some(n) = starts.get_mut(grid.cell(p.0, p.1) + 1) {
                *n += 1;
            }
        }
        for c in 1..starts.len() {
            let before = starts.get(c - 1).copied().unwrap_or(0);
            if let Some(n) = starts.get_mut(c) {
                *n += before;
            }
        }
        // Pass 2: each point into its cell's next slot.
        let mut next = starts.clone();
        let mut ids = vec![(0u32, 0u32); count];
        for (s, pts) in series.iter().enumerate() {
            let s = u32::try_from(s).unwrap_or(u32::MAX);
            for (i, p) in pts.iter().enumerate() {
                if !finite(p) {
                    continue;
                }
                if let Some(slot) = next.get_mut(grid.cell(p.0, p.1)) {
                    if let Some(dst) = ids.get_mut(*slot as usize) {
                        *dst = (s, u32::try_from(i).unwrap_or(u32::MAX));
                    }
                    *slot += 1;
                }
            }
        }
        grid.ids = ids;
        grid.starts = starts;
        grid
    }

    /// Row-major cell of a data point (clamped into the grid).
    fn cell(&self, x: f64, y: f64) -> usize {
        let (cx, cy) = self.cell_xy(x, y);
        cy * self.cols + cx
    }

    fn cell_xy(&self, x: f64, y: f64) -> (usize, usize) {
        let along = |v: f64, origin: f64, per: f64, n: usize| {
            let c = ((v - origin) * per).floor();
            if c.is_nan() || c < 0.0 {
                0
            } else {
                (c as usize).min(n.saturating_sub(1))
            }
        };
        (
            along(x, self.x0, self.per_x, self.cols),
            along(y, self.y0, self.per_y, self.rows),
        )
    }

    /// The point closest to `(x, y)` within `max` dp, measured with `scale`
    /// (dp per data unit on x and on y), whose data lie inside `bounds`
    /// (x0, x1, y0, y1): what is out of the zoom window is not drawn. The
    /// coordinates come from `series`, the same slices the grid was built
    /// from. Equal distances go to the lower series, then the lower index,
    /// as a scan in input order finds them.
    pub(super) fn nearest(
        &self,
        series: &[&[(f64, f64)]],
        (x, y): (f64, f64),
        scale: (f64, f64),
        max: f64,
        bounds: (f64, f64, f64, f64),
    ) -> Option<(usize, usize)> {
        if self.ids.is_empty() {
            return None;
        }
        // The data reach of `max` dp on each axis (all of it when the scale
        // is 0: every distance on that axis is then 0 dp).
        let reach = |s: f64| if s > 0.0 { max / s } else { f64::INFINITY };
        let (rx, ry) = (reach(scale.0), reach(scale.1));
        let (lo_x, lo_y) = self.cell_xy(x - rx, y - ry);
        let (hi_x, hi_y) = self.cell_xy(x + rx, y + ry);
        let (qx, qy) = self.cell_xy(x, y);
        let mut best: Option<(f64, (u32, u32))> = None;
        let mut limit = max * max;
        // Rings of cells around the query's cell, nearest first: once no
        // point outside the rings seen can beat the best one, stop (on a
        // dense plot the first ring settles it).
        let rings = (qx - lo_x).max(hi_x - qx).max(qy - lo_y).max(hi_y - qy);
        for k in 0..=rings {
            let (x0, x1) = (qx.saturating_sub(k).max(lo_x), (qx + k).min(hi_x));
            let (y0, y1) = (qy.saturating_sub(k).max(lo_y), (qy + k).min(hi_y));
            for cy in y0..=y1 {
                let edge_row = cy + k == qy || cy == qy + k;
                // Inside the ring only its two edge cells are new.
                let cells: [Option<(usize, usize)>; 2] = if edge_row || k == 0 {
                    [Some((x0, x1)), None]
                } else {
                    [
                        (qx >= k && qx - k >= lo_x).then(|| (qx - k, qx - k)),
                        (qx + k <= hi_x).then_some((qx + k, qx + k)),
                    ]
                };
                for (from, to) in cells.into_iter().flatten() {
                    self.visit(
                        series,
                        cy,
                        from,
                        to,
                        (x, y),
                        scale,
                        bounds,
                        &mut limit,
                        &mut best,
                    );
                }
            }
            // The nearest point outside ring `k` is at least the distance to
            // its border, on the sides the grid still extends past.
            let border = self.ring_gap((x, y), scale, (qx, qy), k, (lo_x, hi_x, lo_y, hi_y));
            if best.is_some() && limit < border * border {
                break;
            }
        }
        best.map(|(_, (s, i))| (s as usize, i as usize))
    }

    /// Points of row `cy`, cells `from..=to`, against the best so far.
    #[allow(clippy::too_many_arguments)]
    fn visit(
        &self,
        series: &[&[(f64, f64)]],
        cy: usize,
        from: usize,
        to: usize,
        (x, y): (f64, f64),
        scale: (f64, f64),
        bounds: (f64, f64, f64, f64),
        limit: &mut f64,
        best: &mut Option<(f64, (u32, u32))>,
    ) {
        let row = cy * self.cols;
        let (Some(&a), Some(&b)) = (self.starts.get(row + from), self.starts.get(row + to + 1))
        else {
            return;
        };
        for &(s, i) in self.ids.get(a as usize..b as usize).unwrap_or(&[]) {
            let Some(&(px, py)) = series.get(s as usize).and_then(|pts| pts.get(i as usize)) else {
                continue;
            };
            if px < bounds.0 || px > bounds.1 || py < bounds.2 || py > bounds.3 {
                continue;
            }
            let (dx, dy) = ((px - x) * scale.0, (py - y) * scale.1);
            let d = dx * dx + dy * dy;
            let better = match *best {
                None => d < *limit,
                Some((bd, b)) => d < bd || (d == bd && (s, i) < b),
            };
            if better {
                *best = Some((d, (s, i)));
                *limit = d;
            }
        }
    }

    /// Screen distance (dp) from `(x, y)` to the border of ring `k` around
    /// cell `(qx, qy)`, on the sides where cells within `window` (lo_x,
    /// hi_x, lo_y, hi_y) lie beyond it; infinite when the ring covers them
    /// all.
    fn ring_gap(
        &self,
        (x, y): (f64, f64),
        scale: (f64, f64),
        (qx, qy): (usize, usize),
        k: usize,
        (lo_x, hi_x, lo_y, hi_y): (usize, usize, usize, usize),
    ) -> f64 {
        let mut gap = f64::INFINITY;
        let cell_w = 1.0 / self.per_x;
        let cell_h = 1.0 / self.per_y;
        if qx > k && qx - k > lo_x {
            let border = self.x0 + (qx - k) as f64 * cell_w;
            gap = gap.min((x - border).max(0.0) * scale.0);
        }
        if qx + k < hi_x {
            let border = self.x0 + (qx + k + 1) as f64 * cell_w;
            gap = gap.min((border - x).max(0.0) * scale.0);
        }
        if qy > k && qy - k > lo_y {
            let border = self.y0 + (qy - k) as f64 * cell_h;
            gap = gap.min((y - border).max(0.0) * scale.1);
        }
        if qy + k < hi_y {
            let border = self.y0 + (qy + k + 1) as f64 * cell_h;
            gap = gap.min((border - y).max(0.0) * scale.1);
        }
        gap
    }
}

#[cfg(test)]
mod tests {
    use super::PointGrid;

    fn scan(
        pts: &[(f64, f64)],
        q: (f64, f64),
        scale: (f64, f64),
        max: f64,
        bounds: (f64, f64, f64, f64),
    ) -> Option<(usize, usize)> {
        pts.iter()
            .enumerate()
            .filter(|(_, p)| {
                p.0 >= bounds.0 && p.0 <= bounds.1 && p.1 >= bounds.2 && p.1 <= bounds.3
            })
            .map(|(i, p)| {
                let (dx, dy) = ((p.0 - q.0) * scale.0, (p.1 - q.1) * scale.1);
                (dx * dx + dy * dy, i)
            })
            .filter(|(d, _)| *d < max * max)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i)| (0, i))
    }

    /// The grid finds what a scan of every point finds.
    #[test]
    fn the_grid_agrees_with_a_scan() {
        let pts: Vec<(f64, f64)> = (0..2000)
            .map(|i| {
                let t = i as f64;
                ((t * 7.31).sin() * 50.0, (t * 3.17).cos() * 20.0)
            })
            .collect();
        let series = [pts.as_slice()];
        let grid = PointGrid::build(&series);
        for (scale, max) in [((4.0, 9.0), 24.0), ((0.5, 0.2), 24.0), ((40.0, 90.0), 8.0)] {
            let bounds = (-40.0, 45.0, -15.0, 18.0);
            for k in 0..400 {
                let q = (
                    ((k as f64) * 0.37).sin() * 55.0,
                    ((k as f64) * 0.91).cos() * 22.0,
                );
                assert_eq!(
                    grid.nearest(&series, q, scale, max, bounds),
                    scan(&pts, q, scale, max, bounds),
                    "query {q:?} scale {scale:?}"
                );
            }
        }
    }

    /// Degenerate data: every point on one spot, a zero scale, nothing finite.
    #[test]
    fn degenerate_sets_still_answer() {
        let same = vec![(3.0, 3.0); 50];
        let series = [same.as_slice()];
        let grid = PointGrid::build(&series);
        let all = (f64::MIN, f64::MAX, f64::MIN, f64::MAX);
        assert_eq!(
            grid.nearest(&series, (3.0, 3.0), (1.0, 1.0), 24.0, all),
            Some((0, 0))
        );
        assert_eq!(
            grid.nearest(&series, (3.0, 900.0), (0.0, 0.0), 24.0, all),
            Some((0, 0))
        );
        let none = vec![(f64::NAN, 1.0), (1.0, f64::INFINITY)];
        let series = [none.as_slice()];
        let grid = PointGrid::build(&series);
        assert_eq!(
            grid.nearest(&series, (1.0, 1.0), (1.0, 1.0), 24.0, all),
            None
        );
    }

    /// Two series, with a skipped non-finite point: the index is the
    /// point's own in its series.
    #[test]
    fn hits_name_the_series_and_the_index() {
        let a = vec![(0.0, 0.0), (f64::NAN, 2.0), (10.0, 10.0)];
        let b = vec![(5.0, 5.0)];
        let series = [a.as_slice(), b.as_slice()];
        let grid = PointGrid::build(&series);
        let all = (f64::MIN, f64::MAX, f64::MIN, f64::MAX);
        assert_eq!(
            grid.nearest(&series, (5.2, 5.1), (1.0, 1.0), 24.0, all),
            Some((1, 0))
        );
        assert_eq!(
            grid.nearest(&series, (9.0, 9.5), (1.0, 1.0), 24.0, all),
            Some((0, 2))
        );
    }
}
