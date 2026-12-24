#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! Data: series, stacks, extents, summary and export.

use super::*;

/// What is derived from [`ChartData`], computed on first use
/// and kept until the revision changes. One cache with one key, read by the
/// widget and by the rasterization job alike: the extents (scanned on every
/// geometry key, P1), the bubble maximum (refolded per point, P2), the
/// secondary window, the stacks and the sorted flags had four caches
/// with different keys, or none.
#[derive(Debug, Default)]
pub(super) struct Derived {
    revision: u64,
    sorted: OnceLock<Arc<[bool]>>,
    stacks: OnceLock<Stacks>,
    bubble_max: OnceLock<f64>,
    secondary: OnceLock<(f64, f64)>,
    full_view: OnceLock<View>,
    /// Running sums of the pie slices (`n + 1` values); each
    /// slice summed the ones before it (O(n²) per drawing and per hit).
    pie_prefix: OnceLock<Arc<[f64]>>,
    /// The accessible summary (rebuilt O(N) on every
    /// accessibility pass).
    summary: OnceLock<String>,
    /// The scatter points indexed for the hit test (a grid).
    scatter_tree: OnceLock<Arc<point_grid::PointGrid>>,
    /// Hit tests asked of this revision.
    hits: std::sync::atomic::AtomicU32,
}

impl ChartData {
    /// Right to left, the x axis runs from the right (categories,
    /// time and the order of the series), the y labels and the legend go
    /// to the other side and the arrows follow the screen. A pie keeps its
    /// direction and a scatter its numeric x (they are not a sequence read
    /// from the start of the line).
    pub(super) fn mirrored(&self) -> bool {
        self.rtl && !self.kind.is_radial() && self.kind != ChartKind::Scatter
    }

    /// The derived values of this revision.
    pub(super) fn derived(&self) -> Arc<Derived> {
        let mut kept = self.derived.lock().unwrap_or_else(|e| e.into_inner());
        if kept.revision != self.revision {
            *kept = Arc::new(Derived {
                revision: self.revision,
                ..Derived::default()
            });
        }
        Arc::clone(&kept)
    }
}

impl Md3Chart {
    pub(super) fn alloc_ids(&mut self) {
        let cols = self.columns();
        self.header_ids = (0..cols).map(|_| WidgetId::next()).collect();
        self.cell_ids = (0..TABLE_WINDOW * (cols + 1))
            .map(|_| WidgetId::next())
            .collect();
    }
}

impl ChartData {
    /// Table columns: x/category and one per series.
    pub(super) fn columns(&self) -> usize {
        1 + self.series.len()
    }

    pub(super) fn rows(&self) -> usize {
        self.series
            .iter()
            .map(|s| s.points.len())
            .max()
            .unwrap_or(0)
    }

    pub(super) fn point(&self, s: usize, i: usize) -> Option<(f64, f64)> {
        self.series.get(s)?.points.get(i).copied()
    }

    // ------------------------------------------------- variations

