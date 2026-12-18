//! Minimal JSON writing without a serializer crate.
//!
//! [`JsonWriter`] tracks commas and, optionally, indentation. [`escape_into`]
//! and [`quote`] escape one string the same way everywhere: `"`, `\`, `\n`,
//! `\r`, `\t`, other control characters and U+2028/U+2029 (which break
//! JavaScript string literals) are escaped.
//!
//! Reading is here too: [`parse`] is the one strict RFC 8259 reader of the
//! workspace (see [`ParseOptions`]: size and depth limits, repeated keys,
//! errors with line and column).
//!
//! [`Json`] is the small value with sorted object keys and a deterministic
//! compact writer that the MCP server and the declarative screens share;
//! [`JsonValue`] keeps object members in document order.

pub use super::json_read::{
    parse, parse_into, parse_with, DuplicateKeys, JsonBuilder, JsonObject, JsonParseError,
    JsonValue, ObjectMembers, ParseOptions,
};
pub use super::json_tree::Json;

/// Appends `value` to `out` as a quoted, escaped JSON string.
///
/// Scans bytes and copies each run of characters that need no escape in one
/// `push_str`. Only ASCII bytes (`"`, `\`, controls) and the three-byte
/// sequences of U+2028/U+2029 (`E2 80 A8`/`E2 80 A9`) are escaped; both
/// start on a character boundary, so every slice below is valid UTF-8.
pub fn escape_into(out: &mut String, value: &str) {
    use std::fmt::Write as _;
    out.reserve(value.len() + 2);
    out.push('"');
    let bytes = value.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        // Eight bytes at a time while none of them can start an escape.
        if let Some(word) = bytes.get(i..i + 8) {
            if !word_may_escape(word) {
                i += 8;
                continue;
            }
        }
        let (code, len): (u32, usize) = match b {
            b'"' | b'\\' | 0x00..=0x1f => (u32::from(b), 1),
            0xe2 if bytes.get(i + 1) == Some(&0x80)
                && matches!(bytes.get(i + 2), Some(0xa8 | 0xa9)) =>
            {
                (
                    0x2000 + u32::from(bytes.get(i + 2).copied().unwrap_or(0xa8)) - 0x80,
                    3,
                )
            }
            _ => {
                i += 1;
                continue;
            }
        };
        out.push_str(value.get(start..i).unwrap_or_default());
        match code {
            0x22 => out.push_str("\\\""),
            0x5c => out.push_str("\\\\"),
            0x0a => out.push_str("\\n"),
            0x0d => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            code => {
                let _ = write!(out, "\\u{code:04x}");
            }
        }
        i += len;
        start = i;
    }
    out.push_str(value.get(start..).unwrap_or_default());
    out.push('"');
}

/// SWAR check ("SIMD within a register", the scan memchr and simd-json use
/// without vector instructions): false only when none of the 8 bytes is
/// `"`, `\`, a control byte (< 0x20) or 0xE2 (the first byte of
/// U+2028/U+2029). Each test is exact about whether some byte matches.
fn word_may_escape(word: &[u8]) -> bool {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGHS: u64 = 0x8080_8080_8080_8080;
    let mut eight = [0u8; 8];
    eight.copy_from_slice(word);
    let x = u64::from_le_bytes(eight);
    // Some byte is below `n` (n <= 0x80).
    let below = |n: u64| x.wrapping_sub(ONES * n) & !x & HIGHS;
    // Some byte equals `n`: a zero byte in `x ^ n...`.
    let equal = |n: u64| {
        let y = x ^ (ONES * n);
        y.wrapping_sub(ONES) & !y & HIGHS
    };
    (below(0x20) | equal(0x22) | equal(0x5c) | equal(0xe2)) != 0
}

/// `value` as a quoted, escaped JSON string.
pub fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    escape_into(&mut out, value);
    out
}

/// Up to three decimals, trailing zeros removed; non-finite values become
/// `null`, and `-0` becomes `0`.
pub fn format_number(value: f64) -> String {
    let mut out = String::new();
    format_number_into(&mut out, value);
    out
}

/// [`format_number`] appended to `out`, without a temporary `String`.
pub(crate) fn format_number_into(out: &mut String, value: f64) {
    use std::fmt::Write as _;
    if !value.is_finite() {
        out.push_str("null");
        return;
    }
    let start = out.len();
    if value.fract() == 0.0 && value.abs() < 1e15 {
        let _ = write!(out, "{value:.0}");
    } else {
        let _ = write!(out, "{value:.3}");
        // Trailing zeros, then a bare point ("1.500" -> "1.5", "2.000" -> "2").
        let kept = out.get(start..).map_or(0, |text| {
            text.trim_end_matches('0').trim_end_matches('.').len()
        });
        out.truncate(start + kept);
    }
    if out.get(start..) == Some("-0") {
        out.truncate(start);
        out.push('0');
    }
}

