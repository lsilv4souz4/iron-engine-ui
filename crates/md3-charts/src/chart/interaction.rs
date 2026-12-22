//! Interaction: tooltip, hit testing, zoom, pan and keyboard.

use super::*;
use iron_engine_core::core::keyboard::vk;

impl Md3Chart {
    pub(super) fn tooltip_rect(
        &self,
        geo: &ChartGeometry,
        rect: LayoutRect,
    ) -> Option<(LayoutRect, String)> {
        let text = self.active_text()?;
        let (s, i) = self.active?;
        let (px, py) = self.point_position(geo, s, i)?;
        let style = self.type_style(TypeRole::BodySmall);
        let w = TextLayout::shape_styled(&text, &style).width + 16.0;
        let h = style.line_height.max(style.size as f32) + 8.0;
        let mut x = px - w * 0.5;
        x = x.clamp(rect.x, (rect.x + rect.width - w).max(rect.x));
        let mut y = py - h - 12.0;
        if y < rect.y {
            y = py + 12.0;
        }
        Some((LayoutRect::new(x, y, w, h), text))
    }

    // -------------------------------------------------------------- dados

    /// Point closest to `(x, y)` (dp) for the pointer.
    pub fn hit(&self, rect: LayoutRect, x: f32, y: f32) -> Option<(usize, usize)> {
        let geo = self.geo(rect);
        let p = geo.plot;
        if self.kind.is_radial() {
            let (cx, cy, r, inner) = self.radial(p);
            let (dx, dy) = (x - cx, y - cy);
            let d = (dx * dx + dy * dy).sqrt();
            if d > r || d < inner {
                return None;
            }
            let tau = std::f32::consts::TAU;
            let a = (dy.atan2(dx) + std::f32::consts::FRAC_PI_2).rem_euclid(tau)
                - std::f32::consts::FRAC_PI_2;
            return self.slice_at(a).map(|i| (0, i));
        }
        if x < p.x - 4.0 || x > p.x + p.width + 4.0 || y < p.y - 4.0 || y > p.y + p.height + 4.0 {
            return None;
        }
        let (xs, ys) = self.scales(&geo);
        match self.kind {
            ChartKind::Bar => {
                // Along the categories (y on horizontal charts) and the value.
                let (along, across) = if self.is_horizontal() { (y, x) } else { (x, y) };
                let i = xs.invert(along).round().max(0.0) as usize;
                // A combined-chart line near the pointer has priority.
                for s in self.bar_count()..self.series.len() {
                    if let Some((px, py)) = self.point_position(&geo, s, i) {
                        if (px - x).abs() < SCATTER_HIT_DP && (py - y).abs() < 12.0 {
                            return Some((s, i));
                        }
                    }
                }
                let mut best = None;
                let mut best_d = f32::MAX;
                for s in 0..self.bar_count() {
                    if self.point(s, i).is_none() {
                        continue;
                    }
                    let d = if self.is_stacked() {
                        // Same band: the segment under the pointer.
                        let Some(r) = self.bar_rect(&geo, s, i, 1.0) else {
                            continue;
                        };
                        let (lo, hi) = if self.is_horizontal() {
                            (r.x, r.x + r.width)
                        } else {
                            (r.y, r.y + r.height)
                        };
                        if across < lo {
                            lo - across
                        } else if across > hi {
                            across - hi
                        } else {
                            0.0
                        }
                    } else {
                        let (bx, bw) = self.bar_rect_x(&geo, s, i);
                        (along - (bx + bw * 0.5)).abs()
                    };
                    if d < best_d {
                        best_d = d;
                        best = Some((s, i));
                    }
                }
                best
            }
            ChartKind::Scatter => {
                let v = geo.view;
                let plain = self.bubble_sizes.is_empty();
                // The nearest point by the index of this revision (a grid);
                // every point was read on every pointer move.
                if let Some(tree) = plain.then(|| self.scatter_tree()).flatten() {
                    let per = |s: &LinearScale| {
                        let d = s.domain.1 - s.domain.0;
                        if d.is_finite() && d != 0.0 {
                            (f64::from(s.range.1 - s.range.0) / d).abs()
                        } else {
                            0.0
                        }
                    };
                    let series: Vec<&[(f64, f64)]> =
                        self.series.iter().map(|s| s.points.as_slice()).collect();
                    return tree.nearest(
                        &series,
                        (xs.invert(x), ys.invert(y)),
                        (per(&xs), per(&ys)),
                        f64::from(SCATTER_HIT_DP),
                        (v.x0, v.x1, v.y0, v.y1),
                    );
                }
                let mut best = None;
                let mut best_d = SCATTER_HIT_DP * SCATTER_HIT_DP;
                for (s, series) in self.series.iter().enumerate() {
                    for (i, (px, py)) in series.points.iter().enumerate() {
                        // What is out of the zoom window is not
                        // drawn, so it is not hit (as with the tree).
                        if !(*px >= v.x0 && *px <= v.x1 && *py >= v.y0 && *py <= v.y1) {
                            continue;
                        }
                        let (dx, dy) = (xs.map(*px) - x, ys.map(*py) - y);
                        let mut d = dx * dx + dy * dy;
                        if !plain {
                            // Inside the bubble counts as on its center.
                            let r =
                                self.point_radius(s, i, self.metrics.components().chart.bubble_max);
                            d = (d.sqrt() - r).max(0.0).powi(2);
                        }
                        if d < best_d {
                            best_d = d;
                            best = Some((s, i));
                        }
                    }
                }
                best
            }
            _ => {
                let xv = xs.invert(x);
                let mut best = None;
                let mut best_d = f32::MAX;
                for (s, series) in self.series.iter().enumerate() {
                    // The binary search holds only for a series
                    // in x order; an unsorted one is searched point by point
                    // (it activated another point than the one under the
                    // pointer).
                    let found = if self.series_sorted(s) {
                        nearest_x(&series.points, xv)
                    } else {
                        nearest_unsorted(&series.points, xv)
                    };
                    let Some(i) = found else {
                        continue;
                    };
                    let py = ys.map(
                        self.value_y(s, i)
                            .unwrap_or(series.points.get(i).map_or(f64::NAN, |p| p.1)),
                    );
                    let d = (py - y).abs();
                    if d < best_d {
                        best_d = d;
                        best = Some((s, i));
                    }
                }
                best
            }
        }
    }

