//! Number formatting and parsing per locale: separators, fraction digits,
//! affixes (currency, percent), negative style.
//!
//! [`NumberFormat::format_into`] writes straight to any `fmt::Write` without
//! allocating: the digits go through stack buffers. Rounding is "half
//! away from zero" on `value × 10^places` in `f64` (`0.125` with 2 places
//! gives `0,13`).

use std::fmt::{self, Write};

use super::Locale;

/// Largest number of decimal places accepted (`f64` has no more than that).
const MAX_FRACTION: u8 = 15;

/// Separators of a locale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumberSymbols {
    /// Decimal separator.
    pub decimal: char,
    /// Thousands separator; `None` turns grouping off.
    pub group: Option<char>,
    /// Digits per group (3 throughout the table).
    pub group_size: u8,
    /// Minimum digits to the left of the first separator (CLDR
    /// `minimumGroupingDigits`): 2 in es-ES, where 1234 has no dot.
    pub min_grouping: u8,
}

impl NumberSymbols {
    /// Decimal point with no grouping ("machine" format).
    pub const PLAIN: NumberSymbols = NumberSymbols {
        decimal: '.',
        group: None,
        group_size: 3,
        min_grouping: 1,
    };

    /// Separators of the locale (P-33 table, per CLDR).
    pub fn of(locale: Locale) -> NumberSymbols {
        let (decimal, group, min_grouping) = match locale {
            Locale::PtBr | Locale::DeDe => (',', '.', 1),
            Locale::EsEs => (',', '.', 2),
            Locale::FrFr => (',', '\u{202f}', 1),
            Locale::EnUs | Locale::JaJp => ('.', ',', 1),
        };
        NumberSymbols {
            decimal,
            group: Some(group),
            group_size: 3,
            min_grouping,
        }
    }
}

impl Default for NumberSymbols {
    fn default() -> Self {
        Self::PLAIN
    }
}

/// How a negative value appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NegativeStyle {
    /// `-R$ 1,00`, `-1,5 €`.
    #[default]
    Minus,
    /// `(R$ 1,00)`, accounting style.
    Parentheses,
}

/// Number format: separators, decimal places, prefix, suffix and negative.
///
/// `Default` is the "machine" format (decimal point, no grouping, 0 to 2
/// places), the same text as `format!("{:.2}")` with trailing zeros removed.
#[derive(Debug, Clone, PartialEq)]
pub struct NumberFormat {
    /// Decimal and grouping separators.
    pub symbols: NumberSymbols,
    /// Decimal places always written (zero-padded).
    pub min_fraction: u8,
    /// Decimal places after rounding (at most 15).
    pub max_fraction: u8,
    /// Text written before the number.
    pub prefix: String,
    /// Text written after the number.
    pub suffix: String,
    /// How negative numbers are written.
    pub negative: NegativeStyle,
    /// Multiplier applied before writing and undone when parsing
    /// (100 for percent).
    pub scale: f64,
}

impl Default for NumberFormat {
    fn default() -> Self {
        Self::new()
    }
}

impl NumberFormat {
    /// "Machine" format: `1234.5`, 0 to 2 places.
    pub fn new() -> Self {
        Self {
            symbols: NumberSymbols::PLAIN,
            min_fraction: 0,
            max_fraction: 2,
            prefix: String::new(),
            suffix: String::new(),
            negative: NegativeStyle::Minus,
            scale: 1.0,
        }
    }

    /// Locale decimal number, 0 to 3 places (like `Intl.NumberFormat`).
    pub fn for_locale(locale: Locale) -> Self {
        Self::new()
            .with_symbols(locale.number_symbols())
            .with_fraction_digits(0, 3)
    }

    /// Local currency of the locale: R$, US$ (`$`), € or ¥, with the currency's places.
    pub fn currency(locale: Locale) -> Self {
        let base = Self::for_locale(locale).with_fraction_digits(2, 2);
        match locale {
            Locale::PtBr => base.with_prefix("R$\u{a0}"),
            Locale::EnUs => base.with_prefix("$"),
            Locale::DeDe | Locale::FrFr | Locale::EsEs => base.with_suffix("\u{a0}€"),
            Locale::JaJp => base.with_prefix("¥").with_fraction_digits(0, 0),
        }
    }