    /// Kind name with the variation (accessible summary).
    pub(super) fn display_name(&self) -> &'static str {
        match (self.kind, self.stacking, self.orientation) {
            (ChartKind::Bar, _, _) if self.line_from.is_some() => self.strings.chart_combo_full,
            (ChartKind::Bar, Stacking::Stacked, Orientation::Horizontal) => {
                self.strings.chart_bar_h_stacked
            }
            (ChartKind::Bar, Stacking::Percent, Orientation::Horizontal) => {
                self.strings.chart_bar_h_percent
            }
            (ChartKind::Bar, Stacking::None, Orientation::Horizontal) => self.strings.chart_bar_h,
            (ChartKind::Bar, Stacking::Stacked, _) => self.strings.chart_bar_stacked,
            (ChartKind::Bar, Stacking::Percent, _) => self.strings.chart_bar_percent,
            (ChartKind::Area, Stacking::Stacked, _) => self.strings.chart_area_stacked,
            (ChartKind::Area, Stacking::Percent, _) => self.strings.chart_area_percent,
            (ChartKind::Scatter, _, _) if !self.bubble_sizes.is_empty() => {
                self.strings.chart_bubble
            }
            (ChartKind::Line, _, _) if self.curve == Curve::Step => self.strings.chart_line_step,
            (ChartKind::Line, _, _) if self.curve == Curve::Smooth => {
                self.strings.chart_line_smooth
            }
            (kind, _, _) => kind.name_in(self.strings),
        }
    }

    /// Stacked bars or areas.
    pub(super) fn is_stacked(&self) -> bool {
        self.stacking != Stacking::None && matches!(self.kind, ChartKind::Bar | ChartKind::Area)
    }

    /// Horizontal bars (the combined chart is always vertical).
    pub(super) fn is_horizontal(&self) -> bool {
        self.kind == ChartKind::Bar
            && self.orientation == Orientation::Horizontal
            && self.line_from.is_none()
    }

    /// Series drawn as bars (in the combined chart, the first ones).
    pub(super) fn bar_count(&self) -> usize {
        self.line_from
            .unwrap_or(self.series.len())
            .min(self.series.len())
    }

    /// Line series of the combined chart.
    pub(super) fn is_line_series(&self, s: usize) -> bool {
        self.kind == ChartKind::Bar && s >= self.bar_count()
    }

    /// Lines of the combined chart on the secondary axis.
    pub(super) fn has_secondary(&self) -> bool {
        self.secondary && self.line_from.is_some() && self.bar_count() < self.series.len()
    }

    /// Series that go into the stack.
    pub(super) fn stack_members(&self) -> usize {
        if self.kind == ChartKind::Bar {
            self.bar_count()
        } else {
            self.series.len()
        }
    }

    /// Whether series `si` has ascending x (computed once per revision).
    pub(super) fn series_sorted(&self, si: usize) -> bool {
        self.derived()
            .sorted
            .get_or_init(|| self.series.iter().map(|s| x_sorted(&s.points)).collect())
            .get(si)
            .copied()
            .unwrap_or(false)
    }

    /// `(base, top)` of each stacked point (in %, in the 100 % mode).
    pub(super) fn stacks(&self) -> Stacks {
        Arc::clone(self.derived().stacks.get_or_init(|| self.compute_stacks()))
    }

    fn compute_stacks(&self) -> Stacks {
        let n = self.stack_members();
        let rows = self.series[..n]
            .iter()
            .map(|s| s.points.len())
            .max()
            .unwrap_or(0);
        let mut totals = vec![0.0f64; rows];
        if self.stacking == Stacking::Percent {
            for s in &self.series[..n] {
                for (i, (_, y)) in s.points.iter().enumerate() {
                    if y.is_finite() {
                        totals[i] += y.abs();
                    }
                }
            }
        }
        let mut pos = vec![0.0f64; rows];
        let mut neg = vec![0.0f64; rows];
        let out: Vec<Vec<(f64, f64)>> = self.series[..n]
            .iter()
            .map(|s| {
                s.points
                    .iter()
                    .enumerate()
                    .map(|(i, (_, y))| {
                        let mut v = if y.is_finite() { *y } else { 0.0 };
                        if self.stacking == Stacking::Percent {
                            v = if totals[i] > 0.0 {
                                v / totals[i] * 100.0
                            } else {
                                0.0
                            };
                        }
                        let acc = if v >= 0.0 { &mut pos[i] } else { &mut neg[i] };
                        let base = *acc;
                        *acc += v;
                        (base, *acc)
                    })
                    .collect()
            })
            .collect();
        Arc::new(out)
    }

    /// `(base, top)` of point `(s, i)` when stacked.
    pub(super) fn stack_of(&self, s: usize, i: usize) -> Option<(f64, f64)> {
        if !self.is_stacked() || s >= self.stack_members() {
            return None;
        }
        self.stacks().get(s)?.get(i).copied()
    }

    /// Drawn value of `(s, i)`: the top of the stack or its own y.
    pub(super) fn value_y(&self, s: usize, i: usize) -> Option<f64> {
        match self.stack_of(s, i) {
            Some((_, top)) => Some(top),
            None => self.point(s, i).map(|p| p.1),
        }
    }

    /// Radius (dp) of scatter point `(s, i)` (bubbles by area, the largest one
    /// `bubble_max` dp: the theme's).
    pub(super) fn point_radius(&self, s: usize, i: usize, bubble_max: f32) -> f32 {
        if self.bubble_sizes.is_empty() {
            return 3.5;
        }
        let max = *self.derived().bubble_max.get_or_init(|| {
            self.bubble_sizes
                .iter()
                .flatten()
                .filter(|v| v.is_finite())
                .fold(0.0f64, |m, v| m.max(v.abs()))
        });
        let v = self
            .bubble_sizes
            .get(s)
            .and_then(|z| z.get(i))
            .copied()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .abs();
        if max <= 0.0 {
            return 3.5;
        }
        ((v / max).sqrt() as f32 * bubble_max).max(2.0)
    }

    pub(super) fn bubble_size(&self, s: usize, i: usize) -> Option<f64> {
        self.bubble_sizes.get(s)?.get(i).copied()
    }

    /// Window (y0, y1) of the secondary axis.
    pub(super) fn secondary_view(&self) -> (f64, f64) {
        *self
            .derived()
            .secondary
            .get_or_init(|| self.compute_secondary_view())
    }

    fn compute_secondary_view(&self) -> (f64, f64) {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for s in &self.series[self.bar_count()..] {
            for (_, y) in &s.points {
                if y.is_finite() {
                    lo = lo.min(*y);
                    hi = hi.max(*y);
                }
            }
        }
        if lo > hi {
            (lo, hi) = (0.0, 1.0);
        }
        let t = nice_ticks(lo.min(0.0), hi.max(0.0), 5);
        (t.min, t.max)
    }
}

