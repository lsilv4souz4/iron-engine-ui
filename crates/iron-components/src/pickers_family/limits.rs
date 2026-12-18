//! Date and time limits shared by the pickers, the wheels and the fields.
//!
//! [`DateLimits`] is one piece: the earliest and latest dates and a test for
//! unavailable days. Every date component keeps one and gets the same
//! builders from `date_limits_builders!`: `with_min_date`,
//! `with_max_date`, `with_date_unavailable`, `with_date_limits` and their
//! setters and getters. The limits are Gregorian and compared by day, in
//! whatever calendar system the component shows.
//!
//! [`TimeLimits`] does the same for a time of day: the earliest and latest
//! times and the minute step, with `time_limits_builders!` on the time dial
//! picker, the time wheel and the time field.
//!
//! The calendar settings of a date component (year range, calendar system,
//! first day of the week) come from `calendar_view_builders!`, the same on
//! the pickers, the wheel and the fields.

use std::rc::Rc;

use iron_engine_core::locale::{Locale, UiStrings};
use md3_design::motion::{CalendarDate, CalendarKind};

/// The test of an unavailable day: `true` for a day that cannot be chosen.
pub type DateUnavailable = Rc<dyn Fn(CalendarDate) -> bool>;

/// The dates a component lets the user choose: on or after `min`, on or
/// before `max`, and not unavailable.
///
/// ```
/// use iron_components::widgets::DateLimits;
/// use md3_design::motion::CalendarDate;
///
/// let weekdays = DateLimits::new()
///     .with_min(CalendarDate::new(2026, 1, 1))
///     .with_unavailable(|d| matches!(d.day_of_week(), 0 | 6));
/// assert!(weekdays.allows(CalendarDate::new(2026, 1, 2)));
/// assert!(!weekdays.allows(CalendarDate::new(2026, 1, 3))); // Saturday
/// assert!(!weekdays.allows(CalendarDate::new(2025, 12, 31)));
/// ```
#[derive(Clone, Default)]
pub struct DateLimits {
    /// The earliest date allowed.
    pub min: Option<CalendarDate>,
    /// The latest date allowed.
    pub max: Option<CalendarDate>,
    /// The test of an unavailable day.
    pub unavailable: Option<DateUnavailable>,
}

impl std::fmt::Debug for DateLimits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DateLimits")
            .field("min", &self.min)
            .field("max", &self.max)
            .field("unavailable", &self.unavailable.is_some())
            .finish()
    }
}

/// Two limits are equal when their dates are and they share the same test.
impl PartialEq for DateLimits {
    fn eq(&self, other: &Self) -> bool {
        self.min == other.min
            && self.max == other.max
            && match (&self.unavailable, &other.unavailable) {
                (None, None) => true,
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                _ => false,
            }
    }
}

/// Why a date is not allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DateLimitError {
    /// Before the earliest date.
    BeforeMin,
    /// After the latest date.
    AfterMax,
    /// An unavailable day, or a range across one.
    Unavailable,
}

impl DateLimitError {
    /// The reason in the language of `locale`
    /// (`date_before_min`, `date_after_max`, `date_unavailable`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        self.text(UiStrings::of(locale)).to_owned()
    }

    /// The reason in the language of `strings`.
    pub(crate) fn text(self, strings: &UiStrings) -> &'static str {
        match self {
            Self::BeforeMin => strings.date_before_min,
            Self::AfterMax => strings.date_after_max,
            Self::Unavailable => strings.date_unavailable,
        }
    }
}

impl std::fmt::Display for DateLimitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for DateLimitError {}

/// The longest walk, in days, to the next allowed day (ten years).
const SEEK_DAYS: i64 = 3_660;

impl DateLimits {
    /// No limits.
    pub fn new() -> Self {
        Self::default()
    }

    /// The earliest date allowed (`None` for no limit).
    #[must_use]
    pub fn with_min(mut self, min: impl Into<Option<CalendarDate>>) -> Self {
        self.min = min.into();
        self
    }

    /// The latest date allowed (`None` for no limit).
    #[must_use]
    pub fn with_max(mut self, max: impl Into<Option<CalendarDate>>) -> Self {
        self.max = max.into();
        self
    }

    /// The test of an unavailable day.
    #[must_use]
    pub fn with_unavailable(
        mut self,
        unavailable: impl Fn(CalendarDate) -> bool + 'static,
    ) -> Self {
        self.unavailable = Some(Rc::new(unavailable));
        self
    }

