//! Rust. State: low byte = 0 code, 1 block comment, 2 open `"` string,
//! 3 raw string, 4 attribute `#[...]` still open; in the high bits, the comment
//! depth, the number of `#` in the raw string, or the bracket depth of the
//! attribute.

use super::{is_ident_start, push_token, Highlighter, LineScanner, LineState, Token, TokenKind};

/// Rust tokenizer.
#[derive(Debug, Clone, Copy, Default)]
pub struct RustHighlighter;

const CODE: u32 = 0;
const BLOCK: u32 = 1;
const STR: u32 = 2;
const RAW: u32 = 3;
const ATTR: u32 = 4;

/// The next identifier is a function / type name.
const NEXT_NONE: u8 = 0;
const NEXT_FN: u8 = 1;
const NEXT_TYPE: u8 = 2;

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
    "return", "self", "Self", "static", "struct", "super", "trait", "type", "unsafe", "use",
    "where", "while", "yield",
];

const PRIMITIVES: &[&str] = &[
    "bool", "char", "str", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64",
    "u128", "usize", "f32", "f64",
];

const OPERATORS: &[&str] = &[
    "<<=", ">>=", "...", "..=", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=", "%=",
    "^=", "&=", "|=", "<<", ">>", "->", "=>", "..", "+", "-", "*", "/", "%", "^", "!", "&", "|",
    "=", "<", ">", "@", "?", "~",
];

fn pack(kind: u32, count: u32) -> u32 {
    kind | (count.min(0x00ff_ffff) << 8)
}

/// Body of a (nested) block comment. `start` is where the token begins.
/// Returns the end-of-line state.
fn scan_block(s: &mut LineScanner, mut depth: u32, start: usize, out: &mut Vec<Token>) -> u32 {
    while !s.at_end() {
        if s.eat("/*") {
            depth = depth.saturating_add(1);
        } else if s.eat("*/") {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                push_token(out, start, s.pos(), TokenKind::Comment);
                return CODE;
            }
        } else {
            s.bump();
        }
    }
    push_token(out, start, s.pos(), TokenKind::Comment);
    pack(BLOCK, depth)
}

/// Body of an attribute `#[...]` with `depth` brackets open, from the cursor.
/// `start` is where the token begins. Returns the end-of-line state.
fn scan_attr(s: &mut LineScanner, mut depth: u32, start: usize, out: &mut Vec<Token>) -> u32 {
    while let Some(ch) = s.bump() {
        match ch {
            '[' => depth = depth.saturating_add(1),
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    push_token(out, start, s.pos(), TokenKind::Attribute);
                    return CODE;
                }
            }
            _ => {}
        }
    }
    push_token(out, start, s.pos(), TokenKind::Attribute);
    pack(ATTR, depth)
}

/// Raw string body with `hashes` `#`; `true` if it closed on this line.
fn scan_raw(s: &mut LineScanner, hashes: u32, out: &mut Vec<Token>) -> bool {
    let seg = s.pos();
    while !s.at_end() {
        if s.peek() == Some('"') && closes_raw(s.rest(), hashes as usize) {
            s.bump();
            for _ in 0..hashes {
                s.bump();
            }
            push_token(out, seg, s.pos(), TokenKind::String);
            return true;
        }
        s.bump();
    }
    push_token(out, seg, s.pos(), TokenKind::String);
    false
}

/// `rest` starts with the closing quote followed by `hashes` `#`.
fn closes_raw(rest: &str, hashes: usize) -> bool {
    rest.as_bytes()
        .get(1..=hashes)
        .is_some_and(|h| h.iter().all(|&b| b == b'#'))
}

/// Raw string opening (`r"`, `r#"`, `br"`...): (bytes up to and including
/// the quote, number of `#`).
fn raw_open(rest: &str) -> Option<(usize, u32)> {
    let b = rest.as_bytes();
    let mut i = usize::from(b.first() == Some(&b'b'));
    if b.get(i) != Some(&b'r') {
        return None;
    }
    i += 1;
    let hashes_start = i;
    while b.get(i) == Some(&b'#') {
        i += 1;
    }
    if b.get(i) != Some(&b'"') {
        return None;
    }
    Some((i + 1, (i - hashes_start) as u32))
}

/// `rest` starts with a one-character literal: `'a'`, `'é'`.
fn is_char_literal(rest: &str) -> bool {
    let mut it = rest.chars();
    it.next() == Some('\'') && it.next().is_some_and(|c| c != '\'') && it.next() == Some('\'')
}

