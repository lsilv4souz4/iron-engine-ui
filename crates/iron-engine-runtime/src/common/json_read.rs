//! A strict JSON reader (RFC 8259), the one reader behind `iron-mcp`,
//! `iron-engine-ui` (screen files) and `iron-scene3d` (glTF).
//!
//! Separate copies of a reader in each of those crates had the same
//! defects: `\u+041` read as `A`, numbers such as `01`, `1.` or `-` accepted,
//! a repeated key silently taking the last value, and errors without a
//! position. This reader fixes the class:
//!
//! - the grammar is the RFC's: numbers are `-? (0 | [1-9][0-9]*) (. [0-9]+)?
//!   ([eE] [+-]? [0-9]+)?`, `\u` takes exactly four hexadecimal digits and
//!   surrogates must pair;
//! - the input size and the nesting depth are limited ([`ParseOptions`]);
//! - every error carries a 1-based line and column ([`JsonParseError`]);
//! - a repeated key is an error unless the caller asks for
//!   [`DuplicateKeys::LastWins`] (the RFC only says names SHOULD be unique,
//!   and `JSON.parse` keeps the last);
//! - no input makes it panic: the code never indexes, and recursion stops at
//!   the depth limit (itself capped at [`ParseOptions::DEPTH_CEILING`]).
//!
//! Objects keep the order of the document and are searched linearly (a
//! typical object has a handful of members); a caller that needs sorted keys
//! or a map converts [`JsonObject::into_entries`].

use std::collections::HashMap;
use std::fmt;

/// What to do with a repeated key in one object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DuplicateKeys {
    /// Fail with a [`JsonParseError`] at the second key (default: the RFC says
    /// receivers disagree on what a repeated name means, so the safe reading
    /// is to refuse it).
    #[default]
    Reject,
    /// Keep the first position and the last value, as `JSON.parse` does.
    LastWins,
}

/// Limits and choices for [`parse_with`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParseOptions {
    /// Largest accepted text, in bytes (default 1 MiB).
    pub max_input: usize,
    /// Deepest accepted nesting of arrays and objects (default 64). Values
    /// above [`ParseOptions::DEPTH_CEILING`] are lowered to it.
    pub max_depth: usize,
    /// Repeated keys (default [`DuplicateKeys::Reject`]).
    pub duplicate_keys: DuplicateKeys,
}

impl ParseOptions {
    /// Default text limit: 1 MiB.
    pub const DEFAULT_MAX_INPUT: usize = 1 << 20;
    /// Default nesting limit.
    pub const DEFAULT_MAX_DEPTH: usize = 64;
    /// The nesting limit never goes above this, so the recursion of the
    /// reader cannot exhaust a small (web) stack.
    pub const DEPTH_CEILING: usize = 512;

    /// The defaults: 1 MiB, depth 64, repeated keys rejected.
    pub const fn new() -> Self {
        Self {
            max_input: Self::DEFAULT_MAX_INPUT,
            max_depth: Self::DEFAULT_MAX_DEPTH,
            duplicate_keys: DuplicateKeys::Reject,
        }
    }

    /// Sets [`max_input`](Self::max_input).
    #[must_use]
    pub const fn max_input(mut self, bytes: usize) -> Self {
        self.max_input = bytes;
        self
    }

    /// Sets [`max_depth`](Self::max_depth).
    #[must_use]
    pub const fn max_depth(mut self, depth: usize) -> Self {
        self.max_depth = depth;
        self
    }

    /// Sets [`duplicate_keys`](Self::duplicate_keys).
    #[must_use]
    pub const fn duplicate_keys(mut self, policy: DuplicateKeys) -> Self {
        self.duplicate_keys = policy;
        self
    }
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self::new()
    }
}

/// Why a text is not valid JSON, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonParseError {
    /// 1-based line of the error.
    pub line: usize,
    /// 1-based column (in characters) of the error.
    pub column: usize,
    /// Byte offset of the error in the text.
    pub offset: usize,
    /// What is wrong.
    pub message: &'static str,
}

impl fmt::Display for JsonParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {}, column {}: {}",
            self.line, self.column, self.message
        )
    }
}

impl std::error::Error for JsonParseError {}

/// The members of a JSON object, in document order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JsonObject {
    entries: Vec<(String, JsonValue)>,
}