    /// Nothing is limited.
    pub fn is_empty(&self) -> bool {
        self.min.is_none() && self.max.is_none() && self.unavailable.is_none()
    }

    /// `date` is an unavailable day (only the test; the earliest and latest
    /// dates are not read).
    pub fn is_unavailable(&self, date: CalendarDate) -> bool {
        self.unavailable.as_ref().is_some_and(|test| test(date))
    }

    /// Whether `date` may be chosen, and if not, why.
    pub fn check(&self, date: CalendarDate) -> Result<(), DateLimitError> {
        if self.min.is_some_and(|min| date < min) {
            Err(DateLimitError::BeforeMin)
        } else if self.max.is_some_and(|max| date > max) {
            Err(DateLimitError::AfterMax)
        } else if self.is_unavailable(date) {
            Err(DateLimitError::Unavailable)
        } else {
            Ok(())
        }
    }

    /// `date` may be chosen.
    pub fn allows(&self, date: CalendarDate) -> bool {
        self.check(date).is_ok()
    }

    /// Whether the range `start..=end` may be chosen: both ends are allowed
    /// and, unless `across_unavailable`, no day in it is unavailable.
    pub fn check_range(
        &self,
        start: CalendarDate,
        end: CalendarDate,
        across_unavailable: bool,
    ) -> Result<(), DateLimitError> {
        self.check(start)?;
        self.check(end)?;
        if !across_unavailable && self.crosses_unavailable(start, end) {
            return Err(DateLimitError::Unavailable);
        }
        Ok(())
    }

    /// Some day of `start..=end` is unavailable.
    pub fn crosses_unavailable(&self, start: CalendarDate, end: CalendarDate) -> bool {
        let Some(test) = &self.unavailable else {
            return false;
        };
        let (a, b) = (start.min(end).to_days(), start.max(end).to_days());
        (a..=b).any(|days| test(CalendarDate::from_days(days)))
    }

    /// The first allowed day from `from` (itself included) walking `step`
    /// days at a time (±1), inside `lo..=hi`, at most ten years away.
    pub(crate) fn seek(
        &self,
        from: CalendarDate,
        step: i64,
        lo: CalendarDate,
        hi: CalendarDate,
    ) -> Option<CalendarDate> {
        let step = if step < 0 { -1 } else { 1 };
        let mut day = from.clamp(lo, hi);
        for _ in 0..=SEEK_DAYS {
            if self.allows(day) {
                return Some(day);
            }
            let next = day.add_days(step);
            if next < lo || next > hi {
                return None;
            }
            day = next;
        }
        None
    }
}

/// Generates the limit builders of a date component: `with_min_date`,
/// `with_max_date`, `with_date_unavailable`, `with_date_limits`,
/// `set_date_limits`, `date_limits`, `min_date` and `max_date`.
///
/// The component writes two methods: `update_date_limits(&mut self, impl
/// FnOnce(&mut DateLimits))`, which changes its limits and marks what must
/// be laid out or painted again, and `read_date_limits(&self) -> DateLimits`.
macro_rules! date_limits_builders {
    () => {
        /// The earliest date the user can choose. Earlier days are shown
        /// disabled, the month arrows and the year grid stop at it, and a
        /// typed date before it is rejected with the reason.
        #[must_use]
        pub fn with_min_date(
            mut self,
            min: impl Into<Option<::md3_design::motion::CalendarDate>>,
        ) -> Self {
            let min = min.into();
            self.update_date_limits(|limits| limits.min = min);
            self
        }

        /// The latest date the user can choose (see
        /// [`with_min_date`](Self::with_min_date)).
        #[must_use]
        pub fn with_max_date(
            mut self,
            max: impl Into<Option<::md3_design::motion::CalendarDate>>,
        ) -> Self {
            let max = max.into();
            self.update_date_limits(|limits| limits.max = max);
            self
        }

        /// The test of an unavailable day (`true` = cannot be chosen): the
        /// day is shown disabled, reported disabled to assistive technology,
        /// skipped by the keyboard and rejected when typed.
        #[must_use]
        pub fn with_date_unavailable(
            mut self,
            unavailable: impl Fn(::md3_design::motion::CalendarDate) -> bool + 'static,
        ) -> Self {
            let unavailable: $crate::pickers_family::limits::DateUnavailable =
                ::std::rc::Rc::new(unavailable);
            self.update_date_limits(|limits| limits.unavailable = Some(unavailable));
            self
        }

        /// All the limits at once.
        #[must_use]
        pub fn with_date_limits(
            mut self,
            limits: $crate::pickers_family::limits::DateLimits,
        ) -> Self {
            self.set_date_limits(limits);
            self
        }

        /// Changes all the limits at once.
        pub fn set_date_limits(&mut self, limits: $crate::pickers_family::limits::DateLimits) {
            self.update_date_limits(|current| *current = limits);
        }

        /// The limits.
        pub fn date_limits(&self) -> $crate::pickers_family::limits::DateLimits {
            self.read_date_limits()
        }

        /// The earliest date allowed.
        pub fn min_date(&self) -> Option<::md3_design::motion::CalendarDate> {
            self.read_date_limits().min
        }

        /// The latest date allowed.
        pub fn max_date(&self) -> Option<::md3_design::motion::CalendarDate> {
            self.read_date_limits().max
        }
    };
}
pub(crate) use date_limits_builders;