    /// Percent: the value 0.25 appears as `25%` (`25 %` in de, fr and es).
    pub fn percent(locale: Locale) -> Self {
        let base = Self::for_locale(locale)
            .with_fraction_digits(0, 0)
            .with_scale(100.0);
        match locale {
            Locale::DeDe | Locale::FrFr | Locale::EsEs => base.with_suffix("\u{a0}%"),
            Locale::PtBr | Locale::EnUs | Locale::JaJp => base.with_suffix("%"),
        }
    }

    /// Sets the decimal and grouping symbols.
    pub fn with_symbols(mut self, symbols: NumberSymbols) -> Self {
        self.symbols = symbols;
        self
    }

    /// Turns the thousands separator on or off (keeping the locale's).
    pub fn with_grouping(mut self, group: Option<char>) -> Self {
        self.symbols.group = group;
        self
    }

    /// Range of decimal places; `max` is capped at 15 and `min` at `max`.
    pub fn with_fraction_digits(mut self, min: u8, max: u8) -> Self {
        self.max_fraction = max.min(MAX_FRACTION);
        self.min_fraction = min.min(self.max_fraction);
        self
    }

    /// Sets the text written before the number.
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// Sets the text written after the number.
    pub fn with_suffix(mut self, suffix: impl Into<String>) -> Self {
        self.suffix = suffix.into();
        self
    }

    /// Sets how negative numbers are written.
    pub fn with_negative(mut self, negative: NegativeStyle) -> Self {
        self.negative = negative;
        self
    }

    /// Display multiplier; non-finite or zero values become 1.
    pub fn with_scale(mut self, scale: f64) -> Self {
        self.scale = if scale.is_finite() && scale != 0.0 {
            scale
        } else {
            1.0
        };
        self
    }

    /// Formatted text (allocates the `String`; use [`Self::format_into`] to
    /// reuse a buffer).
    pub fn format(&self, value: f64) -> String {
        let mut out = String::new();
        // Escrever numa String nunca falha.
        let _ = self.format_into(value, &mut out);
        out
    }

    /// Writes `value` formatted to `out` without allocating.
    pub fn format_into<W: Write + ?Sized>(&self, value: f64, out: &mut W) -> fmt::Result {
        if value.is_nan() {
            return out.write_str("NaN");
        }
        let scaled = value * self.scale;
        let abs = scaled.abs();
        let max = u32::from(self.max_fraction.min(MAX_FRACTION));
        let pow = 10u128.pow(max);

        // Integer digits (ASCII) and fraction, already rounded.
        let mut int_buf = StackBuf::new();
        let mut fraction: u128 = 0;
        let infinite = abs.is_infinite();
        let rounded = (abs * pow as f64).round();
        if infinite {
            // tratado abaixo
        } else if rounded < 1.0e36 {
            let n = rounded as u128;
            fraction = n % pow;
            write!(int_buf, "{}", n / pow)?;
        } else {
            // Huge values: the integer part is already exact in f64 and there is no fraction.
            write!(int_buf, "{:.0}", abs)?;
        }
        let is_zero = !infinite && int_buf.as_bytes() == b"0" && fraction == 0;
        let negative = scaled.is_sign_negative() && !is_zero;

        if negative {
            out.write_char(match self.negative {
                NegativeStyle::Minus => '-',
                NegativeStyle::Parentheses => '(',
            })?;
        }
        out.write_str(&self.prefix)?;
        if infinite {
            out.write_char('∞')?;
        } else {
            self.write_integer(int_buf.as_bytes(), out)?;
            self.write_fraction(fraction, max, out)?;
        }
        out.write_str(&self.suffix)?;
        if negative && self.negative == NegativeStyle::Parentheses {
            out.write_char(')')?;
        }
        Ok(())
    }

    fn write_integer<W: Write + ?Sized>(&self, digits: &[u8], out: &mut W) -> fmt::Result {
        let size = usize::from(self.symbols.group_size.max(1));
        let min = usize::from(self.symbols.min_grouping.max(1));
        let group = self.symbols.group.filter(|_| digits.len() >= size + min);
        for (index, &digit) in digits.iter().enumerate() {
            let remaining = digits.len() - index;
            if let Some(group) = group {
                if index > 0 && remaining.is_multiple_of(size) {
                    out.write_char(group)?;
                }
            }
            out.write_char(char::from(digit))?;
        }
        Ok(())
    }

