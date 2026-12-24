//! Candlestick and OHLC: open, high, low and close per
//! period. With more candles than pixel columns, the candles of each column are
//! aggregated (first open, highest high, lowest low, last
//! close), so 10,000 periods draw at most one candle per pixel.

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::CanvasColor;
use md3_design::color::Argb;

use crate::plot::{
    count_phrase, extent, pct, DataTable, DrawCtx, Md3Plot, PlotAxes, PlotAxis, PlotScales,
    PlotSpec, TableValue,
};
use crate::scale::format_datetime_in;

/// A period.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// x of the period (UTC seconds on the time axis, or a number).
    pub x: f64,
    /// Opening value.
    pub open: f64,
    /// High.
    pub high: f64,
    /// Low.
    pub low: f64,
    /// Close.
    pub close: f64,
}

impl Candle {
    /// Creates a period with open, high, low and close.
    pub fn new(x: f64, open: f64, high: f64, low: f64, close: f64) -> Self {
        Self {
            x,
            open,
            high,
            low,
            close,
        }
    }

    fn up(&self) -> bool {
        self.close >= self.open
    }
}

/// Visual of the candles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CandleStyle {
    /// Filled body between open and close and wick up to the high/low.
    #[default]
    Candle,
    /// OHLC bar: vertical stroke, open on the left, close on the right.
    Ohlc,
}

/// Candlestick data (ascending x).
#[derive(Debug, Clone, PartialEq)]
pub struct Candlestick {
    name: String,
    candles: Vec<Candle>,
    time: bool,
    style: CandleStyle,
    /// Half the smallest spacing between periods, computed once.
    half_step: f64,
}

impl Candle {
    /// A candle with every number finite is drawn and navigable.
    fn finite(&self) -> bool {
        [self.open, self.high, self.low, self.close]
            .iter()
            .all(|v| v.is_finite())
    }
}

/// Candlestick (see [`Candlestick`]).
pub type Md3Candlestick = Md3Plot<Candlestick>;

impl Candlestick {
    /// `candles` with x in UTC seconds (time axis).
    ///
    /// The candles are sorted by x (stable) and those with a
    /// non-finite x are dropped; the hit test and the per-pixel aggregation
    /// assumed ascending x but nothing sorted it (over `x = [30, 10, 20, 40]`
    /// a hit on candle 0 returned candle 3).
    pub fn new(name: impl Into<String>, candles: Vec<Candle>) -> Self {
        let mut candles: Vec<Candle> = candles.into_iter().filter(|c| c.x.is_finite()).collect();
        candles.sort_by(|a, b| a.x.total_cmp(&b.x));
        // Half the smallest positive spacing: the mean spacing made bodies
        // overlap where the data has gaps (weekends) and went negative for
        // descending input.
        let half_step = candles
            .windows(2)
            .filter_map(|w| match w {
                [a, b] => Some(b.x - a.x),
                _ => None,
            })
            .filter(|d| *d > 0.0 && d.is_finite())
            .fold(f64::INFINITY, f64::min);
        let half_step = if half_step.is_finite() {
            half_step * 0.5
        } else {
            0.5
        };
        Self {
            name: name.into(),
            candles,
            time: true,
            style: CandleStyle::Candle,
            half_step,
        }
    }

    /// Numeric x instead of time.
    pub fn with_linear_x(mut self) -> Self {
        self.time = false;
        self
    }

    /// Chooses the visual of the candles.
    pub fn with_style(mut self, style: CandleStyle) -> Self {
        self.style = style;
        self
    }

    /// Periods of the chart.
    pub fn candles(&self) -> &[Candle] {
        &self.candles
    }

    fn x_text(&self, x: f64, fmt: &NumberFormat, strings: &UiStrings) -> String {
        if self.time {
            format_datetime_in(x, strings)
        } else {
            fmt.format(x)
        }
    }

    /// Half the smallest spacing between periods (margin at the ends).
    fn half_step(&self) -> f64 {
        self.half_step
    }

    fn colors(theme: &ThemeManager) -> (Argb, Argb) {
        let s = theme.scheme();
        (s.primary, s.error)
    }

    fn body_width(&self, sc: &PlotScales) -> f32 {
        let step = (sc.x.map(self.half_step() * 2.0) - sc.x.map(0.0)).abs();
        (step * 0.6).clamp(1.0, 24.0)
    }
}

impl Md3Plot<Candlestick> {
    /// Candlestick from the name and the periods.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn candlestick(name: impl Into<String>, candles: Vec<Candle>) -> Self {
        Self::new(Candlestick::new(name, candles))
    }
}

