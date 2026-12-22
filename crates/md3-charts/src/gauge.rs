//! Radial gauge: a 180° arc with the value, colored ranges
//! (e.g. good/warning/critical) on an outer ring and limits as marks.

use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::{CanvasColor, Path2D};
use md3_design::color::Argb;

use crate::plot::{
    mid, palette_color, pct, unit, DataTable, DrawCtx, LabelAlign, Md3Plot, Measure, PlotLabel,
    PlotScales, PlotSpec, TableValue,
};
use std::f32::consts::PI;

/// A gauge range `[from, to]`.
#[derive(Debug, Clone, PartialEq)]
pub struct GaugeRange {
    /// Start of the range.
    pub from: f64,
    /// End of the range.
    pub to: f64,
    /// Label of the range, such as "good" or "critical".
    pub label: String,
}

impl GaugeRange {
    /// Range from `from` to `to` with a label.
    pub fn new(from: f64, to: f64, label: impl Into<String>) -> Self {
        Self {
            from,
            to,
            label: label.into(),
        }
    }
}

/// Gauge data.
#[derive(Debug, Clone, PartialEq)]
pub struct Gauge {
    label: String,
    value: f64,
    min: f64,
    max: f64,
    unit: String,
    ranges: Vec<GaugeRange>,
    thresholds: Vec<f64>,
}

/// Medidor (ver [`Gauge`]).
pub type Md3Gauge = Md3Plot<Gauge>;

impl Gauge {
    /// Gauge with `value` on the `min..max` scale (the maximum becomes `min + 1` if it is not greater).
    ///
    /// A non-finite bound falls back to a finite one (`NaN`
    /// or `±inf` gave a NaN range, and NaN arcs, anchor and tooltip): a bad
    /// `min` becomes `max - 1` (or 0), a bad `max` becomes `min + 1`.
    pub fn new(label: impl Into<String>, value: f64, min: f64, max: f64) -> Self {
        let (min, max) = match (min.is_finite(), max.is_finite()) {
            (true, true) if max > min => (min, max),
            (true, _) => (min, min + 1.0),
            (false, true) => (max - 1.0, max),
            (false, false) => (0.0, 1.0),
        };
        // `min + 1` or `max - 1` can round back to the bound itself.
        let (min, max) = if max > min { (min, max) } else { (0.0, 1.0) };
        Self {
            label: label.into(),
            value,
            min,
            max,
            unit: String::new(),
            ranges: Vec::new(),
            thresholds: Vec::new(),
        }
    }

    /// Unit written after the value (e.g. " %", " °C").
    pub fn with_unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = unit.into();
        self
    }

    /// Colored ranges drawn on the outer ring.
    pub fn with_ranges(mut self, ranges: Vec<GaugeRange>) -> Self {
        self.ranges = ranges;
        self
    }

    /// Limit marks on the arc.
    pub fn with_thresholds(mut self, thresholds: Vec<f64>) -> Self {
        self.thresholds = thresholds;
        self
    }

    /// The current value.
    pub fn value(&self) -> f64 {
        self.value
    }

    fn frac(&self, v: f64) -> f32 {
        unit(v, self.min, self.max).map_or(0.0, |t| t.clamp(0.0, 1.0) as f32)
    }

    fn angle(&self, v: f64) -> f32 {
        PI + self.frac(v) * PI
    }

    /// Center and outer radius of the arc in the plot.
    fn geometry(sc: &PlotScales) -> (f32, f32, f32) {
        let p = sc.plot;
        let r = (p.width * 0.5).min(p.height * 0.8).max(8.0) - 6.0;
        (
            p.x + p.width * 0.5,
            p.y + p.height * 0.5 + r * 0.45,
            r.max(2.0),
        )
    }

    fn range_containing(&self) -> Option<&GaugeRange> {
        self.ranges
            .iter()
            .find(|r| self.value >= r.from.min(r.to) && self.value <= r.from.max(r.to))
    }

    fn fmt_value(&self, fmt: &NumberFormat, strings: &UiStrings) -> String {
        if self.value.is_finite() {
            format!("{}{}", fmt.format(self.value), self.unit)
        } else {
            strings.plot_no_data.to_owned()
        }
    }
}

