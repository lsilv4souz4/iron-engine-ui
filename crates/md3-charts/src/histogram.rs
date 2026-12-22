//! Histogram: equal-width bins from raw values.

use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::CanvasColor;

use crate::plot::{
    count_phrase, extent, palette_color, pct, unit, DataTable, DrawCtx, Md3Plot, PlotAxes,
    PlotAxis, PlotScales, PlotSpec, TableValue,
};
use crate::scale::nice_number;

/// Limit on the number of bins.
pub const MAX_BINS: usize = 200;

/// A bin `[start, end)` (the last one includes `end`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HistogramBin {
    /// Lower bound of the bin.
    pub start: f64,
    /// Upper bound of the bin (exclusive, except for the last one).
    pub end: f64,
    /// Number of values in the bin.
    pub count: usize,
}

/// Histogram data.
#[derive(Debug, Clone, PartialEq)]
pub struct Histogram {
    name: String,
    bins: Vec<HistogramBin>,
    total: usize,
}

/// Histograma (ver [`Histogram`]).
pub type Md3Histogram = Md3Plot<Histogram>;

impl Histogram {
    /// Automatic bins: Sturges' rule (`⌈log₂ n⌉ + 1`) with the width
    /// rounded to a "nice" number and edges that are multiples of it. Non-finite
    /// values are ignored.
    ///
    /// The last bin is closed and ends at the first edge at or
    /// above the maximum (`0..=10` made a sixth bin `[10, 12)` for the
    /// maximum alone). All-equal values get one bin centred on them.
    pub fn from_values(name: impl Into<String>, values: &[f64]) -> Self {
        let n = values.iter().filter(|v| v.is_finite()).count();
        let k = ((n.max(1) as f64).log2().ceil() as usize + 1).clamp(1, MAX_BINS);
        let Some((lo, hi)) = extent(values.iter().copied()) else {
            return Self::empty(name);
        };
        if hi <= lo {
            return Self::centred(name, values, lo, 1);
        }
        // The span divided before subtracting (`hi - lo`
        // overflowed for ±1e308: a panic in debug, NaN bins in release).
        let raw = hi / k as f64 - lo / k as f64;
        let edges = |step: f64| {
            let (a, b) = ((lo / step).floor(), (hi / step).ceil());
            let count = (b - a).max(1.0);
            (a, count)
        };
        let mut step = nice_number(raw, true);
        let (mut a, mut count) = edges(step);
        if count > MAX_BINS as f64 || !count.is_finite() {
            // The nearest nice step can be below `raw`; the next one is not.
            step = nice_number(raw, false);
            (a, count) = edges(step);
        }
        let count = count.min(MAX_BINS as f64) as usize;
        // Edges snapped to multiples of the step (the labels match them).
        let edges: Vec<f64> = (0..=count).map(|i| (a + i as f64) * step).collect();
        Self::binned(name, values, edges)
    }

    /// `bins` equal bins exactly between the minimum and the maximum.
    pub fn with_bins(name: impl Into<String>, values: &[f64], bins: usize) -> Self {
        let Some((lo, hi)) = extent(values.iter().copied()) else {
            return Self::empty(name);
        };
        let bins = bins.clamp(1, MAX_BINS);
        if hi <= lo {
            return Self::centred(name, values, lo, bins);
        }
        // Convex combinations, so no edge overflows.
        let edges: Vec<f64> = (0..=bins)
            .map(|i| {
                let f = i as f64 / bins as f64;
                lo * (1.0 - f) + hi * f
            })
            .collect();
        Self::binned(name, values, edges)
    }

    /// All values equal to `v`: `n` unit-wide bins with `v` in the middle of
    /// the middle one (they sat on the first edge of bins `v..v + n`).
    fn centred(name: impl Into<String>, values: &[f64], v: f64, n: usize) -> Self {
        // A unit width, or one large enough to separate the edges from `v`.
        let w = (v.abs() * 1e-9).max(1.0);
        let start = v - w * ((n / 2) as f64 + 0.5);
        let edges = (0..=n).map(|i| start + w * i as f64).collect();
        Self::binned(name, values, edges)
    }