/// Streaming JSON writer: tracks commas and (optionally) indentation.
#[derive(Debug)]
pub struct JsonWriter {
    out: String,
    pretty: bool,
    depth: usize,
    need_comma: bool,
    after_key: bool,
}

impl JsonWriter {
    /// A writer; `pretty` indents with two spaces and ends with a newline.
    pub fn new(pretty: bool) -> Self {
        Self::with_capacity(pretty, 16 * 1024)
    }
    /// A writer with a starting buffer of `capacity` bytes.
    pub fn with_capacity(pretty: bool, capacity: usize) -> Self {
        Self {
            out: String::with_capacity(capacity),
            pretty,
            depth: 0,
            need_comma: false,
            after_key: false,
        }
    }
    /// The finished document.
    pub fn finish(mut self) -> String {
        if self.pretty {
            self.out.push('\n');
        }
        self.out
    }
    fn newline(&mut self) {
        if self.pretty {
            self.out.push('\n');
            for _ in 0..self.depth {
                self.out.push_str("  ");
            }
        }
    }
    fn begin_value(&mut self) {
        if self.after_key {
            self.after_key = false;
            return;
        }
        if self.need_comma {
            self.out.push(',');
        }
        if self.depth > 0 {
            self.newline();
        }
    }
    fn open(&mut self, bracket: char) {
        self.begin_value();
        self.out.push(bracket);
        self.depth += 1;
        self.need_comma = false;
    }
    fn close(&mut self, bracket: char) {
        self.depth = self.depth.saturating_sub(1);
        if self.need_comma {
            self.newline();
        }
        self.out.push(bracket);
        self.need_comma = true;
    }
    /// Opens `{`.
    pub fn begin_object(&mut self) {
        self.open('{');
    }
    /// Closes `}`.
    pub fn end_object(&mut self) {
        self.close('}');
    }
    /// Opens `[`.
    pub fn begin_array(&mut self) {
        self.open('[');
    }
    /// Closes `]`.
    pub fn end_array(&mut self) {
        self.close(']');
    }
    /// Writes an object key; the next value belongs to it.
    pub fn key(&mut self, key: &str) {
        self.begin_value();
        escape_into(&mut self.out, key);
        self.out.push(':');
        if self.pretty {
            self.out.push(' ');
        }
        self.after_key = true;
        self.need_comma = false;
    }
    /// Writes already-valid JSON text as one value.
    pub fn raw(&mut self, text: &str) {
        self.begin_value();
        self.out.push_str(text);
        self.need_comma = true;
    }
    /// A string value.
    pub fn string(&mut self, value: &str) {
        self.begin_value();
        escape_into(&mut self.out, value);
        self.need_comma = true;
    }
    /// A number, formatted by [`format_number`].
    pub fn number(&mut self, value: f64) {
        self.begin_value();
        format_number_into(&mut self.out, value);
        self.need_comma = true;
    }
    /// An unsigned integer.
    pub fn integer(&mut self, value: u64) {
        use std::fmt::Write as _;
        self.begin_value();
        let _ = write!(self.out, "{value}");
        self.need_comma = true;
    }
    /// `true` or `false`.
    pub fn boolean(&mut self, value: bool) {
        self.raw(if value { "true" } else { "false" });
    }
    /// `null`.
    pub fn null(&mut self) {
        self.raw("null");
    }
    /// A string, or `null`.
    pub fn opt_string(&mut self, value: Option<&str>) {
        match value {
            Some(v) => self.string(v),
            None => self.null(),
        }
    }
    /// A number, or `null`.
    pub fn opt_number(&mut self, value: Option<f64>) {
        match value {
            Some(v) => self.number(v),
            None => self.null(),
        }
    }
    /// `key` and a string value.
    pub fn field_str(&mut self, key: &str, value: &str) {
        self.key(key);
        self.string(value);
    }
    /// `key` and a number value.
    pub fn field_num(&mut self, key: &str, value: f64) {
        self.key(key);
        self.number(value);
    }
    /// `key` and an integer value.
    pub fn field_int(&mut self, key: &str, value: u64) {
        self.key(key);
        self.integer(value);
    }
    /// `key` and a boolean value.
    pub fn field_bool(&mut self, key: &str, value: bool) {
        self.key(key);
        self.boolean(value);
    }
    /// `key` and a number or `null`.
    pub fn field_opt_num(&mut self, key: &str, value: Option<f64>) {
        self.key(key);
        self.opt_number(value);
    }
    /// `key` and a string or `null`.
    pub fn field_opt_str(&mut self, key: &str, value: Option<&str>) {
        self.key(key);
        self.opt_string(value);
    }
}

#[cfg(test)]
mod tests {
    use super::{format_number, quote, JsonWriter};