/// The longest minute step: one choice per hour.
const MAX_MINUTE_STEP: u32 = 60;

/// The times a time picker lets the user choose: from `min` to `max`
/// (minutes of the day, both included) on a grid of `minute_step` minutes.
///
/// The step is a grid **within each hour**, as the Material 3 pickers
/// offer it: the minutes 0, step, 2·step… below 60, in every hour. With a
/// step of 25 the minutes are 00, 25 and 50; with 45, 00 and 45. The test
/// ([`check`](Self::check), [`allows`](Self::allows)), the nearest allowed
/// time ([`clamp`](Self::clamp)), the time wheel and the dial all read this
/// one definition.
///
/// ```
/// use iron_components::widgets::TimeLimits;
///
/// let office = TimeLimits::new()
///     .with_min((8, 30))
///     .with_max((17, 0))
///     .with_minute_step(25);
/// // 8:30 is not on the step: the first time offered is 8:50.
/// assert!(!office.allows(8, 30));
/// assert!(office.allows(8, 50));
/// assert_eq!(office.clamp(7, 10), (8, 50));
/// assert_eq!(office.clamp(18, 0), (17, 0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeLimits {
    /// The earliest time, as `(hours 0..23, minutes)`.
    pub min: Option<(u32, u32)>,
    /// The latest time, as `(hours 0..23, minutes)`.
    pub max: Option<(u32, u32)>,
    /// The minutes offered in each hour are the multiples of this below 60
    /// (1 to 60).
    pub minute_step: u32,
}

impl Default for TimeLimits {
    fn default() -> Self {
        Self {
            min: None,
            max: None,
            minute_step: 1,
        }
    }
}

/// Why a time is not allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TimeLimitError {
    /// Before the earliest time.
    BeforeMin,
    /// After the latest time.
    AfterMax,
    /// The minutes are not on the minute step.
    OffStep,
}

impl TimeLimitError {
    /// The reason in the language of `locale`
    /// (`time_before_min`, `time_after_max`, `time_off_step`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        self.text(UiStrings::of(locale)).to_owned()
    }

    /// The reason in the language of `strings`.
    pub(crate) fn text(self, strings: &UiStrings) -> &'static str {
        match self {
            Self::BeforeMin => strings.time_before_min,
            Self::AfterMax => strings.time_after_max,
            Self::OffStep => strings.time_off_step,
        }
    }
}

impl std::fmt::Display for TimeLimitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for TimeLimitError {}

fn minute_of_day((hours, minutes): (u32, u32)) -> u32 {
    hours.min(23) * 60 + minutes.min(59)
}

/// The last minute of the day.
const LAST_MINUTE: u32 = 23 * 60 + 59;

impl TimeLimits {
    /// No limits, every minute.
    pub fn new() -> Self {
        Self::default()
    }

    /// The earliest time allowed, as `(hours 0..23, minutes)` (`None` for
    /// no limit).
    #[must_use]
    pub fn with_min(mut self, min: impl Into<Option<(u32, u32)>>) -> Self {
        self.min = min.into();
        self
    }

    /// The latest time allowed, as `(hours 0..23, minutes)` (`None` for no
    /// limit).
    #[must_use]
    pub fn with_max(mut self, max: impl Into<Option<(u32, u32)>>) -> Self {
        self.max = max.into();
        self
    }

