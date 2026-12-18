//! Coptic and Ethiopian calendars (*Calendrical Calculations*, chapter 4).
//!
//! Twelve months of 30 days and a 13th of 5 days (6 in a leap year, every
//! fourth year: `year mod 4 = 3`). The Ethiopian calendar has the same
//! months with another epoch; its years before the Incarnation era count
//! in the Amete Alem era (year + 5500).

use super::{clamp_days, year_i32, CalendarKind, CalendarSystem, SystemDate, RD_TO_EPOCH};

/// A calendar of the Coptic family with its epoch (in Rata Die).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Coptic {
    kind: CalendarKind,
    epoch_rd: i64,
}

/// 284-08-29 Julian (Era of the Martyrs).
pub(crate) const COPTIC: Coptic = Coptic {
    kind: CalendarKind::Coptic,
    epoch_rd: 103_605,
};
/// 8-08-29 Julian (Incarnation era).
pub(crate) const ETHIOPIAN: Coptic = Coptic {
    kind: CalendarKind::Ethiopian,
    epoch_rd: 2_796,
};

/// Ethiopian years of the Amete Alem era are offset by this.
const AMETE_ALEM: i32 = 5_500;

fn leap(year: i64) -> bool {
    year.rem_euclid(4) == 3
}

fn month_len(year: i64, month: u8) -> u8 {
    match month.clamp(1, 13) {
        13 if leap(year) => 6,
        13 => 5,
        _ => 30,
    }
}

impl Coptic {
    fn epoch(&self) -> i64 {
        self.epoch_rd - RD_TO_EPOCH
    }

    fn days_of(&self, year: i64, month: u8, day: u8) -> i64 {
        let month = month.clamp(1, 13);
        self.epoch() - 1
            + 365 * (year - 1)
            + year.div_euclid(4)
            + 30 * (i64::from(month) - 1)
            + i64::from(day.clamp(1, month_len(year, month)))
    }
}

impl CalendarSystem for Coptic {
    fn kind(&self) -> CalendarKind {
        self.kind
    }

    fn date_at_epoch_day(&self, days: i64) -> SystemDate {
        let days = clamp_days(days);
        let year = (4 * (days - self.epoch()) + 1463).div_euclid(1461);
        let month = ((days - self.days_of(year, 1, 1)).div_euclid(30) + 1).clamp(1, 13) as u8;
        let day = (days + 1 - self.days_of(year, month, 1)).clamp(1, 30) as u8;
        SystemDate::new(year_i32(year), month, day)
    }

    fn to_epoch_day(&self, date: SystemDate) -> i64 {
        self.days_of(i64::from(date.year), date.month, date.day)
    }

    fn months_in_year(&self, _year: i32) -> u8 {
        13
    }

    fn days_in_month(&self, year: i32, month: u8) -> u8 {
        month_len(i64::from(year), month)
    }

    fn era_codes(&self) -> &'static [&'static str] {
        match self.kind {
            CalendarKind::Ethiopian => &["AA", "AM"],
            _ => &["BD", "AM"],
        }
    }

    fn era_of(&self, date: SystemDate) -> (u8, i32) {
        match (self.kind, date.year > 0) {
            (_, true) => (1, date.year),
            (CalendarKind::Ethiopian, false) => (0, date.year.saturating_add(AMETE_ALEM)),
            (_, false) => (0, 1i32.saturating_sub(date.year)),
        }
    }

    fn year_from_era(&self, era: u8, year: i32) -> i32 {
        match (self.kind, era) {
            (_, 1..) => year,
            (CalendarKind::Ethiopian, 0) => year.saturating_sub(AMETE_ALEM),
            (_, 0) => 1i32.saturating_sub(year),
        }
    }
}
