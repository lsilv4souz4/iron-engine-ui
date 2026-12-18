//! Calendar systems: a display and editing lens over the Gregorian
//! [`CalendarDate`].
//!
//! A date value is always a Gregorian [`CalendarDate`]; its civil day count
//! since 1970-01-01 ([`CalendarDate::to_days`], the *epoch day*) is the pivot
//! between systems. A [`CalendarSystem`] turns an epoch day into the year,
//! month and day of its own calendar ([`SystemDate`]) and back, and tells how
//! many months a year has, how many days a month has and which era a date
//! falls in. The pickers, the wheel and the core's `DateFormat` read and write dates
//! through it; the stored value, limits and comparisons stay Gregorian.
//!
//! Years are *extended* years: one signed count with no era breaks (the
//! Gregorian year 0 is 1 BC). [`CalendarSystem::era_of`] splits an extended
//! year into an era and a year of that era for display.
//!
//! The systems are written from the published arithmetic rules (Reingold
//! and Dershowitz, *Calendrical Calculations*; the behaviour of ICU and of
//! `@internationalized/date` was used as a reference, not their code):
//!
//! | Kind | Rule |
//! |---|---|
//! | [`Gregorian`](CalendarKind::Gregorian) | proleptic Gregorian, eras BC/AD |
//! | [`Japanese`](CalendarKind::Japanese) | Gregorian fields, eras Meiji to Reiwa (Gregorian eras before 1868-09-08) |
//! | [`Buddhist`](CalendarKind::Buddhist) | Gregorian fields, year + 543 (BE) |
//! | [`Roc`](CalendarKind::Roc) | Gregorian fields, year − 1911 (Minguo, and before it) |
//! | [`IslamicCivil`](CalendarKind::IslamicCivil) | tabular Hijri, Friday epoch (622-07-16 Julian) |
//! | [`IslamicTabular`](CalendarKind::IslamicTabular) | tabular Hijri, Thursday epoch (622-07-15 Julian) |
//! | [`UmmAlQura`](CalendarKind::UmmAlQura) | Saudi month-length table for 1300–1600 AH, civil outside it |
//! | [`Persian`](CalendarKind::Persian) | Solar Hijri, 33-year arithmetic leap rule |
//! | [`Hebrew`](CalendarKind::Hebrew) | arithmetic Hebrew calendar, 13 months in leap years |
//! | [`Indian`](CalendarKind::Indian) | Indian national (Saka) calendar |
//! | [`Coptic`](CalendarKind::Coptic) | Coptic, 13 months |
//! | [`Ethiopian`](CalendarKind::Ethiopian) | Ethiopian, 13 months, eras Amete Alem / Amete Mihret |

mod coptic;
mod gregorian;
mod hebrew;
mod indian;
mod islamic;
mod persian;
#[cfg(test)]
mod tests;

use super::calendar::CalendarDate;

/// Epoch days are clamped to this magnitude before any arithmetic, so no
/// system can overflow (about 3 billion years either way).
pub(crate) const EPOCH_DAY_LIMIT: i64 = 1 << 40;

/// Days from Rata Die (day 1 = 0001-01-01 Gregorian) to the epoch day.
pub(crate) const RD_TO_EPOCH: i64 = 719_163;

/// A date in a calendar system: extended year, month (1 to
/// [`months_in_year`](CalendarSystem::months_in_year), in the order of the
/// year) and day (1 to [`days_in_month`](CalendarSystem::days_in_month)).
///
/// Ordered by year, then month, then day, which is the order of the days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SystemDate {
    /// Extended year: one count with no era breaks.
    pub year: i32,
    /// Month, from 1, in the order of the year.
    pub month: u8,
    /// Day of the month, from 1.
    pub day: u8,
}

impl SystemDate {
    /// A date in a calendar system, unvalidated.
    pub const fn new(year: i32, month: u8, day: u8) -> Self {
        Self { year, month, day }
    }
}

/// A date with its era: the era index (into
/// [`CalendarSystem::era_codes`]), the year of that era, the month and the day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CalendarFields {
    /// Index of the era in [`CalendarSystem::era_codes`].
    pub era: u8,
    /// Year of the era, from 1.
    pub year: i32,
    /// Month, from 1.
    pub month: u8,
    /// Day of the month, from 1.
    pub day: u8,
}

/// The rules of one calendar system. See the [module](self) for the list.
pub trait CalendarSystem: Sync {
    /// Which system this is.
    fn kind(&self) -> CalendarKind;

    /// The date of epoch day `days` (civil days since 1970-01-01).
    fn date_at_epoch_day(&self, days: i64) -> SystemDate;

