//! Calendar conventions ([`CalendarLocale`], which came from
//! `iron-components/src/widgets/pickers.rs`) and date formatting
//! ([`DateFormat`]), in any calendar system ([`CalendarKind`]).

use std::fmt::{self, Write};

use md3_design::motion::{CalendarDate, CalendarKind, SystemDate};

use super::calendar_names;
use super::Locale;

/// Field order in the short date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateOrder {
    /// Day, month, year order (for example, 31/12/2026).
    DayMonthYear,
    /// Month, day, year order (for example, 12/31/2026).
    MonthDayYear,
    /// Year, month, day order (for example, 2026-12-31).
    YearMonthDay,
}

/// Calendar texts and conventions injected into the date picker.
/// No language is hard-coded in the widget.
///
/// The month and era names are those of [`calendar`](Self::calendar) in
/// [`language`](Self::language); [`with_calendar`](Self::with_calendar)
/// switches the system and loads its names. A language without its own
/// names for a system uses the transliterated English ones. The default
/// system is Gregorian for every language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarLocale {
    /// The language of the names.
    pub language: Locale,
    /// The calendar system the dates are shown and read in.
    pub calendar: CalendarKind,
    /// Month names of the calendar system, in the order of its name table
    /// (January..December for the Gregorian systems; 13 names for Coptic
    /// and Ethiopian; 14 for Hebrew, see [`month_name_in`](Self::month_name_in)).
    pub month_names: Vec<String>,
    /// Era names of the calendar system, oldest first (`BC`, `AD`).
    pub era_names: Vec<String>,
    /// Initials of Sunday..Saturday (the displayed order follows `first_weekday`).
    pub weekday_initials: [String; 7],
    /// Abbreviated names of Sunday..Saturday (the `E` to `EEE` tokens).
    pub weekday_abbreviations: [String; 7],
    /// Whole names of Sunday..Saturday, for assistive technology (the
    /// weekday column headers announce the day, not its initial).
    pub weekday_names: [String; 7],
    /// First day of the week in the grid: 0 = Sunday, 1 = Monday, … 6 = Saturday.
    pub first_weekday: u8,
    /// Field order in the short date.
    pub date_order: DateOrder,
    /// Separator between the short date fields.
    pub date_separator: char,
    /// Accessible label of the previous month button.
    pub previous_month_label: String,
    /// Accessible label of the next month button.
    pub next_month_label: String,
    /// Label of the date picker.
    pub picker_label: String,
    /// Label of the button that selects today.
    pub today_label: String,
    /// Accessible label of the date picker title, which opens the year grid.
    pub year_selection_label: String,
    /// Month title pattern (see [`DateFormat::pattern`]), such as `"MMMM y"`.
    pub month_year_pattern: String,
    /// Long date pattern, such as `"d 'de' MMMM 'de' y"`.
    pub long_pattern: String,
}

#[allow(clippy::too_many_arguments)]
fn build(
    language: Locale,
    weekdays: [[&str; 7]; 3],
    first_weekday: u8,
    date_order: DateOrder,
    date_separator: char,
    labels: [&str; 5],
    month_year_pattern: &str,
    long_pattern: &str,
) -> CalendarLocale {
    let [previous, next, picker, today, year_selection] = labels;
    let [initials, abbreviations, names] = weekdays;
    let calendar = CalendarKind::Gregorian;
    CalendarLocale {
        language,
        calendar,
        month_names: names_of(language, calendar),
        era_names: calendar_names::era_names(language, calendar),
        weekday_initials: initials.map(String::from),
        weekday_abbreviations: abbreviations.map(String::from),
        weekday_names: names.map(String::from),
        first_weekday,
        date_order,
        date_separator,
        previous_month_label: previous.into(),
        next_month_label: next.into(),
        picker_label: picker.into(),
        today_label: today.into(),
        year_selection_label: year_selection.into(),
        month_year_pattern: month_year_pattern.into(),
        long_pattern: long_pattern.into(),
    }
}

