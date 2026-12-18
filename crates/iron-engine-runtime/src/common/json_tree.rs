//! A small JSON value with sorted object keys and its compact writer,
//! read through the shared strict reader ([`parse_into`]). Re-exported as
//! [`super::json::Json`]; `iron_mcp::json::Json` and
//! `iron_engine_ui::declarative::json::Json` are this type.
//!
//! Output is deterministic: keys in sorted order, integers below 9e15
//! without a fraction, other finite numbers in Rust's shortest form,
//! non-finite numbers as `null`, strings escaped by [`escape_into`].

use super::json::escape_into;
use super::json_read::{parse_into, JsonBuilder, JsonParseError, ParseOptions};
use std::collections::BTreeMap;

/// A JSON value. Objects keep their keys sorted (output is deterministic).
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    /// JSON null.
    Null,
    /// JSON boolean.
    Bool(bool),
    /// JSON number, stored as f64.
    Number(f64),
    /// JSON string.
    String(String),
    /// JSON array.
    Array(Vec<Json>),
    /// JSON object with keys in sorted order.
    Object(BTreeMap<String, Json>),
}

impl Json {
    /// Largest document [`Json::parse`] accepts, in bytes (1 MiB).
    pub const MAX_INPUT: usize = 1 << 20;
    /// Deepest nesting of arrays and objects [`Json::parse`] accepts.
    pub const MAX_DEPTH: usize = 64;

    /// Object from `(key, value)` pairs.
    pub fn object<K: Into<String>>(pairs: impl IntoIterator<Item = (K, Json)>) -> Self {
        Self::Object(pairs.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    /// Builds a string value.
    pub fn str(text: impl Into<String>) -> Self {
        Self::String(text.into())
    }

    /// Looks up a key; None unless this is an object containing it.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }

    /// Borrows the text, if this is a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    /// Returns the number, if this is a number.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// Returns the number as u64 when it is a finite non-negative integer up to 9e15.
    pub fn as_u64(&self) -> Option<u64> {
        self.as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0 && n.fract() == 0.0 && *n <= 9.0e15)
            .map(|n| n as u64)
    }

    /// Returns the boolean, if this is a boolean.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Borrows the items, if this is an array.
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
            Self::String(s) => escape_into(out, s),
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
                    escape_into(out, k);
                    out.push(':');
                    v.write(out);
                }
                out.push('}');
            }
        }
    }

    /// Parses `text` (whole input; trailing garbage is an error). The error
    /// carries the line, column and byte offset; its text starts with the
    /// line and column. Limits: [`Json::MAX_INPUT`] bytes,
    /// [`Json::MAX_DEPTH`] levels of nesting; a repeated key is refused.
    pub fn parse(text: &str) -> Result<Json, JsonParseError> {
        let options = ParseOptions::new()
            .max_input(Self::MAX_INPUT)
            .max_depth(Self::MAX_DEPTH);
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
    fn writer_numbers_escapes_and_sorted_keys() {
        let value = Json::object([
            ("z", Json::from(1.0)),
            (
                "a",
                Json::Array(vec![
                    Json::from(2.5),
                    Json::from(-3.0),
                    Json::Number(f64::NAN),
                    Json::Number(1.0e16),
                    Json::from(7_u64),
                    Json::Null,
                    Json::from(true),
                ]),
            ),
            ("m", Json::str("q\"\\\n\r\t\u{1}\u{2028}\u{2029}é")),
        ]);
        assert_eq!(
            value.to_text(),
            r#"{"a":[2.5,-3,null,10000000000000000,7,null,true],"m":"q\"\\\n\r\t\u0001\u2028\u2029é","z":1}"#
        );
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
        let big = format!("\"{}\"", "a".repeat(Json::MAX_INPUT));
        assert!(Json::parse(&big).is_err());
    }

    // A battery of the same hostile inputs in the three JSON readers.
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
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(err.contains("line 3"), "{err}");
        assert!(err.contains("column"), "{err}");
        let err = Json::parse("{\"a\":[1,2")
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(err.contains("line 1") && err.contains("column"), "{err}");
    }

    #[test]
    fn json_parse_error_carries_the_position_and_reason() {
        let err = Json::parse("{\"a\": tru}").err();
        assert_eq!(
            err,
            Some(JsonParseError {
                line: 1,
                column: 7,
                offset: 6,
                message: err.map_or("", |e| e.message),
            })
        );
        assert!(err.is_some_and(|e| !e.message.is_empty()));
        let text = err.map(|e| e.to_string()).unwrap_or_default();
        assert!(text.starts_with("line 1, column 7: "), "{text}");
    }

    #[test]
    fn r64_limits() {
        let deep = "[".repeat(200) + &"]".repeat(200);
        assert!(Json::parse(&deep).is_err());
        let big = " ".repeat(Json::MAX_INPUT + 1);
        assert!(Json::parse(&big).is_err());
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

    /// `cargo test --release -p iron-engine-runtime -- --nocapture r64_bench`; with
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
            // About 7.2 ms in release; the limit leaves room
            // for a slower run.
            let median = times[times.len() / 2];
            assert!(median < 18.0, "1 MiB parse: {median:.3} ms");
        }
    }
}
