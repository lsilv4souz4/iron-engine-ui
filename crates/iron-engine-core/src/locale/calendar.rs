//! Calendar conventions ([`CalendarLocale`], which came from
//! `iron-components/src/widgets/pickers.rs`) and date formatting
//! ([`DateFormat`]).

use std::fmt::{self, Write};

use md3_design::motion::CalendarDate;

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarLocale {
    /// January..December.
    pub month_names: [String; 12],
    /// Initials of Sunday..Saturday (the displayed order follows `first_weekday`).
    pub weekday_initials: [String; 7],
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
    months: [&str; 12],
    initials: [&str; 7],
    names: [&str; 7],
    first_weekday: u8,
    date_order: DateOrder,
    date_separator: char,
    labels: [&str; 5],
    month_year_pattern: &str,
    long_pattern: &str,
) -> CalendarLocale {
    let [previous, next, picker, today, year_selection] = labels;
    CalendarLocale {
        month_names: months.map(String::from),
        weekday_initials: initials.map(String::from),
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
            [
                "Janeiro",
                "Fevereiro",
                "Março",
                "Abril",
                "Maio",
                "Junho",
                "Julho",
                "Agosto",
                "Setembro",
                "Outubro",
                "Novembro",
                "Dezembro",
            ],
            ["D", "S", "T", "Q", "Q", "S", "S"],
            [
                "domingo",
                "segunda-feira",
                "terça-feira",
                "quarta-feira",
                "quinta-feira",
                "sexta-feira",
                "sábado",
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
            [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December",
            ],
            ["S", "M", "T", "W", "T", "F", "S"],
            [
                "Sunday",
                "Monday",
                "Tuesday",
                "Wednesday",
                "Thursday",
                "Friday",
                "Saturday",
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
            [
                "Januar",
                "Februar",
                "März",
                "April",
                "Mai",
                "Juni",
                "Juli",
                "August",
                "September",
                "Oktober",
                "November",
                "Dezember",
            ],
            ["S", "M", "D", "M", "D", "F", "S"],
            [
                "Sonntag",
                "Montag",
                "Dienstag",
                "Mittwoch",
                "Donnerstag",
                "Freitag",
                "Samstag",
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
            [
                "janvier",
                "février",
                "mars",
                "avril",
                "mai",
                "juin",
                "juillet",
                "août",
                "septembre",
                "octobre",
                "novembre",
                "décembre",
            ],
            ["D", "L", "M", "M", "J", "V", "S"],
            [
                "dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi",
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
            [
                "enero",
                "febrero",
                "marzo",
                "abril",
                "mayo",
                "junio",
                "julio",
                "agosto",
                "septiembre",
                "octubre",
                "noviembre",
                "diciembre",
            ],
            ["D", "L", "M", "X", "J", "V", "S"],
            [
                "domingo",
                "lunes",
                "martes",
                "miércoles",
                "jueves",
                "viernes",
                "sábado",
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
            [
                "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月",
                "12月",
            ],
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

    /// Returns the month name, where 1 is January and 12 is December.
    pub fn month_name(&self, month: u8) -> &str {
        self.month_names
            .get(usize::from(month.clamp(1, 12)) - 1)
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

/// Date formatter over a [`CalendarLocale`].
///
/// LDML-style patterns: `d`/`dd` day, `M`/`MM` numeric month, `MMM` abbreviated
/// month name (first three characters), `MMMM` full name, `y` year,
/// `yy` two digits, `yyyy` four digits. Text between single quotes is
/// literal (`''` is one quote); other characters are copied.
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
        // Escrever numa String nunca falha.
        let _ = self.format_into(date, &mut out);
        out
    }

    /// Writes the date to `out` without allocating.
    pub fn format_into<W: Write + ?Sized>(&self, date: CalendarDate, out: &mut W) -> fmt::Result {
        match self.kind {
            Kind::Short => {
                let s = self.locale.date_separator;
                let (d, m, y) = (date.day, date.month, date.year);
                match self.locale.date_order {
                    DateOrder::DayMonthYear => write!(out, "{d:02}{s}{m:02}{s}{y:04}"),
                    DateOrder::MonthDayYear => write!(out, "{m:02}{s}{d:02}{s}{y:04}"),
                    DateOrder::YearMonthDay => write!(out, "{y:04}{s}{m:02}{s}{d:02}"),
                }
            }
            Kind::Pattern(pattern) => self.write_pattern(pattern, date, out),
        }
    }

    fn write_pattern<W: Write + ?Sized>(
        &self,
        pattern: &str,
        date: CalendarDate,
        out: &mut W,
    ) -> fmt::Result {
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
            if !matches!(c, 'd' | 'M' | 'y') {
                out.write_char(c)?;
                continue;
            }
            let mut run = 1;
            while chars.peek() == Some(&c) {
                chars.next();
                run += 1;
            }
            match (c, run) {
                ('d', 1) => write!(out, "{}", date.day)?,
                ('d', _) => write!(out, "{:02}", date.day)?,
                ('M', 1) => write!(out, "{}", date.month)?,
                ('M', 2) => write!(out, "{:02}", date.month)?,
                ('M', 3) => {
                    for ch in self.locale.month_name(date.month).chars().take(3) {
                        out.write_char(ch)?;
                    }
                }
                ('M', _) => out.write_str(self.locale.month_name(date.month))?,
                ('y', 2) => write!(out, "{:02}", date.year.rem_euclid(100))?,
                ('y', 1) => write!(out, "{}", date.year)?,
                _ => write!(out, "{:04}", date.year)?,
            }
        }
        Ok(())
    }

    /// Reads a short date in the locale's order. Accepts the locale's separator and
    /// also `/`, `-`, `.` and space; day and month with one or two digits; a
    /// two-digit year becomes 20xx. `None` for invalid dates (31/02) or
    /// long formats.
    pub fn parse(&self, text: &str) -> Option<CalendarDate> {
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
            (y, len) if len <= 2 => 2000 + y,
            (y, _) => y,
        };
        let year = i32::try_from(year)
            .ok()
            .filter(|y| (1..=9998).contains(y))?;
        let month = u8::try_from(month.0)
            .ok()
            .filter(|m| (1..=12).contains(m))?;
        let day = u8::try_from(day.0)
            .ok()
            .filter(|&d| d >= 1 && d <= CalendarDate::days_in_month(year, month))?;
        Some(CalendarDate::new(year, month, day))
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
        assert_eq!(f("EEE d"), "EEE 9");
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
}