impl JsonObject {
    /// Value of `key` (the first member with that name).
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Members in document order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &JsonValue)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Number of members.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True for `{}`.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The members as a slice of `(key, value)`.
    pub fn entries(&self) -> &[(String, JsonValue)] {
        &self.entries
    }

    /// The members, by value, in document order.
    pub fn into_entries(self) -> Vec<(String, JsonValue)> {
        self.entries
    }
}

impl IntoIterator for JsonObject {
    type Item = (String, JsonValue);
    type IntoIter = std::vec::IntoIter<(String, JsonValue)>;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

/// A parsed JSON value. Numbers are `f64`.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum JsonValue {
    /// `null`.
    #[default]
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number.
    Number(f64),
    /// A string.
    String(String),
    /// An array.
    Array(Vec<JsonValue>),
    /// An object.
    Object(JsonObject),
}

impl JsonValue {
    /// Member `key`, if this is an object that has it.
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            Self::Object(o) => o.get(key),
            _ => None,
        }
    }

    /// The text, if this is a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    /// The number, if this is a number.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// The boolean, if this is a boolean.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The items, if this is an array.
    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }

    /// The members, if this is an object.
    pub fn as_object(&self) -> Option<&JsonObject> {
        match self {
            Self::Object(o) => Some(o),
            _ => None,
        }
    }

    /// True for `null`.
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
}

/// Parses `text` with the default [`ParseOptions`].
pub fn parse(text: &str) -> Result<JsonValue, JsonParseError> {
    parse_with(text, &ParseOptions::new())
}

/// Parses `text` (the whole input: anything after the value but white space
/// is an error) with `options`.
pub fn parse_with(text: &str, options: &ParseOptions) -> Result<JsonValue, JsonParseError> {
    parse_into(text, options, &mut ValueBuilder)
}

/// Builds the value of a document while it is read.
///
/// The crates that keep their own value type (sorted maps in `iron-mcp` and
/// the screen files, ordered pairs in glTF) implement this and call
/// [`parse_into`], so the text is read once, straight into their type: no
/// intermediate [`JsonValue`] tree to build, convert and free.
pub trait JsonBuilder {
    /// A finished value.
    type Value;
    /// An array being built.
    type Array;
    /// An object being built.
    type Object;

    /// `null`.
    fn null(&mut self) -> Self::Value;
    /// `true` or `false`.
    fn boolean(&mut self, value: bool) -> Self::Value;
    /// A number (finite).
    fn number(&mut self, value: f64) -> Self::Value;
    /// A string.
    fn string(&mut self, value: String) -> Self::Value;
    /// Starts an array.
    fn array(&mut self) -> Self::Array;
    /// Appends an item.
    fn array_push(&mut self, array: &mut Self::Array, item: Self::Value);
    /// Finishes an array.
    fn array_end(&mut self, array: Self::Array) -> Self::Value;
    /// Starts an object.
    fn object(&mut self) -> Self::Object;
    /// Adds a member. Returns `true` when `key` was already there; the new
    /// value must then have replaced the old one (the reader refuses the
    /// document or keeps the replacement, per [`DuplicateKeys`]).
    fn object_insert(&mut self, object: &mut Self::Object, key: String, value: Self::Value)
        -> bool;
    /// Finishes an object.
    fn object_end(&mut self, object: Self::Object) -> Self::Value;
}

/// Parses `text` into the value type of `builder` (see [`JsonBuilder`]).
pub fn parse_into<B: JsonBuilder>(
    text: &str,
    options: &ParseOptions,
    builder: &mut B,
) -> Result<B::Value, JsonParseError> {
    if text.len() > options.max_input {
        return Err(locate(text, 0, "input larger than the limit"));
    }
    let mut reader = Reader {
        text,
        bytes: text.as_bytes(),
        pos: 0,
        max_depth: options.max_depth.min(ParseOptions::DEPTH_CEILING),
        duplicates: options.duplicate_keys,
        builder,
    };
    reader
        .read_document()
        .map_err(|f| locate(text, f.offset, f.message))
}

/// The members of an object in document order, with a key index once the
/// object is big enough for a linear search to hurt. For [`JsonBuilder`]s
/// whose object is an ordered list of pairs.
#[derive(Debug, Clone)]
pub struct ObjectMembers<V> {
    entries: Vec<(String, V)>,
    index: Option<HashMap<String, usize>>,
}