    fn empty(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            bins: Vec::new(),
            total: 0,
        }
    }

    /// Counts `values` in the bins between consecutive `edges` (ascending,
    /// at least two): `[start, end)`, the last one `[start, end]`.
    ///
    /// The index is guessed from the uniform position and then
    /// checked against the stored edges, so a value is always counted in the
    /// bin whose edges hold it (`floor((v - start) / step)` rounded
    /// differently from `start + step * i`: 668 of 740 configurations
    /// disagreed).
    fn binned(name: impl Into<String>, values: &[f64], edges: Vec<f64>) -> Self {
        let mut bins: Vec<HistogramBin> = edges
            .windows(2)
            .map(|w| HistogramBin {
                start: w.first().copied().unwrap_or(0.0),
                end: w.last().copied().unwrap_or(0.0),
                count: 0,
            })
            .collect();
        let n = bins.len();
        let (Some(lo), Some(hi)) = (edges.first().copied(), edges.last().copied()) else {
            return Self::empty(name);
        };
        let start_of = |i: usize| edges.get(i).copied().unwrap_or(f64::INFINITY);
        let mut total = 0;
        for v in values.iter().copied().filter(|v| v.is_finite()) {
            let guess = unit(v, lo, hi).unwrap_or(0.0) * n as f64;
            let mut i = (guess.floor().max(0.0) as usize).min(n.saturating_sub(1));
            while i + 1 < n && v >= start_of(i + 1) {
                i += 1;
            }
            while i > 0 && v < start_of(i) {
                i -= 1;
            }
            if let Some(bin) = bins.get_mut(i) {
                bin.count += 1;
            }
            total += 1;
        }
        Self {
            name: name.into(),
            bins,
            total,
        }
    }

    /// The bins, in ascending order.
    pub fn bins(&self) -> &[HistogramBin] {
        &self.bins
    }

    /// Total number of values counted.
    pub fn total(&self) -> usize {
        self.total
    }

    fn interval(&self, b: &HistogramBin, fmt: &NumberFormat) -> String {
        format!("{} – {}", fmt.format(b.start), fmt.format(b.end))
    }

    fn rect(&self, sc: &PlotScales, i: usize, progress: f32) -> Option<LayoutRect> {
        let b = self.bins.get(i)?;
        let x0 = sc.x.map(b.start);
        let x1 = sc.x.map(b.end);
        let base = sc.y.map(0.0);
        let top = base + (sc.y.map(b.count as f64) - base) * progress;
        let gap = ((x1 - x0) * 0.04).min(1.0);
        Some(LayoutRect::new(
            x0 + gap,
            top.min(base),
            (x1 - x0 - 2.0 * gap).max(0.5),
            (base - top).abs(),
        ))
    }
}

impl Md3Plot<Histogram> {
    /// Histogram with automatic bins.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn histogram(name: impl Into<String>, values: &[f64]) -> Self {
        Self::new(Histogram::from_values(name, values))
    }
}

