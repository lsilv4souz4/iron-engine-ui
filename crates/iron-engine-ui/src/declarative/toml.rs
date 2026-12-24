//! TOML subset parser (no crates), producing the same [`Json`] value as the
//! JSON loader so both formats share one schema.
//!
//! Supported: comments, `key = value` with bare, quoted and dotted keys,
//! tables `[a.b]`, arrays of tables `[[a.b]]` (a later `[a.b.c]` refers to the
//! last element), basic strings `"…"` with the TOML 1.0 escapes (`\b \t \n \f
//! \r \" \\ \uXXXX \UXXXXXXXX`), literal strings `'…'`, integers and floats
//! (TOML grammar: no leading zeros, `_` only between digits), booleans,
//! arrays (multi-line, trailing comma) and inline tables `{ k = v }`. Not
//! supported: dates/times, multi-line strings, hex/octal/binary integers,
//! `inf`/`nan`. Redefining a key or a table is an error, and so is mixing an
//! array of values with an array of tables, or extending an inline table or a
//! static array with a table header. Errors carry the 1-based line and
//! column.

use super::json::Json;
use std::collections::{BTreeMap, BTreeSet};

/// A TOML parse error with its 1-based line and column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TomlError {
    /// Line (1-based) of the error.
    pub line: usize,
    /// Column (1-based, in characters) of the error.
    pub column: usize,
    /// Error description.
    pub message: String,
}

impl std::fmt::Display for TomlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "line {}, column {}: {}",
            self.line, self.column, self.message
        )
    }
}

impl std::error::Error for TomlError {}

/// Where each key, table header and array item of a document starts, by the
/// same path the schema reports (`pages[1].root.type`). Built only by
/// [`parse_with_positions`], on the error path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Positions {
    marks: BTreeMap<String, (usize, usize)>,
}

impl Positions {
    /// `(line, column)`, both 1-based, of the item at `path`.
    pub fn get(&self, path: &str) -> Option<(usize, usize)> {
        self.marks.get(path).copied()
    }
}

/// How deep a value may be, counting every way of going down a level: table
/// headers, dotted keys, arrays (one level) of tables (another) and inline
/// tables. The tree is walked, and freed, one call a level.
const MAX_DEPTH: usize = 64;

/// Parses a TOML document into a JSON object.
pub fn parse(text: &str) -> Result<Json, TomlError> {
    parse_impl(text, false).map(|(json, _)| json)
}

/// Like [`parse`], also returning the position of every key, table and array
/// item (see [`Positions`]).
pub fn parse_with_positions(text: &str) -> Result<(Json, Positions), TomlError> {
    parse_impl(text, true)
}

/// Document being built, with what the TOML rules need to refuse a repeat.
struct Doc {
    root: Json,
    /// Tables a header or a dotted key already defined.
    explicit: BTreeSet<String>,
    /// Keys given a value with `=` (inline tables and arrays are closed).
    closed: BTreeSet<String>,
    /// Arrays created by `[[…]]`; any other array is a static value.
    tables_arrays: BTreeSet<String>,
}

