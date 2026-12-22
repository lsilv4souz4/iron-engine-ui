//! Frame geometry.

use super::*;

// ---------------------------------------------------------------- moldura

#[derive(Debug, Clone, PartialEq)]
pub(super) struct PlotGeo {
    pub(super) title: Option<LayoutRect>,
    pub(super) plot: LayoutRect,
    pub(super) legend: Vec<(LayoutRect, usize)>,
    /// The last legend entry, "+N", for what did not fit.
    pub(super) legend_more: Option<(LayoutRect, usize)>,
    pub(super) x_labels: Vec<(f32, String)>,
    pub(super) y_labels: Vec<(f32, String)>,
    pub(super) grid_x: Vec<f32>,
    pub(super) grid_y: Vec<f32>,
    pub(super) x_dom: Option<(f64, f64)>,
    pub(super) y_dom: Option<(f64, f64)>,
    pub(super) x_bands: usize,
    pub(super) y_bands: usize,
    /// The x axis runs from the right (right to left, a time or
    /// band axis).
    pub(super) x_mirror: bool,
    /// Laid out right to left (handed to the kinds).
    pub(super) rtl: bool,
    /// The theme's chart sizes the geometry was made with.
    pub(super) chart: md3_design::ChartMetrics,
}

impl PlotGeo {
    pub(super) fn scales_in(&self, plot: LayoutRect) -> PlotScales {
        let range = if self.x_mirror {
            (plot.x + plot.width, plot.x)
        } else {
            (plot.x, plot.x + plot.width)
        };
        let x = if let Some(d) = self.x_dom {
            AxisMap::Linear(LinearScale::new(d, range))
        } else if self.x_bands > 0 {
            AxisMap::Bands(CategoryScale {
                count: self.x_bands,
                range,
            })
        } else {
            AxisMap::None
        };
        let y = if let Some(d) = self.y_dom {
            AxisMap::Linear(LinearScale::new(d, (plot.y + plot.height, plot.y)))
        } else if self.y_bands > 0 {
            AxisMap::Bands(CategoryScale {
                count: self.y_bands,
                range: (plot.y, plot.y + plot.height),
            })
        } else {
            AxisMap::None
        };
        PlotScales {
            plot,
            x,
            y,
            mirror: self.rtl,
            chart: self.chart,
        }
    }

    pub(super) fn scales(&self) -> PlotScales {
        self.scales_in(self.plot)
    }
}

impl<S: PlotSpec> Md3Plot<S> {
    pub(super) fn style(&self, role: TypeRole) -> iron_engine_core::core::metrics::TypeStyle {
        self.metrics.type_style(role)
    }

    pub(super) fn text_width(&self, text: &str, role: TypeRole) -> f32 {
        TextLayout::shape_styled(text, &self.style(role)).width
    }

    /// What the geometry of `rect` depends on, besides the metrics (which
    /// clear the caches in `layout`).
    pub(super) fn geo_key(&self, rect: LayoutRect) -> u64 {
        let mut h = DefaultHasher::new();
        for v in [rect.x, rect.y, rect.width, rect.height] {
            v.to_bits().hash(&mut h);
        }
        self.revision.hash(&mut h);
        self.title.hash(&mut h);
        self.legend.hash(&mut h);
        h.finish()
    }

    pub(super) fn geo(&self, rect: LayoutRect) -> Rc<PlotGeo> {
        let key = self.geo_key(rect);
        if let Some((k, g)) = self.geo_cache.borrow().as_ref() {
            if *k == key {
                return Rc::clone(g);
            }
        }
        let g = Rc::new(self.compute_geo(rect));
        *self.geo_cache.borrow_mut() = Some((key, Rc::clone(&g)));
        g
    }