impl Md3Chart {
    /// Ticks of the secondary axis: value, y in dp and label.
    pub(super) fn secondary_ticks(&self, plot: LayoutRect) -> Vec<(f64, f32, String)> {
        if !self.has_secondary() {
            return Vec::new();
        }
        let (y0, y1) = self.secondary_view();
        let t = nice_ticks(y0, y1, 5);
        let d = tick_decimals(t.step);
        let ys = LinearScale::new((y0, y1), (plot.y + plot.height, plot.y));
        t.values
            .into_iter()
            .filter(|v| *v >= y0 - t.step * 1e-6 && *v <= y1 + t.step * 1e-6)
            .map(|v| (v, ys.map(v), self.tick_text(v, d)))
            .collect()
    }
}

impl ChartData {
    /// y scale of series `s` (secondary for the lines of the combined chart).
    pub(super) fn y_scale_for(&self, geo: &ChartGeometry, s: usize) -> LinearScale {
        let (_, ys) = self.scales(geo);
        if self.has_secondary() && self.is_line_series(s) {
            let p = geo.plot;
            return LinearScale::new(self.secondary_view(), (p.y + p.height, p.y));
        }
        ys
    }

    pub(super) fn categories(&self) -> Option<&[String]> {
        match &self.x_axis {
            XAxis::Category(c) => Some(c),
            _ => None,
        }
    }

    pub(super) fn category_count(&self) -> usize {
        self.categories()
            .map(<[String]>::len)
            .unwrap_or(0)
            .max(self.rows())
    }

    pub(super) fn pie_total(&self) -> f64 {
        self.pie_prefix().last().copied().unwrap_or(0.0)
    }

    /// The point index (a grid), from the second hit test of a
    /// revision on. The 2-d tree read and sorted every point (about 43 ms
    /// for a million, against 2 ms for one scan), so data that change on
    /// every frame are scanned and never pay for a tree.
    pub(super) fn scatter_tree(&self) -> Option<Arc<point_grid::PointGrid>> {
        let d = self.derived();
        let asked = d.hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if asked == 0 && d.scatter_tree.get().is_none() {
            return None;
        }
        Some(Arc::clone(d.scatter_tree.get_or_init(|| {
            let series: Vec<&[(f64, f64)]> =
                self.series.iter().map(|s| s.points.as_slice()).collect();
            Arc::new(point_grid::PointGrid::build(&series))
        })))
    }

    /// `prefix[i]` is the sum of the slices before `i`.
    pub(super) fn pie_prefix(&self) -> Arc<[f64]> {
        Arc::clone(self.derived().pie_prefix.get_or_init(|| {
            let mut sum = 0.0;
            let mut out = vec![0.0];
            if let Some(s) = self.series.first() {
                out.reserve(s.points.len());
                for p in &s.points {
                    sum += slice_value(p.1);
                    out.push(sum);
                }
            }
            out.into()
        }))
    }

    /// Centre, outer and inner radius of a pie or donut in
    /// `plot`. It was written in four places (drawing, hit test, point
    /// position, tooltip), and the radius went negative below 8 dp.
    pub(super) fn radial(&self, plot: LayoutRect) -> (f32, f32, f32, f32) {
        let (cx, cy) = (plot.x + plot.width * 0.5, plot.y + plot.height * 0.5);
        let r = (plot.width * 0.5 - 4.0).max(0.0);
        let inner = if self.kind == ChartKind::Donut {
            r * 0.6
        } else {
            0.0
        };
        (cx, cy, r, inner)
    }

