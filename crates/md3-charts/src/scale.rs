//! Scales and ticks: linear with "nice" numbers (1, 2, 2.5, 5 × 10ⁿ),
//! time (UTC, seconds since 1970, calendar-aligned) and category
//! (equal bands).

/// "Nice" number near `x` (Heckbert): 1, 2, 5 or 10 × 10ⁿ; with
/// `round`, the closest; without, the first ≥ `x`.
pub fn nice_number(x: f64, round: bool) -> f64 {
    if !(x.is_finite() && x > 0.0) {
        return 1.0;
    }
    let exp = x.log10().floor();
    let base = 10f64.powf(exp);
    let f = x / base;
    let nice = if round {
        if f < 1.5 {
            1.0
        } else if f < 3.0 {
            2.0
        } else if f < 7.0 {
            5.0
        } else {
            10.0
        }
    } else if f <= 1.0 {
        1.0
    } else if f <= 2.0 {
        2.0
    } else if f <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * base
}

/// Ticks of an axis: rounded bounds, step and values.
#[derive(Debug, Clone, PartialEq)]
pub struct Ticks {
    /// Rounded lower bound.
    pub min: f64,
    /// Rounded upper bound.
    pub max: f64,
    /// Distance between ticks.
    pub step: f64,
    /// Tick values, from `min` to `max`.
    pub values: Vec<f64>,
}

/// "Nice" ticks that cover `[min, max]` with about `target` marks.
/// Empty or non-finite ranges become a one-unit range.
pub fn nice_ticks(min: f64, max: f64, target: usize) -> Ticks {
    let (mut lo, mut hi) = if min.is_finite() && max.is_finite() {
        (min.min(max), min.max(max))
    } else {
        (0.0, 1.0)
    };
    if hi - lo < f64::EPSILON * hi.abs().max(1.0) {
        let pad = if lo == 0.0 { 1.0 } else { lo.abs() * 0.1 };
        lo -= pad;
        hi += pad;
    }
    let target = target.max(2);
    let parts = (target - 1) as f64;
    let step = if (hi - lo).is_finite() {
        let range = nice_number(hi - lo, false);
        nice_number(range / parts, true)
    } else {
        // A range wider than f64 (−1e308 to 1e308): divide
        // before subtracting.
        nice_number(hi / parts - lo / parts, true)
    };
    let nmin = ((lo / step).floor() * step).max(f64::MIN);
    let nmax = ((hi / step).ceil() * step).min(f64::MAX);
    let n = ((nmax / step - nmin / step).round() as usize).min(1000);
    let wide = !(nmax - nmin).is_finite();
    let values = (0..=n)
        .map(|k| {
            let v = if wide {
                // `k * step` overflows over such a range.
                (nmin / step + k as f64) * step
            } else {
                nmin + k as f64 * step
            };
            // No "-0" and no floating-point residue near zero.
            if v.abs() < step * 1e-9 {
                0.0
            } else {
                v
            }
        })
        .collect();
    Ticks {
        min: nmin,
        max: nmax,
        step,
        values,
    }
}

/// Decimal places to write values that are multiples of `step`.
pub fn tick_decimals(step: f64) -> u8 {
    if !(step.is_finite() && step > 0.0) {
        return 0;
    }
    let mut d = 0u8;
    let mut s = step;
    while d < 10 && (s - s.round()).abs() > 1e-9 * s.abs().max(1.0) {
        s *= 10.0;
        d += 1;
    }
    d
}

/// Linear mapping of a data domain to a range in dp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearScale {
    /// Input domain (data bounds).
    pub domain: (f64, f64),
    /// Output range in dp.
    pub range: (f32, f32),
}

impl LinearScale {
    /// Linear scale from `domain` to `range`.
    pub fn new(domain: (f64, f64), range: (f32, f32)) -> Self {
        Self { domain, range }
    }

