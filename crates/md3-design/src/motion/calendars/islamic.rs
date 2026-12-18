//! Islamic calendars: the tabular Hijri calendar with its two epochs, and
//! the Saudi Umm al-Qura calendar.
//!
//! The tabular calendar has 30-year cycles of 354 and 355-day years (a year
//! is long when `(14 + 11 * year) mod 30 < 11`); odd months have 30 days and
//! even months 29, with a 30th day of Dhu al-Hijjah in long years
//! (*Calendrical Calculations*, chapter 6).
//!
//! Umm al-Qura is set by observation and calculation in Saudi Arabia, so it
//! has no rule: the month lengths of 1300 to 1600 AH (1882-11-12 to
//! 2174-11-25) are a table, one 12-bit mask per year (bit 11 is Muharram, a
//! set bit is a 30-day month; the published data ICU also uses). The first
//! year is placed by the official date of 1 Muharram 1445 AH, 2023-07-19.
//! Outside the table the civil tabular calendar is used.

use std::sync::OnceLock;

use super::{clamp_days, year_i32, CalendarKind, CalendarSystem, SystemDate};

/// 1 Muharram 1 AH, civil (Friday) epoch: 622-07-16 Julian, as an epoch day.
const CIVIL_EPOCH: i64 = -492_148;
/// 1 Muharram 1 AH, astronomical (Thursday) epoch: 622-07-15 Julian.
const TABULAR_EPOCH: i64 = -492_149;

/// A tabular Islamic calendar with its epoch.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tabular {
    kind: CalendarKind,
    epoch: i64,
}

pub(crate) const CIVIL: Tabular = Tabular {
    kind: CalendarKind::IslamicCivil,
    epoch: CIVIL_EPOCH,
};
pub(crate) const TABULAR: Tabular = Tabular {
    kind: CalendarKind::IslamicTabular,
    epoch: TABULAR_EPOCH,
};

/// The year is a 355-day year.
fn tabular_leap(year: i64) -> bool {
    (14 + 11 * year).rem_euclid(30) < 11
}

fn tabular_month_len(year: i64, month: u8) -> u8 {
    if month % 2 == 1 || (month == 12 && tabular_leap(year)) {
        30
    } else {
        29
    }
}

impl Tabular {
    fn days_of(&self, year: i64, month: u8, day: u8) -> i64 {
        let m = i64::from(month.clamp(1, 12));
        let d = i64::from(day.clamp(1, tabular_month_len(year, month.clamp(1, 12))));
        self.epoch - 1
            + (year - 1) * 354
            + (3 + 11 * year).div_euclid(30)
            + 29 * (m - 1)
            + m / 2
            + d
    }

    fn date_of(&self, days: i64) -> SystemDate {
        let days = clamp_days(days);
        let year = (30 * (days - self.epoch) + 10_646).div_euclid(10_631);
        let prior = days - self.days_of(year, 1, 1);
        let month = (11 * prior + 330).div_euclid(325).clamp(1, 12) as u8;
        let day = (days - self.days_of(year, month, 1) + 1).clamp(1, 30) as u8;
        SystemDate::new(year_i32(year), month, day)
    }
}

impl CalendarSystem for Tabular {
    fn kind(&self) -> CalendarKind {
        self.kind
    }
    fn date_at_epoch_day(&self, days: i64) -> SystemDate {
        self.date_of(days)
    }
    fn to_epoch_day(&self, date: SystemDate) -> i64 {
        self.days_of(i64::from(date.year), date.month, date.day)
    }
    fn months_in_year(&self, _year: i32) -> u8 {
        12
    }
    fn days_in_month(&self, year: i32, month: u8) -> u8 {
        tabular_month_len(i64::from(year), month.clamp(1, 12))
    }
    fn era_codes(&self) -> &'static [&'static str] {
        &["AH"]
    }
    fn era_of(&self, date: SystemDate) -> (u8, i32) {
        (0, date.year)
    }
    fn year_from_era(&self, _era: u8, year: i32) -> i32 {
        year
    }
}

/// First and last year of the Umm al-Qura table.
const UQ_FIRST: i32 = 1300;
/// 1 Muharram 1445 AH (2023-07-19), the anchor of the table.
const UQ_ANCHOR_YEAR: i32 = 1445;
const UQ_ANCHOR_DAY: i64 = 19_557;