    fn write_fraction<W: Write + ?Sized>(
        &self,
        fraction: u128,
        max: u32,
        out: &mut W,
    ) -> fmt::Result {
        let mut digits = [b'0'; MAX_FRACTION as usize];
        let max = (max as usize).min(digits.len());
        let mut rest = fraction;
        if let Some(slots) = digits.get_mut(..max) {
            for slot in slots.iter_mut().rev() {
                *slot = b'0' + (rest % 10) as u8;
                rest /= 10;
            }
        }
        let mut len = max;
        while len > usize::from(self.min_fraction) && digits.get(len - 1) == Some(&b'0') {
            len -= 1;
        }
        if len > 0 {
            out.write_char(self.symbols.decimal)?;
            for &digit in digits.get(..len).unwrap_or_default() {
                out.write_char(char::from(digit))?;
            }
        }
        Ok(())
    }

    /// Parses a text in the format. Accepts the prefix and suffix (optional), a
    /// `-`/`−` sign before or after the prefix, accounting parentheses, spaces at the
    /// ends and any space as separator when the locale's is a space.
    /// Thousands separators only count at correct positions ("1,5" is not 15 in
    /// en-US). The result is divided by `scale`.
    pub fn parse(&self, text: &str) -> Option<f64> {
        let mut s = text.trim();
        let mut negative = false;
        if let Some(inner) = s.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
            negative = true;
            s = inner.trim();
        }
        let mut strip_sign = |s: &mut &str| {
            if let Some(rest) = s.strip_prefix(['-', '−']) {
                negative = !negative;
                *s = rest.trim_start();
                return true;
            }
            false
        };
        // `+` is an optional, single sign (before or after the prefix), without
        // flipping the sign; it does not combine with `-`.
        let mut plus = false;
        let strip_plus = |s: &mut &str, plus: &mut bool| {
            if !*plus {
                if let Some(rest) = s.strip_prefix('+') {
                    *s = rest.trim_start();
                    *plus = true;
                }
            }
        };
        strip_plus(&mut s, &mut plus);
        let mut minus_seen = strip_sign(&mut s);
        let prefix = self.prefix.trim();
        if !prefix.is_empty() {
            if let Some(rest) = s.strip_prefix(prefix) {
                s = rest.trim_start();
            }
        }
        strip_plus(&mut s, &mut plus);
        minus_seen |= strip_sign(&mut s);
        if plus && minus_seen {
            return None;
        }
        let suffix = self.suffix.trim();
        if !suffix.is_empty() {
            if let Some(rest) = s.strip_suffix(suffix) {
                s = rest.trim_end();
            }
        }

        let size = usize::from(self.symbols.group_size.max(1));
        let is_group = |c: char| match self.symbols.group {
            Some(g) if g.is_whitespace() => c.is_whitespace(),
            Some(g) => c == g,
            None => false,
        };
        let mut number = String::with_capacity(s.len());
        let mut digits = 0usize;
        let mut since_group: Option<usize> = None;
        let mut seen_decimal = false;
        for c in s.chars() {
            if c.is_ascii_digit() {
                number.push(c);
                digits += 1;
                if let Some(count) = since_group.as_mut() {
                    *count += 1;
                }
            } else if c == self.symbols.decimal && !seen_decimal {
                if since_group.is_some_and(|count| count != size) {
                    return None;
                }
                since_group = None;
                seen_decimal = true;
                number.push('.');
            } else if is_group(c) && !seen_decimal {
                if digits == 0 || since_group.is_some_and(|count| count != size) {
                    return None;
                }
                since_group = Some(0);
            } else {
                return None;
            }
        }
        if digits == 0 || since_group.is_some_and(|count| count != size) {
            return None;
        }
        let value: f64 = number.parse().ok()?;
        let value = value / self.scale;
        Some(if negative { -value } else { value })
    }
}

/// Byte buffer on the stack for the integer digits (up to 320, enough
/// for `f64::MAX`).
struct StackBuf {
    bytes: [u8; 320],
    len: usize,
}

