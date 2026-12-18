//! Gregorian calendar engine with no external dependencies for Md3DatePicker

/// Gregorian calendar date, with year, month and day.
///
/// Dates order by year, then month, then day (the field order), and
/// [`to_days`](Self::to_days), [`from_days`](Self::from_days) and
/// [`add_days`](Self::add_days) count civil days, so the pickers no longer
/// keep their own copies of this arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDate {
    /// Year.
    pub year: i32,
    /// Month, from 1 to 12.
    pub month: u8, // 1..=12
    /// Day of the month, from 1 to 31.
    pub day: u8, // 1..=31
}

impl CalendarDate {
    /// Creates a date without validating the fields.
    pub const fn new(year: i32, month: u8, day: u8) -> Self {
        Self { year, month, day }
    }

    /// Tells whether the year is a leap year.
    pub fn is_leap_year(year: i32) -> bool {
        (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
    }

    /// Number of days in the month of the given year.
    pub fn days_in_month(year: i32, month: u8) -> u8 {
        match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => {
                if Self::is_leap_year(year) {
                    29
                } else {
                    28
                }
            }
            _ => 30,
        }
    }

    /// Day of the week (0 = Sunday, 1 = Monday, ..., 6 = Saturday) via Zeller's congruence
    pub fn day_of_week(&self) -> u8 {
        // Out-of-range months are clamped and the arithmetic uses
        // Euclidean division, so negative years and remainders stay in 0..7.
        let mut m = i32::from(self.month.clamp(1, 12));
        let mut y = self.year;
        if m < 3 {
            m += 12;
            y -= 1;
        }
        let k = y.rem_euclid(100);
        let j = y.div_euclid(100);
        let h = (i32::from(self.day) + (13 * (m + 1)) / 5 + k + k / 4 + j.div_euclid(4) + 5 * j)
            .rem_euclid(7);
        // Zeller: 0 = Saturday, 1 = Sunday, ..., 6 = Friday. Converted so that 0 = Sunday
        ((h + 6) % 7) as u8 // h is in 0..7, so this fits u8
    }

