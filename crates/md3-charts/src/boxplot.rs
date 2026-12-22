//! Box plot: quartiles (linear interpolation, type 7), whiskers up to the
//! most extreme value within 1.5 × IQR, and outliers beyond them.

use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::CanvasColor;

use crate::plot::{
    count_phrase, extent, palette_color, DataTable, DrawCtx, Md3Plot, PlotAxes, PlotAxis,
    PlotScales, PlotSpec, TableValue,
};

/// Statistics of a group.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxStats {
    /// End of the lower whisker (smallest non-outlier value).
    pub low: f64,
    /// Primeiro quartil (25 %).
    pub q1: f64,
    /// Mediana.
    pub median: f64,
    /// Terceiro quartil (75 %).
    pub q3: f64,
    /// End of the upper whisker (largest non-outlier value).
    pub high: f64,
    /// Outliers, beyond 1.5 × IQR.
    pub outliers: Vec<f64>,
    /// Number of finite values in the group.
    pub count: usize,
}

impl BoxStats {
    /// Statistics of the finite values (`None` if there are none).
    pub fn from_values(values: &[f64]) -> Option<Self> {
        let mut v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
        if v.is_empty() {
            return None;
        }
        v.sort_by(f64::total_cmp);
        let q = |p: f64| {
            let h = (v.len() - 1) as f64 * p;
            let (i, f) = (h.floor() as usize, h - h.floor());
            let a = v.get(i).copied().unwrap_or(f64::NAN);
            let b = v.get((i + 1).min(v.len() - 1)).copied().unwrap_or(f64::NAN);
            // `a + (b - a) * f` overflowed for a range such as
            // ±1e308 (every quartile came out infinite).
            if f == 0.0 {
                a
            } else {
                a * (1.0 - f) + b * f
            }
        };
        let (q1, median, q3) = (q(0.25), q(0.5), q(0.75));
        let iqr = q3 - q1;
        let (lo_f, hi_f) = (q1 - 1.5 * iqr, q3 + 1.5 * iqr);
        let inside: Vec<f64> = v
            .iter()
            .copied()
            .filter(|x| *x >= lo_f && *x <= hi_f)
            .collect();
        let low = inside.first().copied().unwrap_or(q1);
        let high = inside.last().copied().unwrap_or(q3);
        let outliers = v
            .iter()
            .copied()
            .filter(|x| *x < lo_f || *x > hi_f)
            .collect();
        Some(Self {
            low,
            q1,
            median,
            q3,
            high,
            outliers,
            count: v.len(),
        })
    }
}

/// Box plot data: one group per category.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxPlot {
    groups: Vec<(String, BoxStats)>,
}

/// Groups listed in the summary.
const SUMMARY_GROUPS: usize = 3;

impl BoxStats {
    /// The smallest value of the group (the lower whisker or
    /// the lowest outlier).
    pub fn min(&self) -> f64 {
        self.outliers.iter().copied().fold(self.low, f64::min)
    }

    /// The largest value of the group (the upper whisker or
    /// the highest outlier).
    pub fn max(&self) -> f64 {
        self.outliers.iter().copied().fold(self.high, f64::max)
    }

    /// Statistics a caller built by hand, made drawable: `None`
    /// when one of the five numbers is not finite; otherwise the five are put
    /// in order (`q1 > q3` drew a box of negative height) and the non-finite
    /// outliers are dropped.
    fn validated(mut self) -> Option<Self> {
        let mut five = [self.low, self.q1, self.median, self.q3, self.high];
        if !five.iter().all(|v| v.is_finite()) {
            return None;
        }
        five.sort_by(f64::total_cmp);
        [self.low, self.q1, self.median, self.q3, self.high] = five;
        self.outliers.retain(|v| v.is_finite());
        Some(self)
    }
}

/// Box plot (see [`BoxPlot`]).
pub type Md3BoxPlot = Md3Plot<BoxPlot>;

impl BoxPlot {
    /// One group per `(name, values)`; groups without finite values are dropped.
    pub fn from_groups(groups: Vec<(String, Vec<f64>)>) -> Self {
        Self {
            groups: groups
                .into_iter()
                .filter_map(|(n, v)| BoxStats::from_values(&v).map(|s| (n, s)))
                .collect(),
        }
    }

    /// Already computed statistics. A group with a non-finite
    /// statistic is dropped, and the five numbers are put in order.
    pub fn from_stats(groups: Vec<(String, BoxStats)>) -> Self {
        Self {
            groups: groups
                .into_iter()
                .filter_map(|(n, s)| s.validated().map(|s| (n, s)))
                .collect(),
        }
    }