    pub(super) fn compute_geo(&self, rect: LayoutRect) -> PlotGeo {
        let m = self.metrics.components().chart;
        let chrome = self.spec.chrome();
        let pad = if chrome { m.padding } else { 1.0 };
        let mut top = rect.y + pad;
        let title = if chrome && !self.title.is_empty() {
            let r = LayoutRect::new(
                rect.x + pad,
                top,
                (rect.width - 2.0 * pad).max(0.0),
                m.title,
            );
            top += m.title;
            Some(r)
        } else {
            None
        };
        let names = if chrome && self.legend {
            self.spec.legend_in(&self.number_format, self.strings)
        } else {
            Vec::new()
        };
        // The legend wraps into lines (it was one line, however
        // many names), and what does not fit is one "+N" entry.
        let label = TypeRole::LabelSmall;
        let max_lines = ((rect.height * 0.3 / m.legend) as usize).clamp(1, 3);
        let legend = crate::surface::legend_layout(
            names.len(),
            |i| m.swatch + 6.0 + names.get(i).map_or(0.0, |n| self.text_width(n, label)),
            |rest| self.text_width(&self.legend_more_text(rest), label),
            (rect.width - 2.0 * pad).max(1.0),
            m.surface_legend_gap,
            max_lines,
        );
        let bottom = rect.y + rect.height - pad - legend.lines as f32 * m.legend;
        let axes = if chrome {
            self.spec.axes()
        } else {
            PlotAxes::default()
        };
        let label = TypeRole::LabelSmall;
        // Domains and labels of the y axis (they need the width before the plot).
        let (y_dom, y_ticks, y_bands) = match &axes.y {
            PlotAxis::Linear { min, max } => {
                let t = nice_ticks(*min, *max, 5);
                let d = tick_decimals(t.step);
                let ticks: Vec<(f64, String)> = t
                    .values
                    .iter()
                    .map(|v| (*v, self.tick_text(*v, d)))
                    .collect();
                (Some((t.min, t.max)), ticks, Vec::new())
            }
            PlotAxis::Time { min, max } => {
                let (ticks, unit) = time_ticks(*min, *max, 5);
                let ticks = ticks
                    .into_iter()
                    .map(|t| (t, format_time_in(t, unit, self.strings)))
                    .collect();
                (Some((*min, *max)), ticks, Vec::new())
            }
            PlotAxis::Bands(names) => {
                // Bands shorter than the font: one label every `k` bands
                // (the others would overlap), without measuring or drawing them.
                let has_x = !matches!(axes.x, PlotAxis::None);
                let gap = if chrome { 4.0 } else { 0.0 };
                let avail = (bottom - if has_x { m.x_labels } else { 0.0 } - top - gap).max(1.0);
                let band = avail / names.len().max(1) as f32;
                let size = self.style(label).size as f32;
                let k = if band < size {
                    (size / band).ceil().max(1.0) as usize
                } else {
                    1
                };
                let kept: Vec<(usize, String)> = names
                    .iter()
                    .enumerate()
                    .step_by(k)
                    .map(|(i, n)| (i, n.clone()))
                    .collect();
                (None, Vec::new(), kept)
            }
            PlotAxis::None => (None, Vec::new(), Vec::new()),
        };
        let y_band_count = match &axes.y {
            PlotAxis::Bands(n) => n.len(),
            _ => 0,
        };
        let left_w = y_ticks
            .iter()
            .map(|(_, l)| self.text_width(l, label))
            .chain(y_bands.iter().map(|(_, l)| self.text_width(l, label)))
            .fold(0.0f32, f32::max);
        let has_y = !matches!(axes.y, PlotAxis::None);
        let has_x = !matches!(axes.x, PlotAxis::None);
        let left = rect.x + pad + if has_y { left_w.max(16.0) + 8.0 } else { 0.0 };
        let right = rect.x + rect.width - pad - if has_x { 12.0 } else { 0.0 };
        let plot_bottom = bottom - if has_x { m.x_labels } else { 0.0 };
        let gap = if chrome { 4.0 } else { 0.0 };
        let mut plot = LayoutRect::new(
            left,
            top + gap,
            (right - left).max(1.0),
            (plot_bottom - top - gap).max(1.0),
        );
        if self.spec.square() {
            let side = plot.width.min(plot.height);
            plot = LayoutRect::new(plot.x + (plot.width - side) * 0.5, plot.y, side, side);
        }
        // Right to left, the y labels' room is on the right.
        if self.rtl {
            plot = mirror_rect(plot, rect);
        }
        let (x_dom, x_bands) = match &axes.x {
            PlotAxis::Linear { min, max } => {
                let t = nice_ticks(*min, *max, 6);
                (Some((t.min, t.max)), 0)
            }
            PlotAxis::Time { min, max } => (Some((*min, *max)), 0),
            PlotAxis::Bands(n) => (None, n.len()),
            PlotAxis::None => (None, 0),
        };
        let mut geo = PlotGeo {
            title,
            plot,
            legend: Vec::new(),
            legend_more: None,
            x_labels: Vec::new(),
            y_labels: Vec::new(),
            grid_x: Vec::new(),
            grid_y: Vec::new(),
            x_dom,
            y_dom,
            x_bands,
            y_bands: y_band_count,
            x_mirror: self.x_mirrored(&axes),
            rtl: self.rtl,
            chart: m,
        };
        let sc = geo.scales();
        geo.y_labels = y_ticks
            .iter()
            .map(|(v, l)| (sc.y.map(*v), l.clone()))
            .chain(
                y_bands
                    .iter()
                    .map(|(i, l)| (sc.y.map(*i as f64), l.clone())),
            )
            .collect();
        if y_dom.is_some() {
            geo.grid_y = geo.y_labels.iter().map(|(y, _)| *y).collect();
        }
        let target = ((plot.width / 90.0).floor() as usize).clamp(2, 10);
        let mut x_labels: Vec<(f32, String)> = match &axes.x {
            PlotAxis::Linear { .. } => {
                let (lo, hi) = x_dom.unwrap_or((0.0, 1.0));
                let t = nice_ticks(lo, hi, target);
                let d = tick_decimals(t.step);
                t.values
                    .into_iter()
                    .filter(|v| *v >= lo - 1e-9 && *v <= hi + 1e-9)
                    .map(|v| (sc.x.map(v), self.tick_text(v, d)))
                    .collect()
            }
            PlotAxis::Time { min, max } => {
                let (ticks, unit) = time_ticks(*min, *max, target);
                ticks
                    .into_iter()
                    .map(|t| (sc.x.map(t), format_time_in(t, unit, self.strings)))
                    .collect()
            }
            PlotAxis::Bands(n) => n
                .iter()
                .enumerate()
                .map(|(i, l)| (sc.x.map(i as f64), l.clone()))
                .collect(),
            PlotAxis::None => Vec::new(),
        };
        let widest = x_labels
            .iter()
            .map(|(_, l)| self.text_width(l, label))
            .fold(0.0f32, f32::max);
        if x_labels.len() > 1 {
            let g = match (x_labels.first(), x_labels.get(1)) {
                (Some(a), Some(b)) => (b.0 - a.0).abs().max(1.0),
                _ => 1.0,
            };
            let k = ((widest + 8.0) / g).ceil().max(1.0) as usize;
            if k > 1 {
                x_labels = x_labels.into_iter().step_by(k).collect();
            }
        }
        if x_dom.is_some() && y_dom.is_none() {
            geo.grid_x = x_labels.iter().map(|(x, _)| *x).collect();
        }
        geo.x_labels = x_labels;
        let place = |s: crate::surface::LegendSlot| {
            let item = LayoutRect::new(
                rect.x + pad + s.x,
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

    /// Right to left, a time or band x axis runs from the right (a
    /// sequence read from the start of the line); a numeric one (a
    /// histogram's values) keeps its direction.
    pub(super) fn x_mirrored(&self, axes: &PlotAxes) -> bool {
        self.rtl && matches!(axes.x, PlotAxis::Time { .. } | PlotAxis::Bands(_))
    }

    pub(super) fn tick_text(&self, v: f64, decimals: u8) -> String {
        self.number_format
            .clone()
            .with_fraction_digits(decimals, decimals)
            .format(v)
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
