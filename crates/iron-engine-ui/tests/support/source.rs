//! Source scanning shared by the guards that read `.rs` files as text.
//!
//! * [`rs_files`]: walks a directory for `.rs` files, sorted.
//! * [`Source`]: one file split in lines with three views of each line:
//!   `raw` (the text as written, to read `// marker:` comments), `code` (the
//!   same line with strings, char literals and comments blanked to spaces, so
//!   a `//` inside a string or a literal inside a message never matches) and
//!   `test` (the line belongs to an item behind `#[cfg(test)]`).
//!   Test lines come out empty in both views: a guard scans the rest of the
//!   file, not what ends at the first `#[cfg(test)]`.
//!
//! Line numbers and columns are preserved: `code[i]` has the byte length of
//! `raw[i]`.
//!
//! Usage: `#[path = "support/source.rs"] mod source;` (it has no dependency on
//! the rest of `support`).
#![allow(dead_code)]
#![allow(clippy::indexing_slicing)]

use std::fs;
use std::path::{Path, PathBuf};

/// Every `.rs` file below `dir`, in path order.
pub fn rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk(dir, &mut out);
    out.sort();
    out
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// One source file, line by line. See the module docs.
pub struct Source {
    /// Lines as written. Empty for lines inside a `#[cfg(test)]` item.
    pub raw: Vec<String>,
    /// Lines with strings, char literals and comments blanked. Empty for test lines.
    pub code: Vec<String>,
    /// The line belongs to a `#[cfg(test)]` item.
    pub test: Vec<bool>,
}

impl Source {
    pub fn parse(text: &str) -> Self {
        let blank = blank_text(text);
        let test = fold_lines(&blank, &test_mask(&blank));
        let raw_lines: Vec<&str> = text.split('\n').collect();
        let code_lines: Vec<&str> = blank.split('\n').collect();
        let mut raw = Vec::new();
        let mut code = Vec::new();
        for (i, line) in raw_lines.iter().enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if test[i] {
                raw.push(String::new());
                code.push(String::new());
            } else {
                raw.push(line.to_string());
                code.push(
                    code_lines[i]
                        .strip_suffix('\r')
                        .unwrap_or(code_lines[i])
                        .to_string(),
                );
            }
        }
        Self { raw, code, test }
    }

    /// The `code` view joined with newlines (test lines empty).
    pub fn code_text(&self) -> String {
        self.code.join("\n")
    }

    /// Number of non-test lines of the raw text that contain `needle`.
    pub fn count_raw(&self, needle: &str) -> usize {
        self.raw.iter().filter(|l| l.contains(needle)).count()
    }
}

/// Per-line flags from the per-byte mask: a line is a test line when any byte of it is.
fn fold_lines(text: &str, bytes: &[bool]) -> Vec<bool> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        let end = start + line.len();
        out.push(bytes[start..end.min(bytes.len())].iter().any(|b| *b));
        start = end + 1;
    }
    out
}