    /// Civil days since 1970-01-01 (negative before it), by Howard Hinnant's
    /// `days_from_civil`. Valid for any `i32` year; the month and day are
    /// taken as given.
    pub fn to_days(&self) -> i64 {
        let m = i64::from(self.month.clamp(1, 12));
        let y = i64::from(self.year) - i64::from(m <= 2);
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The date `days` civil days after 1970-01-01 (the inverse of
    /// [`to_days`](Self::to_days)). The year saturates at the ends of `i32`.
    pub fn from_days(days: i64) -> Self {
        let z = days.saturating_add(719_468);
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        // doy is in 0..366 and mp in 0..12, so both fit u8.
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        let year = (yoe + era * 400 + i64::from(month <= 2))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        Self::new(year, month, day)
    }

    /// The date `days` days later (earlier when negative), across month and
    /// year ends.
    pub fn add_days(&self, days: i64) -> Self {
        Self::from_days(self.to_days().saturating_add(days))
    }

    /// The same day `months` months later (earlier when negative), across
    /// year ends. The day is clamped to the length of the target month, so
    /// January 31 plus one month is February 28 (29 in a leap year). The
    /// year saturates at the ends of `i32`.
    pub fn add_months(&self, months: i64) -> Self {
        let index = i64::from(self.year) * 12 + i64::from(self.month.clamp(1, 12)) - 1;
        let index = index.saturating_add(months);
        let year = index
            .div_euclid(12)
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        // rem_euclid(12) is in 0..12.
        let month = index.rem_euclid(12) as u8 + 1;
        let day = self.day.clamp(1, Self::days_in_month(year, month));
        Self::new(year, month, day)
    }

    /// The same day `years` years later (earlier when negative). February 29
    /// becomes February 28 in a common year.
    pub fn add_years(&self, years: i64) -> Self {
        self.add_months(years.saturating_mul(12))
    }

    /// Formats the date as DD/MM/YYYY.
    pub fn to_formatted_string(&self) -> String {
        format!("{:02}/{:02}/{:04}", self.day, self.month, self.year)
    }
}

/// Represents the exact 42-cell grid (6 rows x 7 columns) of a month in the DatePicker
#[derive(Debug, Clone, PartialEq)]
pub struct MonthGrid {
    /// Year shown in the grid, in the grid's calendar system.
    pub year: i32,
    /// Month shown in the grid, in the grid's calendar system: 1 to 12,
    /// or 13 in a Hebrew leap year and in the Coptic and Ethiopian years.
    pub month: u8,
    /// Grid cells: 6 weeks of 7 days.
    pub cells: [CalendarDate; 42],
    /// Tells which cells belong to the displayed month.
    pub is_current_month: [bool; 42],
}

#[derive(Debug, Clone, Copy, Default)]
/// Generates monthly calendar grids.
pub struct CalendarEngine;

impl CalendarEngine {
    /// Generates the 42-cell grid of the month, with days of the neighboring months.
    pub fn generate_month(year: i32, month: u8) -> MonthGrid {
        let month = month.clamp(1, 12);
        let first_day = CalendarDate::new(year, month, 1);
        // The grid starts on the Sunday on or before the 1st.
        let start = first_day.add_days(-i64::from(first_day.day_of_week()));
        let mut cells = [first_day; 42];
        let mut is_current_month = [false; 42];
        for (i, (cell, is_current)) in cells
            .iter_mut()
            .zip(is_current_month.iter_mut())
            .enumerate()
        {
            *cell = start.add_days(i as i64);
            *is_current = cell.year == year && cell.month == month;
        }
        MonthGrid {
            year,
            month,
            cells,
            is_current_month,
        }
    }
}

#[cfg(test)]
mod revision_8_tests {
    use super::*;

    /// Known weekdays, including negative years and bad months.
    #[test]
    fn day_of_week_is_correct_and_total() {
        assert_eq!(CalendarDate::new(2026, 10, 21).day_of_week(), 3); // Wednesday
        assert_eq!(CalendarDate::new(2000, 1, 1).day_of_week(), 6); // Saturday
        assert_eq!(CalendarDate::new(1970, 1, 1).day_of_week(), 4); // Thursday
        for year in [-400, -1, 0, 1, 1600, 9999] {
            for month in [0, 1, 2, 12, 13, 255] {
                assert!(CalendarDate::new(year, month, 1).day_of_week() < 7);
            }
        }
        let grid = CalendarEngine::generate_month(2026, 13);
        assert_eq!(grid.month, 12);
    }

    /// Day arithmetic across month ends, leap days and centuries,
    /// and the order of dates.
    #[test]
    fn day_arithmetic_crosses_month_ends_and_leap_years() {
        let d = CalendarDate::new;
        assert_eq!(d(1970, 1, 1).to_days(), 0);
        assert_eq!(d(2000, 3, 1).to_days() - d(2000, 2, 28).to_days(), 2);
        assert_eq!(d(1900, 3, 1).to_days() - d(1900, 2, 28).to_days(), 1);
        assert_eq!(d(2024, 2, 28).add_days(1), d(2024, 2, 29));
        assert_eq!(d(2023, 2, 28).add_days(1), d(2023, 3, 1));
        assert_eq!(d(2026, 12, 31).add_days(1), d(2027, 1, 1));
        assert_eq!(d(2026, 1, 1).add_days(-1), d(2025, 12, 31));
        assert_eq!(d(2024, 3, 1).add_days(-1), d(2024, 2, 29));
        assert_eq!(d(2026, 1, 31).add_days(30), d(2026, 3, 2));
        assert_eq!(d(2000, 1, 1).add_days(366), d(2001, 1, 1));
        assert_eq!(d(1, 1, 1).add_days(-1), d(0, 12, 31));
        // Every day from 1600 to 2400 round-trips and counts up by one.
        let (start, end) = (d(1600, 1, 1).to_days(), d(2400, 12, 31).to_days());
        let mut previous = CalendarDate::from_days(start - 1);
        for days in start..=end {
            let date = CalendarDate::from_days(days);
            assert_eq!(date.to_days(), days);
            assert!(date > previous);
            assert!(
                date.day >= 1 && date.day <= CalendarDate::days_in_month(date.year, date.month)
            );
            previous = date;
        }
        assert!(d(2026, 2, 1) > d(2026, 1, 31));
        assert!(d(2027, 1, 1) > d(2026, 12, 31));
        assert_eq!(d(2026, 5, 5).max(d(2026, 5, 4)), d(2026, 5, 5));
    }

    /// Month and year steps clamp the day to the target month and cross
    /// year ends both ways.
    #[test]
    fn month_and_year_steps_clamp_the_day() {
        let d = CalendarDate::new;
        assert_eq!(d(2026, 1, 31).add_months(1), d(2026, 2, 28));
        assert_eq!(d(2024, 1, 31).add_months(1), d(2024, 2, 29));
        assert_eq!(d(2026, 3, 31).add_months(-1), d(2026, 2, 28));
        assert_eq!(d(2026, 12, 15).add_months(1), d(2027, 1, 15));
        assert_eq!(d(2026, 1, 15).add_months(-1), d(2025, 12, 15));
        assert_eq!(d(2026, 5, 31).add_months(-17), d(2024, 12, 31));
        assert_eq!(d(2026, 5, 31).add_months(25), d(2028, 6, 30));
        assert_eq!(d(1, 1, 1).add_months(-1), d(0, 12, 1));
        assert_eq!(d(2024, 2, 29).add_years(1), d(2025, 2, 28));
        assert_eq!(d(2024, 2, 29).add_years(4), d(2028, 2, 29));
        assert_eq!(d(2024, 2, 29).add_years(-1), d(2023, 2, 28));
        assert_eq!(d(i32::MAX, 12, 1).add_months(1).year, i32::MAX);
        // Twelve months is one year, every month of a leap and a common year.
        for month in 1..=12 {
            for day in [1, 15, 28, 31] {
                let date = d(
                    2023,
                    month,
                    day.min(CalendarDate::days_in_month(2023, month)),
                );
                assert_eq!(date.add_months(12), date.add_years(1));
                assert!(date.add_months(1).add_months(-1).day <= date.day);
            }
        }
    }

    #[test]
    fn date_order_still_follows_fields() {
        let d = CalendarDate::new;
        assert!(d(2026, 2, 1) > d(2026, 1, 31));
        assert!(d(2027, 1, 1) > d(2026, 12, 31));
        assert_eq!(d(2026, 5, 5).max(d(2026, 5, 4)), d(2026, 5, 5));
    }
}
