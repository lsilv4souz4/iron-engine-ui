//! Radar: one axis per category from the center, one series per
//! polygon. The value of each axis is the y of point `i` of the series.

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::{CanvasColor, Path2D};

use crate::chart::Series;
use crate::plot::{
    count_phrase, extent, palette_color, DataTable, DrawCtx, LabelAlign, Md3Plot, Measure,
    PlotLabel, PlotScales, PlotSpec, TableValue,
};
use crate::scale::nice_ticks;

/// Grid rings.
const RINGS: usize = 4;

/// Radar data.
#[derive(Debug, Clone, PartialEq)]
pub struct Radar {
    axes: Vec<String>,
    series: Vec<Series>,
    max: Option<f64>,
    /// The outer ring's value, computed once (each vertex
    /// refolded the extent of every point, and the hit test computes every
    /// anchor: quadratic per pointer move).
    outer: f64,
}

/// Radar (see [`Radar`]).
pub type Md3Radar = Md3Plot<Radar>;

impl Radar {
    /// Radar chart from the axis names and the series.
    pub fn new(axes: Vec<String>, series: Vec<Series>) -> Self {
        let mut radar = Self {
            axes,
            series,
            max: None,
            outer: 1.0,
        };
        radar.outer = radar.compute_outer();
        radar
    }

    /// Value of the outer ring (default: rounded maximum of the data).
    pub fn with_max(mut self, max: f64) -> Self {
        self.max = (max.is_finite() && max > 0.0).then_some(max);
        self.outer = self.compute_outer();
        self
    }

    /// A missing or non-finite value is no point (it drew at the
    /// centre and read "NaN").
    fn value(&self, axis: usize, s: usize) -> Option<f64> {
        self.series
            .get(s)?
            .points
            .get(axis)
            .map(|p| p.1)
            .filter(|v| v.is_finite())
    }

    fn compute_outer(&self) -> f64 {
        self.max.unwrap_or_else(|| {
            let hi = extent(
                self.series
                    .iter()
                    .flat_map(|s| s.points.iter().map(|p| p.1)),
            )
            .map(|e| e.1)
            .unwrap_or(1.0);
            let max = nice_ticks(0.0, hi.max(f64::MIN_POSITIVE), RINGS).max;
            if max.is_finite() && max > 0.0 {
                max
            } else {
                hi.max(f64::MIN_POSITIVE)
            }
        })
    }

    fn frame(sc: &PlotScales) -> (f32, f32, f32) {
        let (cx, cy) = sc.center();
        // Never past the plot, however small it is.
        let half = sc.plot.width.min(sc.plot.height) * 0.5;
        let r = (half - sc.chart.radar_label_room)
            .max(4.0)
            .min(half.max(0.0));
        (cx, cy, r)
    }

    fn angle(&self, i: usize) -> f32 {
        let n = self.axes.len().max(1) as f32;
        -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * i as f32 / n
    }

    fn vertex(&self, sc: &PlotScales, axis: usize, v: f64, k: f32) -> (f32, f32) {
        let (cx, cy, r) = Self::frame(sc);
        // A value above the outer ring stops at it (it was
        // drawn up to 1.2 times the radius, over the axis labels).
        let t = if v.is_finite() {
            (v / self.outer).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let a = self.angle(axis);
        (cx + r * t * k * a.cos(), cy + r * t * k * a.sin())
    }
}

impl Md3Plot<Radar> {
    /// Radar chart from the axis names and the series.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn radar(axes: Vec<String>, series: Vec<Series>) -> Self {
        Self::new(Radar::new(axes, series))
    }
}

