//! Finds where a schema error's path (`pages[1].root.type`) is written in the
//! source text, so every error can say line and column.
//!
//! The shared JSON reader (`iron_engine_runtime::common::json`) hands the schema a
//! finished value without offsets, so the position is looked up here, only
//! when there is an error to report: [`json_position`] walks text that the
//! reader already accepted (it skips values, it does not validate), and TOML
//! asks its own parser for [`Positions`](super::toml::Positions).

use super::schema::SchemaError;
use super::toml::Positions;
use super::Format;

/// Adds `line` and `column` to each error, from the source `text`.
pub(super) fn locate_errors(text: &str, format: Format, errors: &mut [SchemaError]) {
    match format {
        Format::Json => {
            for error in errors {
                if let Some(offset) = json_position(text, &error.path) {
                    let (line, column) = line_column(text, offset);
                    error.line = Some(line);
                    error.column = Some(column);
                }
            }
        }
        Format::Toml => {
            let Ok((_, positions)) = super::toml::parse_with_positions(text) else {
                return;
            };
            for error in errors {
                if let Some((line, column)) = toml_position(&positions, &error.path) {
                    error.line = Some(line);
                    error.column = Some(column);
                }
            }
        }
    }
}

/// Position of `path`, or of the closest enclosing item that exists (an error
/// "missing" has no position of its own: it points at the table).
fn toml_position(positions: &Positions, path: &str) -> Option<(usize, usize)> {
    if path == "$" {
        return None;
    }
    let mut path = path;
    loop {
        if let Some(found) = positions.get(path) {
            return Some(found);
        }
        path = parent(path)?;
    }
}

/// The path without its last segment (`a.b[2]` -> `a.b`, `a.b` -> `a`).
fn parent(path: &str) -> Option<&str> {
    if path.ends_with(']') {
        return path.rfind('[').map(|i| &path[..i]);
    }
    path.rfind('.').map(|i| &path[..i])
}

/// 1-based line and column (in characters) of byte `offset`.
fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let bytes = text.as_bytes();
    let before = bytes.get(..offset.min(bytes.len())).unwrap_or_default();
    let line = 1 + before.iter().filter(|b| **b == b'\n').count();
    let start = before
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |i| i + 1);
    let column = 1 + before
        .get(start..)
        .unwrap_or_default()
        .iter()
        .filter(|b| (**b & 0xC0) != 0x80)
        .count();
    (line, column)
}

enum Segment {
    Key(String),
    Index(usize),
}

/// `pages[0].root.type` -> keys and indices. A key that itself holds `.` or
/// `[` cannot be told apart; the walk then stops at the closest parent.
fn segments(path: &str) -> Vec<Segment> {
    let mut out = Vec::new();
    if path == "$" {
        return out;
    }
    for part in path.split('.') {
        let (name, mut rest) = match part.find('[') {
            Some(i) => (&part[..i], &part[i..]),
            None => (part, ""),
        };
        if !name.is_empty() {
            out.push(Segment::Key(name.to_owned()));
        }
        while let Some(inner) = rest.strip_prefix('[') {
            let Some(end) = inner.find(']') else { break };
            if let Ok(i) = inner[..end].parse::<usize>() {
                out.push(Segment::Index(i));
            }
            rest = &inner[end + 1..];
        }
    }
    out
}

/// Byte offset of the key or item at `path` in the JSON `text`, or of the
/// deepest enclosing one that exists. `None` for text that is not a document.
fn json_position(text: &str, path: &str) -> Option<usize> {
    let mut walk = Walk {
        bytes: text.as_bytes(),
        pos: 0,
    };
    walk.skip_white_space();
    walk.bytes.get(walk.pos)?;
    let mut best = walk.pos;
    for segment in segments(path) {
        let found = match segment {
            Segment::Key(key) => walk.enter_key(&key),
            Segment::Index(index) => walk.enter_index(index),
        };
        match found {
            Some(at) => best = at,
            None => break,
        }
    }
    Some(best)
}

