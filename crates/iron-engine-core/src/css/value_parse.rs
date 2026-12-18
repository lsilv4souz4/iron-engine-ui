//! [`CssValue::parse`], CSS text to a [`CssValue`]: lengths with
//! their units, `auto`, `calc()` with `+ - * /` and parentheses, `min()`,
//! `max()`, `clamp()` and `env()`, nested in any order.
//!
//! Types follow CSS Values 4: a length times or divided by a number is a
//! length, a number times a number is a number, and a length times a length
//! (or anything divided by a length) is an error, as is adding a number to a
//! length. `*` and `/` bind tighter than `+` and `-`, and `+`/`-` need white
//! space around them (`1px -2px` is two values, an error here).

use super::values::{CssEnvVar, CssValue};

/// Why [`CssValue::parse`] rejected a text.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CssParseError {
    /// Nothing to parse.
    Empty,
    /// The text ended inside an expression.
    UnexpectedEnd,
    /// A character that does not fit at this byte offset.
    Unexpected(usize),
    /// A unit this engine does not know.
    UnknownUnit(String),
    /// A function this engine does not know.
    UnknownFunction(String),
    /// `env()` of an unknown name and no fallback.
    UnknownEnv(String),
    /// A length times a length (`calc(2px * 3px)`): not a length.
    LengthTimesLength,
    /// Division by a length (`calc(10px / 2px)`).
    DivisionByLength,
    /// A number and a length added or compared (`calc(1px + 2)`).
    NumberAndLength,
    /// The value is a plain number where a length is needed (`calc(2 * 3)`);
    /// only a bare `0` is a length.
    NotALength,
    /// more than 32 nested parentheses or functions, or more
    /// than 256 terms. Deeper values would overflow the stack when parsed,
    /// resolved or dropped.
    TooComplex,
    /// `min()`, `max()` or `clamp()` with a percentage among its
    /// arguments (`min(100%, 300px)`). The percentage is of the parent's
    /// size, known only to the layout engine, and a comparison is not a
    /// linear `percent + points` value it can resolve; it is refused instead
    /// of being computed against the window.
    PercentInComparison,
    /// A percentage mixed with another unit (`calc(100% - 16px)`).
    /// The layout engine keeps a length as points *or* a percentage of the
    /// parent: a mix was measured to slow every layout down (see
    /// `iron_layout::Length`). Use a nested box with padding, or a flex
    /// item that grows, for "the parent minus 16 dp".
    PercentWithOtherUnit,
}

impl std::fmt::Display for CssParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "empty value"),
            Self::UnexpectedEnd => write!(f, "unexpected end of the value"),
            Self::Unexpected(at) => write!(f, "unexpected character at byte {at}"),
            Self::UnknownUnit(u) => write!(f, "unknown unit `{u}`"),
            Self::UnknownFunction(n) => write!(f, "unknown function `{n}()`"),
            Self::UnknownEnv(n) => write!(f, "unknown environment value `{n}`"),
            Self::LengthTimesLength => write!(f, "a length times a length is not a length"),
            Self::DivisionByLength => write!(f, "division by a length"),
            Self::NumberAndLength => write!(f, "a number mixed with a length"),
            Self::NotALength => write!(f, "a number where a length is needed"),
            Self::TooComplex => write!(f, "value too deeply nested or too long"),
            Self::PercentInComparison => write!(
                f,
                "`min()`, `max()` and `clamp()` with a percentage are not supported yet \
                 (use units that do not depend on the parent)"
            ),
            Self::PercentWithOtherUnit => write!(
                f,
                "a percentage mixed with another unit is not supported \
                 (`calc(100% - 16px)`: use padding on the parent, or a growing flex item)"
            ),
        }
    }
}

impl std::error::Error for CssParseError {}

/// A parsed term: a plain number or a length.
#[derive(Debug, Clone, PartialEq)]
enum Term {
    Number(f32),
    Length(CssValue),
}

fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// Most parentheses and functions nested in one value.
const MAX_DEPTH: u32 = 32;
/// Most terms in one value.
const MAX_TERMS: u32 = 256;

