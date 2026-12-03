//! Small JSON value and writer; the reader is
//! `iron_engine_runtime::common::json` (strict RFC 8259, line and column in errors).
//! Limits: 1 MiB input, nesting depth 64. Numbers are `f64`.

use iron_engine_runtime::common::json::{parse_into, JsonBuilder, ParseError, ParseOptions};
use std::collections::BTreeMap;

/// A JSON value. Objects keep their keys sorted (output is deterministic).
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    /// `null`.
    Null,
    /// Boolean.
    Bool(bool),
    /// Number (always `f64`).
    Number(f64),
    /// Text.
    String(String),
    /// List of values.
    Array(Vec<Json>),
    /// Object, with sorted keys.
    Object(BTreeMap<String, Json>),
}

/// Largest accepted document, in bytes.
pub const MAX_INPUT: usize = 1 << 20;
/// Deepest accepted nesting of arrays and objects.
const MAX_DEPTH: usize = 64;

impl Json {
    /// Object from `(key, value)` pairs.
    pub fn object<K: Into<String>>(pairs: impl IntoIterator<Item = (K, Json)>) -> Self {
        Self::Object(pairs.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    /// Text from `&str` or `String`.
    pub fn str(text: impl Into<String>) -> Self {
        Self::String(text.into())
    }

    /// Value of key `key`, if this is an object that contains it.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }

    /// Text, if this is a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    /// Number, if this is a number.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// Non-negative exact integer (up to 9e15), if this is a representable number.
    pub fn as_u64(&self) -> Option<u64> {
        self.as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0 && n.fract() == 0.0 && *n <= 9.0e15)
            .map(|n| n as u64)
    }

    /// Boolean, if this is `true` or `false`.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Items, if this is an array.
    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Compact text.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Number(n) if n.is_finite() => {
                if n.fract() == 0.0 && n.abs() < 9.0e15 {
                    out.push_str(&format!("{}", *n as i64));
                } else {
                    out.push_str(&format!("{n}"));
                }
            }
            Self::Number(_) => out.push_str("null"),
            Self::String(s) => write_string(s, out),
            Self::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Self::Object(map) => {
                out.push('{');
                for (i, (k, v)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_string(k, out);
                    out.push(':');
                    v.write(out);
                }
                out.push('}');
            }
        }
    }

    /// Parses `text` (whole input; trailing garbage is an error). The error
    /// text starts with the line and column. Limits: [`MAX_INPUT`] bytes, 64
    /// levels of nesting; a repeated key is refused.
    pub fn parse(text: &str) -> Result<Json, String> {
        Self::parse_located(text).map_err(|e| e.to_string())
    }

    /// Like [`Json::parse`], with the error as a [`ParseError`] (line, column,
    /// message).
    pub fn parse_located(text: &str) -> Result<Json, ParseError> {
        let options = ParseOptions::new()
            .max_input(MAX_INPUT)
            .max_depth(MAX_DEPTH);
        parse_into(text, &options, &mut Build)
    }
}

/// Builds [`Json`] (sorted objects) straight from the shared reader.
struct Build;

impl JsonBuilder for Build {
    type Value = Json;
    type Array = Vec<Json>;
    type Object = BTreeMap<String, Json>;

    fn null(&mut self) -> Json {
        Json::Null
    }
    fn boolean(&mut self, value: bool) -> Json {
        Json::Bool(value)
    }
    fn number(&mut self, value: f64) -> Json {
        Json::Number(value)
    }
    fn string(&mut self, value: String) -> Json {
        Json::String(value)
    }
    fn array(&mut self) -> Vec<Json> {
        Vec::new()
    }
    fn array_push(&mut self, array: &mut Vec<Json>, item: Json) {
        array.push(item);
    }
    fn array_end(&mut self, array: Vec<Json>) -> Json {
        Json::Array(array)
    }
    fn object(&mut self) -> BTreeMap<String, Json> {
        BTreeMap::new()
    }
    fn object_insert(
        &mut self,
        object: &mut BTreeMap<String, Json>,
        key: String,
        value: Json,
    ) -> bool {
        object.insert(key, value).is_some()
    }
    fn object_end(&mut self, object: BTreeMap<String, Json>) -> Json {
        Json::Object(object)
    }
}