impl Md3Plot<Gauge> {
    /// Gauge with label, value and `min..max` scale.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn gauge(label: impl Into<String>, value: f64, min: f64, max: f64) -> Self {
        Self::new(Gauge::new(label, value, min, max))
    }
}

fn ring(cx: f32, cy: f32, r0: f32, r1: f32, a0: f32, a1: f32) -> Path2D {
    let mut path = Path2D::new();
    path.move_to(cx + r1 * a0.cos(), cy + r1 * a0.sin());
    path.arc(cx, cy, r1, a0, a1);
    path.arc(cx, cy, r0, a1, a0);
    path.close();
    path
}

impl PlotSpec for Gauge {
    fn kind_name(&self) -> &'static str {
        self.kind_name_in(UiStrings::of(Locale::default()))
    }

    fn kind_name_in(&self, strings: &UiStrings) -> &'static str {
        strings.gauge_name
    }

    fn radial(&self) -> bool {
        true
    }

    fn default_height(&self, _chart: &md3_design::ChartMetrics) -> f32 {
        220.0
    }

    /// Row 0: the value; following rows: the ranges.
    fn dims(&self) -> (usize, usize) {
        (1 + self.ranges.len(), 1)
    }

    fn column_count(&self) -> Option<usize> {
        Some(3)
    }

    fn legend(&self) -> Vec<String> {
        self.ranges.iter().map(|r| r.label.clone()).collect()
    }

    fn legend_color(&self, theme: &ThemeManager, i: usize) -> Argb {
        palette_color(theme, i + 1)
    }

    fn table(&self) -> DataTable {
        self.table_in(
            &NumberFormat::for_locale(Locale::default()),
            UiStrings::of(Locale::default()),
        )
    }

    fn table_in(&self, _fmt: &NumberFormat, strings: &UiStrings) -> DataTable {
        let mut rows = vec![(
            self.label.clone(),
            vec![TableValue::Num(self.value), TableValue::Num(self.max)],
        )];
        rows.extend(self.ranges.iter().map(|r| {
            (
                r.label.clone(),
                vec![TableValue::Num(r.from), TableValue::Num(r.to)],
            )
        }));
        DataTable {
            headers: vec![
                strings.plot_item.into(),
                strings.gauge_value_or_start.into(),
                strings.gauge_max_or_end.into(),
            ],
            rows,
        }
    }

    fn item_text(&self, r: usize, c: usize, fmt: &NumberFormat) -> String {
        self.item_text_in(r, c, fmt, UiStrings::of(Locale::default()))
    }

    fn item_text_in(&self, r: usize, _c: usize, fmt: &NumberFormat, strings: &UiStrings) -> String {
        if r == 0 {
            return fill(
                strings.gauge_item,
                &[
                    &self.label,
                    &self.fmt_value(fmt, strings),
                    &pct(fmt, self.frac(self.value) as f64 * 100.0),
                    &fmt.format(self.min),
                    &fmt.format(self.max),
                ],
            );
        }
        self.ranges
            .get(r - 1)
            .map(|g| {
                fill(
                    strings.gauge_range,
                    &[&g.label, &fmt.format(g.from), &fmt.format(g.to)],
                )
            })
            .unwrap_or_default()
    }

    fn summary(&self, fmt: &NumberFormat) -> String {
        self.summary_in(fmt, UiStrings::of(Locale::default()))
    }

    fn summary_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let mut out = fill(
            strings.gauge_summary,
            &[
                &self.label,
                &self.fmt_value(fmt, strings),
                &fmt.format(self.min),
                &fmt.format(self.max),
            ],
        );
        if let Some(r) = self.range_containing() {
            out.push_str(&fill(strings.gauge_band, &[&r.label]));
        }
        if !self.thresholds.is_empty() {
            let t: Vec<String> = self.thresholds.iter().map(|v| fmt.format(*v)).collect();
            out.push_str(&fill(strings.gauge_thresholds, &[&t.join(", ")]));
        }
        out
    }

    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        let (x, y, r) = Self::geometry(&cx.scales);
        let s = cx.theme.scheme();
        let thick = r * 0.18;
        let inner = r - thick - 6.0;
        // Track, ranges on the outer ring and the value.
        cx.canvas.fill_path(
            &ring(x, y, inner, r - 6.0, PI, 2.0 * PI),
            CanvasColor::from_argb(s.surface_container_highest.0),
        );
        for (i, g) in self.ranges.iter().enumerate() {
            let (a0, a1) = (self.angle(g.from.min(g.to)), self.angle(g.from.max(g.to)));
            if a1 > a0 {
                cx.canvas.fill_path(
                    &ring(x, y, r - 4.0, r, a0, a1),
                    CanvasColor::from_argb(palette_color(cx.theme, i + 1).0),
                );
            }
        }
        let p = cx.progress.clamp(0.0, 1.0);
        let a1 = PI + self.frac(self.value) * PI * p;
        if a1 > PI + 1e-4 {
            cx.canvas.fill_path(
                &ring(x, y, inner, r - 6.0, PI, a1),
                CanvasColor::from_argb(s.primary.0),
            );
        }
        let ink = CanvasColor::from_argb(s.on_surface.0);
        for t in &self.thresholds {
            let a = self.angle(*t);
            cx.canvas.stroke_line(
                (x + (inner - 4.0) * a.cos(), y + (inner - 4.0) * a.sin()),
                (x + (r + 2.0) * a.cos(), y + (r + 2.0) * a.sin()),
                2.0,
                ink,
            );
        }
        1 + self.ranges.len()
    }

    fn anchor(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(f32, f32)> {
        let (x, y, rad) = Self::geometry(sc);
        let (a, rr) = if r == 0 {
            (self.angle(self.value), rad * 0.82 - 6.0)
        } else {
            let g = self.ranges.get(r - 1)?;
            (self.angle(mid(g.from, g.to)), rad - 2.0)
        };
        Some((x + rr * a.cos(), y + rr * a.sin()))
    }

    fn hit(&self, sc: &PlotScales, px: f32, py: f32) -> Option<(usize, usize)> {
        let (x, y, r) = Self::geometry(sc);
        let (dx, dy) = (px - x, py - y);
        let d = (dx * dx + dy * dy).sqrt();
        if dy > 4.0 || d > r + 4.0 {
            return None;
        }
        if d >= r - 6.0 {
            let a = dy.atan2(dx).rem_euclid(2.0 * PI);
            let f = ((a - PI) / PI).clamp(0.0, 1.0) as f64;
            let v = self.min * (1.0 - f) + self.max * f;
            if let Some(i) = self
                .ranges
                .iter()
                .position(|g| v >= g.from.min(g.to) && v <= g.from.max(g.to))
            {
                return Some((i + 1, 0));
            }
        }
        Some((0, 0))
    }

    fn highlight(&self, _sc: &PlotScales, _r: usize, _c: usize) -> Option<(LayoutRect, f32)> {
        None
    }

    fn labels(
        &self,
        sc: &PlotScales,
        theme: &ThemeManager,
        fmt: &NumberFormat,
        m: Measure<'_>,
    ) -> Vec<PlotLabel> {
        self.labels_in(sc, theme, fmt, m, UiStrings::of(Locale::default()))
    }

    fn labels_in(
        &self,
        sc: &PlotScales,
        theme: &ThemeManager,
        fmt: &NumberFormat,
        _m: Measure<'_>,
        strings: &UiStrings,
    ) -> Vec<PlotLabel> {
        let (x, y, r) = Self::geometry(sc);
        let muted = theme.scheme().on_surface_variant;
        // In the layout's locale (it was pt-BR here).
        let value = self.fmt_value(fmt, strings);
        vec![
            PlotLabel::new(value, x, y - r * 0.22).role(TypeRole::HeadlineSmall),
            PlotLabel::new(self.label.clone(), x, y + 10.0).color(muted),
            PlotLabel::new(fmt.format(self.min), x - r + 8.0, y + 10.0)
                .align(LabelAlign::Center)
                .color(muted),
            PlotLabel::new(fmt.format(self.max), x + r - 8.0, y + 10.0)
                .align(LabelAlign::Center)
                .color(muted),
        ]
    }
}
