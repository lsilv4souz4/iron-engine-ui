//! Calendar grid, limits and UTC "today" for the date pickers.

use super::*;
use crate::pickers_family::limits::{DateLimitError, DateLimits};
use md3_design::motion::CalendarKind;

/// First date the pickers show (year 1).
pub(crate) const FIRST_DATE: CalendarDate = CalendarDate::new(1, 1, 1);
/// Last date the pickers show (year 9998).
pub(crate) const LAST_DATE: CalendarDate = CalendarDate::new(9998, 12, 31);

/// The one default year range of the pickers, the wheel and the fields
/// (Gregorian years, inclusive).
pub(crate) const DEFAULT_YEAR_RANGE: (i32, i32) = (1900, 2100);

/// A year range clamped to the pickers' years and put in order.
pub(crate) fn year_range(min: i32, max: i32) -> (i32, i32) {
    let (a, b) = (min.clamp(1, 9998), max.clamp(1, 9998));
    (a.min(b), a.max(b))
}

/// 42-cell grid of month `month` of year `year` of calendar `kind`,
/// starting on the requested weekday (0 = Sunday). Shared by both pickers.
pub(crate) fn month_grid_in(
    kind: CalendarKind,
    year: i32,
    month: u8,
    first_weekday: u8,
) -> MonthGrid {
    let first = kind.month_start(year, month);
    let lead = (first.day_of_week() + 7 - first_weekday % 7) % 7;
    // The day arithmetic of `CalendarDate`, not a copy of it here.
    let start = first.add_days(-i64::from(lead));
    let length = i64::from(kind.system().days_in_month(year, month));
    let mut cells = [start; 42];
    let mut is_current_month = [false; 42];
    for ((offset, cell), is_current) in cells
        .iter_mut()
        .enumerate()
        .zip(is_current_month.iter_mut())
    {
        *cell = start.add_days(offset as i64);
        let day = offset as i64 - i64::from(lead);
        *is_current = (0..length).contains(&day);
    }
    MonthGrid {
        year,
        month,
        cells,
        is_current_month,
    }
}

/// What a date picker may show and the user may choose: the calendar
/// system, the limits and the year range. Every rule of the pickers reads it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DateRules {
    /// The system the months are shown in.
    pub(crate) calendar: CalendarKind,
    /// The limits of the app.
    pub(crate) limits: DateLimits,
    /// Gregorian years offered (inclusive).
    pub(crate) year_range: (i32, i32),
}

impl Default for DateRules {
    fn default() -> Self {
        Self {
            calendar: CalendarKind::Gregorian,
            limits: DateLimits::default(),
            year_range: DEFAULT_YEAR_RANGE,
        }
    }
}

impl DateRules {
    /// The first and last dates that may be shown: the year range and the
    /// earliest and latest dates of the limits.
    pub(crate) fn bounds(&self) -> (CalendarDate, CalendarDate) {
        let lo = FIRST_DATE
            .max(CalendarDate::new(self.year_range.0, 1, 1))
            .max(self.limits.min.unwrap_or(FIRST_DATE));
        let hi = LAST_DATE
            .min(CalendarDate::new(self.year_range.1, 12, 31))
            .min(self.limits.max.unwrap_or(LAST_DATE));
        (lo, hi.max(lo))
    }

    /// `date` may be chosen: inside the bounds and not unavailable.
    pub(crate) fn allows(&self, date: CalendarDate) -> bool {
        let (lo, hi) = self.bounds();
        (lo..=hi).contains(&date) && !self.limits.is_unavailable(date)
    }

    /// Why `date` may not be chosen: before the earliest date (or the year
    /// range), after the latest, or unavailable.
    pub(crate) fn reason(&self, date: CalendarDate) -> Option<DateLimitError> {
        let (lo, hi) = self.bounds();
        if date < lo {
            Some(DateLimitError::BeforeMin)
        } else if date > hi {
            Some(DateLimitError::AfterMax)
        } else if self.limits.is_unavailable(date) {
            Some(DateLimitError::Unavailable)
        } else {
            None
        }
    }