impl PlotSpec for Candlestick {
    fn kind_name(&self) -> &'static str {
        self.kind_name_in(UiStrings::of(Locale::default()))
    }

    fn kind_name_in(&self, strings: &UiStrings) -> &'static str {
        strings.candlestick_name
    }

    fn axes(&self) -> PlotAxes {
        let (x0, x1) = extent(self.candles.iter().map(|c| c.x)).unwrap_or((0.0, 1.0));
        let h = self.half_step();
        let (lo, hi) = extent(
            self.candles
                .iter()
                .filter(|c| c.finite())
                .flat_map(|c| [c.low, c.high]),
        )
        .unwrap_or((0.0, 1.0));
        PlotAxes {
            x: if self.time {
                PlotAxis::Time {
                    min: x0 - h,
                    max: x1 + h,
                }
            } else {
                PlotAxis::Linear {
                    min: x0 - h,
                    max: x1 + h,
                }
            },
            y: PlotAxis::Linear { min: lo, max: hi },
        }
    }

    fn dims(&self) -> (usize, usize) {
        (self.candles.len(), 1)
    }

    fn has_item(&self, r: usize, c: usize) -> bool {
        c == 0 && self.candles.get(r).is_some_and(Candle::finite)
    }

    fn column_count(&self) -> Option<usize> {
        Some(5)
    }

    fn legend(&self) -> Vec<String> {
        self.legend_in(
            &NumberFormat::for_locale(Locale::default()),
            UiStrings::of(Locale::default()),
        )
    }

    fn legend_in(&self, _fmt: &NumberFormat, strings: &UiStrings) -> Vec<String> {
        vec![
            strings.candlestick_up.into(),
            strings.candlestick_down.into(),
        ]
    }

    fn legend_color(&self, theme: &ThemeManager, i: usize) -> Argb {
        let (up, down) = Self::colors(theme);
        if i == 0 {
            up
        } else {
            down
        }
    }

    fn item_color(&self, theme: &ThemeManager, r: usize, _c: usize) -> Argb {
        let up = self.candles.get(r).is_none_or(Candle::up);
        self.legend_color(theme, usize::from(!up))
    }

    fn table(&self) -> DataTable {
        self.table_fmt(&NumberFormat::for_locale(
            iron_engine_core::locale::Locale::default(),
        ))
    }

    /// A numeric x in the plot's number format.
    fn table_fmt(&self, fmt: &NumberFormat) -> DataTable {
        self.table_in(fmt, UiStrings::of(Locale::default()))
    }

    fn table_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> DataTable {
        DataTable {
            headers: [
                strings.candlestick_period,
                strings.candlestick_open,
                strings.candlestick_high,
                strings.candlestick_low,
                strings.candlestick_close,
            ]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
            rows: self
                .candles
                .iter()
                .map(|c| {
                    (
                        self.x_text(c.x, fmt, strings),
                        vec![
                            TableValue::Num(c.open),
                            TableValue::Num(c.high),
                            TableValue::Num(c.low),
                            TableValue::Num(c.close),
                        ],
                    )
                })
                .collect(),
        }
    }

    /// The item points to the close.
    fn item_cell(&self, _r: usize, _c: usize) -> usize {
        3
    }

    fn item_text(&self, r: usize, c: usize, fmt: &NumberFormat) -> String {
        self.item_text_in(r, c, fmt, UiStrings::of(Locale::default()))
    }

    fn item_text_in(&self, r: usize, _c: usize, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let Some(c) = self.candles.get(r) else {
            return String::new();
        };
        fill(
            strings.candlestick_item,
            &[
                &self.x_text(c.x, fmt, strings),
                &fmt.format(c.open),
                &fmt.format(c.high),
                &fmt.format(c.low),
                &fmt.format(c.close),
            ],
        )
    }

    fn summary(&self, fmt: &NumberFormat) -> String {
        self.summary_in(fmt, UiStrings::of(Locale::default()))
    }

    fn summary_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let (Some(a), Some(b)) = (self.candles.first(), self.candles.last()) else {
            return fill(strings.candlestick_empty, &[&self.name]);
        };
        let (lo, hi) =
            extent(self.candles.iter().flat_map(|c| [c.low, c.high])).unwrap_or((0.0, 0.0));
        // Divided by the size of the open (a negative open
        // flipped the sign: -10 → -5 read "-50 %").
        let change = if a.open != 0.0 && a.open.is_finite() && b.close.is_finite() {
            (b.close - a.open) / a.open.abs() * 100.0
        } else {
            0.0
        };
        let ups = self.candles.iter().filter(|c| c.up()).count();
        // Each count is a phrase in the singular for one.
        fill(
            strings.candlestick_summary_parts,
            &[
                &self.name,
                &count_phrase(
                    strings,
                    self.candles.len(),
                    strings.candlestick_periods_one,
                    strings.candlestick_periods_other,
                ),
                &self.x_text(a.x, fmt, strings),
                &self.x_text(b.x, fmt, strings),
                &fmt.format(a.open),
                &fmt.format(b.close),
                if change >= 0.0 { "+" } else { "" },
                &pct(fmt, change),
                &fmt.format(hi),
                &fmt.format(lo),
                &count_phrase(
                    strings,
                    ups,
                    strings.candlestick_rising_one,
                    strings.candlestick_rising_other,
                ),
                &count_phrase(
                    strings,
                    self.candles.len() - ups,
                    strings.candlestick_falling_one,
                    strings.candlestick_falling_other,
                ),
            ],
        )
    }

    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        let sc = cx.scales;
        let (up, down) = Self::colors(cx.theme);
        let (up, down) = (CanvasColor::from_argb(up.0), CanvasColor::from_argb(down.0));
        let p = cx.progress.clamp(0.0, 1.0);
        let px_cols = (sc.plot.width * cx.scale).max(1.0) as usize;
        // Aggregates per pixel column when there are too many candles.
        let mut drawn: Vec<Candle> = Vec::new();
        if self.candles.len() > px_cols {
            let col = |x: f64| ((sc.x.map(x) - sc.plot.x) * cx.scale).floor() as i64;
            let mut cur: Option<(i64, Candle)> = None;
            for c in self.candles.iter().filter(|c| c.finite()) {
                let k = col(c.x);
                cur = match cur {
                    Some((ck, mut agg)) if ck == k => {
                        agg.high = agg.high.max(c.high);
                        agg.low = agg.low.min(c.low);
                        agg.close = c.close;
                        Some((ck, agg))
                    }
                    Some((_, agg)) => {
                        drawn.push(agg);
                        Some((k, *c))
                    }
                    None => Some((k, *c)),
                };
            }
            if let Some((_, agg)) = cur {
                drawn.push(agg);
            }
        }
        let list: &[Candle] = if drawn.is_empty() {
            &self.candles
        } else {
            &drawn
        };
        let bw = if drawn.is_empty() {
            self.body_width(&sc)
        } else {
            (1.0 / cx.scale).max(0.5)
        };
        for c in list.iter().filter(|c| c.finite()) {
            let color = if c.up() { up } else { down };
            let x = sc.x.map(c.x);
            let mid = sc.y.map((c.open + c.close) * 0.5);
            let at = |v: f64| mid + (sc.y.map(v) - mid) * p;
            let (yo, yc) = (at(c.open), at(c.close));
            match self.style {
                CandleStyle::Candle => {
                    cx.canvas
                        .stroke_line((x, at(c.high)), (x, at(c.low)), 1.0, color);
                    cx.canvas.fill_rect(
                        LayoutRect::new(x - bw * 0.5, yo.min(yc), bw, (yo - yc).abs().max(1.0)),
                        color,
                    );
                }
                CandleStyle::Ohlc => {
                    cx.canvas
                        .stroke_line((x, at(c.high)), (x, at(c.low)), 1.5, color);
                    cx.canvas
                        .stroke_line((x - bw * 0.5, yo), (x, yo), 1.5, color);
                    cx.canvas
                        .stroke_line((x, yc), (x + bw * 0.5, yc), 1.5, color);
                }
            }
        }
        self.candles.len()
    }

    fn anchor(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(f32, f32)> {
        let c = self.candles.get(r).filter(|c| c.finite())?;
        Some((sc.x.map(c.x), sc.y.map(c.close)))
    }

    fn hit(&self, sc: &PlotScales, x: f32, _y: f32) -> Option<(usize, usize)> {
        let n = self.candles.len();
        let v = sc.x.invert(x);
        let i = self.candles.partition_point(|c| c.x < v);
        // The nearest drawn candle on each side (sorted by x since `new`).
        let after = (i..n).find(|k| self.has_item(*k, 0));
        let before = (0..i).rev().find(|k| self.has_item(*k, 0));
        let dist = |k: usize| {
            self.candles
                .get(k)
                .map_or(f64::INFINITY, |c| (c.x - v).abs())
        };
        [before, after]
            .into_iter()
            .flatten()
            .min_by(|a, b| dist(*a).total_cmp(&dist(*b)))
            .map(|i| (i, 0))
    }

    fn highlight(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(LayoutRect, f32)> {
        let c = self.candles.get(r).filter(|c| c.finite())?;

        let w = self.body_width(sc) + 6.0;
        let (top, bottom) = (sc.y.map(c.high), sc.y.map(c.low));
        Some((
            LayoutRect::new(sc.x.map(c.x) - w * 0.5, top - 3.0, w, bottom - top + 6.0),
            3.0,
        ))
    }
}