impl From<&str> for Json {
    fn from(s: &str) -> Self {
        Self::String(s.to_owned())
    }
}
impl From<String> for Json {
    fn from(s: String) -> Self {
        Self::String(s)
    }
}
impl From<bool> for Json {
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}
impl From<f64> for Json {
    fn from(n: f64) -> Self {
        Self::Number(n)
    }
}
impl From<u64> for Json {
    fn from(n: u64) -> Self {
        Self::Number(n as f64)
    }
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let text = r#"{"a":[1,2.5,-3e2,true,false,null],"b":"x\"y\\z\n\u00e9\ud83d\ude00","c":{}}"#;
        let value = Json::parse(text);
        assert!(value.is_ok());
        let value = value.unwrap_or(Json::Null);
        assert_eq!(value.get("b").and_then(Json::as_str), Some("x\"y\\z\né😀"));
        let again = Json::parse(&value.to_text());
        assert_eq!(again, Ok(value));
    }

    #[test]
    fn hostile_inputs_fail_cleanly() {
        for bad in [
            "",
            "{",
            "[1,]",
            "{\"a\" 1}",
            "\"\\u12\"",
            "\"\\ud800\"",
            "nul",
            "1 2",
            "\"\u{1}\"",
            "1e999",
            "{\"a\":1,}",
        ] {
            assert!(Json::parse(bad).is_err(), "{bad:?}");
        }
        let deep = "[".repeat(100) + &"]".repeat(100);
        assert!(Json::parse(&deep).is_err());
        let big = format!("\"{}\"", "a".repeat(MAX_INPUT));
        assert!(Json::parse(&big).is_err());
    }

    // Battery: the same hostile inputs in the three JSON readers.
    #[test]
    fn r64_strict_grammar_rejects_bad_escapes_and_numbers() {
        for bad in [
            r#""\u+041""#,
            r#""\u-041""#,
            r#""\u 041""#,
            r#""\uD83D\u+E00""#,
            r#""\ude00""#,
            "01",
            "-01",
            "1.",
            "-",
            "1e",
            "1e+",
            ".5",
            "+1",
            "1.e3",
            "[1.]",
            "[01]",
        ] {
            assert!(Json::parse(bad).is_err(), "{bad:?} must be rejected");
        }
        for good in ["0", "-0", "0.5", "1e5", "1E-5", "10", "-1.25e+2"] {
            assert!(Json::parse(good).is_ok(), "{good:?} must be accepted");
        }
    }

    #[test]
    fn r64_duplicate_key_is_rejected() {
        assert!(
            Json::parse(r#"{"a":1,"a":2}"#).is_err(),
            "a repeated key must be an error"
        );
        assert!(Json::parse(r#"{"a":1,"b":{"a":2}}"#).is_ok());
    }

    #[test]
    fn r64_error_says_line_and_column() {
        let err = Json::parse("{\n\"a\": 1,\n\"b\": \"abc")
            .err()
            .unwrap_or_default();
        assert!(err.contains("line 3"), "{err}");
        assert!(err.contains("column"), "{err}");
        let err = Json::parse("{\"a\":[1,2").err().unwrap_or_default();
        assert!(err.contains("line 1") && err.contains("column"), "{err}");
    }

    #[test]
    fn r64_limits() {
        let deep = "[".repeat(200) + &"]".repeat(200);
        assert!(Json::parse(&deep).is_err());
        let big = " ".repeat(MAX_INPUT + 1);
        assert!(Json::parse(&big).is_err());
    }

    #[test]
    fn r64_load_str_reports_the_real_line() {
        use crate::declarative::{load_str, Format, ScreenLoadError};
        let result = load_str("{\n\"a\": 1,\n\"b\": \"abc", Format::Json);
        assert!(
            matches!(result, Err(ScreenLoadError::Parse { .. })),
            "{result:?}"
        );
        if let Err(ScreenLoadError::Parse { line, message }) = result {
            assert_eq!(line, 3, "{message}");
            assert!(message.contains("column"), "{message}");
        }
    }

    /// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
    /// battery sets it, alone and in release).
    fn time_budgets() -> bool {
        std::env::var_os("IRON_TIME_BUDGETS").is_some()
    }

    /// About 1 MiB of objects, numbers and strings with escapes.
    fn bench_document() -> String {
        let mut out = String::from("[");
        let mut i = 0;
        while out.len() < 1_000_000 {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"id\":{i},\"name\":\"item \\\"{i}\\\"\\n\\u00e9\\ud83d\\ude00 tab\\t\",\"x\":{}.25,\"y\":-{}e-3,\"on\":true,\"none\":null,\"tags\":[\"a\",\"bb\",\"ccc\"],\"box\":{{\"w\":{i},\"h\":2}}}}",
                i % 1000,
                i % 77
            ));
            i += 1;
        }
        out.push(']');
        out
    }

    /// `cargo test --release -p <crate> -- --nocapture r64_bench`; with
    /// `IRON_TIME_BUDGETS` set the median is held to a budget.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
    fn r64_bench_parse_1mib() {
        let text = bench_document();
        let mut times = Vec::new();
        for _ in 0..25 {
            let start = std::time::Instant::now();
            let value = std::hint::black_box(Json::parse(std::hint::black_box(&text)));
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            assert!(value.is_ok());
        }
        times.sort_by(|a, b| a.total_cmp(b));
        println!(
            "R64_BENCH {} bytes median {:.3} ms min {:.3} ms",
            text.len(),
            times[times.len() / 2],
            times[0]
        );
        if time_budgets() {
            // About 7.1 ms here (release, Windows); the limit leaves room
            // for a slower run.
            let median = times[times.len() / 2];
            assert!(median < 18.0, "1 MiB parse: {median:.3} ms");
        }
    }
}
