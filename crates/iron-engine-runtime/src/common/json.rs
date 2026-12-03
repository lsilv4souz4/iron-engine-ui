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

pub use super::json_read::{
    parse, parse_into, parse_with, DuplicateKeys, JsonBuilder, JsonObject, JsonValue,
    ObjectMembers, ParseError, ParseOptions,
};

/// Appends `value` to `out` as a quoted, escaped JSON string.
pub fn escape_into(out: &mut String, value: &str) {
    use std::fmt::Write as _;
    out.push('"');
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
        let text = format_number(value);
        self.raw(&text);
    }
    /// An unsigned integer.
    pub fn integer(&mut self, value: u64) {
        self.raw(&value.to_string());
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