/// Month lengths of 1300 to 1600 AH: bit `11 - (month - 1)` set means a
/// 30-day month.
#[rustfmt::skip]
const UQ_MONTHS: [u16; 301] = [
    0x0AAA, 0x0D54, 0x0EC9, // 1300-1302
    0x06D4, 0x06EA, 0x036C, 0x0AAD, 0x0555, // 1303-1307
    0x06A9, 0x0792, 0x0BA9, 0x05D4, 0x0ADA,
    0x055C, 0x0D2D, 0x0695, 0x074A, 0x0B54,
    0x0B6A, 0x05AD, 0x04AE, 0x0A4F, 0x0517,
    0x068B, 0x06A5, 0x0AD5, 0x02D6, 0x095B,
    0x049D, 0x0A4D, 0x0D26, 0x0D95, 0x05AC,
    0x09B6, 0x02BA, 0x0A5B, 0x052B, 0x0A95,
    0x06CA, 0x0AE9, 0x02F4, 0x0976, 0x02B6,
    0x0956, 0x0ACA, 0x0BA4, 0x0BD2, 0x05D9,
    0x02DC, 0x096D, 0x054D, 0x0AA5, 0x0B52,
    0x0BA5, 0x05B4, 0x09B6, 0x0557, 0x0297,
    0x054B, 0x06A3, 0x0752, 0x0B65, 0x056A,
    0x0AAB, 0x052B, 0x0C95, 0x0D4A, 0x0DA5,
    0x05CA, 0x0AD6, 0x0957, 0x04AB, 0x094B,
    0x0AA5, 0x0B52, 0x0B6A, 0x0575, 0x0276,
    0x08B7, 0x045B, 0x0555, 0x05A9, 0x05B4,
    0x09DA, 0x04DD, 0x026E, 0x0936, 0x0AAA,
    0x0D54, 0x0DB2, 0x05D5, 0x02DA, 0x095B,
    0x04AB, 0x0A55, 0x0B49, 0x0B64, 0x0B71,
    0x05B4, 0x0AB5, 0x0A55, 0x0D25, 0x0E92,
    0x0EC9, 0x06D4, 0x0AE9, 0x096B, 0x04AB,
    0x0A93, 0x0D49, 0x0DA4, 0x0DB2, 0x0AB9,
    0x04BA, 0x0A5B, 0x052B, 0x0A95, 0x0B2A,
    0x0B55, 0x055C, 0x04BD, 0x023D, 0x091D,
    0x0A95, 0x0B4A, 0x0B5A, 0x056D, 0x02B6,
    0x093B, 0x049B, 0x0655, 0x06A9, 0x0754,
    0x0B6A, 0x056C, 0x0AAD, 0x0555, 0x0B29,
    0x0B92, 0x0BA9, 0x05D4, 0x0ADA, 0x055A,
    0x0AAB, 0x0595, 0x0749, 0x0764, 0x0BAA,
    0x05B5, 0x02B6, 0x0A56, 0x0E4D, 0x0B25,
    0x0B52, 0x0B6A, 0x05AD, 0x02AE, 0x092F,
    0x0497, 0x064B, 0x06A5, 0x06AC, 0x0AD6,
    0x055D, 0x049D, 0x0A4D, 0x0D16, 0x0D95,
    0x05AA, 0x05B5, 0x02DA, 0x095B, 0x04AD,
    0x0595, 0x06CA, 0x06E4, 0x0AEA, 0x04F5,
    0x02B6, 0x0956, 0x0AAA, 0x0B54, 0x0BD2,
    0x05D9, 0x02EA, 0x096D, 0x04AD, 0x0A95,
    0x0B4A, 0x0BA5, 0x05B2, 0x09B5, 0x04D6,
    0x0A97, 0x0547, 0x0693, 0x0749, 0x0B55, // 1493-1497
    0x056A, 0x0A6B, 0x052B, 0x0A8B, 0x0D46, 0x0DA3, 0x05CA, 0x0AD6, 0x04DB, 0x026B, 0x094B,
    0x0AA5, 0x0B52, 0x0B69, 0x0575, 0x0176, 0x08B7, 0x025B, 0x052B, 0x0565, 0x05B4, 0x09DA,
    0x04ED, 0x016D, 0x08B6, 0x0AA6, 0x0D52, 0x0DA9, 0x05D4, 0x0ADA, 0x095B, 0x04AB, 0x0653,
    0x0729, 0x0762, 0x0BA9, 0x05B2, 0x0AB5, 0x0555, 0x0B25, 0x0D92, 0x0EC9, 0x06D2, 0x0AE9,
    0x056B, 0x04AB, 0x0A55, 0x0D29, 0x0D54, 0x0DAA, 0x09B5, 0x04BA, 0x0A3B, 0x049B, 0x0A4D,
    0x0AAA, 0x0AD5, 0x02DA, 0x095D, 0x045E, 0x0A2E, 0x0C9A, 0x0D55, 0x06B2, 0x06B9, 0x04BA,
    0x0A5D, 0x052D, 0x0A95, 0x0B52, 0x0BA8, 0x0BB4, 0x05B9, 0x02DA, 0x095A, 0x0B4A, 0x0DA4,
    0x0ED1, 0x06E8, 0x0B6A, 0x056D, 0x0535, 0x0695, 0x0D4A, 0x0DA8, 0x0DD4, 0x06DA, 0x055B,
    0x029D, 0x062B, 0x0B15, 0x0B4A, 0x0B95, 0x05AA, 0x0AAE, 0x092E, 0x0C8F, 0x0527, 0x0695,
    0x06AA, 0x0AD6, 0x055D, 0x029D, // 1597-1600
];

