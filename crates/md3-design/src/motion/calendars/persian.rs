//! Solar Hijri (Persian) calendar, arithmetic.
//!
//! Six months of 31 days, five of 30 and Esfand of 29 (30 in a leap year).
//! A year is a leap year when `(25 * year + 11) mod 33 < 8`: the 33-year
//! rule, which matches the astronomical calendar of Iran from 1178 to 1634
//! AP (1799 to 2256).

use super::{clamp_days, year_i32, CalendarKind, CalendarSystem, SystemDate};

/// 1 Farvardin 1 AP: 622-03-19 Julian, as an epoch day.
const EPOCH: i64 = -492_268;

fn leap(year: i64) -> bool {
    (25 * year + 11).rem_euclid(33) < 8
}

/// Days of the year before month `month`.
fn days_before(month: u8) -> i64 {
    let m = i64::from(month.clamp(1, 12)) - 1;
    if m <= 6 {
        31 * m
    } else {
        30 * m + 6
    }
}

fn month_len(year: i64, month: u8) -> u8 {
    match month.clamp(1, 12) {
        1..=6 => 31,
        7..=11 => 30,
        _ if leap(year) => 30,
        _ => 29,
    }
}

/// Epoch day of 1 Farvardin of `year`.
fn new_year(year: i64) -> i64 {
    EPOCH + 365 * (year - 1) + (8 * year + 21).div_euclid(33)
}

/// The Persian calendar.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Persian;

pub(crate) const PERSIAN: Persian = Persian;

impl CalendarSystem for Persian {
    fn kind(&self) -> CalendarKind {
        CalendarKind::Persian
    }

    fn date_at_epoch_day(&self, days: i64) -> SystemDate {
        let days = clamp_days(days);
        let mut year = 1 + (33 * (days - EPOCH) + 3).div_euclid(12_053);
        while new_year(year) > days {
            year -= 1;
        }
        while new_year(year + 1) <= days {
            year += 1;
        }
        let day_of_year = days - new_year(year);
        let month = if day_of_year < 186 {
            day_of_year / 31
        } else {
            (day_of_year - 6) / 30
        }
        .clamp(0, 11) as u8
            + 1;
        let day = (day_of_year - days_before(month) + 1).clamp(1, 31) as u8;
        SystemDate::new(year_i32(year), month, day)
    }

    fn to_epoch_day(&self, date: SystemDate) -> i64 {
        let year = i64::from(date.year);
        let month = date.month.clamp(1, 12);
        new_year(year) + days_before(month) + i64::from(date.day.clamp(1, month_len(year, month)))
            - 1
    }

    fn months_in_year(&self, _year: i32) -> u8 {
        12
    }

    fn days_in_month(&self, year: i32, month: u8) -> u8 {
        month_len(i64::from(year), month)
    }

    fn era_codes(&self) -> &'static [&'static str] {
        &["AP"]
    }
    fn era_of(&self, date: SystemDate) -> (u8, i32) {
        (0, date.year)
    }
    fn year_from_era(&self, _era: u8, year: i32) -> i32 {
        year
    }
}
