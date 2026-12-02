//! JSON (also JSONC: `//` and `/* */` comments). State: 1 = inside a
//! block comment.

use super::{push_token, Highlighter, LineScanner, LineState, Token, TokenKind};

/// JSON tokenizer.
#[derive(Debug, Clone, Copy, Default)]
pub struct JsonHighlighter;

const IN_BLOCK: u32 = 1;

impl Highlighter for JsonHighlighter {
    fn name(&self) -> &str {
        "JSON"
    }

    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        let mut s = LineScanner::new(line);
        if state.top() == IN_BLOCK {
            let start = s.pos();
            let closed = s.skip_past("*/");
            push_token(out, start, s.pos(), TokenKind::Comment);
            if !closed {
                return LineState::from_frame(IN_BLOCK);
            }
        }
        while let Some(c) = s.peek() {
            let start = s.pos();
            if c.is_whitespace() {
                s.bump();
            } else if s.starts_with("//") {
                s.eat_line_comment(start, out);
            } else if s.eat("/*") {
                let closed = s.skip_past("*/");
                push_token(out, start, s.pos(), TokenKind::Comment);
                if !closed {
                    return LineState::from_frame(IN_BLOCK);
                }
            } else if c == '"' {
                s.bump();
                let mut body = Vec::new();
                s.eat_string_body("\"", true, &mut body);
                // A string followed by `:` is a key.
                let mut look = LineScanner::new(s.rest());
                look.eat_while(char::is_whitespace);
                let key = look.peek() == Some(':');
                push_token(
                    out,
                    start,
                    start + 1,
                    if key {
                        TokenKind::Property
                    } else {
                        TokenKind::String
                    },
                );
                for t in body {
                    let kind = match (key, t.kind) {
                        (true, TokenKind::String) => TokenKind::Property,
                        (_, k) => k,
                    };
                    push_token(out, t.start, t.end, kind);
                }
            } else if c == '-' || c.is_ascii_digit() {
                s.bump();
                s.eat_number();
                push_token(out, start, s.pos(), TokenKind::Number);
            } else if let Some(word) = s.eat_ident() {
                let kind = match word {
                    "true" | "false" | "null" => TokenKind::Constant,
                    _ => TokenKind::Invalid,
                };
                push_token(out, start, s.pos(), kind);
            } else {
                s.bump();
                push_token(out, start, s.pos(), TokenKind::Punctuation);
            }
        }
        LineState::default()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tokenize_all;
    use super::*;

    fn kinds(line: &str) -> Vec<(String, TokenKind)> {
        tokenize_all(&JsonHighlighter, line)[0]
            .iter()
            .map(|t| (line[t.start..t.end].to_owned(), t.kind))
            .collect()
    }

    #[test]
    fn keys_values_and_literals() {
        let k = kinds(r#"{"a": "b\n", "n": -1.5e3, "t": true}"#);
        assert!(k.contains(&("\"a\"".into(), TokenKind::Property)));
        assert!(k.contains(&("\"b".into(), TokenKind::String)));
        assert!(k.contains(&("\\n".into(), TokenKind::Escape)));
        assert!(k.contains(&("-1.5e3".into(), TokenKind::Number)));
        assert!(k.contains(&("true".into(), TokenKind::Constant)));
    }

    #[test]
    fn block_comment_spans_lines() {
        let lines = tokenize_all(&JsonHighlighter, "1 /* a\nb\nc */ 2");
        assert_eq!(lines[1][0].kind, TokenKind::Comment);
        assert_eq!(lines[2].last().map(|t| t.kind), Some(TokenKind::Number));
    }
}