struct Parser<'a> {
    text: &'a str,
    at: usize,
    /// Parentheses and functions open around the current position.
    depth: u32,
    /// Terms read so far (each one is a node of the value tree).
    terms: u32,
}

impl<'a> Parser<'a> {
    /// Opens one more parenthesis or function.
    fn enter(&mut self) -> Result<(), CssParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            Err(CssParseError::TooComplex)
        } else {
            Ok(())
        }
    }

    fn rest(&self) -> &'a str {
        self.text.get(self.at..).unwrap_or_default()
    }
    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }
    fn skip_space(&mut self) -> bool {
        let rest = self.rest();
        let trimmed = rest.trim_start();
        self.at += rest.len() - trimmed.len();
        rest.len() != trimmed.len()
    }
    fn eat(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) {
            self.at += ch.len_utf8();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, ch: char) -> Result<(), CssParseError> {
        self.skip_space();
        if self.eat(ch) {
            Ok(())
        } else if self.peek().is_none() {
            Err(CssParseError::UnexpectedEnd)
        } else {
            Err(CssParseError::Unexpected(self.at))
        }
    }
    fn ident(&mut self) -> &'a str {
        let rest = self.rest();
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(rest.len());
        self.at += len;
        rest.get(..len).unwrap_or_default()
    }

    /// `sum := product ((' + ' | ' - ') product)*`
    fn sum(&mut self) -> Result<Term, CssParseError> {
        let mut left = self.product()?;
        loop {
            let spaced = self.skip_space();
            let op = match self.peek() {
                Some(op @ ('+' | '-')) => op,
                _ => return Ok(left),
            };
            let save = self.at;
            self.at += 1;
            let after = self.skip_space();
            if !spaced || !after {
                // `+`/`-` need white space on both sides.
                return Err(CssParseError::Unexpected(save));
            }
            let right = self.product()?;
            left = match (left, right) {
                (Term::Number(a), Term::Number(b)) => {
                    Term::Number(finite_or_zero(if op == '+' { a + b } else { a - b }))
                }
                (Term::Length(a), Term::Length(b)) => Term::Length(if op == '+' {
                    CssValue::Add(Box::new(a), Box::new(b))
                } else {
                    CssValue::Sub(Box::new(a), Box::new(b))
                }),
                _ => return Err(CssParseError::NumberAndLength),
            };
        }
    }

    /// `product := unary (('*' | '/') unary)*`
    fn product(&mut self) -> Result<Term, CssParseError> {
        let mut left = self.unary()?;
        loop {
            let save = self.at;
            self.skip_space();
            let op = match self.peek() {
                Some(op @ ('*' | '/')) => op,
                _ => {
                    self.at = save;
                    return Ok(left);
                }
            };
            self.at += 1;
            self.skip_space();
            let right = self.unary()?;
            left = match (op, left, right) {
                ('*', Term::Number(a), Term::Number(b)) => Term::Number(finite_or_zero(a * b)),
                ('*', Term::Length(a), Term::Number(n))
                | ('*', Term::Number(n), Term::Length(a)) => {
                    Term::Length(CssValue::Mul(Box::new(a), n))
                }
                ('*', Term::Length(_), Term::Length(_)) => {
                    return Err(CssParseError::LengthTimesLength)
                }
                (_, Term::Number(a), Term::Number(b)) => Term::Number(finite_or_zero(a / b)),
                (_, Term::Length(a), Term::Number(n)) => {
                    Term::Length(CssValue::Div(Box::new(a), n))
                }
                (_, _, Term::Length(_)) => return Err(CssParseError::DivisionByLength),
            };
        }
    }

    /// A number, a dimension, a parenthesized sum or a function.
    fn unary(&mut self) -> Result<Term, CssParseError> {
        self.terms += 1;
        if self.terms > MAX_TERMS {
            return Err(CssParseError::TooComplex);
        }
        self.skip_space();
        let Some(ch) = self.peek() else {
            return Err(CssParseError::UnexpectedEnd);
        };
        if ch == '(' {
            self.at += 1;
            self.enter()?;
            let inner = self.sum()?;
            self.depth -= 1;
            self.expect(')')?;
            return Ok(inner);
        }
        if ch.is_ascii_digit() || matches!(ch, '.' | '+' | '-') {
            // A sign followed by a letter is a function or ident, not a number.
            let signed_ident = matches!(ch, '+' | '-')
                && self
                    .rest()
                    .chars()
                    .nth(1)
                    .is_some_and(|c| !(c.is_ascii_digit() || c == '.'));
            if !signed_ident {
                return self.dimension();
            }
        }
        if ch.is_ascii_alphabetic() {
            let start = self.at;
            let name = self.ident();
            if self.eat('(') {
                self.enter()?;
                let value = self.function(name);
                self.depth -= 1;
                return value.map(Term::Length);
            }
            return if name.eq_ignore_ascii_case("auto") {
                Err(CssParseError::Unexpected(start))
            } else {
                Err(CssParseError::UnknownFunction(name.to_owned()))
            };
        }
        Err(CssParseError::Unexpected(self.at))
    }

    fn dimension(&mut self) -> Result<Term, CssParseError> {
        let start = self.at;
        let rest = self.rest();
        let mut len = 0;
        let bytes = rest.as_bytes();
        if matches!(bytes.first(), Some(b'+' | b'-')) {
            len += 1;
        }
        let digits = |from: usize| {
            bytes
                .get(from..)
                .map_or(0, |b| b.iter().take_while(|c| c.is_ascii_digit()).count())
        };
        let int = digits(len);
        len += int;
        let mut frac = 0;
        if bytes.get(len) == Some(&b'.') {
            frac = digits(len + 1);
            if frac > 0 {
                len += 1 + frac;
            }
        }
        if int + frac == 0 {
            return Err(CssParseError::Unexpected(start));
        }
        if matches!(bytes.get(len), Some(b'e' | b'E'))
            && bytes
                .get(len + 1)
                .is_some_and(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-'))
        {
            let sign = usize::from(matches!(bytes.get(len + 1), Some(b'+' | b'-')));
            let exp = digits(len + 1 + sign);
            if exp > 0 {
                len += 1 + sign + exp;
            }
        }
        let value: f32 = rest
            .get(..len)
            .and_then(|n| n.parse().ok())
            .filter(|v: &f32| v.is_finite())
            .ok_or(CssParseError::Unexpected(start))?;
        self.at += len;
        if self.eat('%') {
            return Ok(Term::Length(CssValue::Percent(value)));
        }
        let unit = self.ident();
        if unit.is_empty() {
            return Ok(Term::Number(value));
        }
        let lower = unit.to_ascii_lowercase();
        let length = match lower.as_str() {
            "px" => CssValue::Px(value),
            "dp" => CssValue::Dp(value),
            "rem" => CssValue::Rem(value),
            "em" => CssValue::Em(value),
            "vw" => CssValue::Vw(value),
            "vh" => CssValue::Vh(value),
            "vmin" => CssValue::Vmin(value),
            "vmax" => CssValue::Vmax(value),
            "svh" => CssValue::Svh(value),
            "lvh" => CssValue::Lvh(value),
            "dvh" => CssValue::Dvh(value),
            "svw" => CssValue::Svw(value),
            "lvw" => CssValue::Lvw(value),
            "dvw" => CssValue::Dvw(value),
            _ => return Err(CssParseError::UnknownUnit(unit.to_owned())),
        };
        Ok(Term::Length(length))
    }

    /// Comma-separated lengths up to `)`.
    fn arguments(&mut self) -> Result<Vec<CssValue>, CssParseError> {
        let mut out = Vec::new();
        loop {
            match self.sum()? {
                Term::Length(v) => out.push(v),
                Term::Number(_) => return Err(CssParseError::NumberAndLength),
            }
            self.skip_space();
            if self.eat(',') {
                continue;
            }
            self.expect(')')?;
            return Ok(out);
        }
    }

    fn function(&mut self, name: &str) -> Result<CssValue, CssParseError> {
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "calc" => {
                let inner = self.sum()?;
                self.expect(')')?;
                match inner {
                    Term::Length(v) => Ok(v),
                    Term::Number(_) => Err(CssParseError::NotALength),
                }
            }
            "min" | "max" | "clamp" => {
                let args = self.arguments()?;
                // See `CssParseError::PercentInComparison`.
                if args.iter().any(CssValue::contains_percent) {
                    return Err(CssParseError::PercentInComparison);
                }
                match lower.as_str() {
                    "min" => Ok(CssValue::Min(args)),
                    "max" => Ok(CssValue::Max(args)),
                    _ => {
                        let mut args = args.into_iter();
                        match (args.next(), args.next(), args.next(), args.next()) {
                            (Some(min), Some(preferred), Some(max), None) => Ok(CssValue::Clamp {
                                min: Box::new(min),
                                preferred: Box::new(preferred),
                                max: Box::new(max),
                            }),
                            _ => Err(CssParseError::Unexpected(self.at)),
                        }
                    }
                }
            }
            "env" => {
                self.skip_space();
                let env_name = self.ident();
                self.skip_space();
                let fallback = if self.eat(',') {
                    match self.sum()? {
                        Term::Length(v) => Some(v),
                        Term::Number(_) => return Err(CssParseError::NotALength),
                    }
                } else {
                    None
                };
                self.expect(')')?;
                match (CssEnvVar::from_name(env_name), fallback) {
                    (Some(var), _) => Ok(CssValue::Env(var)),
                    (None, Some(fallback)) => Ok(fallback),
                    (None, None) => Err(CssParseError::UnknownEnv(env_name.to_owned())),
                }
            }
            _ => Err(CssParseError::UnknownFunction(name.to_owned())),
        }
    }
}