/// The month mask of a year of the table.
fn uq_mask(year: i32) -> Option<u16> {
    usize::try_from(year - UQ_FIRST)
        .ok()
        .and_then(|index| UQ_MONTHS.get(index).copied())
}

fn uq_year_len(mask: u16) -> i64 {
    348 + i64::from((mask & 0x0FFF).count_ones())
}

/// Epoch day of 1 Muharram of every year of the table, and of 1601.
fn uq_starts() -> &'static [i64; 302] {
    static STARTS: OnceLock<[i64; 302]> = OnceLock::new();
    STARTS.get_or_init(|| {
        let mut starts = [0i64; 302];
        // Count from 1300 at 0, then move the whole table to the anchor.
        let mut day = 0i64;
        for (slot, mask) in starts.iter_mut().zip(UQ_MONTHS.iter()) {
            *slot = day;
            day += uq_year_len(*mask);
        }
        if let Some(last) = starts.last_mut() {
            *last = day;
        }
        let anchor_index = (UQ_ANCHOR_YEAR - UQ_FIRST) as usize;
        let shift = UQ_ANCHOR_DAY - starts.get(anchor_index).copied().unwrap_or(0);
        for start in &mut starts {
            *start += shift;
        }
        starts
    })
}

fn uq_month_len(mask: u16, month: u8) -> u8 {
    if mask & (1 << (11 - (month.clamp(1, 12) - 1))) != 0 {
        30
    } else {
        29
    }
}

/// The Umm al-Qura calendar.
#[derive(Debug, Clone, Copy)]
pub(crate) struct UmmAlQura;

pub(crate) const UMM_AL_QURA: UmmAlQura = UmmAlQura;

impl CalendarSystem for UmmAlQura {
    fn kind(&self) -> CalendarKind {
        CalendarKind::UmmAlQura
    }

    fn date_at_epoch_day(&self, days: i64) -> SystemDate {
        let starts = uq_starts();
        let (first, end) = (starts[0], starts[301]);
        if days < first || days >= end {
            return CIVIL.date_of(days);
        }
        // The last start not after `days`.
        let index = starts.partition_point(|start| *start <= days) - 1;
        let year = UQ_FIRST + index as i32;
        let mask = uq_mask(year).unwrap_or(0);
        let mut left = days - starts.get(index).copied().unwrap_or(first);
        let mut month = 1u8;
        while month < 12 && left >= i64::from(uq_month_len(mask, month)) {
            left -= i64::from(uq_month_len(mask, month));
            month += 1;
        }
        SystemDate::new(year, month, (left + 1).clamp(1, 30) as u8)
    }

    fn to_epoch_day(&self, date: SystemDate) -> i64 {
        let Some(mask) = uq_mask(date.year) else {
            return CIVIL.to_epoch_day(date);
        };
        let month = date.month.clamp(1, 12);
        let index = (date.year - UQ_FIRST) as usize;
        let start = uq_starts().get(index).copied().unwrap_or(0);
        let before: i64 = (1..month).map(|m| i64::from(uq_month_len(mask, m))).sum();
        start + before + i64::from(date.day.clamp(1, uq_month_len(mask, month))) - 1
    }

    fn months_in_year(&self, _year: i32) -> u8 {
        12
    }

    fn days_in_month(&self, year: i32, month: u8) -> u8 {
        match uq_mask(year) {
            Some(mask) => uq_month_len(mask, month),
            None => CIVIL.days_in_month(year, month),
        }
    }

    fn era_codes(&self) -> &'static [&'static str] {
        &["AH"]
    }
    fn era_of(&self, date: SystemDate) -> (u8, i32) {
        (0, date.year)
    }
    fn year_from_era(&self, _era: u8, year: i32) -> i32 {
        year
    }
}