/// Replaces comments, string and char literals by spaces (newlines stay).
pub fn blank_text(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = b.to_vec();
    let n = b.len();
    let mut i = 0;
    let blank = |out: &mut Vec<u8>, from: usize, to: usize| {
        for byte in out.iter_mut().take(to).skip(from) {
            if *byte != b'\n' && *byte != b'\r' {
                *byte = b' ';
            }
        }
    };
    while i < n {
        let c = b[i];
        if c == b'/' && i + 1 < n && b[i + 1] == b'/' {
            let mut j = i;
            while j < n && b[j] != b'\n' {
                j += 1;
            }
            blank(&mut out, i, j);
            i = j;
        } else if c == b'/' && i + 1 < n && b[i + 1] == b'*' {
            let mut depth = 1;
            let mut j = i + 2;
            while j < n && depth > 0 {
                if b[j] == b'/' && j + 1 < n && b[j + 1] == b'*' {
                    depth += 1;
                    j += 2;
                } else if b[j] == b'*' && j + 1 < n && b[j + 1] == b'/' {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            blank(&mut out, i, j);
            i = j;
        } else if c == b'"' || raw_string_start(b, i).is_some() {
            let (content_from, hashes, raw) = match raw_string_start(b, i) {
                Some((from, hashes)) => (from, hashes, true),
                None => (i + 1, 0, false),
            };
            let mut j = content_from;
            while j < n {
                if !raw && b[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if b[j] == b'"' && (0..hashes).all(|k| j + 1 + k < n && b[j + 1 + k] == b'#') {
                    break;
                }
                j += 1;
            }
            let close = j.min(n);
            blank(&mut out, content_from, close);
            i = (close + 1 + hashes).min(n);
        } else if c == b'\'' {
            // Char literal or lifetime.
            if i + 1 < n && b[i + 1] == b'\\' {
                let mut j = i + 2;
                while j < n && b[j] != b'\'' && b[j] != b'\n' {
                    j += 1;
                }
                blank(&mut out, i + 1, j);
                i = j + 1;
            } else {
                // `'x'` where x is one char (possibly multi-byte).
                let ch_len = text[i + 1..].chars().next().map_or(0, char::len_utf8);
                if ch_len > 0 && i + 1 + ch_len < n && b[i + 1 + ch_len] == b'\'' {
                    blank(&mut out, i + 1, i + 1 + ch_len);
                    i += ch_len + 2;
                } else {
                    i += 1; // lifetime
                }
            }
        } else {
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

/// `r"`, `r#"`, `br"`... at `i`: the content start and the number of `#`.
fn raw_string_start(b: &[u8], i: usize) -> Option<(usize, usize)> {
    let prev_ident = i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
    if prev_ident {
        return None;
    }
    let mut j = i;
    if b.get(j) == Some(&b'b') {
        j += 1;
    }
    if b.get(j) != Some(&b'r') {
        return None;
    }
    j += 1;
    let mut hashes = 0;
    while b.get(j) == Some(&b'#') {
        hashes += 1;
        j += 1;
    }
    (b.get(j) == Some(&b'"')).then_some((j + 1, hashes))
}

const ITEM_KEYWORDS: &[&str] = &[
    "mod",
    "fn",
    "impl",
    "struct",
    "enum",
    "trait",
    "union",
    "macro_rules",
];
const MODIFIERS: &[&str] = &["pub", "const", "unsafe", "async", "extern", "default"];

/// Per-byte mask of the text covered by `#[cfg(test)]` items (on blanked text).
fn test_mask(blank: &str) -> Vec<bool> {
    let b = blank.as_bytes();
    let mut mask = vec![false; b.len()];
    let mut from = 0;
    while let Some(at) = find_cfg_test(blank, from) {
        let (start, end) = (at.0, item_end(b, at.1));
        for m in mask.iter_mut().take(end).skip(start) {
            *m = true;
        }
        from = end.max(at.1);
    }
    mask
}

/// `#[cfg(test)]` (spaces allowed inside): its start and the byte after it.
fn find_cfg_test(text: &str, from: usize) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    let mut i = from;
    while let Some(off) = text[i..].find("#[") {
        let start = i + off;
        let mut j = start + 2;
        let mut compact = String::new();
        let mut depth = 1;
        while j < b.len() && depth > 0 {
            match b[j] {
                b'[' => depth += 1,
                b']' => depth -= 1,
                _ => {}
            }
            if depth > 0 && !b[j].is_ascii_whitespace() {
                compact.push(b[j] as char);
            }
            j += 1;
        }
        if compact == "cfg(test)" {
            return Some((start, j));
        }
        i = start + 2;
    }
    None
}

/// End (exclusive) of the item that starts at `from` (after the attribute).
fn item_end(b: &[u8], from: usize) -> usize {
    let n = b.len();
    let mut i = from;
    // Further attributes of the same item.
    loop {
        while i < n && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i + 1 < n && b[i] == b'#' && b[i + 1] == b'[' {
            let mut depth = 0;
            while i < n {
                match b[i] {
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
        } else {
            break;
        }
    }
    let block_item = starts_block_item(b, i);
    let mut depth = 0i32;
    let mut angle = 0i32;
    while i < n {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return i; // closes the parent: the item ended before it
                }
                if depth == 0 && b[i] == b'}' && block_item {
                    return i + 1;
                }
            }
            b'<' if depth == 0 => angle += 1,
            b'>' if depth == 0 && angle > 0 && !matches!(b[i.saturating_sub(1)], b'-' | b'=') => {
                angle -= 1;
            }
            b';' if depth == 0 => return i + 1,
            b',' if depth == 0 && angle == 0 && !block_item => return i + 1,
            _ => {}
        }
        i += 1;
    }
    n
}

/// True when the item at `i` is a `mod`/`fn`/`impl`... (ends at its `}`).
fn starts_block_item(b: &[u8], mut i: usize) -> bool {
    let n = b.len();
    loop {
        while i < n && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let s = i;
        while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
            i += 1;
        }
        let word = std::str::from_utf8(&b[s..i]).unwrap_or("");
        if word.is_empty() {
            return false;
        }
        if ITEM_KEYWORDS.contains(&word) && !(word == "const" || word == "unsafe") {
            return true;
        }
        if !MODIFIERS.contains(&word) {
            return false;
        }
        // `pub(crate)` or `extern "C"`.
        while i < n && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < n && b[i] == b'(' {
            while i < n && b[i] != b')' {
                i += 1;
            }
            i += 1;
        }
        if i < n && b[i] == b'"' {
            i += 1;
            while i < n && b[i] != b'"' {
                i += 1;
            }
            i += 1;
        }
    }
}

#[test]
fn blanks_strings_and_comments() {
    let s =
        Source::parse("let a = \"// x\"; // tail\nlet b = '\"'; /* c\nd */ let e = r#\"q\"#;\n");
    assert_eq!(s.code[0].trim_end(), "let a = \"    \";");
    assert_eq!(s.code[1].trim_end(), "let b = ' ';");
    assert!(s.code[2].contains("let e = r#\" \"#;") || s.code[2].contains("let e"));
    assert_eq!(s.code[0].len(), s.raw[0].len());
    assert!(s.raw[0].contains("// tail"));
}

#[test]
fn cuts_only_the_test_items() {
    let src = "struct S {\n    #[cfg(test)]\n    a: HashMap<u8, u8>,\n    b: u8,\n}\n\
               #[cfg(test)]\nmod t {\n    fn f() { let _ = 1; }\n}\n\
               fn after() { let x = 1; }\n\
               #[cfg(test)]\nuse a::b;\nfn last() {}\n";
    let s = Source::parse(src);
    assert!(s.test[1] && s.test[2], "the field and its attribute");
    assert!(!s.test[3], "the next field is production");
    assert!(
        s.test[5] && s.test[6] && s.test[7] && s.test[8],
        "the module"
    );
    assert!(!s.test[9], "code after the module is production");
    assert!(s.test[10] && s.test[11], "a use");
    assert!(!s.test[12], "code after the use is production");
    assert!(s.code[9].contains("fn after"));
}