    #[test]
    fn escapes_quotes_controls_and_js_line_separators() {
        assert_eq!(quote("a\"b\\c"), r#""a\"b\\c""#);
        assert_eq!(quote("\n\r\t\u{7}"), r#""\n\r\t\u0007""#);
        assert_eq!(quote("x\u{2028}y\u{2029}"), "\"x\\u2028y\\u2029\"");
        assert_eq!(quote("ação 🎬"), "\"ação 🎬\"");
    }

    #[test]
    fn numbers_drop_trailing_zeros_and_non_finite_is_null() {
        assert_eq!(format_number(1.0), "1");
        assert_eq!(format_number(1.25), "1.25");
        assert_eq!(format_number(1.0004), "1");
        assert_eq!(format_number(-0.0001), "0");
        assert_eq!(format_number(-0.0), "0");
        assert_eq!(format_number(f64::NAN), "null");
        assert_eq!(format_number(f64::INFINITY), "null");
    }

    #[test]
    fn compact_and_pretty_documents() {
        let build = |pretty| {
            let mut w = JsonWriter::new(pretty);
            w.begin_object();
            w.field_str("name", "a");
            w.key("list");
            w.begin_array();
            w.integer(1);
            w.null();
            w.end_array();
            w.field_opt_num("x", None);
            w.end_object();
            w.finish()
        };
        assert_eq!(build(false), r#"{"name":"a","list":[1,null],"x":null}"#);
        assert_eq!(
            build(true),
            "{\n  \"name\": \"a\",\n  \"list\": [\n    1,\n    null\n  ],\n  \"x\": null\n}\n"
        );
    }
}

/// The byte-scanning `escape_into` and the in-place `format_number_into`
/// produce exactly what the previous char-by-char and `format!` versions
/// produced (kept here as the reference).
#[cfg(test)]
mod same_output_as_before {
    use super::*;

    fn escape_reference(value: &str) -> String {
        use std::fmt::Write as _;
        let mut out = String::from("\"");
        for c in value.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                    let _ = write!(out, "\\u{:04x}", c as u32);
                }
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    fn number_reference(value: f64) -> String {
        if !value.is_finite() {
            return "null".to_owned();
        }
        if value.fract() == 0.0 && value.abs() < 1e15 {
            let text = format!("{value:.0}");
            return if text == "-0" { "0".to_owned() } else { text };
        }
        let text = format!("{value:.3}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if text == "-0" {
            "0".to_owned()
        } else {
            text.to_owned()
        }
    }

    #[test]
    fn strings_escape_byte_for_byte_like_before() {
        let pieces = [
            "",
            "a",
            "plain text",
            "\"",
            "\\",
            "\n",
            "\r",
            "\t",
            "\u{0}",
            "\u{1f}",
            "\u{7f}",
            "\u{2028}",
            "\u{2029}",
            "\u{2027}",
            "\u{202a}",
            "\u{20ac}",
            "é",
            "ação",
            "日本",
            "🦀",
            "\u{e2}",
            "x\u{2028}y",
            "end\\",
        ];
        let mut cases: Vec<String> = pieces.iter().map(|p| (*p).to_owned()).collect();
        for a in pieces {
            for b in pieces {
                cases.push(format!("{a}{b}"));
                cases.push(format!("{a}-{b}-{a}"));
            }
        }
        cases.extend((0u32..0x300).filter_map(char::from_u32).map(String::from));
        // Long runs: every escapable piece at every offset of an 8-byte word.
        for piece in pieces {
            for pad in 0..17 {
                cases.push(format!(
                    "{}{piece}{}",
                    "a".repeat(pad),
                    "b".repeat(17 - pad)
                ));
            }
        }
        for c in (0u32..0x3000).filter_map(char::from_u32) {
            cases.push(format!("0123456{c}89abcdef"));
        }
        for case in &cases {
            let mut got = String::from("prefix");
            escape_into(&mut got, case);
            assert_eq!(got, format!("prefix{}", escape_reference(case)), "{case:?}");
            assert_eq!(quote(case), escape_reference(case));
        }
    }

    #[test]
    fn numbers_format_byte_for_byte_like_before() {
        let mut values = vec![
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.5,
            -0.5,
            1.5,
            2.25,
            0.0004,
            -0.0004,
            0.0005,
            -0.0005,
            0.1234,
            1e-9,
            -1e-9,
            999.9995,
            1e14,
            1e15,
            -1e15,
            1e16,
            1.5e16,
            123_456.789,
            f64::MAX,
            f64::MIN,
            f64::MIN_POSITIVE,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut x = 0.000_123_f64;
        while x < 1e18 {
            values.extend([x, -x, x.floor(), x + 0.5]);
            x *= 3.7;
        }
        for v in values {
            assert_eq!(format_number(v), number_reference(v), "{v:e}");
            let mut w = JsonWriter::new(false);
            w.number(v);
            assert_eq!(w.finish(), number_reference(v), "{v:e}");
        }
        let mut w = JsonWriter::new(false);
        w.integer(u64::MAX);
        assert_eq!(w.finish(), u64::MAX.to_string());
    }
}