fn names_of(language: Locale, calendar: CalendarKind) -> Vec<String> {
    calendar_names::month_names(language, calendar)
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

/// `pattern` with the era next to its first year field: `y G` (`G y` in
/// Japanese, with no space: `令和8年`). Quoted text is left alone; a
/// pattern that already has an era is returned as it is.
fn with_era(pattern: &str, language: Locale) -> String {
    let mut out = String::with_capacity(pattern.len() + 3);
    let mut quoted = false;
    let mut done = false;
    let mut chars = pattern.chars().peekable();
    if pattern
        .replace("''", "")
        .split('\'')
        .step_by(2)
        .any(|part| part.contains('G'))
    {
        return pattern.to_owned();
    }
    while let Some(c) = chars.next() {
        if c == '\'' {
            quoted = !quoted;
            out.push(c);
            continue;
        }
        if c == 'y' && !quoted && !done {
            let mut run = String::from("y");
            while chars.peek() == Some(&'y') {
                chars.next();
                run.push('y');
            }
            if language == Locale::JaJp {
                out.push('G');
                out.push_str(&run);
            } else {
                out.push_str(&run);
                out.push_str(" G");
            }
            done = true;
            continue;
        }
        out.push(c);
    }
    out
}

impl CalendarLocale {
    /// Conventions of the locale in the P-33 table.
    pub fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::PtBr => Self::pt_br(),
            Locale::EnUs => Self::en_us(),
            Locale::DeDe => Self::de_de(),
            Locale::FrFr => Self::fr_fr(),
            Locale::EsEs => Self::es_es(),
            Locale::JaJp => Self::ja_jp(),
        }
    }

    /// Brazilian Portuguese: week starts on Sunday, dd/mm/yyyy.
    pub fn pt_br() -> Self {
        build(
            Locale::PtBr,
            [
                ["D", "S", "T", "Q", "Q", "S", "S"],
                ["dom.", "seg.", "ter.", "qua.", "qui.", "sex.", "sáb."],
                [
                    "domingo",
                    "segunda-feira",
                    "terça-feira",
                    "quarta-feira",
                    "quinta-feira",
                    "sexta-feira",
                    "sábado",
                ],
            ],
            0,
            DateOrder::DayMonthYear,
            '/',
            [
                "Mês anterior",
                "Próximo mês",
                "Data",
                "Hoje",
                "Escolher ano",
            ],
            "MMMM y",
            "d 'de' MMMM 'de' y",
        )
    }

    /// US English: week starts on Sunday, mm/dd/yyyy.
    pub fn en_us() -> Self {
        build(
            Locale::EnUs,
            [
                ["S", "M", "T", "W", "T", "F", "S"],
                ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
                [
                    "Sunday",
                    "Monday",
                    "Tuesday",
                    "Wednesday",
                    "Thursday",
                    "Friday",
                    "Saturday",
                ],
            ],
            0,
            DateOrder::MonthDayYear,
            '/',
            [
                "Previous month",
                "Next month",
                "Date",
                "Today",
                "Choose year",
            ],
            "MMMM y",
            "MMMM d, y",
        )
    }

    /// German: week starts on Monday, dd.mm.yyyy.
    pub fn de_de() -> Self {
        build(
            Locale::DeDe,
            [
                ["S", "M", "D", "M", "D", "F", "S"],
                ["So.", "Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa."],
                [
                    "Sonntag",
                    "Montag",
                    "Dienstag",
                    "Mittwoch",
                    "Donnerstag",
                    "Freitag",
                    "Samstag",
                ],
            ],
            1,
            DateOrder::DayMonthYear,
            '.',
            [
                "Vorheriger Monat",
                "Nächster Monat",
                "Datum",
                "Heute",
                "Jahr auswählen",
            ],
            "MMMM y",
            "d. MMMM y",
        )
    }

    /// French: week starts on Monday, dd/mm/yyyy.
    pub fn fr_fr() -> Self {
        build(
            Locale::FrFr,
            [
                ["D", "L", "M", "M", "J", "V", "S"],
                ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
                [
                    "dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi",
                ],
            ],
            1,
            DateOrder::DayMonthYear,
            '/',
            [
                "Mois précédent",
                "Mois suivant",
                "Date",
                "Aujourd’hui",
                "Choisir l’année",
            ],
            "MMMM y",
            "d MMMM y",
        )
    }

    /// Spain Spanish: week starts on Monday, dd/mm/yyyy.
    pub fn es_es() -> Self {
        build(
            Locale::EsEs,
            [
                ["D", "L", "M", "X", "J", "V", "S"],
                ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"],
                [
                    "domingo",
                    "lunes",
                    "martes",
                    "miércoles",
                    "jueves",
                    "viernes",
                    "sábado",
                ],
            ],
            1,
            DateOrder::DayMonthYear,
            '/',
            [
                "Mes anterior",
                "Mes siguiente",
                "Fecha",
                "Hoy",
                "Elegir año",
            ],
            "MMMM 'de' y",
            "d 'de' MMMM 'de' y",
        )
    }

    /// Japanese: week starts on Sunday, yyyy/mm/dd.
    pub fn ja_jp() -> Self {
        build(
            Locale::JaJp,
            [
                ["日", "月", "火", "水", "木", "金", "土"],
                ["日", "月", "火", "水", "木", "金", "土"],
                [
                    "日曜日",
                    "月曜日",
                    "火曜日",
                    "水曜日",
                    "木曜日",
                    "金曜日",
                    "土曜日",
                ],
            ],
            0,
            DateOrder::YearMonthDay,
            '/',
            ["前月", "翌月", "日付", "今日", "年を選択"],
            "y年M月",
            "y年M月d日",
        )
    }

    /// Sets the first day of the week in the grid (0 = Sunday, 6 = Saturday).
    pub fn with_first_weekday(mut self, first_weekday: u8) -> Self {
        self.first_weekday = first_weekday % 7;
        self
    }

    /// Shows and reads dates in calendar system `calendar`: loads its month
    /// and era names in this language (the English ones when the language
    /// has none), and puts the era next to the year in the long and title
    /// patterns of a system other than the Gregorian one (`Ramadan 5, 1445
    /// AH`, `令和8年12月`).
    pub fn with_calendar(mut self, calendar: CalendarKind) -> Self {
        self.set_calendar(calendar);
        self
    }

    /// See [`with_calendar`](Self::with_calendar). A long or title pattern
    /// the app changed is kept as it is.
    pub fn set_calendar(&mut self, calendar: CalendarKind) {
        if calendar == self.calendar {
            return;
        }
        let base = Self::for_locale(self.language);
        let (old_long, old_title) = base.patterns_in(self.calendar);
        let (long, title) = base.patterns_in(calendar);
        if self.long_pattern == old_long {
            self.long_pattern = long;
        }
        if self.month_year_pattern == old_title {
            self.month_year_pattern = title;
        }
        self.calendar = calendar;
        self.month_names = names_of(self.language, calendar);
        self.era_names = calendar_names::era_names(self.language, calendar);
    }

    /// This locale's long and title patterns as they read in `calendar`.
    fn patterns_in(&self, calendar: CalendarKind) -> (String, String) {
        if calendar == CalendarKind::Gregorian {
            (self.long_pattern.clone(), self.month_year_pattern.clone())
        } else {
            (
                with_era(&self.long_pattern, self.language),
                with_era(&self.month_year_pattern, self.language),
            )
        }
    }

    /// Returns the month name by its place in the name table, where 1 is
    /// the first name (January in the Gregorian systems). For a calendar
    /// whose names depend on the year (Hebrew), use
    /// [`month_name_in`](Self::month_name_in).
    pub fn month_name(&self, month: u8) -> &str {
        let index = usize::from(month.max(1)) - 1;
        self.month_names
            .get(index.min(self.month_names.len().saturating_sub(1)))
            .map_or("", String::as_str)
    }

    /// The name of month `month` of extended year `year` of the calendar
    /// system (Adar I, Adar II or Adar, depending on the Hebrew year).
    pub fn month_name_in(&self, year: i32, month: u8) -> &str {
        let index = self.calendar.system().month_name_index(year, month);
        self.month_names.get(index).map_or("", String::as_str)
    }

    /// The name of era `era` (an index into the system's eras).
    pub fn era_name(&self, era: u8) -> &str {
        self.era_names
            .get(usize::from(era))
            .map_or("", String::as_str)
    }

    /// Short date according to `date_order` and `date_separator`
    /// (shortcut for [`DateFormat::short`]).
    pub fn format_date(&self, date: CalendarDate) -> String {
        DateFormat::short(self).format(date)
    }
}