    /// The epoch day of `date`. The month is clamped to the year and the day
    /// to the month, so every input names a real day.
    fn to_epoch_day(&self, date: SystemDate) -> i64;

    /// How many months extended year `year` has (12, or 13 in the Hebrew
    /// leap years and the Coptic and Ethiopian years).
    fn months_in_year(&self, year: i32) -> u8;

    /// How many days month `month` of extended year `year` has.
    fn days_in_month(&self, year: i32, month: u8) -> u8;

    /// The eras, oldest first, by their English names (the names a locale
    /// without its own falls back to).
    fn era_codes(&self) -> &'static [&'static str];

    /// The era index and the year of that era of `date`.
    fn era_of(&self, date: SystemDate) -> (u8, i32);

    /// The extended year of year `year` of era `era` (the inverse of
    /// [`era_of`](Self::era_of) for the year).
    fn year_from_era(&self, era: u8, year: i32) -> i32;

    /// Index of month `month` of year `year` in the system's month name
    /// table. Most systems name month `n` with entry `n - 1`; the Hebrew
    /// calendar names the months by their place in a 14-name table (Adar,
    /// Adar I and Adar II are three names).
    fn month_name_index(&self, _year: i32, month: u8) -> usize {
        usize::from(month.max(1) - 1)
    }

    /// The month of year `year` named by entry `index` of the month name
    /// table (the inverse of [`month_name_index`](Self::month_name_index));
    /// a name the year does not have maps to its closest month.
    fn month_from_name_index(&self, year: i32, index: usize) -> u8 {
        u8::try_from(index + 1)
            .unwrap_or(u8::MAX)
            .clamp(1, self.months_in_year(year))
    }

    /// The date with its era (see [`CalendarFields`]).
    fn fields(&self, days: i64) -> CalendarFields {
        let date = self.date_at_epoch_day(days);
        let (era, year) = self.era_of(date);
        CalendarFields {
            era,
            year,
            month: date.month,
            day: date.day,
        }
    }

    /// The epoch day of a date given with its era.
    fn epoch_day_of_fields(&self, fields: CalendarFields) -> i64 {
        self.to_epoch_day(SystemDate::new(
            self.year_from_era(fields.era, fields.year),
            fields.month,
            fields.day,
        ))
    }
}

/// Which calendar system the pickers, the wheel and the date format use to
/// show and edit a date. The value stays a Gregorian [`CalendarDate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub enum CalendarKind {
    /// Proleptic Gregorian (default).
    #[default]
    Gregorian,
    /// Japanese imperial eras over Gregorian fields.
    Japanese,
    /// Thai Buddhist era over Gregorian fields.
    Buddhist,
    /// Republic of China (Minguo) era over Gregorian fields.
    Roc,
    /// Tabular Islamic calendar, civil (Friday) epoch.
    IslamicCivil,
    /// Tabular Islamic calendar, astronomical (Thursday) epoch.
    IslamicTabular,
    /// Saudi Umm al-Qura calendar (table for 1300–1600 AH, civil outside).
    UmmAlQura,
    /// Solar Hijri (Persian) calendar.
    Persian,
    /// Hebrew calendar.
    Hebrew,
    /// Indian national (Saka) calendar.
    Indian,
    /// Coptic calendar.
    Coptic,
    /// Ethiopian calendar.
    Ethiopian,
}

impl CalendarKind {
    /// Every system, in declaration order.
    pub const ALL: [CalendarKind; 12] = [
        Self::Gregorian,
        Self::Japanese,
        Self::Buddhist,
        Self::Roc,
        Self::IslamicCivil,
        Self::IslamicTabular,
        Self::UmmAlQura,
        Self::Persian,
        Self::Hebrew,
        Self::Indian,
        Self::Coptic,
        Self::Ethiopian,
    ];