    /// Position in dp of `v`.
    pub fn map(&self, v: f64) -> f32 {
        let span = self.domain.1 - self.domain.0;
        let t = if !span.is_finite() {
            // A domain wider than f64, in halves.
            (v * 0.5 - self.domain.0 * 0.5) / (self.domain.1 * 0.5 - self.domain.0 * 0.5)
        } else if span.abs() > f64::MIN_POSITIVE {
            (v - self.domain.0) / span
        } else {
            0.5
        };
        self.range.0 + (t as f32) * (self.range.1 - self.range.0)
    }

    /// Data value at position `px`.
    pub fn invert(&self, px: f32) -> f64 {
        let span = self.range.1 - self.range.0;
        let t = if span.abs() > f32::MIN_POSITIVE {
            ((px - self.range.0) / span) as f64
        } else {
            0.5
        };
        let span = self.domain.1 - self.domain.0;
        if span.is_finite() {
            self.domain.0 + t * span
        } else {
            // A domain wider than f64, in halves.
            (self.domain.0 * 0.5 + t * (self.domain.1 * 0.5 - self.domain.0 * 0.5)) * 2.0
        }
    }
}

/// Equal bands for `count` categories along `range`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CategoryScale {
    /// Number of categories.
    pub count: usize,
    /// Output range in dp.
    pub range: (f32, f32),
}

impl CategoryScale {
    /// Start and width of band `i`.
    pub fn band(&self, i: usize) -> (f32, f32) {
        let n = self.count.max(1) as f32;
        let w = (self.range.1 - self.range.0) / n;
        // A range that runs from the right (right to left) has its
        // first band at the right; the width stays positive.
        if w < 0.0 {
            return (self.range.0 + w * (i + 1) as f32, -w);
        }
        (self.range.0 + w * i as f32, w)
    }

    /// Center of band `i`.
    pub fn center(&self, i: usize) -> f32 {
        let (x, w) = self.band(i);
        x + w * 0.5
    }

    /// Category under `px` (clamped to the existing ones).
    pub fn index_at(&self, px: f32) -> usize {
        let n = self.count.max(1);
        let w = (self.range.1 - self.range.0) / n as f32;
        if w.abs() <= f32::MIN_POSITIVE {
            return 0;
        }
        (((px - self.range.0) / w).floor().max(0.0) as usize).min(n - 1)
    }
}

/// Unit of the time ticks (defines the label format).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeUnit {
    /// Seconds.
    Second,
    /// Minutes.
    Minute,
    /// Hours.
    Hour,
    /// Days.
    Day,
    /// Months.
    Month,
    /// Years.
    Year,
}

const MINUTE: f64 = 60.0;
const HOUR: f64 = 3600.0;
const DAY: f64 = 86_400.0;

/// Candidate steps: (approximate seconds, unit, multiple of the unit).
const TIME_STEPS: [(f64, TimeUnit, u32); 21] = [
    (1.0, TimeUnit::Second, 1),
    (2.0, TimeUnit::Second, 2),
    (5.0, TimeUnit::Second, 5),
    (10.0, TimeUnit::Second, 10),
    (15.0, TimeUnit::Second, 15),
    (30.0, TimeUnit::Second, 30),
    (MINUTE, TimeUnit::Minute, 1),
    (5.0 * MINUTE, TimeUnit::Minute, 5),
    (15.0 * MINUTE, TimeUnit::Minute, 15),
    (30.0 * MINUTE, TimeUnit::Minute, 30),
    (HOUR, TimeUnit::Hour, 1),
    (3.0 * HOUR, TimeUnit::Hour, 3),
    (6.0 * HOUR, TimeUnit::Hour, 6),
    (12.0 * HOUR, TimeUnit::Hour, 12),
    (DAY, TimeUnit::Day, 1),
    (2.0 * DAY, TimeUnit::Day, 2),
    (7.0 * DAY, TimeUnit::Day, 7),
    (30.44 * DAY, TimeUnit::Month, 1),
    (91.31 * DAY, TimeUnit::Month, 3),
    (182.6 * DAY, TimeUnit::Month, 6),
    (365.25 * DAY, TimeUnit::Year, 1),
];