/// The calendar of the default locale (en-US).
impl Default for CalendarLocale {
    fn default() -> Self {
        Self::for_locale(super::Locale::default())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind<'a> {
    Short,
    Pattern(&'a str),
}

/// Date formatter over a [`CalendarLocale`], in its calendar system.
///
/// LDML-style patterns: `d`/`dd` day, `M`/`MM` numeric month, `MMM` abbreviated
/// month name (first three characters), `MMMM` full name, `y` year of the
/// era, `yy` two digits, `yyyy` four digits, `G` era name, `E` to `EEE`
/// abbreviated weekday, `EEEE` whole weekday. Text between single quotes is
/// literal (`''` is one quote); other characters are copied.
///
/// The fields are those of the locale's [`calendar`](CalendarLocale::calendar):
/// day, month and year of the Islamic calendar under
/// [`CalendarKind::IslamicCivil`], and so on. The short date of a system
/// with eras writes the era before the numbers when the date is not in the
/// latest era (`Heisei 31/4/30`), so [`parse`](Self::parse) reads it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateFormat<'a> {
    locale: &'a CalendarLocale,
    kind: Kind<'a>,
}

impl<'a> DateFormat<'a> {
    /// Numeric short date (`01/02/2024`, `02/01/2024`, `2024/02/01`).
    pub fn short(locale: &'a CalendarLocale) -> Self {
        Self {
            locale,
            kind: Kind::Short,
        }
    }