    // ---------------------------------------------------------- zoom and pan

    pub(super) fn clamp_view(&self, mut v: View) -> Option<View> {
        let full = self.full_view();
        let fw = full.x1 - full.x0;
        let fh = full.y1 - full.y0;
        // An extent too wide for f64 (or empty) has no window
        // inside it.
        if !(fw.is_finite() && fh.is_finite() && fw > 0.0 && fh > 0.0) {
            return None;
        }
        let min_w = fw / 1000.0;
        let min_h = fh / 1000.0;
        let w = fit(v.x1 - v.x0, min_w, fw);
        let h = if self.kind == ChartKind::Scatter {
            fit(v.y1 - v.y0, min_h, fh)
        } else {
            fh
        };
        let cx = fit((v.x0 + v.x1) * 0.5, full.x0 + w * 0.5, full.x1 - w * 0.5);
        let cy = if self.kind == ChartKind::Scatter {
            fit((v.y0 + v.y1) * 0.5, full.y0 + h * 0.5, full.y1 - h * 0.5)
        } else {
            (full.y0 + full.y1) * 0.5
        };
        v = View {
            x0: cx - w * 0.5,
            x1: cx + w * 0.5,
            y0: cy - h * 0.5,
            y1: cy + h * 0.5,
        };
        let whole = (w - fw).abs() <= fw * 1e-9 && (h - fh).abs() <= fh * 1e-9;
        (!whole).then_some(v)
    }

    /// Zoom by `factor` (> 1 zooms in) around `(ax, ay)` in data.
    pub fn zoom_by(&mut self, factor: f64, anchor: Option<(f64, f64)>) -> bool {
        if !self.kind.zoomable() || !(factor.is_finite() && factor > 0.0) {
            return false;
        }
        let v = self.current_view();
        // A point with a NaN coordinate is no anchor.
        let (ax, ay) = anchor
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .unwrap_or(((v.x0 + v.x1) * 0.5, (v.y0 + v.y1) * 0.5));
        let k = 1.0 / factor;
        let scatter = self.kind == ChartKind::Scatter;
        let next = View {
            x0: ax - (ax - v.x0) * k,
            x1: ax + (v.x1 - ax) * k,
            y0: if scatter { ay - (ay - v.y0) * k } else { v.y0 },
            y1: if scatter { ay + (v.y1 - ay) * k } else { v.y1 },
        };
        let before = self.view;
        self.view = self.clamp_view(next);
        self.view_changed(before)
    }

