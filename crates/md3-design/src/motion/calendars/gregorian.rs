//! Systems with Gregorian fields: Gregorian, Japanese, Buddhist and ROC.
//! They differ only in how the year is counted and named.

use super::{clamp_days, CalendarKind, CalendarSystem, SystemDate};
use crate::motion::calendar::CalendarDate;

/// How a Gregorian-field system counts its years.
#[derive(Debug, Clone, Copy)]
pub(crate) enum YearRule {
    /// The Gregorian year; eras BC (year <= 0) and AD.
    Gregorian,
    /// Gregorian years and eras before Meiji, then the imperial eras.
    Japanese,
    /// Gregorian year + 543, one era (BE).
    Buddhist,
    /// Gregorian year − 1911; eras "Before R.O.C." and Minguo.
    Roc,
}

/// A Gregorian-field system.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GregorianFields {
    kind: CalendarKind,
    rule: YearRule,
}

pub(crate) const GREGORIAN: GregorianFields = GregorianFields {
    kind: CalendarKind::Gregorian,
    rule: YearRule::Gregorian,
};
pub(crate) const JAPANESE: GregorianFields = GregorianFields {
    kind: CalendarKind::Japanese,
    rule: YearRule::Japanese,
};
pub(crate) const BUDDHIST: GregorianFields = GregorianFields {
    kind: CalendarKind::Buddhist,
    rule: YearRule::Buddhist,
};
pub(crate) const ROC: GregorianFields = GregorianFields {
    kind: CalendarKind::Roc,
    rule: YearRule::Roc,
};

/// First day of each Japanese era (Meiji, Taishō, Shōwa, Heisei, Reiwa), as
/// ICU and CLDR date them.
const JAPANESE_ERAS: [(i32, u8, u8); 5] = [
    (1868, 9, 8),
    (1912, 7, 30),
    (1926, 12, 25),
    (1989, 1, 8),
    (2019, 5, 1),
];

impl GregorianFields {
    /// Offset from the Gregorian year to the extended year.
    fn offset(&self) -> i32 {
        match self.rule {
            YearRule::Gregorian | YearRule::Japanese => 0,
            YearRule::Buddhist => 543,
            YearRule::Roc => -1911,
        }
    }

    fn gregorian_year(&self, year: i32) -> i32 {
        year.saturating_sub(self.offset())
    }
}

impl CalendarSystem for GregorianFields {
    fn kind(&self) -> CalendarKind {
        self.kind
    }

    fn date_at_epoch_day(&self, days: i64) -> SystemDate {
        let d = CalendarDate::from_days(clamp_days(days));
        SystemDate::new(d.year.saturating_add(self.offset()), d.month, d.day)
    }

    fn to_epoch_day(&self, date: SystemDate) -> i64 {
        let year = self.gregorian_year(date.year);
        let month = date.month.clamp(1, 12);
        let day = date.day.clamp(1, CalendarDate::days_in_month(year, month));
        CalendarDate::new(year, month, day).to_days()
    }

    fn months_in_year(&self, _year: i32) -> u8 {
        12
    }

    fn days_in_month(&self, year: i32, month: u8) -> u8 {
        CalendarDate::days_in_month(self.gregorian_year(year), month.clamp(1, 12))
    }

    fn era_codes(&self) -> &'static [&'static str] {
        match self.rule {
            YearRule::Gregorian => &["BC", "AD"],
            YearRule::Japanese => &["BC", "AD", "Meiji", "Taishō", "Shōwa", "Heisei", "Reiwa"],
            YearRule::Buddhist => &["BE"],
            YearRule::Roc => &["Before R.O.C.", "Minguo"],
        }
    }

    fn era_of(&self, date: SystemDate) -> (u8, i32) {
        let bc_ad = |year: i32| {
            if year > 0 {
                (1, year)
            } else {
                (0, 1i32.saturating_sub(year))
            }
        };
        match self.rule {
            YearRule::Gregorian => bc_ad(date.year),
            YearRule::Buddhist => (0, date.year),
            YearRule::Roc => bc_ad(date.year),
            YearRule::Japanese => {
                let key = (date.year, date.month, date.day);
                match JAPANESE_ERAS
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(_, start)| key >= **start)
                {
                    // At most 4, so the era index is 2 to 6.
                    Some((index, start)) => (index as u8 + 2, date.year - start.0 + 1),
                    None => bc_ad(date.year),
                }
            }
        }
    }

    fn year_from_era(&self, era: u8, year: i32) -> i32 {
        let from_bc_ad = |era: u8| {
            if era == 0 {
                1i32.saturating_sub(year)
            } else {
                year
            }
        };
        match self.rule {
            YearRule::Gregorian | YearRule::Roc => from_bc_ad(era),
            YearRule::Buddhist => year,
            YearRule::Japanese => match usize::from(era).checked_sub(2) {
                Some(index) => JAPANESE_ERAS
                    .get(index)
                    .map_or(year, |start| start.0.saturating_add(year - 1)),
                None => from_bc_ad(era),
            },
        }
    }
}
