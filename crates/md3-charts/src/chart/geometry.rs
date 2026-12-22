#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! Geometry: frame, ticks, scales and positions.

use super::*;

impl Md3Chart {
    /// Chart geometry in `rect`.
    pub fn geometry(&self, rect: LayoutRect) -> ChartGeometry {
        (*self.geo(rect)).clone()
    }

    /// Geometry cached by (rect, revision, window, title, legend): one
    /// computation per frame, shared by `render`, `render_text` and
    /// `ordered_paint`. Metrics invalidate the cache in `layout`.
    pub(super) fn geo(&self, rect: LayoutRect) -> Rc<ChartGeometry> {
        let mut h = DefaultHasher::new();
        for v in [rect.x, rect.y, rect.width, rect.height] {
            v.to_bits().hash(&mut h);
        }
        self.revision.hash(&mut h);
        self.current_view().hash_into(&mut h);
        self.title.hash(&mut h);
        self.legend.hash(&mut h);
        self.series.len().hash(&mut h);
        let key = h.finish();
        if let Some((k, g)) = self.geo_cache.borrow().as_ref() {
            if *k == key {
                return Rc::clone(g);
            }
        }
        let g = Rc::new(self.compute_geometry(rect));
        *self.geo_cache.borrow_mut() = Some((key, Rc::clone(&g)));
        g
    }

    pub(super) fn compute_geometry(&self, rect: LayoutRect) -> ChartGeometry {
        self.geometry_count.set(self.geometry_count.get() + 1);
        let m = self.metrics.components().chart;
        let mut top = rect.y + m.padding;
        let title = if self.title.is_empty() {
            None
        } else {
            let r = LayoutRect::new(
                rect.x + m.padding,
                top,
                (rect.width - 2.0 * m.padding).max(0.0),
                m.title,
            );
            top += m.title;
            Some(r)
        };
        let has_legend = self.legend && (self.series.len() > 1 || self.kind.is_radial());
        let label_style = self.type_style(TypeRole::LabelSmall);
        // The legend first, since its lines decide where the plot
        // ends.
        let legend = if has_legend {
            let count = if self.kind.is_radial() {
                self.rows()
            } else {
                self.series.len()
            };
            let name = |i: usize| {
                if self.kind.is_radial() {
                    self.x_text(i as f64)
                } else {
                    self.series
                        .get(i)
                        .map(|s| s.name.clone())
                        .unwrap_or_default()
                }
            };
            let max_lines = ((rect.height * 0.3 / m.legend) as usize).clamp(1, 3);
            legend_layout(
                count,
                |i| m.swatch + 6.0 + TextLayout::shape_styled(&name(i), &label_style).width,
                |rest| TextLayout::shape_styled(&self.legend_more_text(rest), &label_style).width,
                (rect.width - 2.0 * m.padding).max(1.0),
                m.surface_legend_gap,
                max_lines,
            )
        } else {
            LegendLayout::default()
        };
        let bottom = rect.y + rect.height - m.padding - legend.lines as f32 * m.legend;
        let view = self.current_view();
        let mut geo = ChartGeometry {
            title,
            plot: LayoutRect::default(),
            legend: Vec::new(),
            legend_more: None,
            y_ticks: Vec::new(),
            x_ticks: Vec::new(),
            view,
        };
        if self.kind.is_radial() {
            let h = (bottom - top).max(0.0);
            let side = h.min((rect.width - 2.0 * m.padding).max(0.0));
            geo.plot = LayoutRect::new(rect.x + (rect.width - side) * 0.5, top, side, side);
        } else if self.is_horizontal() {
            // Categories on the left (top to bottom), values at the
            // bottom. `y_ticks` carries the categories and `x_ticks` the values.
            let n = self.category_count();
            // The widest label from a sample, as on a vertical
            // category axis; every category's label was made
            // and shaped.
            let label_w = if n == 0 {
                0.0
            } else {
                self.widest_category(0, n - 1, &label_style)
            };
            let left = rect.x + m.padding + label_w.max(16.0) + 8.0;
            let right = rect.x + rect.width - m.padding - 12.0;
            let plot_bottom = bottom - m.x_labels;
            geo.plot = LayoutRect::new(
                left,
                top + 4.0,
                (right - left).max(1.0),
                (plot_bottom - top - 4.0).max(1.0),
            );
            if self.mirrored() {
                geo.plot = mirror_rect(geo.plot, rect);
            }
            let (cs, vs) = self.scales(&geo);
            // The visible categories, one label every `k` when the
            // bands are thinner than a line of text (they overlapped), and
            // only the labels kept are made.
            let lo = view.x0.ceil().max(0.0) as usize;
            let hi = (view.x1.floor().max(0.0) as usize).min(n.saturating_sub(1));
            let band = (cs.map(1.0) - cs.map(0.0)).abs();
            let line = label_style.size as f32 * 1.2;
            let k = (line / band.max(1e-3)).ceil().max(1.0) as usize;
            geo.y_ticks = if n == 0 || lo > hi {
                Vec::new()
            } else {
                (lo..=hi)
                    .step_by(k)
                    .map(|i| (i as f64, cs.map(i as f64), self.x_text(i as f64)))
                    .collect()
            };
            let (ticks, decimals) = self.y_tick_list(view);
            geo.x_ticks = ticks
                .iter()
                .map(|v| (vs.map(*v), self.tick_text(*v, decimals)))
                .collect();
        } else {
            let (ticks, decimals) = self.y_tick_list(view);
            let labels: Vec<String> = ticks.iter().map(|v| self.tick_text(*v, decimals)).collect();
            let label_w = labels
                .iter()
                .map(|l| TextLayout::shape_styled(l, &label_style).width)
                .fold(0.0f32, f32::max);
            let left = rect.x + m.padding + label_w.max(16.0) + 8.0;
            let mut right = rect.x + rect.width - m.padding - 4.0;
            if self.has_secondary() {
                // Labels of the secondary axis on the right.
                let w2 = self
                    .secondary_ticks(LayoutRect::default())
                    .iter()
                    .map(|(_, _, l)| TextLayout::shape_styled(l, &label_style).width)
                    .fold(0.0f32, f32::max);
                right -= w2.max(16.0) + 4.0;
            }
            let plot_bottom = bottom - m.x_labels;
            geo.plot = LayoutRect::new(
                left,
                top + 4.0,
                (right - left).max(1.0),
                (plot_bottom - top - 4.0).max(1.0),
            );
            let ys = LinearScale::new(
                (view.y0, view.y1),
                (geo.plot.y + geo.plot.height, geo.plot.y),
            );
            geo.y_ticks = ticks
                .iter()
                .zip(labels)
                .map(|(v, l)| (*v, ys.map(*v), l))
                .collect();
            if self.mirrored() {
                geo.plot = mirror_rect(geo.plot, rect);
            }
            geo.x_ticks = self.x_tick_list(view, geo.plot, &label_style);
        }
        let place = |s: LegendSlot| {
            let item = LayoutRect::new(
                rect.x + m.padding + s.x,
                bottom + s.line as f32 * m.legend,
                s.width,
                m.legend,
            );
            // Right to left, the legend starts at the right.
            if self.rtl {
                mirror_rect(item, rect)
            } else {
                item
            }
        };
        geo.legend = legend.items.iter().map(|(s, i)| (place(*s), *i)).collect();
        geo.legend_more = legend.more.map(|(s, rest)| (place(s), rest));
        geo
    }