    /// The rules of this system.
    pub fn system(self) -> &'static dyn CalendarSystem {
        match self {
            Self::Gregorian => &gregorian::GREGORIAN,
            Self::Japanese => &gregorian::JAPANESE,
            Self::Buddhist => &gregorian::BUDDHIST,
            Self::Roc => &gregorian::ROC,
            Self::IslamicCivil => &islamic::CIVIL,
            Self::IslamicTabular => &islamic::TABULAR,
            Self::UmmAlQura => &islamic::UMM_AL_QURA,
            Self::Persian => &persian::PERSIAN,
            Self::Hebrew => &hebrew::HEBREW,
            Self::Indian => &indian::INDIAN,
            Self::Coptic => &coptic::COPTIC,
            Self::Ethiopian => &coptic::ETHIOPIAN,
        }
    }

    /// The month names of the system share a table with another system
    /// (the Gregorian-field systems use the Gregorian names, the three
    /// Islamic systems one Islamic table): the system whose table it is.
    pub fn names_kind(self) -> CalendarKind {
        match self {
            Self::Gregorian | Self::Japanese | Self::Buddhist | Self::Roc => Self::Gregorian,
            Self::IslamicCivil | Self::IslamicTabular | Self::UmmAlQura => Self::IslamicCivil,
            other => other,
        }
    }

    /// `date` in this system.
    pub fn date_of(self, date: CalendarDate) -> SystemDate {
        self.system().date_at_epoch_day(date.to_days())
    }

    /// The Gregorian date of `date` of this system (month and day clamped).
    pub fn to_gregorian(self, date: SystemDate) -> CalendarDate {
        CalendarDate::from_days(self.system().to_epoch_day(date))
    }

    /// The first day of month `month` of extended year `year`.
    pub fn month_start(self, year: i32, month: u8) -> CalendarDate {
        self.to_gregorian(SystemDate::new(year, month, 1))
    }

    /// The last day of month `month` of extended year `year`.
    pub fn month_end(self, year: i32, month: u8) -> CalendarDate {
        let system = self.system();
        let month = month.clamp(1, system.months_in_year(year));
        self.to_gregorian(SystemDate::new(
            year,
            month,
            system.days_in_month(year, month),
        ))
    }

    /// The month `months` months after `(year, month)` (before, when
    /// negative), counting the real months of each year (12 or 13).
    pub fn step_month(self, year: i32, month: u8, months: i64) -> (i32, u8) {
        let system = self.system();
        let mut year = year;
        let mut month = month.clamp(1, system.months_in_year(year));
        let mut left = months;
        while left > 0 {
            let count = system.months_in_year(year);
            let room = i64::from(count - month);
            if left <= room {
                // left <= room < 13.
                month += left as u8;
                left = 0;
            } else {
                left -= room + 1;
                year = year.saturating_add(1);
                month = 1;
                if year == i32::MAX {
                    break;
                }
            }
        }
        while left < 0 {
            let room = i64::from(month - 1);
            if -left <= room {
                month -= (-left) as u8;
                left = 0;
            } else {
                left += room + 1;
                year = year.saturating_sub(1);
                month = system.months_in_year(year);
                if year == i32::MIN {
                    break;
                }
            }
        }
        (year, month)
    }

    /// The same day `months` months later in this system (earlier when
    /// negative), the day clamped to the target month. For the Gregorian
    /// kinds this is [`CalendarDate::add_months`].
    pub fn add_months(self, date: CalendarDate, months: i64) -> CalendarDate {
        if self.names_kind() == Self::Gregorian {
            return date.add_months(months);
        }
        let d = self.date_of(date);
        let (year, month) = self.step_month(d.year, d.month, months);
        let day = d.day.min(self.system().days_in_month(year, month));
        self.to_gregorian(SystemDate::new(year, month, day))
    }

    /// The same day and month `years` years later in this system (earlier
    /// when negative). The month keeps its name where the target year has
    /// it (Hebrew: Nisan stays Nisan in a leap year); the day is clamped.
    pub fn add_years(self, date: CalendarDate, years: i64) -> CalendarDate {
        if self.names_kind() == Self::Gregorian {
            return date.add_years(years);
        }
        let system = self.system();
        let d = self.date_of(date);
        let year =
            (i64::from(d.year) + years).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let month = self.same_month_in(d.year, d.month, year);
        let day = d.day.min(system.days_in_month(year, month));
        self.to_gregorian(SystemDate::new(year, month, day))
    }

    /// The month of extended year `target_year` that is month `month` of
    /// year `year`: the same month by its name, not by its number. In the
    /// Hebrew calendar Nisan is month 8 of a leap year and month 7 of a
    /// common one, Adar becomes Adar II in a leap year and Adar I and II
    /// become Adar in a common one; in the other systems the number stays,
    /// clamped to the months of the target year. Every "same month in
    /// another year" (a year step, a year chosen on a grid or a wheel) goes
    /// through it.
    pub fn same_month_in(self, year: i32, month: u8, target_year: i32) -> u8 {
        let system = self.system();
        system.month_from_name_index(target_year, system.month_name_index(year, month))
    }
}

/// Clamps an epoch day to the range every system computes without overflow.
pub(crate) fn clamp_days(days: i64) -> i64 {
    days.clamp(-EPOCH_DAY_LIMIT, EPOCH_DAY_LIMIT)
}

/// An `i64` year as an `i32`, saturating.
pub(crate) fn year_i32(year: i64) -> i32 {
    year.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}
