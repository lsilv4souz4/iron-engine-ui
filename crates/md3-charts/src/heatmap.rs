//! Heatmap: category × category grid colored by the theme's HCT
//! sequential scale ([`sequential_color`]), with a 5-step legend.

use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::CanvasColor;
use md3_design::color::Argb;

use crate::plot::{
    count_phrase, extent, sequential_color, sequential_pair, unit, DataTable, DrawCtx, Md3Plot,
    Measure, PlotAxes, PlotAxis, PlotLabel, PlotScales, PlotSpec, TableValue,
};

/// Legend steps.
const LEGEND_STEPS: usize = 5;

/// Heatmap data: `values[row][column]` (NaN = no data).
#[derive(Debug, Clone, PartialEq)]
pub struct Heatmap {
    columns: Vec<String>,
    rows: Vec<String>,
    values: Vec<Vec<f64>>,
    show_values: bool,
    /// The colour range, computed once (`t` refolded it over
    /// every value for every cell: a 160 × 160 raster took ~1 s). Only the values inside the grid count.
    range: (f64, f64),
}

/// Heatmap (see [`Heatmap`]).
pub type Md3Heatmap = Md3Plot<Heatmap>;

impl Heatmap {
    /// `columns` on the x axis, `rows` on the y axis (top to bottom).
    pub fn new(columns: Vec<String>, rows: Vec<String>, values: Vec<Vec<f64>>) -> Self {
        let range = extent(
            values
                .iter()
                .take(rows.len())
                .flat_map(|row| row.iter().take(columns.len()).copied()),
        )
        .unwrap_or((0.0, 1.0));
        Self {
            columns,
            rows,
            values,
            show_values: true,
            range,
        }
    }

    /// Writes the value inside the cells that fit it (default: yes).
    pub fn with_values_shown(mut self, show: bool) -> Self {
        self.show_values = show;
        self
    }

    /// Value at column `column` and row `row`, or `None` if it is outside the grid.
    pub fn value(&self, column: usize, row: usize) -> Option<f64> {
        self.values
            .get(row)?
            .get(column)
            .copied()
            .filter(|v| v.is_finite())
    }

    fn range(&self) -> (f64, f64) {
        self.range
    }

    fn t(&self, v: f64) -> f64 {
        let (lo, hi) = self.range;
        unit(v, lo, hi).unwrap_or(0.5)
    }

    fn cell(&self, sc: &PlotScales, c: usize, r: usize) -> LayoutRect {
        let (x, w) = sc.x.band(c);
        let (y, h) = sc.y.band(r);
        LayoutRect::new(x + 0.5, y + 0.5, (w - 1.0).max(0.5), (h - 1.0).max(0.5))
    }
}

impl Md3Plot<Heatmap> {
    /// Heatmap from column and row labels and the value grid (one list per row).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn heatmap(columns: Vec<String>, rows: Vec<String>, values: Vec<Vec<f64>>) -> Self {
        Self::new(Heatmap::new(columns, rows, values))
    }
}