impl PlotSpec for Radar {
    fn kind_name(&self) -> &'static str {
        self.kind_name_in(UiStrings::of(Locale::default()))
    }

    fn kind_name_in(&self, strings: &UiStrings) -> &'static str {
        strings.radar_name
    }

    fn radial(&self) -> bool {
        true
    }

    fn square(&self) -> bool {
        true
    }

    fn dims(&self) -> (usize, usize) {
        (self.axes.len(), self.series.len())
    }

    /// Fewer than 3 axes draw nothing, so they have no items.
    fn has_item(&self, r: usize, c: usize) -> bool {
        self.axes.len() >= 3 && r < self.axes.len() && self.value(r, c).is_some()
    }

    fn column_count(&self) -> Option<usize> {
        Some(1 + self.series.len())
    }

    fn legend(&self) -> Vec<String> {
        self.series.iter().map(|s| s.name.clone()).collect()
    }

    fn table(&self) -> DataTable {
        self.table_in(
            &NumberFormat::for_locale(Locale::default()),
            UiStrings::of(Locale::default()),
        )
    }

    fn table_in(&self, _fmt: &NumberFormat, strings: &UiStrings) -> DataTable {
        let mut headers = vec![strings.radar_axis.to_owned()];
        headers.extend(self.series.iter().map(|s| s.name.clone()));
        DataTable {
            headers,
            rows: self
                .axes
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    (
                        a.clone(),
                        (0..self.series.len())
                            .map(|s| match self.value(i, s) {
                                Some(v) => TableValue::Num(v),
                                None => TableValue::Text("—".into()),
                            })
                            .collect(),
                    )
                })
                .collect(),
        }
    }

    fn item_text(&self, r: usize, c: usize, fmt: &NumberFormat) -> String {
        let name = self.series.get(c).map(|s| s.name.as_str()).unwrap_or("");
        let axis = self.axes.get(r).map(String::as_str).unwrap_or("");
        let v = self.value(r, c).map(|v| fmt.format(v)).unwrap_or_default();
        format!("{name}, {axis}: {v}")
    }

    fn summary(&self, fmt: &NumberFormat) -> String {
        self.summary_in(fmt, UiStrings::of(Locale::default()))
    }

    fn summary_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> String {
        // Each count is a phrase in the singular for one.
        let mut out = fill(
            strings.radar_summary_parts,
            &[
                &count_phrase(
                    strings,
                    self.axes.len(),
                    strings.radar_axes_one,
                    strings.radar_axes_other,
                ),
                &self.axes.join(", "),
                &count_phrase(
                    strings,
                    self.series.len(),
                    strings.radar_series_one,
                    strings.radar_series_other,
                ),
            ],
        );
        for (s, series) in self.series.iter().enumerate() {
            let best = (0..self.axes.len())
                .filter_map(|i| self.value(i, s).map(|v| (i, v)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, v)) = best {
                out.push_str(&fill(
                    strings.radar_best,
                    &[
                        &series.name,
                        self.axes.get(i).map(String::as_str).unwrap_or(""),
                        &fmt.format(v),
                    ],
                ));
            }
        }
        out
    }

    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        let n = self.axes.len();
        if n < 3 {
            return 0;
        }
        let s = cx.theme.scheme();
        let grid = CanvasColor::from_argb(s.outline_variant.0);
        let (ox, oy, r) = Self::frame(&cx.scales);
        for k in 1..=RINGS {
            let rr = r * k as f32 / RINGS as f32;
            let ring: Vec<(f32, f32)> = (0..=n)
                .map(|i| {
                    let a = self.angle(i % n);
                    (ox + rr * a.cos(), oy + rr * a.sin())
                })
                .collect();
            cx.canvas.stroke_polyline(&ring, 0.5, grid);
        }
        for i in 0..n {
            let a = self.angle(i);
            cx.canvas
                .stroke_line((ox, oy), (ox + r * a.cos(), oy + r * a.sin()), 0.5, grid);
        }
        let k = cx.progress.clamp(0.0, 1.0);
        let mut count = 0;
        for (si, series) in self.series.iter().enumerate() {
            let color = CanvasColor::from_argb(palette_color(cx.theme, si).0);
            let pts: Vec<(f32, f32)> = (0..n)
                .map(|i| self.vertex(&cx.scales, i, self.value(i, si).unwrap_or(0.0), k))
                .collect();
            count += series.points.len().min(n);
            let mut path = Path2D::new();
            if let Some(first) = pts.first() {
                path.move_to(first.0, first.1);
            }
            for p in pts.iter().skip(1) {
                path.line_to(p.0, p.1);
            }
            path.close();
            cx.canvas.fill_path(&path, color.with_alpha(0.2));
            let mut outline = pts.clone();
            if let Some(first) = pts.first() {
                outline.push(*first);
            }
            cx.canvas.stroke_polyline(&outline, 2.0, color);
        }
        count
    }

    fn anchor(&self, sc: &PlotScales, r: usize, c: usize) -> Option<(f32, f32)> {
        if !self.has_item(r, c) {
            return None;
        }
        let v = self.value(r, c)?;
        Some(self.vertex(sc, r, v, 1.0))
    }

    fn hit(&self, sc: &PlotScales, x: f32, y: f32) -> Option<(usize, usize)> {
        let mut best = None;
        let mut best_d = 24.0f32 * 24.0;
        for c in 0..self.series.len() {
            for r in 0..self.axes.len() {
                if let Some((px, py)) = self.anchor(sc, r, c) {
                    let d = (px - x).powi(2) + (py - y).powi(2);
                    if d < best_d {
                        best_d = d;
                        best = Some((r, c));
                    }
                }
            }
        }
        best
    }

    fn labels(
        &self,
        sc: &PlotScales,
        theme: &ThemeManager,
        _fmt: &NumberFormat,
        _m: Measure<'_>,
    ) -> Vec<PlotLabel> {
        if self.axes.len() < 3 {
            return Vec::new();
        }
        let (ox, oy, r) = Self::frame(sc);
        let muted = theme.scheme().on_surface_variant;
        self.axes
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let a = self.angle(i);
                let (c, s) = (a.cos(), a.sin());
                let align = if c > 0.3 {
                    LabelAlign::Start
                } else if c < -0.3 {
                    LabelAlign::End
                } else {
                    LabelAlign::Center
                };
                PlotLabel::new(name.clone(), ox + (r + 6.0) * c, oy + (r + 10.0) * s)
                    .align(align)
                    .color(muted)
            })
            .collect()
    }
}