    /// Geometry used only for export: the plot takes up all of `plot`.
    #[cfg(feature = "image-png")]
    pub(super) fn geometry_for_plot(&self, plot: LayoutRect) -> ChartGeometry {
        let view = self.current_view();
        let ys = LinearScale::new((view.y0, view.y1), (plot.y + plot.height, plot.y));
        let (ticks, d) = self.y_tick_list(view);
        ChartGeometry {
            title: None,
            plot,
            legend: Vec::new(),
            legend_more: None,
            y_ticks: ticks
                .iter()
                .map(|v| (*v, ys.map(*v), self.tick_text(*v, d)))
                .collect(),
            x_ticks: Vec::new(),
            view,
        }
    }

    pub(super) fn x_tick_list(
        &self,
        view: View,
        plot: LayoutRect,
        style: &iron_engine_core::core::metrics::TypeStyle,
    ) -> Vec<(f32, String)> {
        let xs = LinearScale::new((view.x0, view.x1), self.x_range(plot));
        let target = ((plot.width / 90.0).floor() as usize).clamp(2, 10);
        let mut out: Vec<(f32, String)> = match &self.x_axis {
            XAxis::Category(_) => {
                let n = self.category_count();
                let lo = view.x0.ceil().max(0.0) as usize;
                let hi = (view.x1.floor().max(0.0) as usize).min(n.saturating_sub(1));
                if n == 0 || lo > hi {
                    return Vec::new();
                }
                // The spacing is known before the labels, so
                // only the labels kept are made. Every category's label was
                // shaped to find the widest (100,000 categories: 23 s in a
                // debug build).
                let gap = (xs.map(1.0) - xs.map(0.0)).abs();
                let widest = self.widest_category(lo, hi, style);
                let k = ((widest + 8.0) / gap.max(1e-3)).ceil().max(1.0) as usize;
                return (lo..=hi)
                    .step_by(k)
                    .map(|i| (xs.map(i as f64), self.x_text(i as f64)))
                    .collect();
            }
            XAxis::Time => {
                let (ticks, unit) = time_ticks(view.x0, view.x1, target);
                ticks
                    .into_iter()
                    .map(|t| (xs.map(t), format_time_in(t, unit, self.strings)))
                    .collect()
            }
            XAxis::Linear => {
                let t = nice_ticks(view.x0, view.x1, target);
                let d = tick_decimals(t.step);
                t.values
                    .into_iter()
                    .filter(|v| *v >= view.x0 - 1e-9 && *v <= view.x1 + 1e-9)
                    .map(|v| (xs.map(v), self.tick_text(v, d)))
                    .collect()
            }
        };
        // Labels that would overlap are dropped (keeps one in every k).
        let widest = out
            .iter()
            .map(|(_, l)| TextLayout::shape_styled(l, style).width)
            .fold(0.0f32, f32::max);
        if out.len() > 1 {
            // Not at least 1 dp: closer labels need a larger step
            // (with 1 dp, 12,500 overlapping labels were kept).
            let gap = (out[1].0 - out[0].0).abs().max(1e-3);
            let k = ((widest + 8.0) / gap).ceil().max(1.0) as usize;
            if k > 1 {
                out = out.into_iter().step_by(k).collect();
            }
        }
        out
    }
}

