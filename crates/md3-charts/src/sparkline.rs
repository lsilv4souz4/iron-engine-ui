//! Sparkline: a minimal line with no axes, title, legend or margins,
//! to fit in a grid cell or next to a number. It remains
//! focusable, with tooltip, summary and hidden data table.

use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::{CanvasColor, Path2D};

use crate::chart::decimate;
use crate::plot::{
    extent, palette_color, unit, DataTable, DrawCtx, Md3Plot, PlotScales, PlotSpec, TableValue,
};
use crate::scale::LinearScale;

/// Default height (dp) of the built-in look. The widget reads the theme's
/// `ChartMetrics::sparkline`; a height given by the app wins.
pub const SPARKLINE_HEIGHT: f32 = 32.0;

/// Sparkline data (evenly spaced values). A non-finite value is a gap in
/// the line and has no item.
#[derive(Debug, Clone, PartialEq)]
pub struct Sparkline {
    name: String,
    values: Vec<f64>,
    area: bool,
    color: usize,
    /// The finite extent, computed once (every anchor and
    /// hit refolded it over all values: 3 per paint, 21 per accessibility
    /// snapshot).
    extent: Option<(f64, f64)>,
}

/// Sparkline (see [`Sparkline`]).
pub type Md3Sparkline = Md3Plot<Sparkline>;

impl Sparkline {
    /// Sparkline from a name and the values.
    pub fn new(name: impl Into<String>, values: Vec<f64>) -> Self {
        let extent = extent(values.iter().copied());
        Self {
            name: name.into(),
            values,
            area: false,
            color: 0,
            extent,
        }
    }

    /// Where `v` sits on the y axis, 0 (bottom) to 1, without overflow.
    fn level(&self, v: f64) -> Option<f64> {
        if !v.is_finite() {
            return None;
        }
        let (lo, hi) = self.extent.unwrap_or((0.0, 1.0));
        Some(unit(v, lo, hi).unwrap_or(0.5))
    }

    /// Fills the area under the line.
    pub fn with_area(mut self, area: bool) -> Self {
        self.area = area;
        self
    }

    /// Categorical color `i` of the theme (default 0).
    pub fn with_color_index(mut self, i: usize) -> Self {
        self.color = i;
        self
    }

    /// The plotted values.
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// The x scale over the indices and the y scale over [`Self::level`]
    /// (0 to 1): the extent is applied once, overflow free, by `level`.
    fn scales(&self, sc: &PlotScales) -> (LinearScale, LinearScale) {
        let p = sc.plot;
        let m = 3.0f32.min(p.height * 0.25);
        let n = self.values.len().max(2) - 1;
        (
            LinearScale::new((0.0, n as f64), (p.x + m, p.x + p.width - m)),
            LinearScale::new((0.0, 1.0), (p.y + p.height - m, p.y + m)),
        )
    }
}

impl Md3Plot<Sparkline> {
    /// Sparkline with the name used as the title.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn sparkline(name: impl Into<String>, values: Vec<f64>) -> Self {
        let name = name.into();
        Self::new(Sparkline::new(name.clone(), values)).with_title(name)
    }
}

