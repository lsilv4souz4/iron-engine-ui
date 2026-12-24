//! Funnel: stages from top to bottom, width proportional to the value
//! (the largest takes the full width), with trapezoidal links and the conversion
//! relative to the first stage and to the previous one.

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::{CanvasColor, Path2D};

use crate::plot::{
    count_phrase, on_color, palette_color, pct, DataTable, DrawCtx, Md3Plot, Measure, PlotLabel,
    PlotScales, PlotSpec, TableValue,
};

/// Funnel data. Non-finite values have no data and, like negative ones,
/// count as 0 (the text and the table show what is drawn).
#[derive(Debug, Clone, PartialEq)]
pub struct Funnel {
    stages: Vec<(String, f64)>,
    /// The largest stage, computed once (each bar refolded it:
    /// quadratic in the stages).
    max: f64,
}

/// Stages listed in the summary.
const SUMMARY_STAGES: usize = 3;

/// Funnel (see [`Funnel`]).
pub type Md3Funnel = Md3Plot<Funnel>;

impl Funnel {
    /// Funnel from `(stage, value)`, from top to bottom.
    pub fn new(stages: Vec<(String, f64)>) -> Self {
        let max = stages
            .iter()
            .map(|s| s.1)
            .filter(|v| v.is_finite())
            .fold(0.0, f64::max);
        Self { stages, max }
    }

    /// Stages as `(name, value)` pairs.
    pub fn stages(&self) -> &[(String, f64)] {
        &self.stages
    }

    fn value(&self, i: usize) -> f64 {
        self.stages
            .get(i)
            .map(|s| s.1)
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .max(0.0)
    }

    /// The value as drawn (`None` = no data).
    fn shown(&self, i: usize) -> Option<f64> {
        let v = self.stages.get(i)?.1;
        v.is_finite().then_some(v.max(0.0))
    }

    fn value_text(&self, i: usize, fmt: &NumberFormat, strings: &UiStrings) -> String {
        self.shown(i)
            .map_or_else(|| strings.plot_no_data.to_owned(), |v| fmt.format(v))
    }

    /// % of the first stage and of the previous one.
    fn rates(&self, i: usize) -> (f64, f64) {
        let first = self.value(0);
        let prev = if i == 0 {
            self.value(0)
        } else {
            self.value(i - 1)
        };
        let v = self.value(i);
        let r = |d: f64| if d > 0.0 { v / d * 100.0 } else { 0.0 };
        (r(first), r(prev))
    }

    fn bar(&self, sc: &PlotScales, i: usize, p: f32) -> Option<LayoutRect> {
        let n = self.stages.len();
        if i >= n {
            return None;
        }
        let pl = sc.plot;
        let band = pl.height / n as f32;
        let h = band * 0.7;
        let max = self.max;
        let frac = if max > 0.0 {
            (self.value(i) / max).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let w = (pl.width * frac * p).max(1.0);
        Some(LayoutRect::new(
            pl.x + (pl.width - w) * 0.5,
            pl.y + band * i as f32 + (band - h) * 0.5,
            w,
            h,
        ))
    }
}

impl Md3Plot<Funnel> {
    /// Funnel from the `(name, value)` stages.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn funnel(stages: Vec<(String, f64)>) -> Self {
        Self::new(Funnel::new(stages))
    }
}