impl Md3Chart {
    /// Width (dp) of the widest category label in `lo..=hi`.
    /// Up to 64 labels are all shaped; beyond that, the longest one (in
    /// characters) and 63 spread over the range, which is linear in the
    /// count and shapes a fixed number of labels.
    fn widest_category(
        &self,
        lo: usize,
        hi: usize,
        style: &iron_engine_core::core::metrics::TypeStyle,
    ) -> f32 {
        const SHAPED: usize = 64;
        let width = |i: usize| TextLayout::shape_styled(&self.x_text(i as f64), style).width;
        let count = hi + 1 - lo;
        if count <= SHAPED {
            return (lo..=hi).map(width).fold(0.0, f32::max);
        }
        let cats = self.categories().unwrap_or(&[]);
        let longest = (lo..=hi)
            .max_by_key(|i| cats.get(*i).map_or(0, |c| c.chars().count()))
            .unwrap_or(lo);
        let step = count / (SHAPED - 1);
        (lo..=hi)
            .step_by(step.max(1))
            .take(SHAPED - 1)
            .chain([longest])
            .map(width)
            .fold(0.0, f32::max)
    }
}

impl ChartData {
    /// (category/x, value/y). In horizontal bars the first maps to
    /// the vertical (top to bottom) and the second to the horizontal.
    pub(super) fn scales(&self, geo: &ChartGeometry) -> (LinearScale, LinearScale) {
        let p = geo.plot;
        if self.is_horizontal() {
            return (
                LinearScale::new((geo.view.x0, geo.view.x1), (p.y, p.y + p.height)),
                LinearScale::new((geo.view.y0, geo.view.y1), self.x_range(p)),
            );
        }
        (
            LinearScale::new((geo.view.x0, geo.view.x1), self.x_range(p)),
            LinearScale::new((geo.view.y0, geo.view.y1), (p.y + p.height, p.y)),
        )
    }

    /// The horizontal range of `plot`, from the right when mirrored.
    pub(super) fn x_range(&self, plot: LayoutRect) -> (f32, f32) {
        if self.mirrored() {
            (plot.x + plot.width, plot.x)
        } else {
            (plot.x, plot.x + plot.width)
        }
    }
}

/// `r` mirrored inside `within` (right to left).
fn mirror_rect(r: LayoutRect, within: LayoutRect) -> LayoutRect {
    LayoutRect::new(
        within.x + within.x + within.width - (r.x + r.width),
        r.y,
        r.width,
        r.height,
    )
}