/// Calendar-aligned (UTC) time ticks within `[min, max]`
/// seconds, with at most about `target` marks.
pub fn time_ticks(min: f64, max: f64, target: usize) -> (Vec<f64>, TimeUnit) {
    if !(min.is_finite() && max.is_finite()) || max <= min {
        return (vec![min], TimeUnit::Second);
    }
    let target = target.max(2) as f64;
    let span = max - min;
    let mut chosen = None;
    for (secs, unit, k) in TIME_STEPS {
        if span / secs <= target {
            chosen = Some((secs, unit, k));
            break;
        }
    }
    let (secs, unit, k) = chosen.unwrap_or_else(|| {
        let years = nice_number(span / (365.25 * DAY) / target, true).max(1.0);
        (years * 365.25 * DAY, TimeUnit::Year, years as u32)
    });
    let mut out = Vec::new();
    match unit {
        TimeUnit::Month | TimeUnit::Year => {
            // In i64; `12 * k` overflowed a `u32` over a span
            // of 10^17 s (a panic in debug, wrong ticks in release).
            let months = if unit == TimeUnit::Year {
                12 * i64::from(k)
            } else {
                i64::from(k)
            };
            let (y, m, _) = civil_from_days((min / DAY).floor() as i64);
            // First month that is a multiple of the step.
            let mut index = y * 12 + i64::from(m - 1);
            index -= index.rem_euclid(months);
            loop {
                let (yy, mm) = (index.div_euclid(12), index.rem_euclid(12) as u32 + 1);
                let t = days_from_civil(yy, mm, 1) as f64 * DAY;
                if t > max || out.len() > 1000 {
                    break;
                }
                if t >= min {
                    out.push(t);
                }
                index = index.saturating_add(months);
            }
        }
        _ => {
            let mut t = (min / secs).ceil() * secs;
            while t <= max && out.len() <= 1000 {
                out.push(t);
                t += secs;
            }
        }
    }
    (out, unit)
}

/// Label of an instant (UTC) for the tick unit, in the library's default
/// locale (see [`format_time_in`]).
pub fn format_time(t: f64, unit: TimeUnit) -> String {
    format_time_in(
        t,
        unit,
        iron_engine_core::locale::UiStrings::of(iron_engine_core::locale::Locale::default()),
    )
}

/// The date parts of `t` (day, month, year, hour, minute, second),
/// zero-padded.
fn date_parts(t: f64) -> [String; 6] {
    let days = (t / DAY).floor() as i64;
    let secs = (t - days as f64 * DAY).max(0.0) as u32;
    let (y, m, d) = civil_from_days(days);
    [
        format!("{d:02}"),
        format!("{m:02}"),
        format!("{y}"),
        format!("{:02}", secs / 3600),
        format!("{:02}", secs / 60 % 60),
        format!("{:02}", secs % 60),
    ]
}

/// Label of an instant (UTC) for the tick unit, in the order and
/// with the separators of `strings`' locale (dates were dd/mm in every
/// locale). Times of day keep the 24-hour `hh:mm`.
pub fn format_time_in(
    t: f64,
    unit: TimeUnit,
    strings: &iron_engine_core::locale::UiStrings,
) -> String {
    use iron_engine_core::locale::fill;
    if !t.is_finite() {
        return String::new();
    }
    let [d, m, y, hh, mm, ss] = date_parts(t);
    let parts = [d.as_str(), m.as_str(), y.as_str()];
    match unit {
        TimeUnit::Second => format!("{hh}:{mm}:{ss}"),
        TimeUnit::Minute | TimeUnit::Hour => format!("{hh}:{mm}"),
        TimeUnit::Day => fill(strings.chart_date_day, &parts),
        TimeUnit::Month => fill(strings.chart_date_month, &parts),
        TimeUnit::Year => y,
    }
}