impl<V> Default for ObjectMembers<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> ObjectMembers<V> {
    /// Objects up to this many members are searched linearly.
    const INDEX_FROM: usize = 16;

    /// No members.
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            index: None,
        }
    }

    fn position(&self, key: &str) -> Option<usize> {
        match &self.index {
            Some(index) => index.get(key).copied(),
            None => self.entries.iter().position(|(k, _)| k == key),
        }
    }

    /// Adds a member. A repeated key keeps its first position and takes the
    /// new value; the result is `true` in that case (see
    /// [`JsonBuilder::object_insert`]).
    pub fn insert(&mut self, key: String, value: V) -> bool {
        if let Some(at) = self.position(&key) {
            if let Some(slot) = self.entries.get_mut(at) {
                slot.1 = value;
            }
            return true;
        }
        if let Some(index) = &mut self.index {
            index.insert(key.clone(), self.entries.len());
        }
        self.entries.push((key, value));
        if self.index.is_none() && self.entries.len() >= Self::INDEX_FROM {
            self.index = Some(
                self.entries
                    .iter()
                    .enumerate()
                    .map(|(i, (k, _))| (k.clone(), i))
                    .collect(),
            );
        }
        false
    }

    /// The members, in document order.
    pub fn into_entries(self) -> Vec<(String, V)> {
        self.entries
    }
}

/// The builder behind [`parse`]: [`JsonValue`].
struct ValueBuilder;

impl JsonBuilder for ValueBuilder {
    type Value = JsonValue;
    type Array = Vec<JsonValue>;
    type Object = ObjectMembers<JsonValue>;

    fn null(&mut self) -> JsonValue {
        JsonValue::Null
    }
    fn boolean(&mut self, value: bool) -> JsonValue {
        JsonValue::Bool(value)
    }
    fn number(&mut self, value: f64) -> JsonValue {
        JsonValue::Number(value)
    }
    fn string(&mut self, value: String) -> JsonValue {
        JsonValue::String(value)
    }
    fn array(&mut self) -> Self::Array {
        Vec::new()
    }
    fn array_push(&mut self, array: &mut Self::Array, item: JsonValue) {
        array.push(item);
    }
    fn array_end(&mut self, array: Self::Array) -> JsonValue {
        JsonValue::Array(array)
    }
    fn object(&mut self) -> Self::Object {
        ObjectMembers::new()
    }
    fn object_insert(&mut self, object: &mut Self::Object, key: String, value: JsonValue) -> bool {
        object.insert(key, value)
    }
    fn object_end(&mut self, object: Self::Object) -> JsonValue {
        JsonValue::Object(JsonObject {
            entries: object.into_entries(),
        })
    }
}

/// Turns a byte offset into a 1-based line and column (counted in
/// characters). Only runs on the error path.
fn locate(text: &str, offset: usize, message: &'static str) -> JsonParseError {
    let bytes = text.as_bytes();
    let offset = offset.min(bytes.len());
    let before = bytes.get(..offset).unwrap_or_default();
    let line = 1 + before.iter().filter(|b| **b == b'\n').count();
    let line_start = before
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |i| i + 1);
    // Count characters, not bytes: skip UTF-8 continuation bytes.
    let column = 1 + before
        .get(line_start..)
        .unwrap_or_default()
        .iter()
        .filter(|b| (**b & 0xC0) != 0x80)
        .count();
    JsonParseError {
        line,
        column,
        offset,
        message,
    }
}

/// An error before it is located.
struct Failure {
    offset: usize,
    message: &'static str,
}

type Step<T> = Result<T, Failure>;

struct Reader<'a, B> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    max_depth: usize,
    duplicates: DuplicateKeys,
    builder: &'a mut B,
}