    /// Groups as `(name, statistics)` pairs.
    pub fn groups(&self) -> &[(String, BoxStats)] {
        &self.groups
    }

    /// Box rectangle (vertical scale around the median by `p`).
    fn box_rect(&self, sc: &PlotScales, i: usize, p: f32) -> Option<LayoutRect> {
        let (_, s) = self.groups.get(i)?;
        let (bx, bw) = sc.x.band(i);
        let w = bw * 0.5;
        let m = sc.y.map(s.median);
        let y1 = m + (sc.y.map(s.q3) - m) * p;
        let y0 = m + (sc.y.map(s.q1) - m) * p;
        Some(LayoutRect::new(
            bx + (bw - w) * 0.5,
            y1.min(y0),
            w,
            (y0 - y1).abs(),
        ))
    }
}

impl Md3Plot<BoxPlot> {
    /// Box plot from groups `(name, values)`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn box_plot(groups: Vec<(String, Vec<f64>)>) -> Self {
        Self::new(BoxPlot::from_groups(groups))
    }
}

impl BoxPlot {
    /// The data table with the headers in `strings`.
    fn table_for(&self, strings: &UiStrings) -> DataTable {
        DataTable {
            headers: headers(strings).iter().map(|s| (*s).to_owned()).collect(),
            rows: self
                .groups
                .iter()
                .map(|(n, s)| {
                    (
                        n.clone(),
                        vec![
                            TableValue::Num(s.min()),
                            TableValue::Num(s.low),
                            TableValue::Num(s.q1),
                            TableValue::Num(s.median),
                            TableValue::Num(s.q3),
                            TableValue::Num(s.high),
                            TableValue::Num(s.max()),
                            TableValue::Num(s.outliers.len() as f64),
                        ],
                    )
                })
                .collect(),
        }
    }
}

