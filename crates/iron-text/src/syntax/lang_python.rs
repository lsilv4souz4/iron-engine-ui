//! Python. State: 0 code; 1 and 2 open triple-quoted string (`"""`, `'''`);
//! 3 and 4 the same, in raw form (no escapes); 5 to 8 a single-quoted string
//! continued by a backslash at the end of the line (double quote, single
//! quote, and their raw forms).

use super::{is_ident_start, push_token, Highlighter, LineScanner, LineState, Token, TokenKind};

/// Python tokenizer.
#[derive(Debug, Clone, Copy, Default)]
pub struct PythonHighlighter;

const CODE: u32 = 0;
const TRIPLE_DQ: u32 = 1;
const TRIPLE_SQ: u32 = 2;
const RAW_TRIPLE_DQ: u32 = 3;
const RAW_TRIPLE_SQ: u32 = 4;
const SINGLE_DQ: u32 = 5;
const SINGLE_SQ: u32 = 6;
const RAW_SINGLE_DQ: u32 = 7;
const RAW_SINGLE_SQ: u32 = 8;

/// The next identifier is a function / class name.
const NEXT_NONE: u8 = 0;
const NEXT_DEF: u8 = 1;
const NEXT_CLASS: u8 = 2;

const KEYWORDS: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda",
    "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield", "match",
    "case",
];

const BUILTINS: &[&str] = &[
    "abs",
    "all",
    "any",
    "bin",
    "bool",
    "bytes",
    "callable",
    "chr",
    "dict",
    "dir",
    "divmod",
    "enumerate",
    "eval",
    "exec",
    "filter",
    "float",
    "format",
    "frozenset",
    "getattr",
    "hasattr",
    "hash",
    "help",
    "hex",
    "id",
    "input",
    "int",
    "isinstance",
    "issubclass",
    "iter",
    "len",
    "list",
    "map",
    "max",
    "min",
    "next",
    "object",
    "oct",
    "open",
    "ord",
    "pow",
    "print",
    "range",
    "repr",
    "reversed",
    "round",
    "set",
    "setattr",
    "slice",
    "sorted",
    "str",
    "sum",
    "super",
    "tuple",
    "type",
    "vars",
    "zip",
];

const OPERATORS: &[&str] = &[
    "**=", "//=", ">>=", "<<=", "...", "**", "//", "==", "!=", "<=", ">=", "->", ":=", "+=", "-=",
    "*=", "/=", "%=", "&=", "|=", "^=", "<<", ">>", "+", "-", "*", "/", "%", "&", "|", "^", "~",
    "<", ">", "=", "@",
];

/// String prefix (`r`, `b`, `f`, `rb`, `u`...) followed by a quote:
/// (prefix length, whether it is raw).
fn string_prefix(rest: &str) -> Option<(usize, bool)> {
    let b = rest.as_bytes();
    let len = b
        .iter()
        .take(3)
        .take_while(|c| c.is_ascii_alphabetic())
        .count();
    if len > 2 {
        return None;
    }
    let q = b.get(len)?;
    if *q != b'"' && *q != b'\'' {
        return None;
    }
    let p = rest.get(..len)?;
    if !["", "r", "b", "f", "u", "rb", "br", "fr", "rf"]
        .iter()
        .any(|x| p.eq_ignore_ascii_case(x))
    {
        return None;
    }
    Some((len, p.bytes().any(|c| c.eq_ignore_ascii_case(&b'r'))))
}

/// Whether a single-quoted string left open at the end of `line` continues on the
/// next line: the line ends with an odd number of backslashes (the last one
/// escapes the newline). Only called when the string did not close.
fn continues_with_backslash(line: &str) -> bool {
    line.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
}

/// Opens a string at the current quote (the prefix was already consumed). Returns the
/// end-of-line state.
fn open_string(
    s: &mut LineScanner,
    start: usize,
    raw: bool,
    line: &str,
    out: &mut Vec<Token>,
) -> u32 {
    let quote = if s.peek() == Some('\'') { '\'' } else { '"' };
    let triple = if quote == '\'' { "'''" } else { "\"\"\"" };
    if s.starts_with(triple) {
        s.eat(triple);
        push_token(out, start, s.pos(), TokenKind::String);
        let state = match (quote, raw) {
            ('"', false) => TRIPLE_DQ,
            ('"', true) => RAW_TRIPLE_DQ,
            (_, false) => TRIPLE_SQ,
            (_, true) => RAW_TRIPLE_SQ,
        };
        return if s.eat_string_body(triple, !raw, out) {
            CODE
        } else {
            state
        };
    }
    let single = if quote == '\'' { "'" } else { "\"" };
    s.eat(single);
    push_token(out, start, s.pos(), TokenKind::String);
    if s.eat_string_body(single, !raw, out) || !continues_with_backslash(line) {
        return CODE;
    }
    match (quote, raw) {
        ('"', false) => SINGLE_DQ,
        ('"', true) => RAW_SINGLE_DQ,
        (_, false) => SINGLE_SQ,
        (_, true) => RAW_SINGLE_SQ,
    }
}