impl<B: JsonBuilder> Reader<'_, B> {
    fn fail<T>(&self, offset: usize, message: &'static str) -> Step<T> {
        Err(Failure { offset, message })
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_white_space(&mut self) {
        while let Some(b' ' | b'\n' | b'\r' | b'\t') = self.peek() {
            self.pos += 1;
        }
    }

    fn read_document(&mut self) -> Step<B::Value> {
        let value = self.value(0)?;
        self.skip_white_space();
        if self.pos != self.bytes.len() {
            return self.fail(self.pos, "unexpected data after the value");
        }
        Ok(value)
    }

    fn literal(&mut self, word: &'static [u8]) -> Step<()> {
        if self
            .bytes
            .get(self.pos..)
            .is_some_and(|rest| rest.starts_with(word))
        {
            self.pos += word.len();
            Ok(())
        } else {
            self.fail(self.pos, "invalid literal (expected true, false or null)")
        }
    }

    fn value(&mut self, depth: usize) -> Step<B::Value> {
        self.skip_white_space();
        match self.peek() {
            None => self.fail(self.pos, "unexpected end of input"),
            Some(b'n') => {
                self.literal(b"null")?;
                Ok(self.builder.null())
            }
            Some(b't') => {
                self.literal(b"true")?;
                Ok(self.builder.boolean(true))
            }
            Some(b'f') => {
                self.literal(b"false")?;
                Ok(self.builder.boolean(false))
            }
            Some(b'"') => {
                let s = self.string()?;
                Ok(self.builder.string(s))
            }
            Some(b'[') => self.array(depth),
            Some(b'{') => self.object(depth),
            Some(b'-' | b'0'..=b'9') => {
                let n = self.number()?;
                Ok(self.builder.number(n))
            }
            Some(_) => self.fail(self.pos, "unexpected character"),
        }
    }

    fn enter(&self, depth: usize) -> Step<()> {
        if depth >= self.max_depth {
            self.fail(self.pos, "nesting too deep")
        } else {
            Ok(())
        }
    }

    fn array(&mut self, depth: usize) -> Step<B::Value> {
        self.enter(depth)?;
        self.pos += 1; // [
        let mut items = self.builder.array();
        self.skip_white_space();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(self.builder.array_end(items));
        }
        loop {
            let item = self.value(depth + 1)?;
            self.builder.array_push(&mut items, item);
            self.skip_white_space();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(self.builder.array_end(items));
                }
                None => return self.fail(self.pos, "unexpected end of input"),
                Some(_) => return self.fail(self.pos, "expected `,` or `]`"),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Step<B::Value> {
        self.enter(depth)?;
        self.pos += 1; // {
        let mut members = self.builder.object();
        self.skip_white_space();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(self.builder.object_end(members));
        }
        loop {
            self.skip_white_space();
            match self.peek() {
                Some(b'"') => {}
                None => return self.fail(self.pos, "unexpected end of input"),
                Some(_) => return self.fail(self.pos, "expected a string as the member name"),
            }
            let key_at = self.pos;
            let key = self.string()?;
            self.skip_white_space();
            match self.peek() {
                Some(b':') => self.pos += 1,
                None => return self.fail(self.pos, "unexpected end of input"),
                Some(_) => return self.fail(self.pos, "expected `:` after the member name"),
            }
            let value = self.value(depth + 1)?;
            let repeated = self.builder.object_insert(&mut members, key, value);
            if repeated && self.duplicates == DuplicateKeys::Reject {
                return self.fail(key_at, "duplicate member name");
            }
            self.skip_white_space();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(self.builder.object_end(members));
                }
                None => return self.fail(self.pos, "unexpected end of input"),
                Some(_) => return self.fail(self.pos, "expected `,` or `}`"),
            }
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while let Some(b'0'..=b'9') = self.peek() {
            self.pos += 1;
        }
        self.pos - start
    }

    fn number(&mut self) -> Step<f64> {
        let start = self.pos;
        let negative = self.peek() == Some(b'-');
        if negative {
            self.pos += 1;
        }
        let int_start = self.pos;
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if let Some(b'0'..=b'9') = self.peek() {
                    return self.fail(self.pos, "a number cannot have leading zeros");
                }
            }
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return self.fail(self.pos, "expected a digit"),
        }
        let int_end = self.pos;
        let mut plain_integer = true;
        if self.peek() == Some(b'.') {
            plain_integer = false;
            self.pos += 1;
            if self.digits() == 0 {
                return self.fail(self.pos, "expected a digit after the decimal point");
            }
        }
        if let Some(b'e' | b'E') = self.peek() {
            plain_integer = false;
            self.pos += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.pos += 1;
            }
            if self.digits() == 0 {
                return self.fail(self.pos, "expected a digit in the exponent");
            }
        }
        // Up to 15 digits are exact in f64: skip the general converter.
        if plain_integer && int_end - int_start <= 15 {
            let value = self
                .bytes
                .get(int_start..int_end)
                .unwrap_or_default()
                .iter()
                .fold(0u64, |acc, d| acc * 10 + u64::from(d - b'0'));
            let value = value as f64;
            return Ok(if negative { -value } else { value });
        }
        let text = self.text.get(start..self.pos).unwrap_or_default();
        match text.parse::<f64>() {
            Ok(n) if n.is_finite() => Ok(n),
            _ => self.fail(start, "number out of range"),
        }
    }

    /// Four hexadecimal digits (digits only: no sign, no space).
    fn hex4(&mut self) -> Step<u32> {
        let mut value = 0u32;
        for i in 0..4 {
            let digit = self
                .bytes
                .get(self.pos + i)
                .and_then(|b| char::from(*b).to_digit(16));
            match digit {
                Some(d) => value = value * 16 + d,
                None => {
                    return self.fail(self.pos + i, "expected four hexadecimal digits after `\\u`")
                }
            }
        }
        self.pos += 4;
        Ok(value)
    }

    fn unicode_escape(&mut self, escape_at: usize) -> Step<char> {
        let first = self.hex4()?;
        let code = match first {
            0xD800..=0xDBFF => {
                let paired = self.bytes.get(self.pos) == Some(&b'\\')
                    && self.bytes.get(self.pos + 1) == Some(&b'u');
                if !paired {
                    return self.fail(escape_at, "high surrogate without a low surrogate");
                }
                self.pos += 2;
                let second_at = self.pos;
                let second = self.hex4()?;
                if !(0xDC00..=0xDFFF).contains(&second) {
                    return self.fail(second_at, "high surrogate followed by a non-low surrogate");
                }
                0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
            }
            0xDC00..=0xDFFF => {
                return self.fail(escape_at, "low surrogate without a high surrogate")
            }
            other => other,
        };
        match char::from_u32(code) {
            Some(c) => Ok(c),
            None => self.fail(escape_at, "invalid code point"),
        }
    }

    fn string(&mut self) -> Step<String> {
        let open = self.pos;
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            let start = self.pos;
            while let Some(b) = self.peek() {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            // Only ASCII bytes stop the scan, so `start..pos` is on character
            // boundaries.
            let chunk = self.text.get(start..self.pos).unwrap_or_default();
            if out.is_empty() && self.peek() == Some(b'"') {
                // No escape: one exact allocation.
                self.pos += 1;
                return Ok(chunk.to_owned());
            }
            out.push_str(chunk);
            match self.peek() {
                None => return self.fail(open, "unterminated string"),
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    let escape_at = self.pos;
                    self.pos += 1;
                    let Some(code) = self.peek() else {
                        return self.fail(open, "unterminated string");
                    };
                    self.pos += 1;
                    match code {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => out.push(self.unicode_escape(escape_at)?),
                        _ => return self.fail(escape_at, "invalid escape sequence"),
                    }
                }
                Some(b'\n') => {
                    return self.fail(self.pos, "line break inside a string (unterminated string)")
                }
                Some(_) => return self.fail(self.pos, "control character inside a string"),
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn err(text: &str) -> JsonParseError {
        match parse(text) {
            Ok(v) => panic!("{text:?} parsed as {v:?}"),
            Err(e) => e,
        }
    }

    #[test]
    fn reads_every_kind_of_value() {
        let v = parse(
            r#" {"a":[1,2.5,-3e2,true,false,null],"b":"x\"y\\z\n\u00e9\ud83d\ude00/\/","c":{}} "#,
        )
        .unwrap_or_default();
        let a = v.get("a").and_then(JsonValue::as_array).unwrap_or_default();
        assert_eq!(a.len(), 6);
        assert_eq!(a[0].as_f64(), Some(1.0));
        assert_eq!(a[1].as_f64(), Some(2.5));
        assert_eq!(a[2].as_f64(), Some(-300.0));
        assert_eq!(a[3].as_bool(), Some(true));
        assert!(a[5].is_null());
        assert_eq!(
            v.get("b").and_then(JsonValue::as_str),
            Some("x\"y\\z\né😀//")
        );
        assert!(v
            .get("c")
            .and_then(JsonValue::as_object)
            .is_some_and(JsonObject::is_empty));
    }

    #[test]
    fn objects_keep_document_order() {
        let v = parse(r#"{"z":1,"a":2,"m":3}"#).unwrap_or_default();
        let keys: Vec<&str> = v
            .as_object()
            .map(|o| o.iter().map(|(k, _)| k).collect())
            .unwrap_or_default();
        assert_eq!(keys, ["z", "a", "m"]);
    }

    #[test]
    fn plus_sign_is_not_a_hex_digit() {
        for bad in [
            r#""\u+041""#,
            r#""\u-041""#,
            r#""\u 041""#,
            r#""\u004""#,
            r#""\u00""#,
            r#""\u""#,
            r#""\uD83D\u+E00""#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert_eq!(
            parse(r#""\u0041""#)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned)),
            Some("A".to_owned())
        );
        assert_eq!(
            parse(r#""\u00Ff""#)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned)),
            Some("ÿ".to_owned())
        );
    }

    #[test]
    fn surrogates_must_pair() {
        for bad in [
            r#""\ud800""#,
            r#""\ud800x""#,
            r#""\ud800\n""#,
            r#""\ud800\u0041""#,
            r#""\ud800\ud800""#,
            r#""\udc00""#,
            r#""\ude00\ud83d""#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let v = parse(r#""\ud83d\ude00""#).unwrap_or_default();
        assert_eq!(v.as_str(), Some("😀"));
    }

    #[test]
    fn number_grammar_is_rfc_8259() {
        for good in [
            "0",
            "-0",
            "7",
            "-7",
            "10",
            "0.5",
            "-0.5",
            "1e5",
            "1E5",
            "1e+5",
            "1e-5",
            "1.5e10",
            "123456789012345678",
            "0e0",
        ] {
            assert!(parse(good).is_ok(), "{good}");
        }
        for bad in [
            "01",
            "-01",
            "00",
            "1.",
            "-",
            "1e",
            "1e+",
            "1e-",
            "1.e3",
            ".5",
            "-.5",
            "+1",
            "1.5.2",
            "1e5e5",
            "0x10",
            "--1",
            "1_0",
            "NaN",
            "Infinity",
            "-Infinity",
            "1e999",
            "-1e999",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert_eq!(
            parse("-0")
                .ok()
                .and_then(|v| v.as_f64())
                .map(f64::is_sign_negative),
            Some(true)
        );
        assert_eq!(
            parse("123456789012345").ok().and_then(|v| v.as_f64()),
            Some(123_456_789_012_345.0)
        );
        assert_eq!(
            parse("1234567890123456789").ok().and_then(|v| v.as_f64()),
            Some(1.234_567_890_123_456_8e18)
        );
        assert_eq!(parse("0.1").ok().and_then(|v| v.as_f64()), Some(0.1));
        assert_eq!(parse("[01]").err().map(|e| e.column), Some(3));
    }

    #[test]
    fn literals_and_structure_errors() {
        for bad in [
            "",
            " ",
            "{",
            "[",
            "[1,]",
            "[,1]",
            "[1 2]",
            "{\"a\" 1}",
            "{\"a\":}",
            "{\"a\":1,}",
            "{,}",
            "{1:2}",
            "{'a':1}",
            "nul",
            "tru",
            "truex",
            "nulll",
            "1 2",
            "[] []",
            "]",
            "}",
            "\"\u{1}\"",
            "\"a\nb\"",
            "\"\\x\"",
            "\"\\",
            "\"abc",
            "/* c */ 1",
            "// c\n1",
            "[1] x",
            "\u{feff}1",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn duplicate_keys_are_rejected_by_default() {
        let e = err("{\n  \"a\": 1,\n  \"a\": 2\n}");
        assert_eq!((e.line, e.column), (3, 3));
        assert_eq!(e.message, "duplicate member name");
        assert!(parse(r#"{"a":1,"b":{"a":2}}"#).is_ok());
        // Many members: the index path finds repeats too.
        let mut doc = String::from("{");
        for i in 0..40 {
            doc.push_str(&format!("\"k{i}\":{i},"));
        }
        doc.push_str("\"k20\":0}");
        assert_eq!(err(&doc).message, "duplicate member name");
    }

    #[test]
    fn last_wins_keeps_first_position_and_last_value() {
        let opts = ParseOptions::new().duplicate_keys(DuplicateKeys::LastWins);
        let v = parse_with(r#"{"a":1,"b":0,"a":2}"#, &opts).unwrap_or_default();
        let members: Vec<(&str, Option<f64>)> = v
            .as_object()
            .map(|o| o.iter().map(|(k, v)| (k, v.as_f64())).collect())
            .unwrap_or_default();
        assert_eq!(members, [("a", Some(2.0)), ("b", Some(0.0))]);
        let mut doc = String::from("{");
        for i in 0..40 {
            doc.push_str(&format!("\"k{i}\":{i},"));
        }
        doc.push_str("\"k20\":99,\"k39\":98}");
        let v = parse_with(&doc, &opts).unwrap_or_default();
        assert_eq!(v.get("k20").and_then(JsonValue::as_f64), Some(99.0));
        assert_eq!(v.get("k39").and_then(JsonValue::as_f64), Some(98.0));
        assert_eq!(v.as_object().map(JsonObject::len), Some(40));
    }

    #[test]
    fn errors_have_line_and_column() {
        let e = err("{\n\"a\": 1,\n\"b\": \"abc");
        assert_eq!((e.line, e.column), (3, 6), "{e}");
        assert_eq!(e.message, "unterminated string");
        let e = err("{\"a\":[1,2");
        assert_eq!((e.line, e.column), (1, 10), "{e}");
        let e = err("");
        assert_eq!((e.line, e.column), (1, 1));
        // Columns count characters, not bytes.
        let e = err("[\"é😀\", x]");
        assert_eq!((e.line, e.column), (1, 8), "{e}");
        let e = err("[1,\r\n 2,\r\n 3 4]");
        assert_eq!((e.line, e.column), (3, 4), "{e}");
        assert_eq!(e.to_string(), "line 3, column 4: expected `,` or `]`");
        // A line break inside a string reports where the break is.
        let e = err("[\n\"ab\ncd\"]");
        assert_eq!((e.line, e.column), (2, 4), "{e}");
    }

    #[test]
    fn depth_limit_counts_nested_containers() {
        let nested = |n: usize| "[".repeat(n) + &"]".repeat(n);
        let opts = ParseOptions::new().max_depth(8);
        assert!(parse_with(&nested(8), &opts).is_ok());
        assert_eq!(
            parse_with(&nested(9), &opts).err().map(|e| e.message),
            Some("nesting too deep")
        );
        let object = |n: usize| "{\"a\":".repeat(n) + "1" + &"}".repeat(n);
        assert!(parse_with(&object(8), &opts).is_ok());
        assert!(parse_with(&object(9), &opts).is_err());
        assert!(parse(&nested(64)).is_ok());
        assert!(parse(&nested(65)).is_err());
        // A huge limit is lowered to the ceiling: no stack overflow.
        let huge = ParseOptions::new()
            .max_depth(usize::MAX)
            .max_input(usize::MAX);
        assert!(parse_with(&nested(ParseOptions::DEPTH_CEILING), &huge).is_ok());
        assert!(parse_with(&nested(ParseOptions::DEPTH_CEILING + 1), &huge).is_err());
        assert!(parse_with(&"[".repeat(1_000_000), &huge).is_err());
        assert!(parse_with("[]", &ParseOptions::new().max_depth(0)).is_err());
        assert!(parse_with("1", &ParseOptions::new().max_depth(0)).is_ok());
    }

    #[test]
    fn size_limit_is_checked_before_reading() {
        let opts = ParseOptions::new().max_input(10);
        assert!(parse_with("[1,2,3,4,5]", &opts).is_err());
        assert!(parse_with("[1,2,3,4]", &opts).is_ok());
        let e = parse_with("[1,2,3,4,5]", &opts).err();
        assert_eq!(
            e.map(|e| (e.line, e.column, e.message)),
            Some((1, 1, "input larger than the limit"))
        );
        let big = " ".repeat(ParseOptions::DEFAULT_MAX_INPUT + 1);
        assert!(parse(&big).is_err());
        assert!(parse(&(" ".repeat(ParseOptions::DEFAULT_MAX_INPUT - 1) + "1")).is_ok());
    }

    #[test]
    fn no_input_panics() {
        // Every prefix and every single-byte change of a rich document, and
        // short strings over the JSON alphabet, give a value or an error.
        let doc = r#" {"a":[1,-2.5e3,true,null,"x\u00e9\ud83d\ude00\n"],"b":{"c":{}},"d":"é😀"} "#;
        for end in 0..=doc.len() {
            if let Some(prefix) = doc.get(..end) {
                let _ = parse(prefix);
            }
        }
        let bytes = doc.as_bytes();
        for i in 0..bytes.len() {
            for replacement in [
                b'"', b'\\', b'{', b'}', b'[', b']', b',', b':', b'-', b'0', b'e', b'.', b'u', 0u8,
                b' ',
            ] {
                let mut copy = bytes.to_vec();
                if let Some(slot) = copy.get_mut(i) {
                    *slot = replacement;
                }
                if let Ok(text) = String::from_utf8(copy) {
                    let _ = parse(&text);
                }
            }
        }
        let alphabet = [
            '"', '\\', 'u', '0', '1', '-', '.', 'e', '+', '{', '}', '[', ']', ',', ':', 't', 'é',
            '\n', 'D',
        ];
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..20_000 {
            let mut s = String::new();
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let len = (state % 14) as usize;
            for _ in 0..len {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                s.push(alphabet[(state % alphabet.len() as u64) as usize]);
            }
            let _ = parse(&s);
        }
    }

    #[test]
    fn many_members_keep_working() {
        let mut doc = String::from("{");
        for i in 0..5000 {
            if i > 0 {
                doc.push(',');
            }
            doc.push_str(&format!("\"key{i}\":{i}"));
        }
        doc.push('}');
        let v = parse(&doc).unwrap_or_default();
        assert_eq!(v.as_object().map(JsonObject::len), Some(5000));
        assert_eq!(v.get("key4999").and_then(JsonValue::as_f64), Some(4999.0));
    }

    /// A builder that only sums the numbers: no tree is built.
    struct Sum;

    impl JsonBuilder for Sum {
        type Value = f64;
        type Array = f64;
        type Object = (ObjectMembers<()>, f64);
        fn null(&mut self) -> f64 {
            0.0
        }
        fn boolean(&mut self, _: bool) -> f64 {
            0.0
        }
        fn number(&mut self, n: f64) -> f64 {
            n
        }
        fn string(&mut self, _: String) -> f64 {
            0.0
        }
        fn array(&mut self) -> f64 {
            0.0
        }
        fn array_push(&mut self, array: &mut f64, item: f64) {
            *array += item;
        }
        fn array_end(&mut self, array: f64) -> f64 {
            array
        }
        fn object(&mut self) -> Self::Object {
            (ObjectMembers::new(), 0.0)
        }
        fn object_insert(&mut self, object: &mut Self::Object, key: String, value: f64) -> bool {
            object.1 += value;
            object.0.insert(key, ())
        }
        fn object_end(&mut self, object: Self::Object) -> f64 {
            object.1
        }
    }

    #[test]
    fn a_custom_builder_reads_without_a_tree() {
        let opts = ParseOptions::new();
        assert_eq!(
            parse_into(r#"[1,{"a":2,"b":[3,4]},"x"]"#, &opts, &mut Sum),
            Ok(10.0)
        );
        let e = parse_into(r#"{"a":1,"a":2}"#, &opts, &mut Sum).err();
        assert_eq!(e.map(|e| e.message), Some("duplicate member name"));
        let last = opts.clone().duplicate_keys(DuplicateKeys::LastWins);
        assert!(parse_into(r#"{"a":1,"a":2}"#, &last, &mut Sum).is_ok());
    }

    #[test]
    fn strings_with_and_without_escapes_read_alike() {
        assert_eq!(
            parse(r#""plain é😀""#)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned)),
            Some("plain é😀".to_owned())
        );
        assert_eq!(
            parse(r#""a\tb""#)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned)),
            Some("a\tb".to_owned())
        );
        assert_eq!(
            parse(r#""\n""#)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned)),
            Some("\n".to_owned())
        );
        assert_eq!(
            parse(r#""""#)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned)),
            Some(String::new())
        );
    }
}
