//! TOML. The line state is a stack: a `"""` or `'''` string left open at the
//! end of a line is the top frame, and each array that is still open is a frame
//! below it (arrays span lines, so a `[` inside one is a value, not a header).
//! A full stack loses the deepest frames; the rest of the line is then read
//! without them.

use super::{push_token, Highlighter, LineScanner, LineState, Token, TokenKind};

/// TOML tokenizer.
#[derive(Debug, Clone, Copy, Default)]
pub struct TomlHighlighter;

const MULTI_BASIC: u32 = 1;
const MULTI_LITERAL: u32 = 2;
/// One `[` of an array that has not been closed yet.
const IN_ARRAY: u32 = 3;

fn is_bare(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

/// The span after a name is `=` (with dotted-key `.` segments before it).
fn key_follows(rest: &str) -> bool {
    let mut t = rest.trim_start();
    loop {
        if t.starts_with('=') {
            return true;
        }
        let r = match t.strip_prefix('.') {
            Some(r) => r.trim_start(),
            None => return false,
        };
        let body = r.trim_start_matches(is_bare);
        if body.len() == r.len() {
            return false;
        }
        t = body.trim_start();
    }
}

impl Highlighter for TomlHighlighter {
    fn name(&self) -> &str {
        "TOML"
    }

    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        let mut s = LineScanner::new(line);
        let mut st = state;
        // A multi-line string left open by an earlier line is the top frame.
        let open_string = match st.top() {
            MULTI_BASIC => Some(("\"\"\"", true)),
            MULTI_LITERAL => Some(("'''", false)),
            _ => None,
        };
        if let Some((delim, escapes)) = open_string {
            if !s.eat_string_body(delim, escapes, out) {
                return st;
            }
            st.pop();
        }

        let mut line_start = true;
        while let Some(c) = s.peek() {
            if c.is_whitespace() {
                s.bump();
                continue;
            }
            let start = s.pos();
            let at_start = std::mem::replace(&mut line_start, false);
            if c == '#' {
                s.eat_line_comment(start, out);
            } else if at_start && c == '[' && st.is_initial() {
                s.bump();
                let double = s.eat("[");
                s.eat_while(|ch| ch != ']');
                s.eat("]");
                if double {
                    s.eat("]");
                }
                push_token(out, start, s.pos(), TokenKind::Heading);
            } else if s.starts_with("\"\"\"") || s.starts_with("'''") {
                let literal = s.starts_with("'''");
                let delim = if literal { "'''" } else { "\"\"\"" };
                s.eat(delim);
                push_token(out, start, s.pos(), TokenKind::String);
                if !s.eat_string_body(delim, !literal, out) {
                    // With a full stack the string is not remembered.
                    st.push(if literal { MULTI_LITERAL } else { MULTI_BASIC });
                    return st;
                }
            } else if c == '"' || c == '\'' {
                let before = out.len();
                s.bump();
                push_token(out, start, s.pos(), TokenKind::String);
                let (quote, escapes) = if c == '"' { ("\"", true) } else { ("'", false) };
                s.eat_string_body(quote, escapes, out);
                if key_follows(s.rest()) {
                    for t in out.iter_mut().skip(before) {
                        if t.kind == TokenKind::String {
                            t.kind = TokenKind::Property;
                        }
                    }
                }
            } else if c.is_ascii_digit()
                || (matches!(c, '+' | '-')
                    && s.peek_nth(1)
                        .is_some_and(|d| d.is_ascii_digit() || d == 'i' || d == 'n'))
            {
                // Number, date/time (1979-05-27T07:32:00Z), inf, nan.
                s.bump();
                s.eat_while(|ch| is_bare(ch) || matches!(ch, ':' | '.' | '+'));
                let word = s.line().get(start..s.pos()).unwrap_or("");
                let kind = if key_follows(s.rest()) {
                    TokenKind::Property
                } else if matches!(word, "+inf" | "-inf" | "+nan" | "-nan" | "inf" | "nan") {
                    TokenKind::Constant
                } else {
                    TokenKind::Number
                };
                push_token(out, start, s.pos(), kind);
            } else if is_bare(c) {
                s.eat_while(is_bare);
                let word = s.line().get(start..s.pos()).unwrap_or("");
                let kind = if key_follows(s.rest()) {
                    TokenKind::Property
                } else if matches!(word, "true" | "false" | "inf" | "nan") {
                    TokenKind::Constant
                } else {
                    TokenKind::Invalid
                };
                push_token(out, start, s.pos(), kind);
            } else {
                s.bump();
                // Arrays nest: `[` opens one, `]` closes the innermost.
                match c {
                    '[' => {
                        st.push(IN_ARRAY);
                    }
                    ']' if st.top() == IN_ARRAY => {
                        st.pop();
                    }
                    _ => {}
                }
                if matches!(c, '=' | ',' | '[' | ']' | '{' | '}' | '.') {
                    push_token(out, start, s.pos(), TokenKind::Punctuation);
                }
            }
        }
        st
    }
}