/// Continues an open string (triple-quoted or continued by a backslash). Returns the
/// end-of-line state.
fn continue_string(s: &mut LineScanner, state: u32, line: &str, out: &mut Vec<Token>) -> u32 {
    let (delim, escapes, again) = match state {
        TRIPLE_DQ => ("\"\"\"", true, TRIPLE_DQ),
        TRIPLE_SQ => ("'''", true, TRIPLE_SQ),
        RAW_TRIPLE_DQ => ("\"\"\"", false, RAW_TRIPLE_DQ),
        RAW_TRIPLE_SQ => ("'''", false, RAW_TRIPLE_SQ),
        SINGLE_DQ => ("\"", true, SINGLE_DQ),
        SINGLE_SQ => ("'", true, SINGLE_SQ),
        RAW_SINGLE_DQ => ("\"", false, RAW_SINGLE_DQ),
        RAW_SINGLE_SQ => ("'", false, RAW_SINGLE_SQ),
        _ => return CODE,
    };
    if s.eat_string_body(delim, escapes, out) {
        return CODE;
    }
    // A single-quoted string ends with the line unless the line was continued.
    if state >= SINGLE_DQ && !continues_with_backslash(line) {
        CODE
    } else {
        again
    }
}

impl Highlighter for PythonHighlighter {
    fn name(&self) -> &str {
        "Python"
    }

    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        let mut s = LineScanner::new(line);
        let open = continue_string(&mut s, state.top(), line, out);
        if open != CODE {
            return LineState::from_frame(open);
        }

        let mut next = NEXT_NONE;
        while let Some(c) = s.peek() {
            if c.is_whitespace() {
                s.bump();
                continue;
            }
            let start = s.pos();
            let prev = std::mem::replace(&mut next, NEXT_NONE);
            if c == '#' {
                s.eat_line_comment(start, out);
            } else if let Some((plen, raw)) = string_prefix(s.rest()) {
                for _ in 0..plen {
                    s.bump();
                }
                let st = open_string(&mut s, start, raw, line, out);
                if st != CODE {
                    return LineState::from_frame(st);
                }
            } else if c == '@' && s.peek_nth(1).is_some_and(is_ident_start) {
                // Decorator: @name or @name.sub.
                s.bump();
                s.eat_ident();
                while s.eat(".") {
                    s.eat_ident();
                }
                push_token(out, start, s.pos(), TokenKind::Attribute);
            } else if c.is_ascii_digit() {
                s.eat_number_with_suffix();
                push_token(out, start, s.pos(), TokenKind::Number);
            } else if is_ident_start(c) {
                let word = s.eat_ident().unwrap_or("");
                let kind = if matches!(word, "False" | "None" | "True") {
                    Some(TokenKind::Constant)
                } else if KEYWORDS.contains(&word) {
                    Some(TokenKind::Keyword)
                } else if prev == NEXT_DEF {
                    Some(TokenKind::Function)
                } else if prev == NEXT_CLASS {
                    Some(TokenKind::Type)
                } else if BUILTINS.contains(&word) || s.peek() == Some('(') {
                    Some(TokenKind::Function)
                } else {
                    None
                };
                next = match word {
                    "def" => NEXT_DEF,
                    "class" => NEXT_CLASS,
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
                        if matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | ',' | ':' | ';' | '.') {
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
        tokenize_all(&PythonHighlighter, line)[0]
            .iter()
            .map(|t| (line.get(t.start..t.end).unwrap_or("").to_owned(), t.kind))
            .collect()
    }

    #[test]
    fn keywords_constants_and_builtins() {
        let k = kinds("def f(x): return len(x) if None else True");
        assert!(k.contains(&("def".into(), TokenKind::Keyword)));
        assert!(k.contains(&("f".into(), TokenKind::Function)));
        assert!(k.contains(&("return".into(), TokenKind::Keyword)));
        assert!(k.contains(&("len".into(), TokenKind::Function)));
        assert!(k.contains(&("None".into(), TokenKind::Constant)));
        assert!(k.contains(&("True".into(), TokenKind::Constant)));
    }

    #[test]
    fn decorators_and_classes() {
        let k = kinds("@functools.wraps(x)");
        assert!(k.contains(&("@functools.wraps".into(), TokenKind::Attribute)));
        let k = kinds("class Foo:");
        assert!(k.contains(&("Foo".into(), TokenKind::Type)));
    }

    #[test]
    fn string_prefixes_and_escapes() {
        let k = kinds(r#"s = rb"a\n""#);
        assert!(k.contains(&("rb\"a\\n\"".into(), TokenKind::String)));
        let k = kinds(r#"t = f"x\t{y}""#);
        assert!(k.contains(&("\\t".into(), TokenKind::Escape)));
    }

    #[test]
    fn triple_quoted_strings_carry_state() {
        let lines = tokenize_all(&PythonHighlighter, "x = '''a\nb''' + 1\n");
        assert_eq!(lines[1][0], Token::new(0, 4, TokenKind::String));
        assert!(lines[1].iter().any(|t| t.kind == TokenKind::Number));
    }

    #[test]
    fn backslash_continuation_keeps_a_simple_string_open() {
        // `s = "abc\` continues on the next line; `def"` closes it (A12).
        let lines = tokenize_all(&PythonHighlighter, "s = \"abc\\\ndef\"\nx = 1");
        assert_eq!(lines[1], vec![Token::new(0, 4, TokenKind::String)]);
        assert!(lines[2].iter().any(|t| t.kind == TokenKind::Number));
        // Without a backslash the string still ends at the end of the line.
        let lines = tokenize_all(&PythonHighlighter, "s = \"abc\nx = 1");
        assert!(lines[1].iter().any(|t| t.kind == TokenKind::Number));
    }

    #[test]
    fn comments_and_unicode() {
        assert!(kinds("# café 名").contains(&("# café 名".into(), TokenKind::Comment)));
        let k = kinds("π = \"日本\"  # ok");
        assert!(k.contains(&("\"日本\"".into(), TokenKind::String)));
        assert!(k.contains(&("# ok".into(), TokenKind::Comment)));
    }
}
