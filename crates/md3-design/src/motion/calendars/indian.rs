//! Indian national (Saka) calendar.
//!
//! The year starts on 1 Chaitra, which is March 22 (March 21 in a Gregorian
//! leap year), and Saka year `y` starts in Gregorian year `y + 78`. Chaitra
//! has 30 days (31 in a leap year), Vaishakha to Bhadra 31 and the last six
//! months 30.

use super::{clamp_days, CalendarKind, CalendarSystem, SystemDate};
use crate::motion::calendar::CalendarDate;

/// Saka year + this = the Gregorian year it starts in.
const OFFSET: i32 = 78;

fn leap(year: i32) -> bool {
    CalendarDate::is_leap_year(year.saturating_add(OFFSET))
}

/// Epoch day of 1 Chaitra of `year`.
fn new_year(year: i32) -> i64 {
    let gregorian = year.saturating_add(OFFSET);
    let day = if CalendarDate::is_leap_year(gregorian) {
        21
    } else {
        22
    };
    CalendarDate::new(gregorian, 3, day).to_days()
}

fn month_len(year: i32, month: u8) -> u8 {
    match month.clamp(1, 12) {
        1 if leap(year) => 31,
        1 => 30,
        2..=6 => 31,
        _ => 30,
    }
}

/// The Indian national calendar.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Indian;

pub(crate) const INDIAN: Indian = Indian;

impl CalendarSystem for Indian {
    fn kind(&self) -> CalendarKind {
        CalendarKind::Indian
    }

    fn date_at_epoch_day(&self, days: i64) -> SystemDate {
        let days = clamp_days(days);
        let gregorian = CalendarDate::from_days(days).year;
        let mut year = gregorian.saturating_sub(OFFSET);
        if new_year(year) > days {
            year = year.saturating_sub(1);
        }
        let mut left = days - new_year(year);
        let mut month = 1u8;
        while month < 12 && left >= i64::from(month_len(year, month)) {
            left -= i64::from(month_len(year, month));
            month += 1;
        }
        SystemDate::new(year, month, (left + 1).clamp(1, 31) as u8)
    }

    fn to_epoch_day(&self, date: SystemDate) -> i64 {
        let month = date.month.clamp(1, 12);
        let before: i64 = (1..month).map(|m| i64::from(month_len(date.year, m))).sum();
        new_year(date.year) + before + i64::from(date.day.clamp(1, month_len(date.year, month))) - 1
    }

    fn months_in_year(&self, _year: i32) -> u8 {
        12
    }

    fn days_in_month(&self, year: i32, month: u8) -> u8 {
        month_len(year, month)
    }

    fn era_codes(&self) -> &'static [&'static str] {
        &["Saka"]
    }
    fn era_of(&self, date: SystemDate) -> (u8, i32) {
        (0, date.year)
    }
    fn year_from_era(&self, _era: u8, year: i32) -> i32 {
        year
    }
}