    /// `date` kept inside the bounds.
    pub(crate) fn clamp(&self, date: CalendarDate) -> CalendarDate {
        let (lo, hi) = self.bounds();
        date.clamp(lo, hi)
    }

    /// The `(year, month)` of `date` in the calendar system.
    pub(crate) fn month_of(&self, date: CalendarDate) -> (i32, u8) {
        let d = self.calendar.date_of(date);
        (d.year, d.month)
    }

    /// The day of the month of `date` in the calendar system.
    pub(crate) fn day_of(&self, date: CalendarDate) -> u8 {
        self.calendar.date_of(date).day
    }

    /// Some day of the month may be shown.
    pub(crate) fn month_visible(&self, year: i32, month: u8) -> bool {
        let (lo, hi) = self.bounds();
        self.calendar.month_end(year, month) >= lo && self.calendar.month_start(year, month) <= hi
    }

    /// The month `delta` months from `(year, month)`, if it may be shown.
    pub(crate) fn step_month(&self, year: i32, month: u8, delta: i64) -> Option<(i32, u8)> {
        let (y, m) = self.calendar.step_month(year, month, delta);
        self.month_visible(y, m).then_some((y, m))
    }

    /// The years of the calendar system that may be shown.
    pub(crate) fn years(&self) -> (i32, i32) {
        let (lo, hi) = self.bounds();
        (self.month_of(lo).0, self.month_of(hi).0)
    }

    /// The months of `year` in the calendar system.
    pub(crate) fn months_in_year(&self, year: i32) -> u8 {
        self.calendar.system().months_in_year(year)
    }

    /// The first allowed day from `target` in the direction of `step`
    /// (`target` itself first), else the other way; `None` when no day in
    /// the bounds is allowed nearby.
    pub(crate) fn seek(&self, target: CalendarDate, step: i64) -> Option<CalendarDate> {
        let (lo, hi) = self.bounds();
        self.limits
            .seek(target, step, lo, hi)
            .or_else(|| self.limits.seek(target, -step, lo, hi))
    }

    /// An allowed day of month `(year, month)`, nearest to day `day`.
    pub(crate) fn day_in_month(&self, year: i32, month: u8, day: u8) -> Option<CalendarDate> {
        let system = self.calendar.system();
        let target = self
            .calendar
            .to_gregorian(md3_design::motion::SystemDate::new(
                year,
                month,
                day.min(system.days_in_month(year, month)),
            ));
        self.seek(target, 1)
            .filter(|d| self.month_of(*d) == (year, month))
    }

    /// The 42-cell grid of `(year, month)`.
    pub(crate) fn grid(&self, year: i32, month: u8, first_weekday: u8) -> MonthGrid {
        month_grid_in(self.calendar, year, month, first_weekday)
    }

    /// The label of `year` on a year grid: the number, with its era in a
    /// system that has more than one beside the Gregorian one (`Reiwa 8`).
    pub(crate) fn year_label(&self, locale: &CalendarLocale, year: i32) -> String {
        let system = self.calendar.system();
        if self.calendar == CalendarKind::Gregorian || system.era_codes().len() < 2 {
            return year.to_string();
        }
        let start = self.calendar.month_start(year, 1);
        let pattern = if locale.language == Locale::JaJp {
            "Gy"
        } else {
            "G y"
        };
        DateFormat::pattern(locale, pattern).format(start)
    }
}

/// UTC date from the system clock ([`iron_engine_core::time::unix_time`], which a
/// host or a test can install with `iron_engine_core::time::set_wall_clock`). The
/// core has no local time zone: the date fields and `Md3DateWheel::default`
/// use it as "today", and an app gives its local date with `with_today`
/// (fields and pickers).
pub(crate) fn utc_today() -> CalendarDate {
    let days = (iron_engine_core::time::unix_time().as_secs() / 86_400) as i64;
    CalendarDate::from_days(days).clamp(FIRST_DATE, LAST_DATE)
}