fn parse_impl(text: &str, positions: bool) -> Result<(Json, Positions), TomlError> {
    let mut p = Parser {
        src: text.as_bytes(),
        pos: 0,
        line: 1,
        line_start: 0,
        marks: positions.then(BTreeMap::new),
    };
    if text.len() > super::json::Json::MAX_INPUT {
        return Err(p.err("input too large"));
    }
    let mut doc = Doc {
        root: Json::Object(BTreeMap::new()),
        explicit: BTreeSet::new(),
        closed: BTreeSet::new(),
        tables_arrays: BTreeSet::new(),
    };
    // Path of the current table and the same path with array indices.
    let mut current: Vec<String> = Vec::new();
    // How many levels down that table is.
    let mut depth = 0;
    loop {
        p.skip_ws_comments_newlines();
        let Some(c) = p.peek() else { break };
        let (start_line, start_column) = (p.line, p.column());
        if c == b'[' {
            let array = p.src.get(p.pos + 1) == Some(&b'[');
            p.pos += if array { 2 } else { 1 };
            p.skip_spaces();
            let path = p.key_path(0)?;
            p.skip_spaces();
            let close: &[u8] = if array { b"]]" } else { b"]" };
            if !p.src.get(p.pos..).unwrap_or(&[]).starts_with(close) {
                return Err(p.err("expected ] after table name"));
            }
            p.pos += close.len();
            p.end_of_line()?;
            let resolved = doc
                .open_table(&path, array)
                .map_err(|m| p.err_at(start_line, start_column, &m))?;
            depth = doc.depth_of(&path);
            if depth > MAX_DEPTH {
                return Err(p.err_at(start_line, start_column, "nesting too deep"));
            }
            p.mark(&resolved, start_line, start_column);
            current = path;
        } else {
            let keys = p.key_path(depth)?;
            p.skip_spaces();
            if p.peek() != Some(b'=') {
                return Err(p.err("expected ="));
            }
            p.pos += 1;
            p.skip_spaces();
            let value_path = if p.marks.is_some() {
                let base = doc.resolve(&current);
                keys.iter().fold(base, |acc, k| join(&acc, k))
            } else {
                String::new()
            };
            let value = p.value(depth + keys.len(), &value_path)?;
            p.end_of_line()?;
            let prefix = doc
                .insert_key(&current, &keys, value)
                .map_err(|m| p.err_at(start_line, start_column, &m))?;
            if p.marks.is_some() {
                let mut path = prefix;
                for key in &keys {
                    path = join(&path, key);
                    p.mark(&path, start_line, start_column);
                }
            }
        }
    }
    let marks = p.marks.take().unwrap_or_default();
    Ok((doc.root, Positions { marks }))
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

impl Doc {
    /// The path of `path` with the array indices of the tables it crosses
    /// (`pages.root` becomes `pages[1].root`). Only for positions.
    fn resolve(&self, path: &[String]) -> String {
        let mut node = &self.root;
        let mut out = String::new();
        for key in path {
            out = join(&out, key);
            let Some(child) = node.get(key) else { break };
            node = match child {
                Json::Array(items) => match items.last() {
                    Some(last) => {
                        out = format!("{out}[{}]", items.len() - 1);
                        last
                    }
                    None => child,
                },
                other => other,
            };
        }
        out
    }

    /// How many levels down the table at `path` is.
    fn depth_of(&self, path: &[String]) -> usize {
        let mut node = &self.root;
        let mut depth = 0;
        for key in path {
            let Some(child) = node.get(key) else { break };
            depth += 1;
            node = match child {
                Json::Array(items) => match items.last() {
                    Some(last) => {
                        depth += 1;
                        last
                    }
                    None => child,
                },
                other => other,
            };
        }
        depth
    }

    /// Opens `[path]` or `[[path]]`; returns the path with array indices.
    fn open_table(&mut self, path: &[String], array: bool) -> Result<String, String> {
        let Doc {
            root,
            explicit,
            closed,
            tables_arrays,
        } = self;
        let Some((last, parent)) = path.split_last() else {
            return Err("empty table name".to_owned());
        };
        let name = path.join(".");
        let (map, parent_at) = table_at(root, closed, tables_arrays, parent)?;
        let at = join(&parent_at, last);
        if array {
            if closed.contains(&at) {
                return Err(format!(
                    "`{name}` is already a value, not an array of tables"
                ));
            }
            let created = !map.contains_key(last);
            let entry = map
                .entry(last.clone())
                .or_insert_with(|| Json::Array(Vec::new()));
            match entry {
                Json::Array(items) => {
                    if !created && !tables_arrays.contains(&at) {
                        return Err(format!(
                            "`{name}` is an array of values, not an array of tables"
                        ));
                    }
                    items.push(Json::Object(BTreeMap::new()));
                    let index = items.len() - 1;
                    tables_arrays.insert(at.clone());
                    Ok(format!("{at}[{index}]"))
                }
                _ => Err(format!("`{name}` is not an array of tables")),
            }
        } else {
            if explicit.contains(&at) || closed.contains(&at) {
                return Err(format!("table `{name}` defined twice"));
            }
            match map
                .entry(last.clone())
                .or_insert_with(|| Json::Object(BTreeMap::new()))
            {
                Json::Object(_) => {
                    explicit.insert(at.clone());
                    Ok(at)
                }
                Json::Array(_) => Err(format!(
                    "`{name}` is an array of tables, use [[{name}]] to add one"
                )),
                _ => Err(format!("`{name}` is already a value")),
            }
        }
    }

    /// `keys = value` inside the table `current`; returns the table's path
    /// with array indices.
    fn insert_key(
        &mut self,
        current: &[String],
        keys: &[String],
        value: Json,
    ) -> Result<String, String> {
        let Doc {
            root,
            explicit,
            closed,
            tables_arrays,
        } = self;
        let Some((last, parents)) = keys.split_last() else {
            return Err("empty key".to_owned());
        };
        let (table, base) = table_at(root, closed, tables_arrays, current)?;
        let mut map = table;
        let mut at = base.clone();
        for key in parents {
            at = join(&at, key);
            if closed.contains(&at) {
                return Err(format!("`{key}` is a value and cannot be extended"));
            }
            let child = map
                .entry(key.clone())
                .or_insert_with(|| Json::Object(BTreeMap::new()));
            map = match child {
                Json::Object(inner) => inner,
                _ => return Err(format!("`{key}` is not a table")),
            };
            explicit.insert(at.clone());
        }
        if map.contains_key(last) {
            return Err(format!("key `{last}` defined twice"));
        }
        map.insert(last.clone(), value);
        closed.insert(join(&at, last));
        Ok(base)
    }
}

/// The table at `path`, descending into the last element of arrays of
/// tables; also its path with indices.
fn table_at<'a>(
    root: &'a mut Json,
    closed: &BTreeSet<String>,
    tables_arrays: &BTreeSet<String>,
    path: &[String],
) -> Result<(&'a mut BTreeMap<String, Json>, String), String> {
    let mut node = root;
    let mut prefix = String::new();
    for key in path {
        let map = match node {
            Json::Object(map) => map,
            _ => return Err(format!("`{key}` is not a table")),
        };
        let at = join(&prefix, key);
        if closed.contains(&at) {
            return Err(format!(
                "`{key}` is a value (inline table or array) and cannot be extended"
            ));
        }
        let child = map
            .entry(key.clone())
            .or_insert_with(|| Json::Object(BTreeMap::new()));
        node = match child {
            Json::Array(items) => {
                if !tables_arrays.contains(&at) {
                    return Err(format!("`{key}` is an array of values, not of tables"));
                }
                let index = items.len().saturating_sub(1);
                prefix = format!("{at}[{index}]");
                match items.last_mut() {
                    Some(last) => last,
                    None => return Err(format!("`{key}` is an empty array")),
                }
            }
            other => {
                prefix = at;
                other
            }
        };
    }
    match node {
        Json::Object(map) => Ok((map, prefix)),
        _ => Err("not a table".to_owned()),
    }
}

