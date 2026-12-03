//! Minimal cardinal plural rules, per CLDR 44 (operands `n`, `i`,
//! `v`). An `f64` does not carry visible trailing zeros: `1.0` counts as an
//! integer (`v = 0`). The difference only shows in en and de ("1.0 items"); it is a
//! known limitation of the minimal version.

use super::Locale;

/// CLDR cardinal plural category. Only the categories used by the locale
/// table exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluralCategory {
    /// Singular form ("um").
    One,
    /// Form used for many items.
    Many,
    /// Any other count.
    Other,
}

/// Plural category of `n` in `locale`.
///
/// - en, de: `one` when `i = 1` and `v = 0` (1 item, 1.5 items);
/// - pt, fr: `one` when `i = 0..1` (0 item, 1,5 item); `many` for whole
///   millions (1 000 000 de itens);
/// - es: `one` when `n = 1`; `many` for whole millions;
/// - ja: always `other`.
///
/// The sign is ignored; non-finite values are `other`.
pub fn plural(locale: Locale, n: f64) -> PluralCategory {
    if !n.is_finite() {
        return PluralCategory::Other;
    }
    let n = n.abs();
    let i = n.trunc();
    let integer = n.fract() == 0.0;
    let millions = integer && i != 0.0 && i % 1_000_000.0 == 0.0;
    match locale {
        Locale::EnUs | Locale::DeDe if i == 1.0 && integer => PluralCategory::One,
        Locale::PtBr | Locale::FrFr if i <= 1.0 => PluralCategory::One,
        Locale::EsEs if n == 1.0 => PluralCategory::One,
        Locale::PtBr | Locale::FrFr | Locale::EsEs if millions => PluralCategory::Many,
        _ => PluralCategory::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PluralCategory::{Many, One, Other};

    #[test]
    fn cldr_table() {
        let cases: &[(Locale, f64, PluralCategory)] = &[
            (Locale::PtBr, 0.0, One),
            (Locale::PtBr, 1.0, One),
            (Locale::PtBr, 1.5, One),
            (Locale::PtBr, 2.0, Other),
            (Locale::PtBr, 0.5, One),
            (Locale::PtBr, 1_000_000.0, Many),
            (Locale::PtBr, 2_000_000.0, Many),
            (Locale::PtBr, 1_000_001.0, Other),
            (Locale::PtBr, -1.0, One),
            (Locale::EnUs, 0.0, Other),
            (Locale::EnUs, 1.0, One),
            (Locale::EnUs, 1.5, Other),
            (Locale::EnUs, 2.0, Other),
            (Locale::EnUs, 1_000_000.0, Other),
            (Locale::EnUs, -1.0, One),
            (Locale::DeDe, 1.0, One),
            (Locale::DeDe, 0.0, Other),
            (Locale::EsEs, 0.0, Other),
            (Locale::EsEs, 1.0, One),
            (Locale::EsEs, 1.5, Other),
            (Locale::EsEs, 3_000_000.0, Many),
            (Locale::FrFr, 0.0, One),
            (Locale::FrFr, 1.9, One),
            (Locale::FrFr, 2.0, Other),
            (Locale::JaJp, 1.0, Other),
            (Locale::EnUs, f64::NAN, Other),
            (Locale::PtBr, f64::INFINITY, Other),
        ];
        for &(locale, n, expected) in cases {
            assert_eq!(plural(locale, n), expected, "{locale:?} {n}");
            assert_eq!(locale.plural(n), expected);
        }
    }
}