#[cfg(test)]
mod tests {
    use super::super::tokenize_all;
    use super::*;

    fn kinds(line: &str) -> Vec<(String, TokenKind)> {
        tokenize_all(&TomlHighlighter, line)[0]
            .iter()
            .map(|t| (line.get(t.start..t.end).unwrap_or("").to_owned(), t.kind))
            .collect()
    }

    #[test]
    fn table_headers_and_keys() {
        assert!(kinds("[package]").contains(&("[package]".into(), TokenKind::Heading)));
        assert!(kinds("[[bin]]").contains(&("[[bin]]".into(), TokenKind::Heading)));
        let k = kinds("a.b = 1");
        assert!(k.contains(&("a".into(), TokenKind::Property)));
        assert!(k.contains(&("b".into(), TokenKind::Property)));
        assert!(
            kinds("\"quoted key\" = 2").contains(&("\"quoted key\"".into(), TokenKind::Property))
        );
    }

    #[test]
    fn basic_and_literal_strings_with_escapes() {
        let k = kinds(r#"s = "a\tb""#);
        assert!(k.contains(&("\\t".into(), TokenKind::Escape)));
        assert!(k.contains(&("s".into(), TokenKind::Property)));
        let k = kinds(r"p = 'C:\x'");
        assert!(k.contains(&("'C:\\x'".into(), TokenKind::String)));
    }

    #[test]
    fn multiline_strings_carry_state() {
        let lines = tokenize_all(&TomlHighlighter, "s = \"\"\"\nabc\n\"\"\"\nn = 1");
        assert_eq!(lines[1][0], Token::new(0, 3, TokenKind::String));
        assert_eq!(lines[2][0], Token::new(0, 3, TokenKind::String));
        assert!(lines[3].iter().any(|t| t.kind == TokenKind::Property));
        assert!(lines[3].iter().any(|t| t.kind == TokenKind::Number));
    }

    #[test]
    fn numbers_dates_and_constants() {
        assert!(kinds("d = 1979-05-27T07:32:00Z")
            .contains(&("1979-05-27T07:32:00Z".into(), TokenKind::Number)));
        assert!(kinds("f = +inf").contains(&("+inf".into(), TokenKind::Constant)));
        assert!(kinds("b = true").contains(&("true".into(), TokenKind::Constant)));
        assert!(kinds("i = 1_000").contains(&("1_000".into(), TokenKind::Number)));
    }

    #[test]
    fn comments_and_unicode_keys() {
        assert!(kinds("# comentário \"x\"")
            .contains(&("# comentário \"x\"".into(), TokenKind::Comment)));
        let k = kinds("名前 = \"café\" # fim");
        assert!(k.contains(&("名前".into(), TokenKind::Property)));
        assert!(k.contains(&("\"café\"".into(), TokenKind::String)));
        assert!(k.contains(&("# fim".into(), TokenKind::Comment)));
    }

    #[test]
    fn array_across_lines_is_not_a_table_header() {
        // A3: a `[` inside an array that is still open is a value, not a header.
        let lines = tokenize_all(&TomlHighlighter, "m = [\n  [1, 2],\n  [3, 4],\n]\n[t]");
        assert!(lines[1].iter().all(|t| t.kind != TokenKind::Heading));
        assert!(lines[2].iter().all(|t| t.kind != TokenKind::Heading));
        assert!(lines[4].iter().any(|t| t.kind == TokenKind::Heading));
    }
}