impl CssValue {
    /// Parses a CSS length: `auto`, `0`, a dimension (`16px`, `2rem`,
    /// `50%`, `100dvh`, ...) or a math function (`calc()`, `min()`, `max()`,
    /// `clamp()`, `env()`), nested freely:
    ///
    /// ```
    /// use iron_engine_core::css::values::CssValue;
    /// let v = CssValue::parse("calc(100dvh - 2 * 16px)");
    /// assert!(v.is_ok());
    /// assert!(CssValue::parse("calc(2px * 3px)").is_err());
    /// ```
    ///
    /// Unknown `env()` names take their fallback (`env(foo, 8px)`). See
    /// [`CssValue::Div`] for division by zero.
    pub fn parse(text: &str) -> Result<CssValue, CssParseError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(CssParseError::Empty);
        }
        if trimmed.eq_ignore_ascii_case("auto") {
            return Ok(CssValue::Auto);
        }
        let mut parser = Parser {
            text: trimmed,
            at: 0,
            depth: 0,
            terms: 0,
        };
        let value = match parser.unary()? {
            Term::Length(v) => v,
            Term::Number(0.0) => CssValue::Px(0.0),
            Term::Number(_) => return Err(CssParseError::NotALength),
        };
        parser.skip_space();
        if parser.at < trimmed.len() {
            return Err(CssParseError::Unexpected(parser.at));
        }
        // See `CssParseError::PercentWithOtherUnit`.
        if value.contains_percent() && value.contains_non_percent() {
            return Err(CssParseError::PercentWithOtherUnit);
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::values::{CssContext, CssEnv};

    fn px(text: &str, ctx: &CssContext) -> Result<f32, String> {
        CssValue::parse(text)
            .map_err(|e| e.to_string())?
            .resolve_px(ctx)
            .ok_or_else(|| "unresolved".to_owned())
    }

    /// A 400 x 800 phone with a 24 dp status bar and a 48 dp gesture bar.
    fn phone(keyboard: f32) -> CssContext {
        CssContext::new(400.0, 800.0).with_env(CssEnv::new([24.0, 0.0, 48.0, 0.0], keyboard))
    }

    #[test]
    fn dynamic_viewport_height_follows_the_keyboard() -> Result<(), String> {
        let expr = "calc(100dvh - 2 * 16px)";
        // Hidden: 800 - 24 - 48 = 728, minus 32.
        assert_eq!(px(expr, &phone(0.0))?, 696.0);
        // Shown (300 dp from the window edge, over the gesture bar).
        assert_eq!(px(expr, &phone(300.0))?, 800.0 - 24.0 - 300.0 - 32.0);
        // A keyboard lower than the gesture bar takes nothing more.
        assert_eq!(px(expr, &phone(20.0))?, 696.0);
        Ok(())
    }

    #[test]
    fn small_and_large_viewports_ignore_whether_the_keyboard_is_up() -> Result<(), String> {
        let hidden = phone(0.0)
            .with_env(CssEnv::new([24.0, 0.0, 48.0, 0.0], 0.0).with_keyboard_shown_height(300.0));
        let shown = phone(300.0);
        for ctx in [hidden, shown] {
            assert_eq!(px("100lvh", &ctx)?, 800.0);
            assert_eq!(px("100vh", &ctx)?, 800.0, "vh is the large viewport");
            assert_eq!(px("100svh", &ctx)?, 800.0 - 24.0 - 300.0);
            assert_eq!(px("50lvw", &ctx)?, 200.0);
        }
        assert_eq!(px("100dvh", &hidden)?, 728.0);
        assert_eq!(px("100dvh", &shown)?, 476.0);
        // Side bars narrow the small and dynamic widths only.
        let side = CssContext::new(800.0, 400.0).with_env(CssEnv::new([0.0, 40.0, 0.0, 60.0], 0.0));
        assert_eq!(px("100svw", &side)?, 700.0);
        assert_eq!(px("100dvw", &side)?, 700.0);
        assert_eq!(px("100lvw", &side)?, 800.0);
        assert_eq!(px("10vmin", &side)?, 40.0);
        assert_eq!(px("10vmax", &side)?, 80.0);
        Ok(())
    }

    #[test]
    fn env_values_read_the_safe_areas_and_the_keyboard() -> Result<(), String> {
        let ctx = phone(300.0);
        assert_eq!(px("env(safe-area-inset-top)", &ctx)?, 24.0);
        assert_eq!(px("env(SAFE-AREA-INSET-BOTTOM)", &ctx)?, 48.0);
        assert_eq!(px("env(keyboard-inset-height)", &ctx)?, 300.0);
        assert_eq!(
            px("calc(env(safe-area-inset-top) + 8px)", &ctx)?,
            32.0,
            "inside calc"
        );
        assert_eq!(px("env(no-such-thing, 12px)", &ctx)?, 12.0, "fallback");
        assert_eq!(
            CssValue::parse("env(no-such-thing)"),
            Err(CssParseError::UnknownEnv("no-such-thing".into()))
        );
        let bad = CssEnv::new([f32::NAN, -4.0, f32::INFINITY, 2.0], -1.0);
        assert_eq!(bad.safe_area, [0.0, 0.0, 0.0, 2.0]);
        assert_eq!(bad.keyboard_height, 0.0);
        Ok(())
    }

    #[test]
    fn multiply_and_divide_bind_tighter_and_nest() -> Result<(), String> {
        let ctx = CssContext::new(400.0, 800.0);
        assert_eq!(px("calc(10px + 2 * 3px)", &ctx)?, 16.0);
        assert_eq!(px("calc(10px + 3px * 2)", &ctx)?, 16.0);
        assert_eq!(px("calc((10px + 2px) * 3)", &ctx)?, 36.0);
        assert_eq!(px("calc(100px / 4 * 2)", &ctx)?, 50.0, "left to right");
        assert_eq!(px("calc(2 * 3 * 4px)", &ctx)?, 24.0);
        assert_eq!(px("calc(100px - 10px - 20px)", &ctx)?, 70.0);
        assert_eq!(px("calc(100px - (10px - 20px))", &ctx)?, 110.0);
        assert_eq!(px("calc(-2 * -5px)", &ctx)?, 10.0);
        assert_eq!(px("calc(1.5e1px / 3)", &ctx)?, 5.0);
        // A percentage has no base outside the layout engine; it
        // stays a percentage of the parent (it used to be 50% of the window).
        assert_eq!(
            CssValue::parse("calc(50% / 2)").map(|v| v.to_length(&ctx)),
            Ok(crate::layout::Length::Percent(25.0))
        );
        assert!(px("calc(50% / 2)", &ctx).is_err());
        assert_eq!(
            px("calc(min(10px, 2 * 4px) + max(1px, calc(2px * 2)))", &ctx)?,
            12.0
        );
        assert_eq!(px("clamp(10px, 50vw, 300px)", &ctx)?, 200.0);
        assert_eq!(px("clamp(10px, 1vw, 300px)", &ctx)?, 10.0);
        // MIN wins over a smaller MAX (CSS), instead of panicking.
        assert_eq!(px("clamp(50px, 10px, 20px)", &ctx)?, 50.0);
        assert_eq!(px("min(100vw / 2, 150px)", &ctx)?, 150.0);
        assert_eq!(CssValue::parse("0"), Ok(CssValue::Px(0.0)));
        assert_eq!(CssValue::parse(" auto "), Ok(CssValue::Auto));
        assert_eq!(
            CssValue::parse("calc(2 * 16px)"),
            Ok(CssValue::Mul(Box::new(CssValue::Px(16.0)), 2.0))
        );
        Ok(())
    }

    #[test]
    fn division_by_zero_resolves_to_zero() -> Result<(), String> {
        let ctx = CssContext::new(400.0, 800.0);
        assert_eq!(px("calc(10px / 0)", &ctx)?, 0.0);
        assert_eq!(px("calc(10px / (2 - 2))", &ctx)?, 0.0);
        assert_eq!(px("calc(20px + 10px / 0)", &ctx)?, 20.0);
        assert_eq!(px("calc(10px * (1 / 0))", &ctx)?, 0.0);
        let typed = CssValue::Div(Box::new(CssValue::Px(10.0)), 0.0);
        assert_eq!(typed.resolve_px(&ctx), Some(0.0));
        Ok(())
    }

    #[test]
    fn type_errors_and_syntax_errors_are_rejected() {
        use CssParseError as E;
        let err = |s: &str| CssValue::parse(s).err();
        assert_eq!(err("calc(2px * 3px)"), Some(E::LengthTimesLength));
        assert_eq!(err("calc(10px / 2px)"), Some(E::DivisionByLength));
        assert_eq!(err("calc(10 / 2px)"), Some(E::DivisionByLength));
        assert_eq!(err("calc(1px + 2)"), Some(E::NumberAndLength));
        assert_eq!(err("min(1px, 2)"), Some(E::NumberAndLength));
        assert_eq!(err("calc(2 * 3)"), Some(E::NotALength));
        assert_eq!(err("12"), Some(E::NotALength));
        assert_eq!(err("calc(10px -2px)"), Some(E::Unexpected(10)));
        assert_eq!(err("calc(10px+2px)").map(|_| ()), Some(()));
        assert_eq!(err("3furlongs"), Some(E::UnknownUnit("furlongs".into())));
        assert_eq!(err("sqrt(4px)"), Some(E::UnknownFunction("sqrt".into())));
        assert_eq!(err("calc(1px + 2px"), Some(E::UnexpectedEnd));
        assert_eq!(err("calc(1px))").map(|_| ()), Some(()));
        assert_eq!(err("10px 20px").map(|_| ()), Some(()));
        assert_eq!(err("clamp(1px, 2px)").map(|_| ()), Some(()));
        assert_eq!(err(""), Some(E::Empty));
    }

    /// hostile values are refused instead of overflowing the
    /// stack, and values out of the `f32` range never reach layout.
    #[test]
    fn deep_long_and_infinite_values_are_refused() {
        let deep = format!("calc({}1px{})", "(".repeat(50_000), ")".repeat(50_000));
        assert_eq!(CssValue::parse(&deep), Err(CssParseError::TooComplex));
        let nested = format!("{}1px{}", "min(".repeat(40), ")".repeat(40));
        assert_eq!(CssValue::parse(&nested), Err(CssParseError::TooComplex));
        let long = format!("calc(1px{})", " + 1px".repeat(50_000));
        assert_eq!(CssValue::parse(&long), Err(CssParseError::TooComplex));
        let fine = format!("calc({}1px{})", "(".repeat(30), ")".repeat(30));
        assert!(CssValue::parse(&fine).is_ok());
        assert!(CssValue::parse("1e39px").is_err());
        let ctx = CssContext::new(100.0, 100.0);
        let huge = CssValue::Add(Box::new(CssValue::Px(3e38)), Box::new(CssValue::Px(3e38)));
        assert_eq!(huge.resolve_px(&ctx), None);
        assert_eq!(CssValue::Px(f32::NAN).resolve_px(&ctx), None);
    }
}