struct Walk<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Walk<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_white_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.pos += 1;
        }
    }

    /// Moves past the string that starts at the cursor.
    fn skip_string(&mut self) {
        self.pos += 1;
        while let Some(b) = self.peek() {
            self.pos += 1;
            match b {
                b'\\' => self.pos += 1,
                b'"' => return,
                _ => {}
            }
        }
    }

    /// The string at the cursor, with the common escapes decoded.
    fn read_key(&mut self) -> String {
        let start = self.pos;
        self.skip_string();
        let raw = self
            .bytes
            .get(start + 1..self.pos.saturating_sub(1))
            .unwrap_or_default();
        let raw = String::from_utf8_lossy(raw);
        if !raw.contains('\\') {
            return raw.into_owned();
        }
        let mut out = String::new();
        let mut chars = raw.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('b') => out.push('\u{8}'),
                Some('f') => out.push('\u{c}'),
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(
                        u32::from_str_radix(&hex, 16)
                            .ok()
                            .and_then(char::from_u32)
                            .unwrap_or('\u{fffd}'),
                    );
                }
                Some(other) => out.push(other),
                None => {}
            }
        }
        out
    }

    /// Moves past the value that starts at the cursor.
    fn skip_value(&mut self) {
        match self.peek() {
            Some(b'"') => self.skip_string(),
            Some(b'{' | b'[') => {
                let mut depth = 0usize;
                while let Some(b) = self.peek() {
                    match b {
                        b'"' => {
                            self.skip_string();
                            continue;
                        }
                        b'{' | b'[' => depth += 1,
                        b'}' | b']' => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                self.pos += 1;
                                return;
                            }
                        }
                        _ => {}
                    }
                    self.pos += 1;
                }
            }
            _ => {
                while let Some(b) = self.peek() {
                    if matches!(b, b',' | b'}' | b']' | b' ' | b'\n' | b'\r' | b'\t') {
                        break;
                    }
                    self.pos += 1;
                }
            }
        }
    }

    /// With the cursor on an object, moves to the value of `key`; returns the
    /// offset of the key.
    fn enter_key(&mut self, key: &str) -> Option<usize> {
        if self.peek() != Some(b'{') {
            return None;
        }
        self.pos += 1;
        loop {
            self.skip_white_space();
            if self.peek() != Some(b'"') {
                return None;
            }
            let key_at = self.pos;
            let name = self.read_key();
            self.skip_white_space();
            if self.peek() != Some(b':') {
                return None;
            }
            self.pos += 1;
            self.skip_white_space();
            if name == key {
                return Some(key_at);
            }
            self.skip_value();
            self.skip_white_space();
            if self.peek() == Some(b',') {
                self.pos += 1;
            } else {
                return None;
            }
        }
    }

    /// With the cursor on an array, moves to item `index`; returns its offset.
    fn enter_index(&mut self, index: usize) -> Option<usize> {
        if self.peek() != Some(b'[') {
            return None;
        }
        self.pos += 1;
        for n in 0.. {
            self.skip_white_space();
            if matches!(self.peek(), Some(b']') | None) {
                return None;
            }
            if n == index {
                return Some(self.pos);
            }
            self.skip_value();
            self.skip_white_space();
            if self.peek() == Some(b',') {
                self.pos += 1;
            } else {
                return None;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_positions_follow_keys_and_indices() {
        let text = "{\n  \"a\": [1, {\"b\": \"x,}\\\"\"}, 3],\n  \"c\": {\"d\": 1}\n}";
        let at = |path: &str| json_position(text, path).map(|o| line_column(text, o));
        assert_eq!(at("$"), Some((1, 1)));
        assert_eq!(at("a"), Some((2, 3)));
        assert_eq!(at("a[1].b"), Some((2, 13)));
        assert_eq!(at("c.d"), Some((3, 9)));
        // Missing keys point at the closest parent.
        assert_eq!(at("c.zzz"), Some((3, 3)));
        assert_eq!(at("a[9]"), Some((2, 3)));
    }

    #[test]
    fn escaped_keys_and_columns_in_characters() {
        let text = "{\"\u{e9}\": 1, \"k\\u0041\": {\"x\": 2}}";
        assert_eq!(
            json_position(text, "kA.x").map(|o| line_column(text, o)),
            Some((1, 22))
        );
    }
}