/// `keys = value` inside an inline table (no path to track).
fn insert_dotted(
    table: &mut BTreeMap<String, Json>,
    keys: &[String],
    value: Json,
) -> Result<(), String> {
    let Some((last, parents)) = keys.split_last() else {
        return Err("empty key".to_owned());
    };
    let mut map = table;
    for key in parents {
        let child = map
            .entry(key.clone())
            .or_insert_with(|| Json::Object(BTreeMap::new()));
        map = match child {
            Json::Object(inner) => inner,
            _ => return Err(format!("`{key}` is not a table")),
        };
    }
    if map.contains_key(last) {
        return Err(format!("key `{last}` defined twice"));
    }
    map.insert(last.clone(), value);
    Ok(())
}

/// TOML number grammar: `[+-]` int (`0` or no leading zero, `_` only between
/// digits) with an optional fraction and exponent.
fn valid_number(raw: &str) -> bool {
    fn digits(bytes: &[u8], mut i: usize, no_leading_zero: bool) -> Option<usize> {
        let start = i;
        let mut last_digit = false;
        while let Some(&b) = bytes.get(i) {
            if b.is_ascii_digit() {
                last_digit = true;
            } else if b == b'_' && last_digit {
                last_digit = false;
            } else {
                break;
            }
            i += 1;
        }
        if !last_digit {
            return None; // empty, or ends with `_`
        }
        if no_leading_zero && bytes.get(start) == Some(&b'0') && i - start > 1 {
            return None;
        }
        Some(i)
    }
    let bytes = raw.as_bytes();
    let mut i = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let Some(next) = digits(bytes, i, true) else {
        return false;
    };
    i = next;
    if bytes.get(i) == Some(&b'.') {
        let Some(next) = digits(bytes, i + 1, false) else {
            return false;
        };
        i = next;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let Some(next) = digits(bytes, i, false) else {
            return false;
        };
        i = next;
    }
    i == bytes.len()
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
    line: usize,
    /// Byte offset where the current line starts.
    line_start: usize,
    /// Position of every key, table and item, when asked for.
    marks: Option<BTreeMap<String, (usize, usize)>>,
}

