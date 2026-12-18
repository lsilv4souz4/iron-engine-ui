//! # Formatting and locale
//!
//! Numbers ([`NumberFormat`]), input masks ([`Mask`]), plural
//! ([`plural`]), dates ([`DateFormat`] over [`CalendarLocale`]) and clock
//! times ([`TimeFormat`]), with no
//! external dependencies and no `cfg(target_os)`: the core stays clean for
//! `wasm32`.
//!
//! The locale table is our own: pt-BR, en-US, de-DE, fr-FR,
//! es-ES and ja-JP. Detecting the system locale is the platform's contract: the host
//! reads the system tag (`navigator.language`, `GetUserDefaultLocaleName`,
//! `LANG`...) and resolves it with [`Locale::from_tag`] or [`Locale::negotiate`].
//!
//! ```
//! use iron_engine_core::locale::{plural, Locale, Mask, NumberFormat, PluralCategory};
//!
//! let pt = NumberFormat::for_locale(Locale::PtBr).with_fraction_digits(0, 2);
//! assert_eq!(pt.format(1234.5), "1.234,5");
//! assert_eq!(pt.parse("1.234,5"), Some(1234.5));
//!
//! let cpf = Mask::new("999.999.999-99").unwrap_or_default();
//! assert_eq!(cpf.apply("12345678901").display, "123.456.789-01");
//!
//! assert_eq!(plural(Locale::EnUs, 1.0), PluralCategory::One);
//! ```

mod calendar;
mod calendar_names;
mod mask;
mod number;
mod plural;
mod strings;
mod time;

pub use calendar::{CalendarLocale, DateFormat, DateOrder};
pub use mask::{Mask, MaskError, MaskedText};
pub use number::{NegativeStyle, NumberFormat, NumberSymbols};
pub use plural::{plural, PluralCategory};
pub use strings::{fill, UiStrings};
pub use time::{HourCycle, TimeFormat};

/// Locales of the built-in string table. `Default` is en-US: every widget
/// starts in English until the app sets another locale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Locale {
    /// Portuguese (Brazil).
    PtBr,
    #[default]
    /// English (United States).
    EnUs,
    /// German (Germany).
    DeDe,
    /// French (France).
    FrFr,
    /// Spanish (Spain).
    EsEs,
    /// Japanese (Japan).
    JaJp,
}

impl Locale {
    /// All locales in the table.
    pub const ALL: [Locale; 6] = [
        Locale::PtBr,
        Locale::EnUs,
        Locale::DeDe,
        Locale::FrFr,
        Locale::EsEs,
        Locale::JaJp,
    ];

    /// Canonical BCP 47 tag ("en-US").
    pub fn tag(self) -> &'static str {
        match self {
            Locale::PtBr => "pt-BR",
            Locale::EnUs => "en-US",
            Locale::DeDe => "de-DE",
            Locale::FrFr => "fr-FR",
            Locale::EsEs => "es-ES",
            Locale::JaJp => "ja-JP",
        }
    }

    /// Resolves a system tag. Accepts `_` or `-`, upper or
    /// lower case and suffixes such as `.UTF-8` or `@euro`; a tag of another
    /// region ("pt-PT", "en-GB") or with only the language ("de") falls back to the table
    /// locale with the same language. `None` when the language is not in the table.
    pub fn from_tag(tag: &str) -> Option<Locale> {
        let tag = tag.split(['.', '@']).next().unwrap_or_default().trim();
        let language = tag.split(['-', '_']).next().unwrap_or_default();
        let table = [
            ("pt", Locale::PtBr),
            ("en", Locale::EnUs),
            ("de", Locale::DeDe),
            ("fr", Locale::FrFr),
            ("es", Locale::EsEs),
            ("ja", Locale::JaJp),
        ];
        table
            .into_iter()
            .find(|(lang, _)| language.eq_ignore_ascii_case(lang))
            .map(|(_, locale)| locale)
    }

    /// First supported locale in a list of system preferences, or
    /// `fallback`.
    pub fn negotiate<'a>(
        preferences: impl IntoIterator<Item = &'a str>,
        fallback: Locale,
    ) -> Locale {
        preferences
            .into_iter()
            .find_map(Locale::from_tag)
            .unwrap_or(fallback)
    }

    /// Theme interface locale (en-US when the tag is not
    /// in the table).
    pub fn of_theme(theme: &crate::core::theme::ThemeManager) -> Locale {
        Locale::from_tag(theme.locale_tag()).unwrap_or_default()
    }

    /// Fixed widget texts in this locale.
    pub fn strings(self) -> &'static UiStrings {
        UiStrings::of(self)
    }

    /// Numeric separators of the locale.
    pub fn number_symbols(self) -> NumberSymbols {
        NumberSymbols::of(self)
    }

    /// Calendar texts and conventions of the locale.
    pub fn calendar(self) -> CalendarLocale {
        CalendarLocale::for_locale(self)
    }

    /// Plural category of `n` in this locale.
    pub fn plural(self, n: f64) -> PluralCategory {
        plural(self, n)
    }

    /// Hour cycle of the locale's clock (12 h in en-US, 24 h in the others).
    pub fn hour_cycle(self) -> HourCycle {
        TimeFormat::short(self).hour_cycle()
    }

    /// Short time of day in this locale ("2:05 PM", "14:05", "9:05"; see
    /// [`TimeFormat`]).
    pub fn format_time(self, hour: u8, minute: u8) -> String {
        TimeFormat::short(self).format(hour, minute)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_round_trip_and_fallbacks() {
        for locale in Locale::ALL {
            assert_eq!(Locale::from_tag(locale.tag()), Some(locale));
        }
        for (tag, expected) in [
            ("pt_BR.UTF-8", Some(Locale::PtBr)),
            ("PT-pt", Some(Locale::PtBr)),
            ("en-GB", Some(Locale::EnUs)),
            ("de_DE@euro", Some(Locale::DeDe)),
            ("fr", Some(Locale::FrFr)),
            ("es-419", Some(Locale::EsEs)),
            ("ja", Some(Locale::JaJp)),
            ("it-IT", None),
            ("", None),
        ] {
            assert_eq!(Locale::from_tag(tag), expected, "{tag}");
        }
        assert_eq!(
            Locale::negotiate(["it-IT", "fr-CA", "en"], Locale::EnUs),
            Locale::FrFr
        );
        assert_eq!(Locale::negotiate(["zz"], Locale::JaJp), Locale::JaJp);
    }
}