    /// The minute step (1 to 60; see the [type](Self)).
    #[must_use]
    pub fn with_minute_step(mut self, step: u32) -> Self {
        self.minute_step = step.clamp(1, MAX_MINUTE_STEP);
        self
    }

    /// Nothing is limited: every minute of the day.
    pub fn is_empty(&self) -> bool {
        self.min.is_none() && self.max.is_none() && self.step() == 1
    }

    /// The step in use (1 to 60).
    fn step(&self) -> u32 {
        self.minute_step.clamp(1, MAX_MINUTE_STEP)
    }

    /// The minute of the day on the step at or after `m`, if the day has one.
    fn next_on_step(&self, m: u32) -> Option<u32> {
        let step = self.step();
        let (hour, minute) = (m / 60, m % 60);
        let up = minute.div_ceil(step) * step;
        if up < 60 {
            Some(hour * 60 + up)
        } else {
            (hour < 23).then_some((hour + 1) * 60)
        }
    }

    /// The minute of the day on the step at or before `m` (the minute 0 of
    /// its hour always is).
    fn prev_on_step(&self, m: u32) -> u32 {
        let step = self.step();
        let minute = m % 60;
        m - minute + minute / step * step
    }

    /// The earliest and latest minutes of the day allowed, both on the
    /// step. With no time on the step between the limits, both are the
    /// first time on the step after the earliest one.
    fn span(&self) -> (u32, u32) {
        let min = self.min.map_or(0, minute_of_day);
        let lo = self
            .next_on_step(min)
            .unwrap_or_else(|| self.prev_on_step(min));
        let hi = self.prev_on_step(self.max.map_or(LAST_MINUTE, minute_of_day));
        (lo, hi.max(lo))
    }

    /// Whether `(hours, minutes)` may be chosen, and if not, why: before
    /// the earliest time, after the latest, or off the minute step.
    pub fn check(&self, hours: u32, minutes: u32) -> Result<(), TimeLimitError> {
        let m = minute_of_day((hours, minutes));
        if self.min.is_some_and(|min| m < minute_of_day(min)) {
            Err(TimeLimitError::BeforeMin)
        } else if self.max.is_some_and(|max| m > minute_of_day(max)) {
            Err(TimeLimitError::AfterMax)
        } else if !(minutes.min(59)).is_multiple_of(self.step()) {
            Err(TimeLimitError::OffStep)
        } else {
            Ok(())
        }
    }

    /// `(hours, minutes)` is on the step and between the limits.
    pub fn allows(&self, hours: u32, minutes: u32) -> bool {
        self.check(hours, minutes).is_ok()
    }

    /// The closest allowed time: the minutes rounded down to the step of
    /// their hour, then kept between the limits (on the step too).
    pub fn clamp(&self, hours: u32, minutes: u32) -> (u32, u32) {
        let (lo, hi) = self.span();
        let m = self
            .prev_on_step(minute_of_day((hours, minutes)))
            .clamp(lo, hi);
        (m / 60, m % 60)
    }

    /// The minutes of hour `hours` that may be chosen, in order.
    pub fn minutes_of_hour(&self, hours: u32) -> impl Iterator<Item = u32> + '_ {
        (0..60)
            .step_by(self.step() as usize)
            .filter(move |m| self.allows(hours, *m))
    }

    /// The hours (0 to 23) that have some time that may be chosen.
    pub fn hours(&self) -> impl Iterator<Item = u32> + '_ {
        (0..24).filter(|h| self.minutes_of_hour(*h).next().is_some())
    }

    /// The minutes one step after `minutes` (before, when not `forward`)
    /// on the grid of the hour, wrapping around it: what the dial's arrow
    /// keys move by. The limits are not applied.
    pub(crate) fn step_minutes(&self, minutes: u32, forward: bool) -> u32 {
        let step = self.step();
        let minutes = minutes.min(59);
        let last = 59 / step * step;
        if forward {
            let next = minutes / step * step + step;
            if next > last {
                0
            } else {
                next
            }
        } else if minutes == 0 {
            last
        } else {
            (minutes - 1) / step * step
        }
    }
}