/// Constant by convention: uppercase letters, digits and `_` (with at least one letter).
fn is_const_name(word: &str) -> bool {
    word.len() > 1
        && word.chars().any(char::is_uppercase)
        && word
            .chars()
            .all(|c| c.is_uppercase() || c.is_ascii_digit() || c == '_')
}

impl Highlighter for RustHighlighter {
    fn name(&self) -> &str {
        "Rust"
    }

    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        let mut s = LineScanner::new(line);
        let (kind, count) = (state.top() & 0xff, state.top() >> 8);
        let st = match kind {
            BLOCK => scan_block(&mut s, count, 0, out),
            ATTR => scan_attr(&mut s, count, 0, out),
            STR => {
                if s.eat_string_body("\"", true, out) {
                    CODE
                } else {
                    STR
                }
            }
            RAW => {
                if scan_raw(&mut s, count, out) {
                    CODE
                } else {
                    pack(RAW, count)
                }
            }
            _ => CODE,
        };
        if st != CODE {
            return LineState::from_frame(st);
        }

        let mut next = NEXT_NONE;
        while let Some(c) = s.peek() {
            if c.is_whitespace() {
                s.bump();
                continue;
            }
            let start = s.pos();
            let prev = std::mem::replace(&mut next, NEXT_NONE);
            if s.starts_with("//") {
                s.eat_line_comment(start, out);
            } else if s.starts_with("/*") {
                let st = scan_block(&mut s, 0, start, out);
                if st != CODE {
                    return LineState::from_frame(st);
                }
            } else if c == '"' || s.starts_with("b\"") {
                if c == 'b' {
                    s.bump();
                }
                s.bump();
                push_token(out, start, s.pos(), TokenKind::String);
                if !s.eat_string_body("\"", true, out) {
                    return LineState::from_frame(STR);
                }
            } else if let Some((open, hashes)) = raw_open(s.rest()) {
                for _ in 0..open {
                    s.bump();
                }
                push_token(out, start, s.pos(), TokenKind::String);
                if !scan_raw(&mut s, hashes, out) {
                    return LineState::from_frame(pack(RAW, hashes));
                }
            } else if c == '\'' {
                if s.peek_nth(1) == Some('\\') {
                    s.bump();
                    push_token(out, start, s.pos(), TokenKind::String);
                    let esc = s.pos();
                    s.bump();
                    s.bump();
                    push_token(out, esc, s.pos(), TokenKind::Escape);
                    let body = s.pos();
                    s.eat_while(|ch| ch != '\'');
                    s.eat("'");
                    push_token(out, body, s.pos(), TokenKind::String);
                } else if is_char_literal(s.rest()) {
                    for _ in 0..3 {
                        s.bump();
                    }
                    push_token(out, start, s.pos(), TokenKind::String);
                } else if s.peek_nth(1).is_some_and(is_ident_start) {
                    // Lifetime ('a, 'static).
                    s.bump();
                    s.eat_ident();
                    push_token(out, start, s.pos(), TokenKind::Attribute);
                } else {
                    s.bump();
                }
            } else if s.starts_with("#[") || s.starts_with("#![") {
                let st = scan_attr(&mut s, 0, start, out);
                if st != CODE {
                    return LineState::from_frame(st);
                }
            } else if c.is_ascii_digit() {
                s.eat_number_with_suffix();
                push_token(out, start, s.pos(), TokenKind::Number);
            } else if is_ident_start(c) {
                let word = s.eat_ident().unwrap_or("");
                let call =
                    s.peek() == Some('(') || (s.peek() == Some('!') && s.peek_nth(1) != Some('='));
                let kind = if KEYWORDS.contains(&word) {
                    Some(TokenKind::Keyword)
                } else if matches!(word, "true" | "false") {
                    Some(TokenKind::Constant)
                } else if PRIMITIVES.contains(&word) {
                    Some(TokenKind::Type)
                } else if prev == NEXT_FN || call {
                    Some(TokenKind::Function)
                } else if prev == NEXT_TYPE {
                    Some(TokenKind::Type)
                } else if is_const_name(word) {
                    Some(TokenKind::Constant)
                } else if word.starts_with(char::is_uppercase) {
                    Some(TokenKind::Type)
                } else {
                    None
                };
                next = match word {
                    "fn" => NEXT_FN,
                    "struct" | "enum" | "trait" | "type" => NEXT_TYPE,
                    _ => NEXT_NONE,
                };
                if let Some(k) = kind {
                    push_token(out, start, s.pos(), k);
                }
            } else {
                let op = s.eat_first_of(OPERATORS);
                match op {
                    Some(_) => {
                        push_token(out, start, s.pos(), TokenKind::Operator);
                    }
                    None => {
                        s.bump();
                        if matches!(
                            c,
                            '(' | ')' | '[' | ']' | '{' | '}' | ';' | ',' | '.' | ':' | '#' | '$'
                        ) {
                            push_token(out, start, s.pos(), TokenKind::Punctuation);
                        }
                    }
                }
            }
        }
        LineState::from_frame(CODE)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tokenize_all;
    use super::*;