    /// The share (%) of a slice of value `y`. A negative or
    /// NaN slice is not drawn (`slice_angles`), so it has no share; the
    /// summary and the tooltip said "-50 %".
    pub(super) fn pie_share(&self, y: f64) -> f64 {
        let total = self.pie_total();
        if total > 0.0 {
            slice_value(y) / total * 100.0
        } else {
            0.0
        }
    }
}

impl Md3Chart {
    // --------------------------------------------------------------- texts

    /// Number formatted by the chart's format.
    pub fn format_value(&self, v: f64) -> String {
        self.number_format.format(v)
    }

    /// x label of a point (category, date or number).
    pub fn x_text(&self, x: f64) -> String {
        match &self.x_axis {
            XAxis::Category(c) => {
                let i = x.round().max(0.0) as usize;
                c.get(i).cloned().unwrap_or_else(|| format!("{}", i + 1))
            }
            XAxis::Time => format_datetime_in(x, self.strings),
            XAxis::Linear => self.number_format.format(x),
        }
    }

    /// Text of the active point (tooltip and node value).
    pub fn active_text(&self) -> Option<String> {
        let (s, i) = self.active?;
        let (x, y) = self.point(s, i)?;
        let name = &self.series.get(s)?.name;
        Some(match self.kind {
            ChartKind::Pie | ChartKind::Donut => {
                let pct = self.pie_share(y);
                format!(
                    "{}: {} ({} %)",
                    self.x_text(x),
                    self.format_value(y),
                    self.number_format
                        .clone()
                        .with_fraction_digits(0, 1)
                        .format(pct)
                )
            }
            ChartKind::Scatter => {
                let mut t = format!(
                    "{name}: {} = {}, {} = {}",
                    self.x_label,
                    self.x_text(x),
                    self.y_label,
                    self.format_value(y)
                );
                if let Some(z) = self.bubble_size(s, i) {
                    t.push_str(&format!(
                        ", {} = {}",
                        fill(self.strings.chart_bubble_size, &[name]),
                        self.format_value(z)
                    ));
                }
                t
            }
            _ if self.stacking == Stacking::Percent && self.stack_of(s, i).is_some() => {
                let (b, top) = self.stack_of(s, i).unwrap_or((0.0, 0.0));
                format!(
                    "{name}, {}: {} ({} %)",
                    self.x_text(x),
                    self.format_value(y),
                    NumberFormat::for_locale(Locale::default())
                        .with_fraction_digits(0, 1)
                        .format((top - b).abs())
                )
            }
            _ => format!("{name}, {}: {}", self.x_text(x), self.format_value(y)),
        })
    }

    /// Summary for screen readers.
    pub fn summary(&self) -> String {
        self.data
            .derived()
            .summary
            .get_or_init(|| self.compute_summary())
            .clone()
    }

    fn compute_summary(&self) -> String {
        // At most this many slices or series are read out; the
        // summary listed them all (5,000 slices made one description).
        const LISTED: usize = 12;
        let points: usize = self.series.iter().map(|s| s.points.len()).sum();
        let mut out = String::new();
        let n = self.series.len();
        if self.kind.is_radial() {
            let total = self.pie_total();
            let rows = self.rows();
            // "1 slice", not "1 slices".
            out.push_str(&fill(
                if self.strings.is_singular(rows as f64) {
                    self.strings.chart_summary_pie_one
                } else {
                    self.strings.chart_summary_pie
                },
                &[
                    self.kind.name_in(self.strings),
                    &rows.to_string(),
                    &self.format_value(total),
                ],
            ));
            if let Some(s) = self.series.first() {
                for (x, y) in s.points.iter().take(LISTED) {
                    let pct = self.pie_share(*y);
                    out.push_str(&fill(
                        self.strings.chart_summary_slice,
                        &[&self.x_text(*x), &format!("{pct:.0}")],
                    ));
                }
                if let Some(more) = s.points.len().checked_sub(LISTED).filter(|n| *n > 0) {
                    out.push_str(&self.more_text(more));
                }
            }
            return out;
        }
        out.push_str(&fill(
            if self.strings.is_singular(points as f64) {
                self.strings.chart_summary_one
            } else {
                self.strings.chart_summary
            },
            &[
                self.display_name(),
                &n.to_string(),
                if self.strings.is_singular(n as f64) {
                    self.strings.chart_series_one
                } else {
                    self.strings.chart_series_many
                },
                &points.to_string(),
            ],
        ));
        for s in self.series.iter().take(LISTED) {
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for (_, y) in &s.points {
                if y.is_finite() {
                    lo = lo.min(*y);
                    hi = hi.max(*y);
                }
            }
            if lo > hi {
                continue;
            }
            out.push_str(&fill(
                self.strings.chart_series_range,
                &[&s.name, &self.format_value(lo), &self.format_value(hi)],
            ));
            if let Some((_, last)) = s.points.last() {
                out.push_str(&fill(
                    self.strings.chart_series_last,
                    &[&self.format_value(*last)],
                ));
            }
            out.push('.');
        }
        if let Some(more) = n.checked_sub(LISTED).filter(|n| *n > 0) {
            out.push_str(&self.more_text(more));
        }
        out
    }