impl Md3Chart {
    /// Position in dp of point `(s, i)`.
    pub fn point_position(&self, geo: &ChartGeometry, s: usize, i: usize) -> Option<(f32, f32)> {
        let (x, y) = self.point(s, i)?;
        let p = geo.plot;
        if self.kind.is_radial() {
            let (a0, a1) = self.slice_angles(i, 1.0)?;
            let mid = (a0 + a1) * 0.5;
            let (cx, cy, r, _) = self.radial(p);
            let rr = if self.kind == ChartKind::Donut {
                r * 0.8
            } else {
                r * 0.6
            };
            return Some((cx + rr * mid.cos(), cy + rr * mid.sin()));
        }
        let (xs, ys) = self.scales(geo);
        if self.kind == ChartKind::Bar && !self.is_line_series(s) {
            let (bx, bw) = self.bar_rect_x(geo, s, i);
            let v = self.value_y(s, i).unwrap_or(y);
            if self.is_horizontal() {
                return Some((ys.map(v), bx + bw * 0.5));
            }
            return Some((bx + bw * 0.5, ys.map(v)));
        }
        let v = self.value_y(s, i).unwrap_or(y);
        // A line of the combined chart is at category `i`.
        let x = if self.kind == ChartKind::Bar {
            i as f64
        } else {
            x
        };
        Some((xs.map(x), self.y_scale_for(geo, s).map(v)))
    }
}

impl ChartData {
    /// Start and width of bar `(s, i)` along the category axis.
    pub(super) fn bar_rect_x(&self, geo: &ChartGeometry, s: usize, i: usize) -> (f32, f32) {
        let (xs, _) = self.scales(geo);
        // Point `i` of a bar series is category `i`, as for
        // the hit test, the tooltip, the stacks and the table; the bar was
        // drawn at the point's x, so a point whose x was not its index was
        // drawn in one category and found in another.
        let x = i as f64;
        let band = (xs.map(x + 0.5) - xs.map(x - 0.5)).abs();
        let group = band * 0.72;
        // Stacked bars share one band; grouped bars get one per bar series.
        let (n, slot) = if self.is_stacked() {
            (1.0, 0.0)
        } else {
            let n = self.bar_count().max(1);
            // Right to left, the first series is the rightmost bar.
            let slot = if self.mirrored() {
                n.saturating_sub(1 + s)
            } else {
                s
            };
            (n as f32, slot as f32)
        };
        let w = group / n;
        (xs.map(x) - group * 0.5 + w * slot + w * 0.08, w * 0.84)
    }

    /// Rectangle (dp) of bar `(s, i)` grown by `progress` from
    /// the baseline (stacked or not, vertical or horizontal).
    pub(super) fn bar_rect(
        &self,
        geo: &ChartGeometry,
        s: usize,
        i: usize,
        progress: f32,
    ) -> Option<LayoutRect> {
        let (_, y) = self.point(s, i)?;
        let (_, vs) = self.scales(geo);
        let (pos, w) = self.bar_rect_x(geo, s, i);
        let base_v = 0.0f64.clamp(geo.view.y0, geo.view.y1);
        let b = vs.map(base_v);
        let (v0, v1) = self.stack_of(s, i).unwrap_or((base_v, y));
        let a = b + (vs.map(v0) - b) * progress;
        let c = b + (vs.map(v1) - b) * progress;
        let (lo, hi) = if a < c { (a, c) } else { (c, a) };
        Some(if self.is_horizontal() {
            LayoutRect::new(lo, pos, (hi - lo).max(0.0), w)
        } else {
            LayoutRect::new(pos, lo, w, (hi - lo).max(0.0))
        })
    }

    pub(super) fn slice_angles(&self, i: usize, progress: f32) -> Option<(f32, f32)> {
        let prefix = self.pie_prefix();
        let total = prefix.last().copied().unwrap_or(0.0);
        let (before, after) = (*prefix.get(i)?, *prefix.get(i + 1)?);
        if total <= 0.0 {
            return None;
        }
        let tau = std::f32::consts::TAU * progress.clamp(0.0, 1.0);
        let start = -std::f32::consts::FRAC_PI_2 + (before / total) as f32 * tau;
        let sweep = ((after - before) / total) as f32 * tau;
        Some((start, start + sweep))
    }

    /// The slice at angle `a` (radians from 12 o'clock minus
    /// a quarter turn, as `slice_angles`), by binary search in the running
    /// sums; the hit test tried every slice, each summing the ones before.
    pub(super) fn slice_at(&self, a: f32) -> Option<usize> {
        let prefix = self.pie_prefix();
        let total = prefix.last().copied().unwrap_or(0.0);
        if !(total > 0.0 && a.is_finite()) {
            return None;
        }
        let tau = std::f32::consts::TAU;
        let f = f64::from((a + std::f32::consts::FRAC_PI_2) / tau) * total;
        // First running sum above `f`; the slice before it holds `f` (empty
        // slices have equal sums on both sides and are skipped).
        let k = prefix.partition_point(|v| *v <= f);
        let i = k.checked_sub(1)?;
        (i + 1 < prefix.len()).then_some(i)
    }
}
