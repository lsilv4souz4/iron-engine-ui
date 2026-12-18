//! Hebrew calendar, arithmetic (*Calendrical Calculations*, chapter 8).
//!
//! Months are numbered in the order of the civil year, from Tishri: 1
//! Tishri, 2 Heshvan, 3 Kislev, 4 Tevet, 5 Shevat, then in a common year 6
//! Adar, 7 Nisan … 12 Elul, and in a leap year (7 of every 19) 6 Adar I,
//! 7 Adar II, 8 Nisan … 13 Elul. Heshvan and Kislev have 29 or 30 days
//! depending on the length of the year (353 to 355, or 383 to 385, days).

use super::{clamp_days, year_i32, CalendarKind, CalendarSystem, SystemDate, RD_TO_EPOCH};

/// 1 Tishri AM 1 (3761-10-07 BC Julian), in Rata Die.
const EPOCH_RD: i64 = -1_373_427;

fn leap(year: i64) -> bool {
    (7 * year + 1).rem_euclid(19) < 7
}

/// Days from the epoch to the molad of Tishri of `year`, with the first
/// postponement rule.
fn elapsed_days(year: i64) -> i64 {
    let months = (235 * year - 234).div_euclid(19);
    let parts = 12_084 + 13_753 * months;
    let day = 29 * months + parts.div_euclid(25_920);
    if (3 * (day + 1)).rem_euclid(7) < 3 {
        day + 1
    } else {
        day
    }
}

/// The other postponements, which keep years between 353 and 385 days.
fn year_correction(year: i64) -> i64 {
    let (before, this, after) = (
        elapsed_days(year - 1),
        elapsed_days(year),
        elapsed_days(year + 1),
    );
    if after - this == 356 {
        2
    } else if this - before == 382 {
        1
    } else {
        0
    }
}

/// Epoch day of 1 Tishri of `year`.
fn new_year(year: i64) -> i64 {
    EPOCH_RD + elapsed_days(year) + year_correction(year) - RD_TO_EPOCH
}

fn year_days(year: i64) -> i64 {
    new_year(year + 1) - new_year(year)
}

fn months(year: i64) -> u8 {
    if leap(year) {
        13
    } else {
        12
    }
}

fn month_len(year: i64, month: u8) -> u8 {
    let leap = leap(year);
    let month = month.clamp(1, months(year));
    match month {
        1 | 5 => 30,
        2 if year_days(year) % 10 == 5 => 30,
        2 | 4 => 29,
        3 if year_days(year) % 10 == 3 => 29,
        3 => 30,
        6 if leap => 30,
        6 => 29,
        // After Adar the months alternate; Adar II (leap) and Iyar, Tamuz
        // and Elul have 29 days.
        m if leap => {
            if (m - 7) % 2 == 0 {
                29
            } else {
                30
            }
        }
        m => {
            if (m - 7) % 2 == 0 {
                30
            } else {
                29
            }
        }
    }
}

/// The Hebrew calendar.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Hebrew;

pub(crate) const HEBREW: Hebrew = Hebrew;

impl CalendarSystem for Hebrew {
    fn kind(&self) -> CalendarKind {
        CalendarKind::Hebrew
    }

    fn date_at_epoch_day(&self, days: i64) -> SystemDate {
        let days = clamp_days(days);
        let rd = days + RD_TO_EPOCH;
        let mut year = ((rd - EPOCH_RD) * 98_496).div_euclid(35_975_351) + 1;
        while new_year(year) > days {
            year -= 1;
        }
        while new_year(year + 1) <= days {
            year += 1;
        }
        let mut left = days - new_year(year);
        let mut month = 1u8;
        let count = months(year);
        while month < count && left >= i64::from(month_len(year, month)) {
            left -= i64::from(month_len(year, month));
            month += 1;
        }
        SystemDate::new(year_i32(year), month, (left + 1).clamp(1, 30) as u8)
    }

    fn to_epoch_day(&self, date: SystemDate) -> i64 {
        let year = i64::from(date.year);
        let month = date.month.clamp(1, months(year));
        let before: i64 = (1..month).map(|m| i64::from(month_len(year, m))).sum();
        new_year(year) + before + i64::from(date.day.clamp(1, month_len(year, month))) - 1
    }

    fn months_in_year(&self, year: i32) -> u8 {
        months(i64::from(year))
    }

    fn days_in_month(&self, year: i32, month: u8) -> u8 {
        month_len(i64::from(year), month)
    }

    fn era_codes(&self) -> &'static [&'static str] {
        &["AM"]
    }
    fn era_of(&self, date: SystemDate) -> (u8, i32) {
        (0, date.year)
    }
    fn year_from_era(&self, _era: u8, year: i32) -> i32 {
        year
    }

    /// The 14 names: Tishri, Heshvan, Kislev, Tevet, Shevat, Adar I,
    /// Adar II, Nisan, Iyar, Sivan, Tamuz, Av, Elul, Adar.
    fn month_name_index(&self, year: i32, month: u8) -> usize {
        let month = month.clamp(1, months(i64::from(year)));
        match month {
            m if leap(i64::from(year)) || m <= 5 => usize::from(m - 1),
            6 => 13,
            m => usize::from(m),
        }
    }

    /// Adar (common) becomes Adar II in a leap year; Adar I and Adar II
    /// become Adar in a common year.
    fn month_from_name_index(&self, year: i32, index: usize) -> u8 {
        let leap = leap(i64::from(year));
        let month = match index {
            0..=4 => index + 1,
            5 | 6 if !leap => 6,
            5 | 6 => index + 1,
            13 if leap => 7,
            13 => 6,
            7..=12 if leap => index + 1,
            7..=12 => index,
            _ => 1,
        };
        u8::try_from(month).unwrap_or(1)
    }
}