    /// Long date (`1 de fevereiro de 2024`).
    pub fn long(locale: &'a CalendarLocale) -> Self {
        Self::pattern(locale, &locale.long_pattern)
    }

    /// Month title (`Fevereiro 2024`, `2024年2月`).
    pub fn month_year(locale: &'a CalendarLocale) -> Self {
        Self::pattern(locale, &locale.month_year_pattern)
    }

    /// Free pattern (see the type).
    pub fn pattern(locale: &'a CalendarLocale, pattern: &'a str) -> Self {
        Self {
            locale,
            kind: Kind::Pattern(pattern),
        }
    }

    /// Formats a date in the short format, with this locale's order and separator.
    pub fn format(&self, date: CalendarDate) -> String {
        let mut out = String::new();
        // Writing to a String never fails.
        let _ = self.format_into(date, &mut out);
        out
    }

    /// Writes the date to `out` without allocating.
    pub fn format_into<W: Write + ?Sized>(&self, date: CalendarDate, out: &mut W) -> fmt::Result {
        let system = self.locale.calendar.system();
        let fields = system.date_at_epoch_day(date.to_days());
        match self.kind {
            Kind::Short => {
                let (era, year) = system.era_of(fields);
                let eras = system.era_codes().len();
                if usize::from(era) + 1 < eras && self.locale.calendar != CalendarKind::Gregorian {
                    write!(out, "{} ", self.locale.era_name(era))?;
                }
                let s = self.locale.date_separator;
                let (d, m) = (fields.day, fields.month);
                // Gregorian years are written with four digits; era years
                // (Reiwa 8) as they are.
                let y = if self.locale.calendar == CalendarKind::Gregorian {
                    format!("{year:04}")
                } else {
                    year.to_string()
                };
                match self.locale.date_order {
                    DateOrder::DayMonthYear => write!(out, "{d:02}{s}{m:02}{s}{y}"),
                    DateOrder::MonthDayYear => write!(out, "{m:02}{s}{d:02}{s}{y}"),
                    DateOrder::YearMonthDay => write!(out, "{y}{s}{m:02}{s}{d:02}"),
                }
            }
            Kind::Pattern(pattern) => self.write_pattern(pattern, date, fields, out),
        }
    }

