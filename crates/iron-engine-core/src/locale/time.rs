//! Clock times ([`TimeFormat`]): the short time of day ("2:05 PM", "14:05",
//! "9:05") as each locale of the table writes it, following the CLDR short
//! time patterns.

use std::fmt::{self, Write};

use super::Locale;

/// How a locale counts the hours of the day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HourCycle {
    /// 12-hour clock with a day period: 12, 1, … 11 AM/PM.
    H12,
    /// 24-hour clock: 0 … 23.
    H23,
}

/// The short time format of a locale (hour and minute).
///
/// | Locale | Pattern  | 09:05 | 14:05     |
/// |--------|----------|-------|-----------|
/// | pt-BR  | `HH:mm`  | 09:05 | 14:05     |
/// | en-US  | `h:mm a` | 9:05 AM | 2:05 PM |
/// | de-DE  | `HH:mm`  | 09:05 | 14:05     |
/// | fr-FR  | `HH:mm`  | 09:05 | 14:05     |
/// | es-ES  | `H:mm`   | 9:05  | 14:05     |
/// | ja-JP  | `H:mm`   | 9:05  | 14:05     |
///
/// ```
/// use iron_engine_core::locale::{HourCycle, Locale, TimeFormat};
///
/// assert_eq!(TimeFormat::short(Locale::EnUs).format(14, 5), "2:05 PM");
/// assert_eq!(TimeFormat::short(Locale::PtBr).format(9, 5), "09:05");
/// assert_eq!(TimeFormat::short(Locale::JaJp).format(9, 5), "9:05");
/// assert_eq!(Locale::EnUs.hour_cycle(), HourCycle::H12);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeFormat {
    cycle: HourCycle,
    /// The hour is written with two digits (`HH`) instead of one or two (`H`).
    pad_hour: bool,
    /// Day period markers of a 12-hour clock (before and after noon).
    periods: [&'static str; 2],
}

impl TimeFormat {
    /// The short time of `locale` (see the table above).
    pub fn short(locale: Locale) -> Self {
        let (cycle, pad_hour) = match locale {
            Locale::EnUs => (HourCycle::H12, false),
            Locale::PtBr | Locale::DeDe | Locale::FrFr => (HourCycle::H23, true),
            Locale::EsEs | Locale::JaJp => (HourCycle::H23, false),
        };
        Self {
            cycle,
            pad_hour,
            periods: ["AM", "PM"],
        }
    }

    /// The same format on another hour cycle (an app setting such as "use
    /// 24-hour time").
    pub fn with_hour_cycle(mut self, cycle: HourCycle) -> Self {
        self.cycle = cycle;
        self
    }

    /// Hour cycle of this format.
    pub fn hour_cycle(&self) -> HourCycle {
        self.cycle
    }

    /// The pattern shown to the user as an input hint: "h:mm AM/PM" on the
    /// 12-hour cycle, "hh:mm" when the hour is padded, "h:mm" otherwise.
    pub fn input_hint(&self) -> &'static str {
        match self.cycle {
            HourCycle::H12 => "h:mm AM/PM",
            HourCycle::H23 if self.pad_hour => "hh:mm",
            HourCycle::H23 => "h:mm",
        }
    }

    /// Writes `hour` (0..=23) and `minute` (0..=59); larger values are
    /// clamped.
    pub fn format(&self, hour: u8, minute: u8) -> String {
        let mut out = String::with_capacity(8);
        let _ = self.format_into(hour, minute, &mut out);
        out
    }

    /// Writes the time into `out` (no allocation of its own).
    pub fn format_into<W: Write + ?Sized>(&self, hour: u8, minute: u8, out: &mut W) -> fmt::Result {
        let (hour, minute) = (hour.min(23), minute.min(59));
        match self.cycle {
            HourCycle::H12 => {
                let shown = match hour % 12 {
                    0 => 12,
                    h => h,
                };
                let [am, pm] = self.periods;
                let period = if hour >= 12 { pm } else { am };
                write!(out, "{shown}:{minute:02} {period}")
            }
            HourCycle::H23 if self.pad_hour => write!(out, "{hour:02}:{minute:02}"),
            HourCycle::H23 => write!(out, "{hour}:{minute:02}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_time_follows_each_locale() {
        let f = |locale, h, m| TimeFormat::short(locale).format(h, m);
        assert_eq!(f(Locale::EnUs, 0, 0), "12:00 AM");
        assert_eq!(f(Locale::EnUs, 12, 30), "12:30 PM");
        assert_eq!(f(Locale::EnUs, 23, 59), "11:59 PM");
        assert_eq!(f(Locale::PtBr, 9, 5), "09:05");
        assert_eq!(f(Locale::DeDe, 14, 5), "14:05");
        assert_eq!(f(Locale::FrFr, 0, 7), "00:07");
        assert_eq!(f(Locale::EsEs, 9, 5), "9:05");
        assert_eq!(f(Locale::JaJp, 9, 5), "9:05");
        assert_eq!(f(Locale::JaJp, 21, 40), "21:40");
    }

    #[test]
    fn hour_cycle_per_locale_and_override() {
        for locale in Locale::ALL {
            let want = if locale == Locale::EnUs {
                HourCycle::H12
            } else {
                HourCycle::H23
            };
            assert_eq!(locale.hour_cycle(), want, "{locale:?}");
        }
        let en24 = TimeFormat::short(Locale::EnUs).with_hour_cycle(HourCycle::H23);
        assert_eq!(en24.format(14, 5), "14:05");
        let pt12 = TimeFormat::short(Locale::PtBr).with_hour_cycle(HourCycle::H12);
        assert_eq!(pt12.format(14, 5), "2:05 PM");
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        assert_eq!(TimeFormat::short(Locale::PtBr).format(99, 99), "23:59");
    }

    #[test]
    fn input_hint_matches_what_the_field_shows() {
        assert_eq!(TimeFormat::short(Locale::EnUs).input_hint(), "h:mm AM/PM");
        assert_eq!(TimeFormat::short(Locale::PtBr).input_hint(), "hh:mm");
        assert_eq!(TimeFormat::short(Locale::JaJp).input_hint(), "h:mm");
        assert_eq!(TimeFormat::short(Locale::EsEs).input_hint(), "h:mm");
    }
}