impl PlotSpec for Histogram {
    fn kind_name(&self) -> &'static str {
        self.kind_name_in(UiStrings::of(Locale::default()))
    }

    fn kind_name_in(&self, strings: &UiStrings) -> &'static str {
        strings.histogram_name
    }

    fn axes(&self) -> PlotAxes {
        let (lo, hi) = match (self.bins.first(), self.bins.last()) {
            (Some(a), Some(b)) => (a.start, b.end),
            _ => (0.0, 1.0),
        };
        let max = self.bins.iter().map(|b| b.count).max().unwrap_or(0);
        PlotAxes {
            x: PlotAxis::Linear { min: lo, max: hi },
            y: PlotAxis::Linear {
                min: 0.0,
                max: max.max(1) as f64,
            },
        }
    }

    fn dims(&self) -> (usize, usize) {
        (self.bins.len(), 1)
    }

    fn column_count(&self) -> Option<usize> {
        Some(2)
    }

    /// The bars grow past their height in the entry's
    /// overshoot (the only kind that draws the spring above 1).
    fn overshoots(&self) -> bool {
        true
    }

    fn table(&self) -> DataTable {
        self.table_fmt(&NumberFormat::for_locale(
            iron_engine_core::locale::Locale::default(),
        ))
    }

    /// The intervals in the plot's number format.
    fn table_fmt(&self, fmt: &NumberFormat) -> DataTable {
        self.table_in(fmt, UiStrings::of(Locale::default()))
    }

    fn table_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> DataTable {
        DataTable {
            headers: vec![
                strings.histogram_interval.into(),
                fill(strings.histogram_count, &[&self.name]),
            ],
            rows: self
                .bins
                .iter()
                .map(|b| (self.interval(b, fmt), vec![TableValue::Num(b.count as f64)]))
                .collect(),
        }
    }

    fn item_text(&self, r: usize, _c: usize, fmt: &NumberFormat) -> String {
        let Some(b) = self.bins.get(r) else {
            return String::new();
        };
        let share = if self.total > 0 {
            b.count as f64 / self.total as f64 * 100.0
        } else {
            0.0
        };
        format!(
            "{}: {} ({} %)",
            self.interval(b, fmt),
            fmt.format(b.count as f64),
            pct(fmt, share)
        )
    }

    fn summary(&self, fmt: &NumberFormat) -> String {
        self.summary_in(fmt, UiStrings::of(Locale::default()))
    }

    fn summary_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> String {
        // Each count is a phrase in the singular for one (the
        // number of values is written in the plot's number format).
        let values = if strings.is_singular(self.total as f64) {
            strings.histogram_values_one
        } else {
            strings.histogram_values_other
        };
        let mut out = fill(
            strings.histogram_summary_parts,
            &[
                &self.name,
                &fill(values, &[&fmt.format(self.total as f64)]),
                &count_phrase(
                    strings,
                    self.bins.len(),
                    strings.histogram_bins_one,
                    strings.histogram_bins_other,
                ),
            ],
        );
        if let (Some(a), Some(b)) = (self.bins.first(), self.bins.last()) {
            out.push_str(&fill(
                strings.histogram_span,
                &[&fmt.format(a.start), &fmt.format(b.end)],
            ));
        }
        if let Some(m) = self.bins.iter().max_by_key(|b| b.count) {
            out.push_str(&fill(
                strings.histogram_mode,
                &[&self.interval(m, fmt), &fmt.format(m.count as f64)],
            ));
        }
        out
    }

    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        let color = CanvasColor::from_argb(palette_color(cx.theme, 0).0);
        for i in 0..self.bins.len() {
            if let Some(r) = self.rect(&cx.scales, i, cx.progress) {
                cx.canvas.fill_rect(r, color);
            }
        }
        self.total
    }

    fn anchor(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(f32, f32)> {
        let rect = self.rect(sc, r, 1.0)?;
        Some((rect.x + rect.width * 0.5, rect.y))
    }

    fn hit(&self, sc: &PlotScales, x: f32, _y: f32) -> Option<(usize, usize)> {
        let v = sc.x.invert(x);
        self.bins
            .iter()
            .position(|b| v >= b.start && v < b.end)
            .or_else(|| {
                // The last bin is closed.
                self.bins
                    .last()
                    .filter(|b| v >= b.start && v <= b.end)
                    .map(|_| self.bins.len() - 1)
            })
            .map(|i| (i, 0))
    }

    fn highlight(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(LayoutRect, f32)> {
        self.rect(sc, r, 1.0).map(|r| (r, 0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bins_cover_all_values() {
        let v: Vec<f64> = (0..1000).map(|i| (i % 97) as f64 * 0.37).collect();
        let h = Histogram::from_values("x", &v);
        assert_eq!(h.total(), 1000);
        assert_eq!(h.bins().iter().map(|b| b.count).sum::<usize>(), 1000);
        let h = Histogram::with_bins("x", &v, 7);
        assert_eq!(h.bins().len(), 7);
        assert_eq!(h.bins().iter().map(|b| b.count).sum::<usize>(), 1000);
        assert_eq!(Histogram::from_values("x", &[]).bins().len(), 0);
        assert_eq!(Histogram::from_values("x", &[2.0, 2.0]).bins()[0].count, 2);
    }
}
