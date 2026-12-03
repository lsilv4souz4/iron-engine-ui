//! Calendar grid and UTC "today" for the date pickers.

use super::*;

/// First date the pickers show (year 1).
pub(crate) const FIRST_DATE: CalendarDate = CalendarDate::new(1, 1, 1);
/// Last date the pickers show (year 9998).
pub(crate) const LAST_DATE: CalendarDate = CalendarDate::new(9998, 12, 31);

/// 42-cell grid starting on the requested weekday (0 = Sunday).
/// Shared with `Md3DateRangePicker`.
pub(crate) fn month_grid(year: i32, month: u8, first_weekday: u8) -> MonthGrid {
    let year = year.clamp(1, 9998);
    let month = month.clamp(1, 12);
    let first = CalendarDate::new(year, month, 1);
    let lead = (first.day_of_week() + 7 - first_weekday % 7) % 7;
    // The day arithmetic of `CalendarDate`, not a copy of it here.
    let start = first.add_days(-i64::from(lead));
    let mut cells = [start; 42];
    let mut is_current_month = [false; 42];
    for ((offset, cell), is_current) in cells
        .iter_mut()
        .enumerate()
        .zip(is_current_month.iter_mut())
    {
        *cell = start.add_days(offset as i64);
        *is_current = cell.year == year && cell.month == month;
    }
    MonthGrid {
        year,
        month,
        cells,
        is_current_month,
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