impl PlotSpec for BoxPlot {
    fn kind_name(&self) -> &'static str {
        self.kind_name_in(UiStrings::of(Locale::default()))
    }

    fn kind_name_in(&self, strings: &UiStrings) -> &'static str {
        strings.boxplot_name
    }

    fn axes(&self) -> PlotAxes {
        let (lo, hi) = extent(self.groups.iter().flat_map(|(_, s)| {
            [s.low, s.high]
                .into_iter()
                .chain(s.outliers.iter().copied())
        }))
        .unwrap_or((0.0, 1.0));
        // 4 % of slack so the outliers do not sit on the edge.
        // Halved before subtracting (±1e308 overflowed).
        let pad = (hi * 0.5 - lo * 0.5).abs().max(1e-9) * 0.08;
        let (lo, hi) = (lo - pad, hi + pad);
        PlotAxes {
            x: PlotAxis::Bands(self.groups.iter().map(|(n, _)| n.clone()).collect()),
            y: PlotAxis::Linear { min: lo, max: hi },
        }
    }

    fn dims(&self) -> (usize, usize) {
        (self.groups.len(), 1)
    }

    fn column_count(&self) -> Option<usize> {
        Some(headers(UiStrings::of(Locale::default())).len())
    }

    /// The whisker ends are named as whiskers, and the real
    /// extremes have their own columns (the table read the upper whisker, 9,
    /// as the maximum of `1..9, 100`).
    fn table(&self) -> DataTable {
        self.table_for(UiStrings::of(Locale::default()))
    }

    fn table_in(&self, _fmt: &NumberFormat, strings: &UiStrings) -> DataTable {
        self.table_for(strings)
    }

    /// The item points to the median.
    fn item_cell(&self, _r: usize, _c: usize) -> usize {
        3
    }

    fn item_text(&self, r: usize, c: usize, fmt: &NumberFormat) -> String {
        self.item_text_in(r, c, fmt, UiStrings::of(Locale::default()))
    }

    fn item_text_in(&self, r: usize, _c: usize, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let Some((n, s)) = self.groups.get(r) else {
            return String::new();
        };
        // "1 outlier", not "1 outliers".
        let template = if strings.is_singular(s.outliers.len() as f64) {
            strings.boxplot_item_one
        } else {
            strings.boxplot_item
        };
        fill(
            template,
            &[
                n,
                &fmt.format(s.median),
                &fmt.format(s.q1),
                &fmt.format(s.q3),
                &fmt.format(s.low),
                &fmt.format(s.high),
                &s.outliers.len().to_string(),
            ],
        )
    }

    fn summary(&self, fmt: &NumberFormat) -> String {
        self.summary_in(fmt, UiStrings::of(Locale::default()))
    }

    fn summary_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let n = self.groups.len();
        let summary = if strings.is_singular(n as f64) {
            strings.boxplot_summary_one
        } else {
            strings.boxplot_summary
        };
        let mut out = fill(summary, &[&n.to_string()]);
        for i in 0..n.min(SUMMARY_GROUPS) {
            out.push(' ');
            out.push_str(&self.item_text_in(i, 0, fmt, strings));
            out.push('.');
        }
        if n > SUMMARY_GROUPS {
            out.push_str(&count_phrase(
                strings,
                n - SUMMARY_GROUPS,
                strings.boxplot_more_one,
                strings.boxplot_more,
            ));
        }
        out
    }

    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        let p = cx.progress.clamp(0.0, 1.0);
        let mut n = 0;
        for (i, (_, s)) in self.groups.iter().enumerate() {
            let color = CanvasColor::from_argb(palette_color(cx.theme, 0).0);
            let Some(b) = self.box_rect(&cx.scales, i, p) else {
                continue;
            };
            let sc = &cx.scales;
            let m = sc.y.map(s.median);
            let at = |v: f64| m + (sc.y.map(v) - m) * p;
            let mid = b.x + b.width * 0.5;
            let cap = b.width * 0.25;
            for (from, to) in [(s.q3, s.high), (s.q1, s.low)] {
                cx.canvas
                    .stroke_line((mid, at(from)), (mid, at(to)), 1.5, color);
                cx.canvas
                    .stroke_line((mid - cap, at(to)), (mid + cap, at(to)), 1.5, color);
            }
            cx.canvas.fill_rect(b, color.with_alpha(0.3));
            let edge = [
                (b.x, b.y),
                (b.x + b.width, b.y),
                (b.x + b.width, b.y + b.height),
                (b.x, b.y + b.height),
                (b.x, b.y),
            ];
            cx.canvas.stroke_polyline(&edge, 1.5, color);
            cx.canvas.stroke_line(
                (b.x, at(s.median)),
                (b.x + b.width, at(s.median)),
                3.0,
                color,
            );
            for o in &s.outliers {
                cx.canvas
                    .fill_circle(mid, at(*o), 3.0 * p, color.with_alpha(0.8));
            }
            n += s.count;
        }
        n
    }

    fn anchor(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(f32, f32)> {
        let (_, s) = self.groups.get(r)?;
        let (bx, bw) = sc.x.band(r);
        Some((bx + bw * 0.5, sc.y.map(s.median)))
    }

    fn hit(&self, sc: &PlotScales, x: f32, _y: f32) -> Option<(usize, usize)> {
        let i = sc.x.invert(x) as usize;
        (i < self.groups.len()).then_some((i, 0))
    }

    fn highlight(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(LayoutRect, f32)> {
        let (_, s) = self.groups.get(r)?;
        let (bx, bw) = sc.x.band(r);
        let top = sc.y.map(s.high);
        let bottom = sc.y.map(s.low);
        Some((
            LayoutRect::new(bx + bw * 0.15, top - 4.0, bw * 0.7, bottom - top + 8.0),
            4.0,
        ))
    }
}

/// Headers of the table in `strings` (whiskers and extremes apart).
fn headers(strings: &UiStrings) -> [&'static str; 9] {
    [
        strings.plot_group,
        strings.boxplot_min,
        strings.boxplot_low_whisker,
        strings.boxplot_q1,
        strings.boxplot_median,
        strings.boxplot_q3,
        strings.boxplot_high_whisker,
        strings.boxplot_max,
        strings.boxplot_outliers,
    ]
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn quartiles_whiskers_and_outliers() {
        let v = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 100.0];
        let s = BoxStats::from_values(&v).unwrap_or_else(|| BoxStats {
            low: 0.0,
            q1: 0.0,
            median: 0.0,
            q3: 0.0,
            high: 0.0,
            outliers: vec![],
            count: 0,
        });
        assert_eq!(s.count, 10);
        assert!((s.median - 5.5).abs() < 1e-9);
        assert!((s.q1 - 3.25).abs() < 1e-9);
        assert!((s.q3 - 7.75).abs() < 1e-9);
        assert_eq!(s.outliers, vec![100.0]);
        assert_eq!((s.low, s.high), (1.0, 9.0));
        assert!(BoxStats::from_values(&[f64::NAN]).is_none());
    }
}