/// The old body of [`format_time`], kept to check that pt-BR did
/// not change.
#[cfg(test)]
fn format_time_pt_br(t: f64, unit: TimeUnit) -> String {
    if !t.is_finite() {
        return String::new();
    }
    let days = (t / DAY).floor() as i64;
    let secs = (t - days as f64 * DAY).max(0.0) as u32;
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (secs / 3600, secs / 60 % 60, secs % 60);
    match unit {
        TimeUnit::Second => format!("{hh:02}:{mm:02}:{ss:02}"),
        TimeUnit::Minute | TimeUnit::Hour => format!("{hh:02}:{mm:02}"),
        TimeUnit::Day => format!("{d:02}/{m:02}"),
        TimeUnit::Month => format!("{m:02}/{y}"),
        TimeUnit::Year => format!("{y}"),
    }
}

/// Full date (UTC) for tooltip and table in the library's default locale
/// (see [`format_datetime_in`]).
pub fn format_datetime(t: f64) -> String {
    format_datetime_in(
        t,
        iron_engine_core::locale::UiStrings::of(iron_engine_core::locale::Locale::default()),
    )
}

/// Full date (UTC) for tooltip and table in `strings`' locale.
pub fn format_datetime_in(t: f64, strings: &iron_engine_core::locale::UiStrings) -> String {
    if !t.is_finite() {
        return String::new();
    }
    let [d, m, y, hh, mm, _] = date_parts(t);
    iron_engine_core::locale::fill(strings.chart_date_time, &[&d, &m, &y, &hh, &mm])
}

/// The old body of [`format_datetime`] (see `format_time_pt_br`).
#[cfg(test)]
fn format_datetime_pt_br(t: f64) -> String {
    if !t.is_finite() {
        return String::new();
    }
    let days = (t / DAY).floor() as i64;
    let secs = (t - days as f64 * DAY).max(0.0) as u32;
    let (y, m, d) = civil_from_days(days);
    format!("{d:02}/{m:02}/{y} {:02}:{:02}", secs / 3600, secs / 60 % 60)
}