    /// " … and N more.", in the singular for one.
    fn more_text(&self, more: usize) -> String {
        let template = if self.strings.is_singular(more as f64) {
            self.strings.chart_more_one
        } else {
            self.strings.chart_more
        };
        fill(template, &[&more.to_string()])
    }

    /// Data as CSV (RFC 4180, comma and decimal point): one x column and one
    /// per series.
    pub fn export_csv(&self) -> String {
        let quote = |s: &str| {
            if s.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.to_owned()
            }
        };
        let mut out = quote(&self.x_label);
        for s in &self.series {
            out.push(',');
            out.push_str(&quote(&s.name));
        }
        // Bubbles get a size column per series.
        let bubbles = self.kind == ChartKind::Scatter && !self.bubble_sizes.is_empty();
        if bubbles {
            for s in &self.series {
                out.push(',');
                out.push_str(&quote(&fill(self.strings.chart_bubble_size, &[&s.name])));
            }
        }
        out.push_str("\r\n");
        for (x, at) in self.csv_rows() {
            let label = match &self.x_axis {
                XAxis::Category(_) => self.x_text(x),
                // ISO 8601 in every locale.
                XAxis::Time => format_datetime_in(x, UiStrings::of_export(self.locale)),
                XAxis::Linear => format!("{x}"),
            };
            out.push_str(&quote(&label));
            for (s, i) in self.series.iter().zip(&at) {
                out.push(',');
                if let Some((_, y)) = i.and_then(|i| s.points.get(i)) {
                    out.push_str(&format!("{y}"));
                }
            }
            if bubbles {
                for (si, i) in at.iter().enumerate() {
                    out.push(',');
                    if let Some(z) = i.and_then(|i| self.bubble_size(si, i)) {
                        out.push_str(&format!("{z}"));
                    }
                }
            }
            out.push_str("\r\n");
        }
        out
    }

    /// The CSV rows: an x and, per series, the index of its point there.
    /// Series that share x (the same x at each index, as
    /// [`Series::from_values`] makes them, or categories) have one row per
    /// index. Otherwise one row per distinct x, in order; the
    /// rows were by index, under the first series' x, so a value was
    /// written next to another series' x.
    fn csv_rows(&self) -> Vec<(f64, Vec<Option<usize>>)> {
        let shared = self.categories().is_some()
            || self.series.windows(2).all(|w| match w {
                [a, b] => a
                    .points
                    .iter()
                    .zip(&b.points)
                    .all(|(p, q)| p.0.to_bits() == q.0.to_bits()),
                _ => true,
            });
        if shared {
            return (0..self.rows())
                .map(|i| {
                    let x = self
                        .series
                        .iter()
                        .find_map(|s| s.points.get(i).map(|p| p.0))
                        .unwrap_or(i as f64);
                    let at = self
                        .series
                        .iter()
                        .map(|s| (i < s.points.len()).then_some(i))
                        .collect();
                    (x, at)
                })
                .collect();
        }
        let mut xs: Vec<f64> = self
            .series
            .iter()
            .flat_map(|s| s.points.iter().map(|p| p.0))
            .filter(|x| x.is_finite())
            .collect();
        xs.sort_by(f64::total_cmp);
        xs.dedup();
        let index: Vec<std::collections::HashMap<u64, usize>> = self
            .series
            .iter()
            .map(|s| {
                let mut m = std::collections::HashMap::with_capacity(s.points.len());
                for (i, p) in s.points.iter().enumerate() {
                    m.entry(p.0.to_bits()).or_insert(i);
                }
                m
            })
            .collect();
        xs.into_iter()
            .map(|x| {
                let at = index.iter().map(|m| m.get(&x.to_bits()).copied()).collect();
                (x, at)
            })
            .collect()
    }

    /// PNG (RGBA) of the plot area at `width` × `height` dp, at 1 px per
    /// dp, over the theme's surface color. Without the axis texts.
    #[cfg(feature = "image-png")]
    pub fn export_png(
        &self,
        width: f32,
        height: f32,
        theme: &ThemeManager,
    ) -> Result<Vec<u8>, iron_engine_core::image::ImageError> {
        let plot = LayoutRect::new(0.0, 0.0, width.max(1.0), height.max(1.0));
        let geo = self.geometry_for_plot(plot);
        let mut canvas = Canvas2D::new(plot.width, plot.height, 1.0);
        canvas.clear(CanvasColor::from_argb(theme.scheme().surface.0));
        self.draw_plot(
            &mut canvas,
            &geo,
            theme,
            1.0,
            self.entry_progress(),
            true,
            self.metrics.components().chart.bubble_max,
        );
        let (w, h) = canvas.size_px();
        let mut rgba = canvas.pixels().to_vec();
        for px in rgba.as_chunks_mut::<4>().0 {
            let a = px[3];
            if a != 0 && a != 255 {
                for c in &mut px[..3] {
                    *c = ((*c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                }
            }
        }
        iron_engine_core::image::encode_png_rgba(w, h, &rgba)
    }

    // ------------------------------------------------------------- domain

    pub(super) fn x_extent(&self) -> (f64, f64) {
        if self.categories().is_some() {
            return (-0.5, self.category_count().max(1) as f64 - 0.5);
        }
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for s in &self.series {
            for (x, _) in &s.points {
                if x.is_finite() {
                    lo = lo.min(*x);
                    hi = hi.max(*x);
                }
            }
        }
        if lo > hi {
            (0.0, 1.0)
        } else if lo == hi {
            (lo - 1.0, hi + 1.0)
        } else {
            (lo, hi)
        }
    }

    pub(super) fn y_extent(&self) -> (f64, f64) {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        if self.is_stacked() {
            for (b, t) in self.stacks().iter().flatten() {
                lo = lo.min(b.min(*t));
                hi = hi.max(b.max(*t));
            }
        }
        let primary = if self.has_secondary() {
            self.bar_count()
        } else {
            self.series.len()
        };
        let skip = if self.is_stacked() {
            self.stack_members()
        } else {
            0
        };
        for s in self.series[..primary].iter().skip(skip) {
            for (_, y) in &s.points {
                if y.is_finite() {
                    lo = lo.min(*y);
                    hi = hi.max(*y);
                }
            }
        }
        if lo > hi {
            return (0.0, 1.0);
        }
        if matches!(self.kind, ChartKind::Bar | ChartKind::Area) {
            lo = lo.min(0.0);
            hi = hi.max(0.0);
        }
        (lo, hi)
    }

    /// Full window (y rounded to the ticks; linear x too).
    pub fn full_view(&self) -> View {
        *self
            .data
            .derived()
            .full_view
            .get_or_init(|| self.compute_full_view())
    }

    fn compute_full_view(&self) -> View {
        let (x0, x1) = self.x_extent();
        let (x0, x1) = match (&self.x_axis, self.kind) {
            (XAxis::Linear, ChartKind::Scatter) => {
                let t = nice_ticks(x0, x1, 6);
                (t.min, t.max)
            }
            _ => (x0, x1),
        };
        let (y0, y1) = self.y_extent();
        let t = nice_ticks(y0, y1, 5);
        View {
            x0,
            x1,
            y0: t.min,
            y1: t.max,
        }
    }

    pub(super) fn current_view(&self) -> View {
        self.view.unwrap_or_else(|| self.full_view())
    }

    // ------------------------------------------------------------- geometry

    pub(super) fn type_style(&self, role: TypeRole) -> iron_engine_core::core::metrics::TypeStyle {
        self.metrics.type_style(role)
    }

    pub(super) fn y_tick_list(&self, view: View) -> (Vec<f64>, u8) {
        let t = nice_ticks(view.y0, view.y1, 5);
        let d = tick_decimals(t.step);
        (
            t.values
                .into_iter()
                .filter(|v| *v >= view.y0 - t.step * 1e-6 && *v <= view.y1 + t.step * 1e-6)
                .collect(),
            d,
        )
    }

    pub(super) fn tick_text(&self, v: f64, decimals: u8) -> String {
        self.number_format
            .clone()
            .with_fraction_digits(decimals, decimals)
            .format(v)
    }
}

/// What a pie slice of value `y` counts for: nothing when it
/// is negative or not a number.
pub(super) fn slice_value(y: f64) -> f64 {
    if y.is_finite() {
        y.max(0.0)
    } else {
        0.0
    }
}