impl PlotSpec for Funnel {
    fn kind_name(&self) -> &'static str {
        self.kind_name_in(UiStrings::of(Locale::default()))
    }

    fn kind_name_in(&self, strings: &UiStrings) -> &'static str {
        strings.funnel_name
    }

    fn dims(&self) -> (usize, usize) {
        (self.stages.len(), 1)
    }

    fn column_count(&self) -> Option<usize> {
        Some(4)
    }

    fn table(&self) -> DataTable {
        self.table_in(
            &NumberFormat::for_locale(Locale::default()),
            UiStrings::of(Locale::default()),
        )
    }

    fn table_in(&self, _fmt: &NumberFormat, strings: &UiStrings) -> DataTable {
        DataTable {
            headers: vec![
                strings.funnel_stage.into(),
                strings.chart_value.into(),
                strings.funnel_of_first.into(),
                strings.funnel_of_previous.into(),
            ],
            rows: self
                .stages
                .iter()
                .enumerate()
                .map(|(i, (n, _))| {
                    let (a, b) = self.rates(i);
                    let v = self
                        .shown(i)
                        .map_or_else(|| TableValue::Text("—".into()), TableValue::Num);
                    (n.clone(), vec![v, TableValue::Num(a), TableValue::Num(b)])
                })
                .collect(),
        }
    }

    fn item_text(&self, r: usize, c: usize, fmt: &NumberFormat) -> String {
        self.item_text_in(r, c, fmt, UiStrings::of(Locale::default()))
    }

    fn item_text_in(&self, r: usize, _c: usize, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let Some((n, _)) = self.stages.get(r) else {
            return String::new();
        };
        let (a, b) = self.rates(r);
        let v = self.value_text(r, fmt, strings);
        if r == 0 {
            format!("{n}: {v}")
        } else {
            fill(strings.funnel_item, &[n, &v, &pct(fmt, a), &pct(fmt, b)])
        }
    }

    fn summary(&self, fmt: &NumberFormat) -> String {
        self.summary_in(fmt, UiStrings::of(Locale::default()))
    }

    fn summary_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let n = self.stages.len();
        // In the singular for one stage.
        let mut out = count_phrase(
            strings,
            n,
            strings.funnel_summary_one,
            strings.funnel_summary,
        );
        for i in 0..n.min(SUMMARY_STAGES) {
            out.push(' ');
            out.push_str(&self.item_text_in(i, 0, fmt, strings));
            out.push('.');
        }
        if n > SUMMARY_STAGES {
            out.push_str(&count_phrase(
                strings,
                n - SUMMARY_STAGES,
                strings.funnel_more_one,
                strings.funnel_more,
            ));
        }
        out
    }

    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        let p = cx.progress.clamp(0.0, 1.0);
        let n = self.stages.len();
        for i in 0..n {
            let Some(b) = self.bar(&cx.scales, i, p) else {
                continue;
            };
            let color = CanvasColor::from_argb(palette_color(cx.theme, i).0);
            cx.canvas.fill_rect(b, color);
            if let Some(next) = self.bar(&cx.scales, i + 1, p) {
                let mut path = Path2D::new();
                path.move_to(b.x, b.y + b.height);
                path.line_to(b.x + b.width, b.y + b.height);
                path.line_to(next.x + next.width, next.y);
                path.line_to(next.x, next.y);
                path.close();
                cx.canvas.fill_path(&path, color.with_alpha(0.25));
            }
        }
        n
    }

    fn anchor(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(f32, f32)> {
        let b = self.bar(sc, r, 1.0)?;
        Some((b.x + b.width * 0.5, b.y + b.height * 0.5))
    }

    fn hit(&self, sc: &PlotScales, _x: f32, y: f32) -> Option<(usize, usize)> {
        let n = self.stages.len();
        if n == 0 {
            return None;
        }
        let band = sc.plot.height / n as f32;
        let i = ((y - sc.plot.y) / band.max(1e-3)).floor().max(0.0) as usize;
        Some((i.min(n - 1), 0))
    }

    fn highlight(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(LayoutRect, f32)> {
        let b = self.bar(sc, r, 1.0)?;
        Some((
            LayoutRect::new(b.x - 3.0, b.y - 3.0, b.width + 6.0, b.height + 6.0),
            4.0,
        ))
    }

    fn labels(
        &self,
        sc: &PlotScales,
        theme: &ThemeManager,
        fmt: &NumberFormat,
        measure: Measure<'_>,
    ) -> Vec<PlotLabel> {
        self.labels_in(sc, theme, fmt, measure, UiStrings::of(Locale::default()))
    }

    fn labels_in(
        &self,
        sc: &PlotScales,
        theme: &ThemeManager,
        fmt: &NumberFormat,
        measure: Measure<'_>,
        strings: &UiStrings,
    ) -> Vec<PlotLabel> {
        let mut out = Vec::new();
        // Stages thinner than a line of text get a label every `k`
        // stages (the others would overlap), without measuring the rest.
        let band = sc.plot.height / self.stages.len().max(1) as f32;
        let k = if band < sc.chart.funnel_label {
            (sc.chart.funnel_label / band.max(1e-3)).ceil() as usize
        } else {
            1
        };
        for (i, (name, _)) in self.stages.iter().enumerate().step_by(k.max(1)) {
            let Some(b) = self.bar(sc, i, 1.0) else {
                continue;
            };
            // In the layout's locale (it was pt-BR here).
            let text = format!("{name}: {}", self.value_text(i, fmt, strings));
            let w = measure(&text, iron_engine_core::core::metrics::TypeRole::LabelSmall);
            let (x, color) = if w + 12.0 <= b.width {
                (b.x + b.width * 0.5, on_color(palette_color(theme, i)))
            } else {
                // Does not fit: writes to the right of the bar.
                let x = (b.x + b.width + 8.0 + w * 0.5).min(sc.plot.x + sc.plot.width - w * 0.5);
                (x, theme.scheme().on_surface)
            };
            out.push(PlotLabel::new(text, x, b.y + b.height * 0.5).color(color));
        }
        out
    }
}