impl Parser<'_> {
    /// 1-based column (in characters) of the cursor.
    fn column(&self) -> usize {
        let end = self.pos.min(self.src.len());
        1 + self
            .src
            .get(self.line_start..end)
            .unwrap_or(&[])
            .iter()
            .filter(|b| (**b & 0xC0) != 0x80)
            .count()
    }

    fn err(&self, message: &str) -> TomlError {
        self.err_at(self.line, self.column(), message)
    }

    fn err_at(&self, line: usize, column: usize, message: &str) -> TomlError {
        TomlError {
            line,
            column,
            message: message.to_owned(),
        }
    }

    fn mark(&mut self, path: &str, line: usize, column: usize) {
        if let Some(marks) = &mut self.marks {
            marks.entry(path.to_owned()).or_insert((line, column));
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn skip_spaces(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.pos += 1;
        }
    }

    fn skip_comment(&mut self) {
        if self.peek() == Some(b'#') {
            while !matches!(self.peek(), None | Some(b'\n')) {
                self.pos += 1;
            }
        }
    }

    fn skip_ws_comments_newlines(&mut self) {
        loop {
            self.skip_spaces();
            self.skip_comment();
            match self.peek() {
                Some(b'\n') => {
                    self.line += 1;
                    self.pos += 1;
                    self.line_start = self.pos;
                }
                Some(b'\r') => self.pos += 1,
                _ => break,
            }
        }
    }

    fn end_of_line(&mut self) -> Result<(), TomlError> {
        self.skip_spaces();
        self.skip_comment();
        match self.peek() {
            None | Some(b'\n') | Some(b'\r') => Ok(()),
            _ => Err(self.err("expected end of line")),
        }
    }

    /// A key with its dots, for a place already `depth` levels down.
    fn key_path(&mut self, depth: usize) -> Result<Vec<String>, TomlError> {
        let mut keys = vec![self.key()?];
        loop {
            if depth + keys.len() > MAX_DEPTH {
                return Err(self.err("nesting too deep"));
            }
            self.skip_spaces();
            if self.peek() == Some(b'.') {
                self.pos += 1;
                self.skip_spaces();
                keys.push(self.key()?);
            } else {
                return Ok(keys);
            }
        }
    }

    fn key(&mut self) -> Result<String, TomlError> {
        match self.peek() {
            Some(b'"') => self.basic_string(),
            Some(b'\'') => self.literal_string(),
            _ => {
                let start = self.pos;
                while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                {
                    self.pos += 1;
                }
                if start == self.pos {
                    return Err(self.err("expected a key"));
                }
                Ok(
                    String::from_utf8_lossy(self.src.get(start..self.pos).unwrap_or(&[]))
                        .into_owned(),
                )
            }
        }
    }

    /// A value; `path` is its path for [`Positions`] (empty when not asked).
    fn value(&mut self, depth: usize, path: &str) -> Result<Json, TomlError> {
        if depth > MAX_DEPTH {
            return Err(self.err("nesting too deep"));
        }
        match self.peek() {
            Some(b'"') => self.basic_string().map(Json::String),
            Some(b'\'') => self.literal_string().map(Json::String),
            Some(b'[') => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_ws_comments_newlines();
                    if self.peek() == Some(b']') {
                        self.pos += 1;
                        return Ok(Json::Array(items));
                    }
                    let (line, column) = (self.line, self.column());
                    let item_path = if self.marks.is_some() {
                        let p = format!("{path}[{}]", items.len());
                        self.mark(&p, line, column);
                        p
                    } else {
                        String::new()
                    };
                    items.push(self.value(depth + 1, &item_path)?);
                    self.skip_ws_comments_newlines();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {}
                        _ => return Err(self.err("expected , or ] in array")),
                    }
                }
            }
            Some(b'{') => {
                self.pos += 1;
                let mut map = BTreeMap::new();
                self.skip_spaces();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(Json::Object(map));
                }
                loop {
                    self.skip_spaces();
                    let (line, column) = (self.line, self.column());
                    let keys = self.key_path(depth)?;
                    self.skip_spaces();
                    if self.peek() != Some(b'=') {
                        return Err(self.err("expected = in inline table"));
                    }
                    self.pos += 1;
                    self.skip_spaces();
                    let member_path = if self.marks.is_some() {
                        let mut p = path.to_owned();
                        for key in &keys {
                            p = join(&p, key);
                            self.mark(&p, line, column);
                        }
                        p
                    } else {
                        String::new()
                    };
                    let value = self.value(depth + keys.len(), &member_path)?;
                    insert_dotted(&mut map, &keys, value).map_err(|m| self.err(&m))?;
                    self.skip_spaces();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(Json::Object(map));
                        }
                        _ => return Err(self.err("expected , or } in inline table")),
                    }
                }
            }
            Some(b't') if self.src.get(self.pos..).unwrap_or(&[]).starts_with(b"true") => {
                self.pos += 4;
                Ok(Json::Bool(true))
            }
            Some(b'f')
                if self
                    .src
                    .get(self.pos..)
                    .unwrap_or(&[])
                    .starts_with(b"false") =>
            {
                self.pos += 5;
                Ok(Json::Bool(false))
            }
            Some(c) if c == b'+' || c == b'-' || c.is_ascii_digit() => self.number(),
            _ => Err(self.err("expected a value")),
        }
    }

    fn number(&mut self) -> Result<Json, TomlError> {
        let start = self.pos;
        let (line, column) = (self.line, self.column());
        while matches!(self.peek(), Some(c) if c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.' | b'e' | b'E' | b'_'))
        {
            self.pos += 1;
        }
        let raw =
            String::from_utf8_lossy(self.src.get(start..self.pos).unwrap_or(&[])).into_owned();
        let clean: String = raw.chars().filter(|c| *c != '_').collect();
        if valid_number(&raw) {
            if let Some(n) = clean.parse::<f64>().ok().filter(|n| n.is_finite()) {
                return Ok(Json::Number(n));
            }
        }
        Err(self.err_at(line, column, "invalid number"))
    }

    fn literal_string(&mut self) -> Result<String, TomlError> {
        self.pos += 1;
        let start = self.pos;
        loop {
            match self.peek() {
                Some(b'\'') => {
                    let s = String::from_utf8_lossy(self.src.get(start..self.pos).unwrap_or(&[]))
                        .into_owned();
                    self.pos += 1;
                    return Ok(s);
                }
                None | Some(b'\n') => return Err(self.err("unterminated string")),
                _ => self.pos += 1,
            }
        }
    }

    fn basic_string(&mut self) -> Result<String, TomlError> {
        self.pos += 1;
        let mut out = Vec::new();
        loop {
            match self.peek() {
                Some(b'"') => {
                    self.pos += 1;
                    return String::from_utf8(out).map_err(|_| self.err("invalid UTF-8"));
                }
                Some(b'\\') => {
                    self.pos += 1;
                    let c = self.peek().ok_or_else(|| self.err("bad escape"))?;
                    self.pos += 1;
                    let ch = match c {
                        b'b' => '\u{8}',
                        b't' => '\t',
                        b'n' => '\n',
                        b'f' => '\u{c}',
                        b'r' => '\r',
                        b'"' => '"',
                        b'\\' => '\\',
                        b'u' | b'U' => {
                            let len = if c == b'u' { 4 } else { 8 };
                            let digits = self.src.get(self.pos..self.pos + len);
                            // `from_str_radix` accepts a sign: check the digits.
                            let ch = digits
                                .filter(|d| d.iter().all(u8::is_ascii_hexdigit))
                                .and_then(|d| std::str::from_utf8(d).ok())
                                .and_then(|d| u32::from_str_radix(d, 16).ok())
                                .and_then(char::from_u32)
                                .ok_or_else(|| self.err("bad unicode escape"))?;
                            self.pos += len;
                            ch
                        }
                        _ => return Err(self.err("bad escape")),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                None | Some(b'\n') => return Err(self.err("unterminated string")),
                Some(c) => {
                    out.push(c);
                    self.pos += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_arrays_and_values() {
        let doc = r#"
# comment
title = "Olá"   # trailing
version = 1
[theme]
seed = '#6750A4'
dark = true
[[pages]]
id = "home"
[pages.root]
type = "column"
children = [
  { type = "text", text = "a\tb" },
  { type = "slider", min = -1.5, max = 1_000 },
]
[[pages]]
id = "two"
"#;
        let parsed = parse(doc);
        assert!(parsed.is_ok(), "parse failed");
        let Ok(v) = parsed else {
            return;
        };
        assert_eq!(v.get("title").and_then(Json::as_str), Some("Olá"));
        assert_eq!(
            v.get("theme")
                .and_then(|t| t.get("dark"))
                .and_then(Json::as_bool),
            Some(true)
        );
        let pages = v.get("pages").and_then(Json::as_array).unwrap_or(&[]);
        assert_eq!(pages.len(), 2);
        let kids = pages[0]
            .get("root")
            .and_then(|r| r.get("children"))
            .and_then(Json::as_array)
            .unwrap_or(&[]);
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[1].get("max").and_then(Json::as_f64), Some(1000.0));
        assert_eq!(kids[0].get("text").and_then(Json::as_str), Some("a\tb"));
    }

    /// A small file could nest thousands of tables with dots alone, and
    /// freeing them overflowed the stack.
    #[test]
    fn every_way_of_nesting_has_the_same_limit() {
        let dotted = |n: usize| vec!["a"; n].join(".");
        let deep = dotted(20_000);
        let half = dotted(MAX_DEPTH / 2);
        for text in [
            format!("{deep} = 1"),
            format!("[{deep}]"),
            format!("[[{deep}]]"),
            format!("x = {{ {deep} = 1 }}"),
            format!("x = {}", "[".repeat(20_000)),
            format!("[{half}]\n{half}.b = 1"),
            format!("[{half}]\n{half} = [1]"),
            format!("{half} = {{ {half}.b = 1 }}"),
        ] {
            let error = parse(&text).map_err(|e| e.message);
            assert_eq!(error, Err("nesting too deep".to_owned()));
        }
        // An array of tables is two levels: the array and its last table.
        let headers =
            |n: usize| -> String { (1..=n).map(|k| format!("[[{}]]\n", dotted(k))).collect() };
        assert!(parse(&headers(MAX_DEPTH / 2)).is_ok());
        for text in [
            headers(MAX_DEPTH / 2 + 1),
            format!("{}[{half}.b]\n", headers(MAX_DEPTH / 2)),
            format!("{}b.c = 1\n", headers(MAX_DEPTH / 2)),
        ] {
            assert!(parse(&text).is_err());
        }
        for text in [
            format!("{} = 1", dotted(MAX_DEPTH)),
            format!("[{half}]\n{half} = 1"),
        ] {
            assert!(parse(&text).is_ok(), "{text}");
        }
    }

    #[test]
    fn errors_have_lines() {
        let e = parse("a = 1\nb = \n").err();
        assert_eq!(e.map(|e| e.line), Some(2));
        assert!(parse("a = 1\na = 2").is_err());
        assert!(parse("a = \"open").is_err());
        assert!(parse("[x").is_err());
        assert!(parse(&"[".repeat(200)).is_err());
    }
}