/// Generates the time limit builders of a time component: `with_min_time`,
/// `with_max_time`, `with_minute_step`, `with_time_limits`,
/// `set_time_limits`, `time_limits`, `min_time`, `max_time` and
/// `minute_step`. The component writes
/// `update_time_limits(&mut self, impl FnOnce(&mut TimeLimits))`, which
/// changes the limits and brings its time inside them, and
/// `read_time_limits(&self) -> TimeLimits`.
macro_rules! time_limits_builders {
    () => {
        /// The earliest time the user can choose, as `(hours 0..23,
        /// minutes)`. An earlier time is moved to it.
        #[must_use]
        pub fn with_min_time(mut self, min: impl Into<Option<(u32, u32)>>) -> Self {
            let min = min.into();
            self.update_time_limits(|limits| limits.min = min);
            self
        }

        /// The latest time the user can choose, as `(hours 0..23, minutes)`.
        #[must_use]
        pub fn with_max_time(mut self, max: impl Into<Option<(u32, u32)>>) -> Self {
            let max = max.into();
            self.update_time_limits(|limits| limits.max = max);
            self
        }

        /// Minute step (1 to 60; default 1): each hour offers the minutes
        /// 0, step, 2·step… below 60, and the current time is rounded down
        /// to the step (see [`TimeLimits`]($crate::pickers_family::limits::TimeLimits)).
        #[must_use]
        pub fn with_minute_step(mut self, step: u32) -> Self {
            self.update_time_limits(|limits| *limits = limits.with_minute_step(step));
            self
        }

        /// All the time limits at once.
        #[must_use]
        pub fn with_time_limits(
            mut self,
            limits: $crate::pickers_family::limits::TimeLimits,
        ) -> Self {
            self.set_time_limits(limits);
            self
        }

        /// Changes all the time limits at once.
        pub fn set_time_limits(&mut self, limits: $crate::pickers_family::limits::TimeLimits) {
            let limits = limits.with_minute_step(limits.minute_step);
            self.update_time_limits(|current| *current = limits);
        }

        /// The time limits.
        pub fn time_limits(&self) -> $crate::pickers_family::limits::TimeLimits {
            self.read_time_limits()
        }

        /// The earliest time allowed, as `(hours 0..23, minutes)`.
        pub fn min_time(&self) -> Option<(u32, u32)> {
            self.read_time_limits().min
        }

        /// The latest time allowed, as `(hours 0..23, minutes)`.
        pub fn max_time(&self) -> Option<(u32, u32)> {
            self.read_time_limits().max
        }

        /// The minute step (1 to 60).
        pub fn minute_step(&self) -> u32 {
            self.read_time_limits().minute_step
        }
    };
}
pub(crate) use time_limits_builders;

/// One change of what a date component shows (see
/// `calendar_view_builders!`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CalendarViewChange {
    /// The Gregorian years offered, inclusive, already clamped to 1..=9998
    /// and put in order.
    YearRange((i32, i32)),
    /// The calendar system the dates are shown and read in.
    Calendar(CalendarKind),
    /// The first day of the week (0 = Sunday … 6 = Saturday).
    FirstWeekday(u8),
}

/// What a date component shows, as it is in effect (the locale's calendar
/// system and first day of the week when the app chose none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CalendarView {
    /// The calendar system.
    pub(crate) calendar: CalendarKind,
    /// The Gregorian years offered, inclusive.
    pub(crate) year_range: (i32, i32),
    /// The first day of the week (0 = Sunday … 6 = Saturday).
    pub(crate) first_weekday: u8,
}