impl PlotSpec for Sparkline {
    fn kind_name(&self) -> &'static str {
        self.kind_name_in(UiStrings::of(Locale::default()))
    }

    fn kind_name_in(&self, strings: &UiStrings) -> &'static str {
        strings.sparkline_name
    }

    fn chrome(&self) -> bool {
        false
    }

    fn default_height(&self, chart: &md3_design::ChartMetrics) -> f32 {
        chart.sparkline
    }

    fn dims(&self) -> (usize, usize) {
        (self.values.len(), 1)
    }

    fn has_item(&self, r: usize, c: usize) -> bool {
        c == 0 && self.values.get(r).is_some_and(|v| v.is_finite())
    }

    fn column_count(&self) -> Option<usize> {
        Some(2)
    }

    fn table(&self) -> DataTable {
        self.table_in(
            &NumberFormat::for_locale(Locale::default()),
            UiStrings::of(Locale::default()),
        )
    }

    fn table_in(&self, _fmt: &NumberFormat, strings: &UiStrings) -> DataTable {
        DataTable {
            headers: vec![strings.sparkline_index.into(), self.name.clone()],
            rows: self
                .values
                .iter()
                .enumerate()
                .map(|(i, v)| (format!("{}", i + 1), vec![TableValue::Num(*v)]))
                .collect(),
        }
    }

    fn item_text(&self, r: usize, c: usize, fmt: &NumberFormat) -> String {
        self.item_text_in(r, c, fmt, UiStrings::of(Locale::default()))
    }

    fn item_text_in(&self, r: usize, _c: usize, fmt: &NumberFormat, strings: &UiStrings) -> String {
        self.values
            .get(r)
            .map(|v| {
                let v = if v.is_finite() {
                    fmt.format(*v)
                } else {
                    strings.plot_no_data.to_owned()
                };
                format!("{} {}: {v}", self.name, r + 1)
            })
            .unwrap_or_default()
    }

    fn summary(&self, fmt: &NumberFormat) -> String {
        self.summary_in(fmt, UiStrings::of(Locale::default()))
    }

    fn summary_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let n = self.values.len();
        let Some((lo, hi)) = self.extent else {
            return fill(strings.sparkline_empty, &[&self.name]);
        };
        // The first and last finite values (a NaN first value
        // made every comparison false, and a flat line read "falling").
        let mut finite = self.values.iter().copied().filter(|v| v.is_finite());
        let first = finite.next().unwrap_or(0.0);
        let last = self
            .values
            .iter()
            .rev()
            .copied()
            .find(|v| v.is_finite())
            .unwrap_or(first);
        let change = unit(last, lo, hi).unwrap_or(0.0) - unit(first, lo, hi).unwrap_or(0.0);
        let trend = if change.abs() <= 0.05 {
            strings.sparkline_steady
        } else if last > first {
            strings.sparkline_rising
        } else {
            strings.sparkline_falling
        };
        // "1 point", not "1 points".
        let template = if strings.is_singular(n as f64) {
            strings.sparkline_summary_one
        } else {
            strings.sparkline_summary
        };
        fill(
            template,
            &[
                &self.name,
                &n.to_string(),
                trend,
                &fmt.format(lo),
                &fmt.format(hi),
                &fmt.format(first),
                &fmt.format(last),
            ],
        )
    }

    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        let (xs, ys) = self.scales(&cx.scales);
        let n = self.values.len().max(1);
        let px = (cx.scales.plot.width * cx.scale).max(1.0) as usize;
        let color = CanvasColor::from_argb(palette_color(cx.theme, self.color).0);
        let p = cx.scales.plot;
        // One line per run of finite values; a NaN went into
        // the polyline as a NaN vertex.
        let mut runs: Vec<Vec<(f32, f32)>> = Vec::new();
        let mut pts: Vec<(f64, f64)> = Vec::new();
        let flush = |pts: &mut Vec<(f64, f64)>, runs: &mut Vec<Vec<(f32, f32)>>| {
            if !pts.is_empty() {
                // Each run gets its share of the pixel columns.
                let cols = (px * pts.len()).div_ceil(n).max(1);
                runs.push(decimate(pts, &xs, &ys, cols));
                pts.clear();
            }
        };
        for (i, v) in self.values.iter().enumerate() {
            match self.level(*v) {
                Some(t) => pts.push((i as f64, t)),
                None => flush(&mut pts, &mut runs),
            }
        }
        flush(&mut pts, &mut runs);
        // Draw: reveals from left to right.
        cx.canvas.save();
        cx.canvas
            .clip_rect(iron_engine_core::layout::engine::LayoutRect::new(
                p.x,
                p.y,
                p.width * cx.progress.clamp(0.0, 1.0),
                p.height,
            ));
        for line in &runs {
            if self.area && line.len() > 1 {
                let mut path = Path2D::new();
                let bottom = p.y + p.height;
                if let (Some(a), Some(b)) = (line.first(), line.last()) {
                    path.move_to(a.0, bottom);
                    for pt in line {
                        path.line_to(pt.0, pt.1);
                    }
                    path.line_to(b.0, bottom);
                }
                cx.canvas.fill_path(&path, color.with_alpha(0.2));
            }
            if line.len() > 1 {
                cx.canvas.stroke_polyline(line, 1.5, color);
            }
        }
        if let Some(last) = runs.last().and_then(|l| l.last()) {
            cx.canvas.fill_circle(last.0, last.1, 2.5, color);
        }
        cx.canvas.restore();
        self.values.len()
    }

    fn anchor(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(f32, f32)> {
        let t = self.level(*self.values.get(r)?)?;
        let (xs, ys) = self.scales(sc);
        Some((xs.map(r as f64), ys.map(t)))
    }

    fn hit(&self, sc: &PlotScales, x: f32, _y: f32) -> Option<(usize, usize)> {
        let (xs, _) = self.scales(sc);
        let n = self.values.len();
        let i = (xs.invert(x).round().max(0.0) as usize).min(n.checked_sub(1)?);
        // The nearest finite point (a NaN one has no item).
        let ok = |i: &usize| self.has_item(*i, 0);
        let after = (i..n).find(ok);
        let before = (0..i).rev().find(ok);
        match (before, after) {
            (Some(b), Some(a)) => Some(if i - b < a - i { b } else { a }),
            (b, a) => b.or(a),
        }
        .map(|i| (i, 0))
    }
}