    fn write_pattern<W: Write + ?Sized>(
        &self,
        pattern: &str,
        date: CalendarDate,
        fields: SystemDate,
        out: &mut W,
    ) -> fmt::Result {
        let system = self.locale.calendar.system();
        let (era, year) = system.era_of(fields);
        let month_name = self.locale.month_name_in(fields.year, fields.month);
        let weekday = usize::from(date.day_of_week());
        let mut chars = pattern.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    out.write_char('\'')?;
                    continue;
                }
                while let Some(q) = chars.next() {
                    if q == '\'' {
                        if chars.peek() == Some(&'\'') {
                            chars.next();
                            out.write_char('\'')?;
                            continue;
                        }
                        break;
                    }
                    out.write_char(q)?;
                }
                continue;
            }
            if !matches!(c, 'd' | 'M' | 'y' | 'G' | 'E') {
                out.write_char(c)?;
                continue;
            }
            let mut run = 1;
            while chars.peek() == Some(&c) {
                chars.next();
                run += 1;
            }
            match (c, run) {
                ('d', 1) => write!(out, "{}", fields.day)?,
                ('d', _) => write!(out, "{:02}", fields.day)?,
                ('M', 1) => write!(out, "{}", fields.month)?,
                ('M', 2) => write!(out, "{:02}", fields.month)?,
                ('M', 3) => {
                    for ch in month_name.chars().take(3) {
                        out.write_char(ch)?;
                    }
                }
                ('M', _) => out.write_str(month_name)?,
                ('y', 2) => write!(out, "{:02}", year.rem_euclid(100))?,
                ('y', 1) => write!(out, "{year}")?,
                ('y', _) => write!(out, "{year:04}")?,
                ('G', _) => out.write_str(self.locale.era_name(era))?,
                ('E', 1..=3) => out.write_str(
                    self.locale
                        .weekday_abbreviations
                        .get(weekday)
                        .map_or("", String::as_str),
                )?,
                _ => out.write_str(
                    self.locale
                        .weekday_names
                        .get(weekday)
                        .map_or("", String::as_str),
                )?,
            }
        }
        Ok(())
    }

    /// Reads a short date in the locale's order and calendar system.
    /// Accepts the locale's separator and also `/`, `-`, `.` and space; day
    /// and month with one or two digits; a two-digit Gregorian year becomes
    /// 20xx. An era name before or after the numbers picks the era; with
    /// none, the year is one of the latest era (Reiwa, Minguo, AD). `None`
    /// for invalid dates (31/02), dates outside the Gregorian years 1 to
    /// 9998, or long formats.
    pub fn parse(&self, text: &str) -> Option<CalendarDate> {
        let system = self.locale.calendar.system();
        let (era, text) = self.strip_era(text.trim());
        let separator = self.locale.date_separator;
        let mut parts = text
            .trim()
            .split([separator, '/', '-', '.', ' '])
            .filter(|part| !part.is_empty());
        let mut next = || -> Option<(u32, usize)> {
            let part = parts.next()?;
            if part.len() > 4 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some((part.parse().ok()?, part.len()))
        };
        let (a, b, c) = (next()?, next()?, next()?);
        if next().is_some() {
            return None;
        }
        let (day, month, year) = match self.locale.date_order {
            DateOrder::DayMonthYear => (a, b, c),
            DateOrder::MonthDayYear => (b, a, c),
            DateOrder::YearMonthDay => (c, b, a),
        };
        let year = match year {
            (y, len) if len <= 2 && self.locale.calendar == CalendarKind::Gregorian => 2000 + y,
            (y, _) => y,
        };
        let year = i32::try_from(year).ok()?;
        let latest = u8::try_from(system.era_codes().len().saturating_sub(1)).unwrap_or(0);
        let year = system.year_from_era(era.unwrap_or(latest), year);
        let month = u8::try_from(month.0)
            .ok()
            .filter(|m| (1..=system.months_in_year(year)).contains(m))?;
        let day = u8::try_from(day.0)
            .ok()
            .filter(|&d| d >= 1 && d <= system.days_in_month(year, month))?;
        let date = CalendarDate::from_days(system.to_epoch_day(SystemDate::new(year, month, day)));
        (1..=9998).contains(&date.year).then_some(date)
    }

    /// The era named at the start or the end of `text`, and the rest.
    fn strip_era<'t>(&self, text: &'t str) -> (Option<u8>, &'t str) {
        // The longest name first, so "Before R.O.C." wins over a shorter one.
        let mut eras: Vec<(usize, &str)> = self
            .locale
            .era_names
            .iter()
            .enumerate()
            .map(|(i, name)| (i, name.as_str()))
            .filter(|(_, name)| !name.is_empty())
            .collect();
        eras.sort_by_key(|(_, name)| std::cmp::Reverse(name.len()));
        for (index, name) in eras {
            let era = u8::try_from(index).ok();
            if let Some(rest) = text.strip_prefix(name) {
                return (era, rest);
            }
            if let Some(rest) = text.strip_suffix(name) {
                return (era, rest);
            }
        }
        (None, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATE: CalendarDate = CalendarDate::new(2024, 2, 5);

    #[test]
    fn short_long_and_title_by_locale() {
        let cases: &[(Locale, &str, &str, &str)] = &[
            (
                Locale::PtBr,
                "05/02/2024",
                "5 de Fevereiro de 2024",
                "Fevereiro 2024",
            ),
            (
                Locale::EnUs,
                "02/05/2024",
                "February 5, 2024",
                "February 2024",
            ),
            (
                Locale::DeDe,
                "05.02.2024",
                "5. Februar 2024",
                "Februar 2024",
            ),
            (Locale::FrFr, "05/02/2024", "5 février 2024", "février 2024"),
            (
                Locale::EsEs,
                "05/02/2024",
                "5 de febrero de 2024",
                "febrero de 2024",
            ),
            (Locale::JaJp, "2024/02/05", "2024年2月5日", "2024年2月"),
        ];
        for &(locale, short, long, title) in cases {
            let cal = locale.calendar();
            assert_eq!(DateFormat::short(&cal).format(DATE), short, "{locale:?}");
            assert_eq!(cal.format_date(DATE), short);
            assert_eq!(DateFormat::long(&cal).format(DATE), long, "{locale:?}");
            assert_eq!(
                DateFormat::month_year(&cal).format(DATE),
                title,
                "{locale:?}"
            );
            assert_eq!(
                DateFormat::short(&cal).parse(short),
                Some(DATE),
                "{locale:?}"
            );
        }
    }

    #[test]
    fn pattern_tokens_and_quotes() {
        let cal = CalendarLocale::en_us();
        let f = |p: &str| DateFormat::pattern(&cal, p).format(CalendarDate::new(987, 11, 9));
        assert_eq!(f("dd/MM/yyyy"), "09/11/0987");
        assert_eq!(f("d/M/y"), "9/11/987");
        assert_eq!(f("MMM yy"), "Nov 87");
        assert_eq!(f("'day' d 'of' MMMM"), "day 9 of November");
        assert_eq!(f("d 'o''clock' ''"), "9 o'clock '");
        assert_eq!(f("EEE d"), "Fri 9");
        assert_eq!(f("EEEE, d"), "Friday, 9");
        assert_eq!(f("y G"), "987 AD");
        assert_eq!(f("'EG' d"), "EG 9");
    }

    #[test]
    fn short_parse_is_lenient_but_validates() {
        let pt = CalendarLocale::pt_br();
        let short = DateFormat::short(&pt);
        for (text, expected) in [
            ("5/2/2024", Some(DATE)),
            (" 05-02-2024 ", Some(DATE)),
            ("05.02.24", Some(DATE)),
            ("29/02/2024", Some(CalendarDate::new(2024, 2, 29))),
            ("29/02/2023", None),
            ("31/04/2024", None),
            ("00/01/2024", None),
            ("01/13/2024", None),
            ("01/01", None),
            ("01/01/2024/1", None),
            ("aa/01/2024", None),
            ("", None),
        ] {
            assert_eq!(short.parse(text), expected, "{text:?}");
        }
        let en = CalendarLocale::en_us();
        assert_eq!(DateFormat::short(&en).parse("2/5/2024"), Some(DATE));
    }

    #[test]
    fn locale_table_consistency() {
        for locale in Locale::ALL {
            let cal = CalendarLocale::for_locale(locale);
            assert!(cal.first_weekday < 7);
            assert!(cal.month_names.iter().all(|m| !m.is_empty()));
            assert!(!cal.year_selection_label.is_empty());
            assert_eq!(cal.month_name(0), cal.month_name(1));
            assert_eq!(cal.month_name(13), cal.month_name(12));
        }
        assert_eq!(CalendarLocale::default(), CalendarLocale::en_us());
    }

    /// The weekday token follows the language: abbreviated and whole.
    #[test]
    fn weekday_token_by_language() {
        let date = CalendarDate::new(2026, 12, 16); // a Wednesday
        let f = |locale: Locale, p: &str| DateFormat::pattern(&locale.calendar(), p).format(date);
        assert_eq!(f(Locale::EnUs, "EEE"), "Wed");
        assert_eq!(f(Locale::PtBr, "EEEE"), "quarta-feira");
        assert_eq!(f(Locale::DeDe, "E"), "Mi.");
        assert_eq!(f(Locale::JaJp, "E"), "水");
    }

    /// Other calendar systems: names, eras, the era beside the year in the
    /// long and title patterns, and the short date read back.
    #[test]
    fn other_calendars_format_and_parse() {
        let date = CalendarDate::new(2024, 3, 11); // 1 Ramadan 1445 (Umm al-Qura)
        let en = CalendarLocale::en_us().with_calendar(CalendarKind::UmmAlQura);
        assert_eq!(DateFormat::long(&en).format(date), "Ramadan 1, 1445 AH");
        assert_eq!(DateFormat::month_year(&en).format(date), "Ramadan 1445 AH");
        assert_eq!(DateFormat::short(&en).format(date), "09/01/1445");
        assert_eq!(DateFormat::short(&en).parse("09/01/1445"), Some(date));
        let ja = CalendarLocale::ja_jp().with_calendar(CalendarKind::Japanese);
        let reiwa = CalendarDate::new(2026, 12, 16);
        assert_eq!(DateFormat::long(&ja).format(reiwa), "令和8年12月16日");
        assert_eq!(DateFormat::month_year(&ja).format(reiwa), "令和8年12月");
        assert_eq!(DateFormat::short(&ja).format(reiwa), "8/12/16");
        assert_eq!(DateFormat::short(&ja).parse("8/12/16"), Some(reiwa));
        // A date of an earlier era carries it, so it reads back.
        let heisei = CalendarDate::new(2019, 4, 30);
        let text = DateFormat::short(&ja).format(heisei);
        assert_eq!(text, "平成 31/04/30");
        assert_eq!(DateFormat::short(&ja).parse(&text), Some(heisei));
        // Hebrew: 13 months in a leap year, and the month name by year.
        let he = CalendarLocale::en_us().with_calendar(CalendarKind::Hebrew);
        let adar_ii = CalendarDate::new(2024, 3, 22); // 12 Adar II 5784
        assert_eq!(
            DateFormat::pattern(&he, "d MMMM y").format(adar_ii),
            "12 Adar II 5784"
        );
        assert_eq!(DateFormat::short(&he).format(adar_ii), "07/12/5784");
        // Month first in en-US: month 13 (Elul) is there only in a leap year.
        assert_eq!(
            DateFormat::short(&he).parse("13/01/5784"),
            Some(CalendarDate::new(2024, 9, 4))
        );
        assert_eq!(DateFormat::short(&he).parse("13/01/5785"), None);
        // Back to Gregorian restores the language's own patterns.
        let back = en.clone().with_calendar(CalendarKind::Gregorian);
        assert_eq!(back, CalendarLocale::en_us());
        // A language without names of its own falls back to English.
        let pt = CalendarLocale::pt_br().with_calendar(CalendarKind::Persian);
        assert_eq!(pt.month_name(1), "Farvardin");
        // Round trip of every day of 2024 in every system and language.
        for kind in CalendarKind::ALL {
            for locale in Locale::ALL {
                let cal = locale.calendar().with_calendar(kind);
                let short = DateFormat::short(&cal);
                for days in
                    CalendarDate::new(2024, 1, 1).to_days()..CalendarDate::new(2025, 1, 1).to_days()
                {
                    let day = CalendarDate::from_days(days);
                    assert_eq!(
                        short.parse(&short.format(day)),
                        Some(day),
                        "{kind:?} {locale:?} {day:?}"
                    );
                }
            }
        }
    }
}