/// Generates the calendar settings of a date component, the same on the
/// pickers, the wheel and the fields: `with_year_range` / `set_year_range` /
/// `year_range`, `with_calendar` / `set_calendar` / `calendar` and
/// `with_first_weekday` / `set_first_weekday` / `first_weekday`.
///
/// The component writes `change_calendar_view(&mut self,
/// CalendarViewChange)`, which applies one change (already normalized: the
/// year range clamped and in order, the weekday below 7) and marks what must
/// be laid out again, and `read_calendar_view(&self) -> CalendarView`.
/// `calendar_view_builders!(no_first_weekday)` leaves the first day of the
/// week out, for a component with no week (the date wheel).
macro_rules! calendar_view_builders {
    () => {
        $crate::pickers_family::limits::calendar_view_builders!(no_first_weekday);

        /// First day of the week (0 = Sunday … 6 = Saturday) over the
        /// locale's. Values from 7 wrap around.
        #[must_use]
        pub fn with_first_weekday(mut self, first_weekday: u8) -> Self {
            self.set_first_weekday(first_weekday);
            self
        }

        /// See [`with_first_weekday`](Self::with_first_weekday).
        pub fn set_first_weekday(&mut self, first_weekday: u8) {
            self.change_calendar_view(
                $crate::pickers_family::limits::CalendarViewChange::FirstWeekday(first_weekday % 7),
            );
        }

        /// The first day of the week in effect (0 = Sunday … 6 = Saturday):
        /// the one chosen, else the locale's.
        pub fn first_weekday(&self) -> u8 {
            self.read_calendar_view().first_weekday
        }
    };
    (no_first_weekday) => {
        /// Year range (Gregorian years, inclusive, 1..=9998; default
        /// 1900..=2100): only dates inside it are offered and taken, and a
        /// typed date outside it is rejected. Reversed values are swapped.
        #[must_use]
        pub fn with_year_range(mut self, min: i32, max: i32) -> Self {
            self.set_year_range(min, max);
            self
        }

        /// See [`with_year_range`](Self::with_year_range).
        pub fn set_year_range(&mut self, min: i32, max: i32) {
            self.change_calendar_view(
                $crate::pickers_family::limits::CalendarViewChange::YearRange(
                    $crate::pickers_family::pickers::year_range(min, max),
                ),
            );
        }

        /// Year range (Gregorian years, inclusive).
        pub fn year_range(&self) -> (i32, i32) {
            self.read_calendar_view().year_range
        }

        /// Shows, reads and writes the dates in calendar system `calendar`
        /// (the value stays a Gregorian date). Without it the component
        /// follows the locale's calendar system, Gregorian by default.
        #[must_use]
        pub fn with_calendar(mut self, calendar: ::md3_design::motion::CalendarKind) -> Self {
            self.set_calendar(calendar);
            self
        }

        /// See [`with_calendar`](Self::with_calendar).
        pub fn set_calendar(&mut self, calendar: ::md3_design::motion::CalendarKind) {
            self.change_calendar_view(
                $crate::pickers_family::limits::CalendarViewChange::Calendar(calendar),
            );
        }

        /// The calendar system in effect.
        pub fn calendar(&self) -> ::md3_design::motion::CalendarKind {
            self.read_calendar_view().calendar
        }
    };
}
pub(crate) use calendar_view_builders;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_limits_give_the_reason() {
        let d = CalendarDate::new;
        let limits = DateLimits::new()
            .with_min(d(2026, 1, 10))
            .with_max(d(2026, 1, 20))
            .with_unavailable(|date| date.day == 15);
        assert_eq!(limits.check(d(2026, 1, 9)), Err(DateLimitError::BeforeMin));
        assert_eq!(limits.check(d(2026, 1, 21)), Err(DateLimitError::AfterMax));
        assert_eq!(
            limits.check(d(2026, 1, 15)),
            Err(DateLimitError::Unavailable)
        );
        assert_eq!(limits.check(d(2026, 1, 14)), Ok(()));
        assert_eq!(
            limits.check_range(d(2026, 1, 12), d(2026, 1, 18), false),
            Err(DateLimitError::Unavailable)
        );
        assert_eq!(
            limits.check_range(d(2026, 1, 12), d(2026, 1, 18), true),
            Ok(())
        );
        assert_eq!(
            limits.check_range(d(2026, 1, 16), d(2026, 1, 18), false),
            Ok(())
        );
        let (lo, hi) = (d(2026, 1, 10), d(2026, 1, 20));
        assert_eq!(limits.seek(d(2026, 1, 15), 1, lo, hi), Some(d(2026, 1, 16)));
        assert_eq!(
            limits.seek(d(2026, 1, 15), -1, lo, hi),
            Some(d(2026, 1, 14))
        );
        assert_eq!(limits.seek(d(2026, 2, 1), 1, lo, hi), Some(d(2026, 1, 20)));
        let none = DateLimits::new().with_unavailable(|_| true);
        assert_eq!(none.seek(d(2026, 1, 1), 1, lo, hi), None);
        assert_eq!(limits, limits.clone());
        assert_ne!(limits, DateLimits::new());
    }

    #[test]
    fn time_limits_clamp_to_the_step_and_the_span() {
        let limits = TimeLimits {
            min: Some((9, 10)),
            max: Some((17, 50)),
            minute_step: 15,
        };
        assert_eq!(limits.clamp(8, 0), (9, 15));
        assert_eq!(limits.clamp(12, 44), (12, 30));
        assert_eq!(limits.clamp(18, 0), (17, 45));
        assert!(limits.allows(9, 15));
        assert!(!limits.allows(9, 0));
        assert!(!limits.allows(12, 40));
        assert_eq!(TimeLimits::new().clamp(23, 59), (23, 59));
    }

    /// The step is one grid within each hour: `clamp` only gives times
    /// `allows` accepts, also for steps that do not divide 60 (the audit
    /// case: step 25, earliest 8:30, `clamp(7, 10)` gave 8:45).
    #[test]
    fn time_clamp_gives_only_allowed_times_for_any_step() {
        let office = TimeLimits::new()
            .with_min((8, 30))
            .with_max((17, 0))
            .with_minute_step(25);
        assert_eq!(office.clamp(7, 10), (8, 50));
        assert!(office.allows(8, 50));
        assert!(!office.allows(8, 45));
        assert_eq!(office.clamp(18, 0), (17, 0));
        assert_eq!(office.minutes_of_hour(9).collect::<Vec<_>>(), [0, 25, 50]);
        assert_eq!(
            office.hours().collect::<Vec<_>>(),
            (8..=17).collect::<Vec<_>>()
        );
        for step in [7, 25, 45] {
            let grid: Vec<u32> = (0..60).step_by(step as usize).collect();
            let free = TimeLimits::new().with_minute_step(step);
            assert_eq!(
                free.minutes_of_hour(3).collect::<Vec<_>>(),
                grid,
                "step {step}"
            );
        }
        for step in 1..=60 {
            for (min, max) in [
                (None, None),
                (Some((8, 30)), Some((17, 0))),
                (Some((0, 59)), Some((23, 1))),
                (Some((23, 58)), None),
                (Some((12, 10)), Some((12, 20))),
            ] {
                let limits = TimeLimits {
                    min,
                    max,
                    minute_step: step,
                };
                let some_allowed = (0..24 * 60).any(|m| limits.allows(m / 60, m % 60));
                for m in (0..24 * 60).step_by(7) {
                    let (h, mm) = limits.clamp(m / 60, m % 60);
                    assert!(
                        !some_allowed || limits.allows(h, mm),
                        "step {step}, {min:?}..{max:?}: clamp({}, {}) = {h}:{mm}",
                        m / 60,
                        m % 60
                    );
                }
            }
        }
    }

    #[test]
    fn time_limits_give_the_reason() {
        let limits = TimeLimits::new()
            .with_min((9, 0))
            .with_max((17, 30))
            .with_minute_step(45);
        assert_eq!(limits.check(8, 45), Err(TimeLimitError::BeforeMin));
        assert_eq!(limits.check(18, 0), Err(TimeLimitError::AfterMax));
        assert_eq!(limits.check(10, 30), Err(TimeLimitError::OffStep));
        assert_eq!(limits.check(10, 45), Ok(()));
        assert_eq!(limits.minute_step, 45, "45 is a step of its own");
        assert_eq!(TimeLimits::new().with_minute_step(90).minute_step, 60);
        assert_eq!(TimeLimits::new().with_minute_step(0).minute_step, 1);
        let strings = UiStrings::of(iron_engine_core::locale::Locale::EnUs);
        assert_eq!(TimeLimitError::OffStep.text(strings), strings.time_off_step);
        assert!(TimeLimits::new().is_empty());
        assert!(!limits.is_empty());
    }

    /// The dial's arrow keys walk the grid of the hour, wrapping around it.
    #[test]
    fn dial_steps_walk_the_grid_of_the_hour() {
        let walk = |step: u32, forward: bool| {
            let limits = TimeLimits::new().with_minute_step(step);
            let mut m = 0;
            let mut seen = Vec::new();
            for _ in 0..(60 / step + 2) {
                m = limits.step_minutes(m, forward);
                seen.push(m);
            }
            seen
        };
        assert_eq!(walk(25, true), [25, 50, 0, 25]);
        assert_eq!(walk(25, false), [50, 25, 0, 50]);
        assert_eq!(walk(45, true), [45, 0, 45]);
        assert_eq!(walk(7, true)[..9], [7, 14, 21, 28, 35, 42, 49, 56, 0]);
        assert_eq!(walk(7, false)[..2], [56, 49]);
        // Off the grid: to the next or previous minute on it.
        let limits = TimeLimits::new().with_minute_step(15);
        assert_eq!(limits.step_minutes(20, true), 30);
        assert_eq!(limits.step_minutes(20, false), 15);
    }
}