    fn kinds(line: &str) -> Vec<(String, TokenKind)> {
        tokenize_all(&RustHighlighter, line)[0]
            .iter()
            .map(|t| (line.get(t.start..t.end).unwrap_or("").to_owned(), t.kind))
            .collect()
    }

    #[test]
    fn keywords_types_functions_and_attributes() {
        let k = kinds("let v: Vec<u8> = make(1u8); #[derive(Debug)] fn f() {}");
        assert!(k.contains(&("let".into(), TokenKind::Keyword)));
        assert!(k.contains(&("Vec".into(), TokenKind::Type)));
        assert!(k.contains(&("u8".into(), TokenKind::Type)));
        assert!(k.contains(&("make".into(), TokenKind::Function)));
        assert!(k.contains(&("1u8".into(), TokenKind::Number)));
        assert!(k.contains(&("#[derive(Debug)]".into(), TokenKind::Attribute)));
        assert!(k.contains(&("f".into(), TokenKind::Function)));
    }

    #[test]
    fn strings_chars_and_lifetimes() {
        let k = kinds(r#"let c = 'a'; let e = '\n'; let s = "x\t"; fn g<'b>() {}"#);
        assert!(k.contains(&("'a'".into(), TokenKind::String)));
        assert!(k.contains(&("\\n".into(), TokenKind::Escape)));
        assert!(k.contains(&("\\t".into(), TokenKind::Escape)));
        assert!(k.contains(&("'b".into(), TokenKind::Attribute)));
    }

    #[test]
    fn comments_nest_within_a_line() {
        let k = kinds("x // tail");
        assert!(k.contains(&("// tail".into(), TokenKind::Comment)));
        let k = kinds("/* a /* b */ still */ let");
        assert_eq!(k[0], ("/* a /* b */ still */".into(), TokenKind::Comment));
        assert_eq!(k[1], ("let".into(), TokenKind::Keyword));
    }

    #[test]
    fn multiline_strings_and_block_comments_carry_state() {
        let lines = tokenize_all(
            &RustHighlighter,
            "let s = \"abc\n def\";\nlet r = r#\"x\ny\"#;",
        );
        assert_eq!(lines[1][0], Token::new(0, 5, TokenKind::String));
        assert_eq!(
            lines[1].last().map(|t| t.kind),
            Some(TokenKind::Punctuation)
        );
        assert_eq!(lines[3][0], Token::new(0, 3, TokenKind::String));
        assert_eq!(
            lines[3].last().map(|t| t.kind),
            Some(TokenKind::Punctuation)
        );

        // A nested comment that crosses two lines: depth 2 -> 1 -> 0.
        let lines = tokenize_all(&RustHighlighter, "/* a /*\nb */ c */ x");
        assert_eq!(lines[1][0], Token::new(0, 9, TokenKind::Comment));
    }

    #[test]
    fn attribute_spanning_lines_carries_state() {
        // `#[derive(` opens and `Debug)]` closes: the second line is all attribute (A13).
        let lines = tokenize_all(&RustHighlighter, "#[derive(\n  Debug)]\nlet x = 1;");
        assert_eq!(lines[1], vec![Token::new(0, 9, TokenKind::Attribute)]);
        assert_eq!(lines[2][0].kind, TokenKind::Keyword);
        // Brackets nest: the attribute closes only when the depth returns to 0.
        let lines = tokenize_all(&RustHighlighter, "#[a[1\n]2]\nlet y");
        assert_eq!(lines[1], vec![Token::new(0, 3, TokenKind::Attribute)]);
        assert_eq!(lines[2][0].kind, TokenKind::Keyword);
    }

    #[test]
    fn unicode_does_not_panic() {
        let k = kinds("let café = \"ação 日本\"; let c = 'é'; // ünï");
        assert!(k.contains(&("\"ação 日本\"".into(), TokenKind::String)));
        assert!(k.contains(&("'é'".into(), TokenKind::String)));
        assert!(k.contains(&("// ünï".into(), TokenKind::Comment)));
        let _ = kinds("let 名 = r#\"δ\"#; /* ∑ */ ü");
    }
}