impl StackBuf {
    fn new() -> Self {
        Self {
            bytes: [0; 320],
            len: 0,
        }
    }

    fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or_default()
    }
}

impl Write for StackBuf {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len + s.len();
        let target = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        target.copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fixed-size writer: proves that `format_into` needs no heap.
    struct Fixed {
        bytes: [u8; 64],
        len: usize,
    }

    impl Write for Fixed {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            let end = self.len + s.len();
            self.bytes
                .get_mut(self.len..end)
                .ok_or(fmt::Error)?
                .copy_from_slice(s.as_bytes());
            self.len = end;
            Ok(())
        }
    }

    fn two(locale: Locale) -> NumberFormat {
        NumberFormat::for_locale(locale).with_fraction_digits(0, 2)
    }

    #[test]
    fn decimal_table_by_locale() {
        let cases: &[(Locale, f64, &str)] = &[
            (Locale::PtBr, 1234.5, "1.234,5"),
            (Locale::PtBr, 1234567.891, "1.234.567,89"),
            (Locale::PtBr, 0.5, "0,5"),
            (Locale::PtBr, 999.0, "999"),
            (Locale::EnUs, 1234.5, "1,234.5"),
            (Locale::EnUs, 1234567.0, "1,234,567"),
            (Locale::DeDe, 1234.5, "1.234,5"),
            (Locale::FrFr, 1234.5, "1\u{202f}234,5"),
            (Locale::EsEs, 1234.5, "1234,5"),
            (Locale::EsEs, 12345.5, "12.345,5"),
            (Locale::JaJp, 1234.5, "1,234.5"),
            (Locale::PtBr, -1234.5, "-1.234,5"),
            (Locale::EnUs, 1e20, "100,000,000,000,000,000,000"),
        ];
        for &(locale, value, expected) in cases {
            assert_eq!(two(locale).format(value), expected, "{locale:?} {value}");
        }
    }

    #[test]
    fn rounding_and_fraction_padding() {
        let f = NumberFormat::new();
        assert_eq!(f.format(0.125), "0.13");
        assert_eq!(f.format(2.675), "2.68");
        assert_eq!(f.format(2.5), "2.5");
        assert_eq!(f.format(1.0), "1");
        assert_eq!(f.clone().with_fraction_digits(0, 0).format(2.5), "3");
        assert_eq!(f.clone().with_fraction_digits(0, 0).format(-2.5), "-3");
        assert_eq!(f.clone().with_fraction_digits(2, 4).format(1.5), "1.50");
        assert_eq!(
            f.clone().with_fraction_digits(2, 4).format(1.23456),
            "1.2346"
        );
        assert_eq!(f.clone().with_fraction_digits(3, 1).format(1.0), "1.0");
        assert_eq!(f.clone().with_fraction_digits(0, 40).max_fraction, 15);
        assert_eq!(f.format(0.999), "1");
        assert_eq!(f.format(9.999), "10");
    }

    #[test]
    fn negatives_zero_and_non_finite() {
        let f = NumberFormat::currency(Locale::PtBr);
        assert_eq!(f.format(-12.5), "-R$\u{a0}12,50");
        let acc = f.clone().with_negative(NegativeStyle::Parentheses);
        assert_eq!(acc.format(-12.5), "(R$\u{a0}12,50)");
        assert_eq!(acc.format(12.5), "R$\u{a0}12,50");
        // -0.001 rounds to zero: no sign.
        assert_eq!(f.format(-0.001), "R$\u{a0}0,00");
        assert_eq!(NumberFormat::new().format(-0.0), "0");
        assert_eq!(NumberFormat::new().format(f64::NAN), "NaN");
        assert_eq!(NumberFormat::new().format(f64::INFINITY), "∞");
        assert_eq!(NumberFormat::new().format(f64::NEG_INFINITY), "-∞");
        let huge = NumberFormat::new().format(1e300);
        assert_eq!(huge.len(), 301);
        assert!(huge.starts_with("1000000000000000"));
        assert_eq!(NumberFormat::new().format(-f64::MAX).len(), 310);
    }

    #[test]
    fn currency_and_percent_presets() {
        let cases: &[(Locale, &str, &str)] = &[
            (Locale::PtBr, "R$\u{a0}1.234,56", "12%"),
            (Locale::EnUs, "$1,234.56", "12%"),
            (Locale::DeDe, "1.234,56\u{a0}€", "12\u{a0}%"),
            (Locale::FrFr, "1\u{202f}234,56\u{a0}€", "12\u{a0}%"),
            (Locale::EsEs, "1234,56\u{a0}€", "12\u{a0}%"),
            (Locale::JaJp, "¥1,235", "12%"),
        ];
        for &(locale, money, percent) in cases {
            assert_eq!(NumberFormat::currency(locale).format(1234.556), money);
            assert_eq!(NumberFormat::percent(locale).format(0.123), percent);
        }
    }

    #[test]
    fn format_into_fixed_buffer_without_heap() {
        let mut out = Fixed {
            bytes: [0; 64],
            len: 0,
        };
        let f = NumberFormat::currency(Locale::EnUs);
        assert!(f.format_into(-9876543.21, &mut out).is_ok());
        assert_eq!(
            std::str::from_utf8(&out.bytes[..out.len]).ok(),
            Some("-$9,876,543.21")
        );
        // A full buffer returns an error instead of panicking.
        let mut tiny = Fixed {
            bytes: [0; 64],
            len: 60,
        };
        assert!(f.format_into(1234.0, &mut tiny).is_err());
    }

    #[test]
    fn parse_table() {
        let pt = two(Locale::PtBr);
        let en = two(Locale::EnUs);
        let cases: &[(&NumberFormat, &str, Option<f64>)] = &[
            (&pt, "1.234,5", Some(1234.5)),
            (&pt, "  1234,5 ", Some(1234.5)),
            (&pt, "-1.234,5", Some(-1234.5)),
            (&pt, "−7", Some(-7.0)),
            (&pt, "(3,5)", Some(-3.5)),
            (&pt, ",5", Some(0.5)),
            (&pt, "12.34", None),
            (&pt, "1.2345", None),
            (&pt, ".123", None),
            (&pt, "1,2,3", None),
            (&pt, "abc", None),
            (&pt, "", None),
            (&pt, "-", None),
            (&en, "1,234.5", Some(1234.5)),
            (&en, "1,5", None),
            (&en, "1.5.5", None),
        ];
        for &(format, text, expected) in cases {
            assert_eq!(format.parse(text), expected, "{text:?}");
        }
        let fr = two(Locale::FrFr);
        assert_eq!(fr.parse("1 234,5"), Some(1234.5));
        assert_eq!(fr.parse("1\u{a0}234,5"), Some(1234.5));
        let brl = NumberFormat::currency(Locale::PtBr);
        assert_eq!(brl.parse("R$ 1.234,56"), Some(1234.56));
        assert_eq!(brl.parse("-R$ 5,00"), Some(-5.0));
        assert_eq!(brl.parse("R$ -5,00"), Some(-5.0));
        assert_eq!(brl.parse("(R$ 5,00)"), Some(-5.0));
        assert_eq!(brl.parse("1.234,56"), Some(1234.56));
        let eur = NumberFormat::currency(Locale::DeDe);
        assert_eq!(eur.parse("1.234,56 €"), Some(1234.56));
        let pct = NumberFormat::percent(Locale::EnUs);
        assert_eq!(pct.parse("25%"), Some(0.25));
    }

    #[test]
    fn round_trips_in_every_locale() {
        let values = [
            0.0, 1.0, -1.0, 0.5, 12.34, -12.34, 999.99, 1000.0, 1234.56, -98765.43, 1e9, 0.01,
        ];
        for locale in Locale::ALL {
            for format in [
                two(locale),
                NumberFormat::currency(locale),
                two(locale).with_negative(NegativeStyle::Parentheses),
                NumberFormat::percent(locale).with_fraction_digits(0, 2),
            ] {
                let digits = i32::from(format.max_fraction);
                for value in values {
                    let text = format.format(value);
                    let expected = (value * format.scale * 10f64.powi(digits)).round()
                        / 10f64.powi(digits)
                        / format.scale;
                    let parsed = format.parse(&text);
                    assert!(
                        parsed.is_some_and(|p| (p - expected).abs() < 1e-9),
                        "{locale:?} {value} -> {text:?} -> {parsed:?}"
                    );
                }
            }
        }
    }
}