    /// Zooms in around the active point, if any; returns whether the window changed.
    pub fn zoom_in(&mut self) -> bool {
        let anchor = self.active.and_then(|(s, i)| self.point(s, i));
        self.zoom_by(ZOOM_STEP, anchor)
    }

    /// Zooms out around the active point, if any; returns whether the window changed.
    pub fn zoom_out(&mut self) -> bool {
        let anchor = self.active.and_then(|(s, i)| self.point(s, i));
        self.zoom_by(1.0 / ZOOM_STEP, anchor)
    }

    /// Removes the zoom; returns whether there was a zoom window.
    pub fn reset_zoom(&mut self) -> bool {
        let before = self.view.take();
        self.view_changed(before)
    }

    /// Marks the paint when the window changed from `before` (the
    /// zoom functions marked it even when nothing changed).
    fn view_changed(&mut self, before: Option<View>) -> bool {
        let changed = before != self.view;
        if changed {
            self.retained.mark(Dirty::PAINT);
        }
        changed
    }

    /// Moves the window by fractions of the width (`dx`) and of the height (`dy`).
    pub fn pan_by(&mut self, dx: f64, dy: f64) -> bool {
        let Some(v) = self.view else {
            return false;
        };
        let (w, h) = (v.x1 - v.x0, v.y1 - v.y0);
        let next = View {
            x0: v.x0 + dx * w,
            x1: v.x1 + dx * w,
            y0: v.y0 + dy * h,
            y1: v.y1 + dy * h,
        };
        self.view = self.clamp_view(next);
        self.view_changed(Some(v))
    }

    /// Ensures point `(s, i)` is inside the zoom window.
    pub(super) fn reveal(&mut self, s: usize, i: usize) {
        let (Some(v), Some((x, y))) = (self.view, self.point(s, i)) else {
            return;
        };
        let (w, h) = (v.x1 - v.x0, v.y1 - v.y0);
        let mut next = v;
        if x < v.x0 || x > v.x1 {
            next.x0 = x - w * 0.5;
            next.x1 = x + w * 0.5;
        }
        if self.kind == ChartKind::Scatter && (y < v.y0 || y > v.y1) {
            next.y0 = y - h * 0.5;
            next.y1 = y + h * 0.5;
        }
        if next != v {
            self.view = self.clamp_view(next);
        }
    }

    // ------------------------------------------------------------ teclado

    pub(super) fn move_active(&mut self, step: isize) -> bool {
        let rows = if self.kind == ChartKind::Scatter {
            self.active
                .and_then(|(s, _)| self.series.get(s))
                .or(self.series.first())
                .map(|s| s.points.len())
                .unwrap_or(0)
        } else {
            self.rows()
        };
        if rows == 0 {
            return false;
        }
        let (s, i) = self
            .active
            .unwrap_or((0, if step < 0 { rows } else { usize::MAX }));
        let next = if i == usize::MAX {
            0
        } else {
            (i as isize + step).clamp(0, rows as isize - 1) as usize
        };
        let s = self.first_series_with(next, s);
        self.set_active(Some((s, next)));
        true
    }

    pub(super) fn first_series_with(&self, i: usize, prefer: usize) -> usize {
        if self.point(prefer, i).is_some() {
            return prefer;
        }
        (0..self.series.len())
            .find(|s| self.point(*s, i).is_some())
            .unwrap_or(prefer)
    }

    pub(super) fn switch_series(&mut self, delta: isize) -> bool {
        if self.kind.is_radial() || self.series.len() < 2 {
            return false;
        }
        let (s, i) = self.active.unwrap_or((0, 0));
        let n = self.series.len() as isize;
        let s = (s as isize + delta).rem_euclid(n) as usize;
        let Some(len) = self.series.get(s).map(|x| x.points.len()) else {
            return false;
        };
        if len == 0 {
            return false;
        }
        self.set_active(Some((s, i.min(len - 1))));
        true
    }