impl PlotSpec for Heatmap {
    fn kind_name(&self) -> &'static str {
        self.kind_name_in(UiStrings::of(Locale::default()))
    }

    fn kind_name_in(&self, strings: &UiStrings) -> &'static str {
        strings.heatmap_name
    }

    fn axes(&self) -> PlotAxes {
        PlotAxes {
            x: PlotAxis::Bands(self.columns.clone()),
            y: PlotAxis::Bands(self.rows.clone()),
        }
    }

    /// Items: navigation row = map column, column = map row.
    fn dims(&self) -> (usize, usize) {
        (self.columns.len(), self.rows.len())
    }

    fn legend(&self) -> Vec<String> {
        self.legend_fmt(&NumberFormat::for_locale(Locale::default()))
    }

    /// The ranges in the plot's number format. With all values equal, one entry (five "5–5" in different colours,
    /// while every cell drew the middle one).
    fn legend_fmt(&self, fmt: &NumberFormat) -> Vec<String> {
        let (lo, hi) = self.range;
        let fmt = fmt.clone().with_fraction_digits(0, 1);
        if hi <= lo {
            return vec![fmt.format(lo)];
        }
        // Edges as convex combinations: no overflow for ±1e308.
        let edge = |i: usize| {
            let f = i as f64 / LEGEND_STEPS as f64;
            lo * (1.0 - f) + hi * f
        };
        (0..LEGEND_STEPS)
            .map(|i| format!("{}–{}", fmt.format(edge(i)), fmt.format(edge(i + 1))))
            .collect()
    }

    fn legend_color(&self, theme: &ThemeManager, i: usize) -> Argb {
        let (lo, hi) = self.range;
        if hi <= lo {
            return sequential_color(theme, 0.5);
        }
        sequential_color(theme, (i as f64 + 0.5) / LEGEND_STEPS as f64)
    }

    fn column_count(&self) -> Option<usize> {
        Some(1 + self.rows.len())
    }

    fn table(&self) -> DataTable {
        self.table_in(
            &NumberFormat::for_locale(Locale::default()),
            UiStrings::of(Locale::default()),
        )
    }

    fn table_in(&self, _fmt: &NumberFormat, strings: &UiStrings) -> DataTable {
        let mut headers = vec![strings.heatmap_column.to_owned()];
        headers.extend(self.rows.iter().cloned());
        DataTable {
            headers,
            rows: self
                .columns
                .iter()
                .enumerate()
                .map(|(c, name)| {
                    (
                        name.clone(),
                        (0..self.rows.len())
                            .map(|r| match self.value(c, r) {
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
        self.item_text_in(r, c, fmt, UiStrings::of(Locale::default()))
    }

    fn item_text_in(&self, r: usize, c: usize, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let col = self.columns.get(r).cloned().unwrap_or_default();
        let row = self.rows.get(c).cloned().unwrap_or_default();
        let v = self
            .value(r, c)
            .map(|v| fmt.format(v))
            .unwrap_or_else(|| strings.plot_no_data.into());
        format!("{row}, {col}: {v}")
    }

    fn summary(&self, fmt: &NumberFormat) -> String {
        self.summary_in(fmt, UiStrings::of(Locale::default()))
    }

    fn summary_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let (lo, hi) = self.range();
        let mut best = None;
        for c in 0..self.columns.len() {
            for r in 0..self.rows.len() {
                if let Some(v) = self.value(c, r) {
                    if best.is_none_or(|(_, _, b)| v > b) {
                        best = Some((c, r, v));
                    }
                }
            }
        }
        // Each count is a phrase in the singular for one.
        let mut out = fill(
            strings.heatmap_summary_parts,
            &[
                &count_phrase(
                    strings,
                    self.rows.len(),
                    strings.heatmap_rows_one,
                    strings.heatmap_rows_other,
                ),
                &count_phrase(
                    strings,
                    self.columns.len(),
                    strings.heatmap_columns_one,
                    strings.heatmap_columns_other,
                ),
                &fmt.format(lo),
                &fmt.format(hi),
            ],
        );
        if let Some((c, r, _)) = best {
            out.push_str(&fill(
                strings.heatmap_largest,
                &[&self.item_text_in(c, r, fmt, strings)],
            ));
        }
        out
    }

    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        let p = cx.progress.clamp(0.0, 1.0);
        let empty = CanvasColor::from_argb(cx.theme.scheme().outline_variant.0).with_alpha(0.3);
        let mut n = 0;
        // Row by row, so the cells painted one after the other sit
        // side by side in the raster's memory (column by column, each cell
        // went to other rows of a raster of several megabytes).
        for r in 0..self.rows.len() {
            for c in 0..self.columns.len() {
                let rect = self.cell(&cx.scales, c, r);
                let color = match self.value(c, r) {
                    Some(v) => {
                        n += 1;
                        CanvasColor::from_argb(sequential_pair(cx.theme, self.t(v)).0 .0)
                    }
                    None => empty,
                };
                cx.canvas.fill_rect(rect, color.with_alpha(p));
            }
        }
        n
    }

    fn anchor(&self, sc: &PlotScales, r: usize, c: usize) -> Option<(f32, f32)> {
        (r < self.columns.len() && c < self.rows.len()).then(|| {
            let cell = self.cell(sc, r, c);
            (cell.x + cell.width * 0.5, cell.y + cell.height * 0.5)
        })
    }

    fn hit(&self, sc: &PlotScales, x: f32, y: f32) -> Option<(usize, usize)> {
        if self.columns.is_empty() || self.rows.is_empty() {
            return None;
        }
        Some((sc.x.invert(x) as usize, sc.y.invert(y) as usize))
    }

    fn highlight(&self, sc: &PlotScales, r: usize, c: usize) -> Option<(LayoutRect, f32)> {
        self.anchor(sc, r, c).map(|_| (self.cell(sc, r, c), 2.0))
    }

    fn item_color(&self, theme: &ThemeManager, r: usize, c: usize) -> Argb {
        let v = self.value(r, c).unwrap_or(f64::NAN);
        sequential_pair(theme, self.t(v)).1
    }

    fn labels(
        &self,
        sc: &PlotScales,
        theme: &ThemeManager,
        fmt: &NumberFormat,
        measure: Measure<'_>,
    ) -> Vec<PlotLabel> {
        if !self.show_values {
            return Vec::new();
        }
        let mut out = Vec::new();
        for c in 0..self.columns.len() {
            for r in 0..self.rows.len() {
                let Some(v) = self.value(c, r) else {
                    continue;
                };
                let cell = self.cell(sc, c, r);
                let text = fmt.format(v);
                if measure(&text, TypeRole::LabelSmall) + 4.0 > cell.width || cell.height < 14.0 {
                    continue;
                }
                out.push(
                    PlotLabel::new(text, cell.x + cell.width * 0.5, cell.y + cell.height * 0.5)
                        .color(sequential_pair(theme, self.t(v)).1),
                );
            }
        }
        out
    }
}