/// (year, month, day) of day `z` since 1970-01-01 (Gregorian calendar).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Days since 1970-01-01 of (year, month, day).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(m);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    /// pt-BR dates keep their format; en-US, de-DE and ja-JP put the day,
    /// the month and the year in their own order.
    #[test]
    fn dates_follow_the_locale() {
        use super::{
            format_datetime, format_datetime_in, format_datetime_pt_br, format_time,
            format_time_in, format_time_pt_br, TimeUnit,
        };
        use iron_engine_core::locale::{Locale, UiStrings};
        // 2026-11-22 14:05:09 UTC.
        let t = 1_795_356_309.0;
        let s = |l| UiStrings::of(l);
        for k in 0..200 {
            let t = t + k as f64 * 7_919.0 * 61.0;
            assert_eq!(
                format_datetime_in(t, s(Locale::PtBr)),
                format_datetime_pt_br(t)
            );
            assert_eq!(
                format_datetime(t),
                format_datetime_in(t, s(Locale::default()))
            );
            for u in [
                TimeUnit::Second,
                TimeUnit::Minute,
                TimeUnit::Hour,
                TimeUnit::Day,
                TimeUnit::Month,
                TimeUnit::Year,
            ] {
                assert_eq!(
                    format_time_in(t, u, s(Locale::PtBr)),
                    format_time_pt_br(t, u)
                );
                assert_eq!(
                    format_time(t, u),
                    format_time_in(t, u, s(Locale::default()))
                );
            }
        }
        assert_eq!(format_datetime_in(t, s(Locale::PtBr)), "22/11/2026 14:05");
        assert_eq!(format_datetime_in(t, s(Locale::EnUs)), "11/22/2026 14:05");
        assert_eq!(format_datetime_in(t, s(Locale::DeDe)), "22.11.2026 14:05");
        assert_eq!(format_datetime_in(t, s(Locale::JaJp)), "2026/11/22 14:05");
        assert_eq!(format_time_in(t, TimeUnit::Day, s(Locale::EnUs)), "11/22");
        assert_eq!(
            format_time_in(t, TimeUnit::Month, s(Locale::JaJp)),
            "2026/11"
        );
    }

    /// A time span of 10^17 s multiplied a saturated
    /// `u32` (a panic in debug builds).
    #[test]
    fn a_huge_time_span_has_ticks() {
        let (ticks, unit) = super::time_ticks(0.0, 1e17, 5);
        assert_eq!(unit, super::TimeUnit::Year);
        assert!(!ticks.is_empty() && ticks.iter().all(|t| t.is_finite()));
    }

    /// A range wider than f64 gave an infinite domain, and
    /// every mapped position was NaN.
    #[test]
    fn a_range_wider_than_f64_maps_to_finite_positions() {
        let t = super::nice_ticks(-1e308, 1e308, 5);
        assert!(
            t.min.is_finite() && t.max.is_finite() && t.step.is_finite(),
            "{t:?}"
        );
        assert!(t.values.len() >= 2 && t.values.iter().all(|v| v.is_finite()));
        let s = super::LinearScale::new((t.min, t.max), (0.0, 100.0));
        let (a, b, c) = (s.map(-1e308), s.map(0.0), s.map(1e308));
        assert!(a.is_finite() && b.is_finite() && c.is_finite());
        assert!(a < b && b < c, "{a} {b} {c}");
        assert!(s.invert(50.0).is_finite());
    }

    use super::*;

    #[test]
    fn nice_ticks_cover_the_range_with_round_steps() {
        let t = nice_ticks(0.3, 9.7, 5);
        assert_eq!((t.min, t.max, t.step), (0.0, 10.0, 2.0));
        assert_eq!(t.values, vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
        let t = nice_ticks(-13.0, 87.0, 6);
        assert_eq!(t.step, 20.0);
        assert!(t.min <= -13.0 && t.max >= 87.0);
        let t = nice_ticks(5.0, 5.0, 5);
        assert!(t.min < 5.0 && t.max > 5.0);
        let t = nice_ticks(f64::NAN, 1.0, 5);
        assert_eq!((t.min, t.max), (0.0, 1.0));
        assert_eq!(tick_decimals(0.25), 2);
        assert_eq!(tick_decimals(20.0), 0);
    }

    #[test]
    fn calendar_round_trip_and_time_ticks() {
        for z in [-800_000i64, -1, 0, 59, 10_957, 19_723, 2_000_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2024-01-01 to 2024-12-31: monthly ticks on day 1.
        let a = days_from_civil(2024, 1, 1) as f64 * DAY;
        let b = days_from_civil(2024, 12, 31) as f64 * DAY;
        let (ticks, unit) = time_ticks(a, b, 12);
        assert_eq!(unit, TimeUnit::Month);
        assert_eq!(ticks.len(), 12);
        assert_eq!(format_time(ticks[1], unit), "02/2024");
        let (ticks, unit) = time_ticks(0.0, 3.0 * HOUR, 6);
        assert_eq!(unit, TimeUnit::Minute);
        assert_eq!(format_time(ticks[1], unit), "00:30");
        assert_eq!(format_datetime(a), "01/01/2024 00:00");
    }

    #[test]
    fn linear_and_category_scales() {
        let s = LinearScale::new((0.0, 10.0), (0.0, 200.0));
        assert_eq!(s.map(5.0), 100.0);
        assert_eq!(s.invert(50.0), 2.5);
        let c = CategoryScale {
            count: 4,
            range: (0.0, 400.0),
        };
        assert_eq!(c.band(1), (100.0, 100.0));
        assert_eq!(c.center(3), 350.0);
        assert_eq!(c.index_at(399.0), 3);
        assert_eq!(c.index_at(-5.0), 0);
    }
}