    pub(super) fn key(&mut self, key_code: u32, shift: bool) -> bool {
        use iron_engine_core::core::keyboard::KeyCode;
        // '+', '=', numpad + and OEM plus; '-', numpad - and OEM minus.
        match key_code {
            vk::Execute | vk::FirefoxEqual | vk::NumpadAdd | vk::Equal => return self.zoom_in(),
            vk::Insert | vk::NumpadSubtract | vk::Minus => return self.zoom_out(),
            vk::Digit0 | vk::Numpad0 => return self.reset_zoom(),
            _ => {}
        }
        let Some(k) = KeyCode::from_vk(key_code) else {
            return false;
        };
        // On a mirrored axis the left arrow goes to the next point
        // (it is on the left), and pans towards the end of the data.
        let k = match k {
            KeyCode::ArrowLeft if self.mirrored() => KeyCode::ArrowRight,
            KeyCode::ArrowRight if self.mirrored() => KeyCode::ArrowLeft,
            k => k,
        };
        if shift && self.kind.zoomable() {
            return match k {
                KeyCode::ArrowLeft => self.pan_by(-PAN_STEP, 0.0),
                KeyCode::ArrowRight => self.pan_by(PAN_STEP, 0.0),
                KeyCode::ArrowUp if self.kind == ChartKind::Scatter => self.pan_by(0.0, PAN_STEP),
                KeyCode::ArrowDown if self.kind == ChartKind::Scatter => {
                    self.pan_by(0.0, -PAN_STEP)
                }
                _ => false,
            };
        }
        match k {
            KeyCode::ArrowRight => self.move_active(1),
            KeyCode::ArrowLeft => self.move_active(-1),
            KeyCode::PageDown => self.move_active(10),
            KeyCode::PageUp => self.move_active(-10),
            KeyCode::Home => {
                self.active = None;
                self.move_active(1)
            }
            KeyCode::End => {
                let s = self.active.map(|a| a.0).unwrap_or(0);
                let last = if self.kind == ChartKind::Scatter {
                    self.series.get(s).map(|x| x.points.len()).unwrap_or(0)
                } else {
                    self.rows()
                };
                if last == 0 {
                    return false;
                }
                let s = self.first_series_with(last - 1, s);
                self.set_active(Some((s, last - 1)));
                true
            }
            KeyCode::ArrowDown => self.switch_series(1),
            KeyCode::ArrowUp => self.switch_series(-1),
            KeyCode::Escape => self.active.take().is_some(),
            _ => false,
        }
    }

    // ------------------------------------------------------- acessibilidade

    pub(super) fn table_rows_window(&self) -> std::ops::Range<usize> {
        let rows = self.rows();
        let center = self.active.map(|a| a.1).unwrap_or(0);
        let start = center
            .saturating_sub(TABLE_WINDOW / 2)
            .min(rows.saturating_sub(TABLE_WINDOW));
        start..(start + TABLE_WINDOW).min(rows)
    }

    pub(super) fn cell_id(&self, row: usize, col: usize) -> Option<WidgetId> {
        let cols = self.columns() + 1;
        self.cell_ids
            .get((row % TABLE_WINDOW) * cols + col)
            .copied()
    }

    /// Id of the value cell of point `(s, i)` in the hidden table.
    pub fn value_cell_id(&self, s: usize, i: usize) -> Option<WidgetId> {
        self.table_rows_window()
            .contains(&i)
            .then(|| self.cell_id(i, 1 + s))
            .flatten()
    }

    /// Id of the hidden data table.
    pub fn table_id(&self) -> WidgetId {
        self.table_id
    }
}

/// `c` inside `[lo, hi]`, or the middle when the range is
/// inverted by rounding (a window as wide as the data: 0.4 against
/// 0.39999999999999997) or `c` is NaN. `f64::clamp` panics on both.
fn fit(c: f64, lo: f64, hi: f64) -> f64 {
    if lo <= hi && !c.is_nan() {
        c.clamp(lo, hi)
    } else {
        (lo + hi) * 0.5
    }
}

/// Index of the point whose x is closest to `x`, in a series
/// that is not in x order (points that are not numbers are skipped).
fn nearest_unsorted(points: &[(f64, f64)], x: f64) -> Option<usize> {
    points
        .iter()
        .enumerate()
        .filter(|(_, p)| p.0.is_finite() && p.1.is_finite())
        .min_by(|a, b| (a.1 .0 - x).abs().total_cmp(&(b.1 .0 - x).abs()))
        .map(|(i, _)| i)
}
