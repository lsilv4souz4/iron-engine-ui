//! CSS. State (bits): 1 = block comment open; 2 = after `:` in a
//! declaration (value); 4 = pending at-rule (`@` before the `{`); bits 3..=6 =
//! block depth; from bit 7 onwards, one bit per level (up to 15): 1 if the
//! block is a grouping block (`@media`, `@supports`...), 0 if it holds
//! declarations; bits 23..=30 = how many blocks are open beyond the 15 that
//! have a level bit (so `{` and `}` stay balanced at any depth, up to 255 more);
//! bit 31 = the current statement inside a declaration block is the selector of
//! a nested rule (`&:hover {`).

use super::{
    is_ident_continue, is_ident_start, push_token, quote_text, Highlighter, LineScanner, LineState,
    Token, TokenKind,
};

/// CSS tokenizer.
#[derive(Debug, Clone, Copy, Default)]
pub struct CssHighlighter;

const IN_COMMENT: u32 = 1;
const VALUE: u32 = 2;
const AT_PENDING: u32 = 4;
const DEPTH_SHIFT: u32 = 3;
const DEPTH_MAX: u32 = 15;
const DEPTH_MASK: u32 = DEPTH_MAX << DEPTH_SHIFT;
const GROUP_SHIFT: u32 = 7;
const OVER_SHIFT: u32 = 23;
const OVER_MAX: u32 = 255;
const OVER_MASK: u32 = OVER_MAX << OVER_SHIFT;
const NESTED_SEL: u32 = 1 << 31;

fn depth(st: u32) -> u32 {
    (st & DEPTH_MASK) >> DEPTH_SHIFT
}

/// Inside a declaration block (and not the selectors of a grouping block).
fn in_decl(st: u32) -> bool {
    let d = depth(st);
    d > 0 && ((st >> (GROUP_SHIFT + d - 1)) & 1) == 0
}

fn open_block(st: u32) -> u32 {
    let d = depth(st);
    let group = (st & AT_PENDING) != 0;
    let mut out = st & !(VALUE | AT_PENDING | NESTED_SEL);
    if d < DEPTH_MAX {
        let bit = 1 << (GROUP_SHIFT + d);
        out = (out & !DEPTH_MASK) | ((d + 1) << DEPTH_SHIFT);
        out = if group { out | bit } else { out & !bit };
    } else {
        // Past the last level bit: only count, so `}` can undo it.
        let over = (out & OVER_MASK) >> OVER_SHIFT;
        if over < OVER_MAX {
            out = (out & !OVER_MASK) | ((over + 1) << OVER_SHIFT);
        }
    }
    out
}

fn close_block(st: u32) -> u32 {
    let d = depth(st);
    let out = st & !(VALUE | AT_PENDING | NESTED_SEL);
    let over = (out & OVER_MASK) >> OVER_SHIFT;
    if over > 0 {
        (out & !OVER_MASK) | ((over - 1) << OVER_SHIFT)
    } else if d > 0 {
        (out & !DEPTH_MASK) | ((d - 1) << DEPTH_SHIFT)
    } else {
        out
    }
}

impl Highlighter for CssHighlighter {
    fn name(&self) -> &str {
        "CSS"
    }

    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        let mut s = LineScanner::new(line);
        let mut st = state.top();
        while let Some(c) = s.peek() {
            let start = s.pos();
            let value = (st & VALUE) != 0;
            // In a declaration block a statement that reaches a `{` before a
            // `;` or `}` (or starts with `&`) is the selector of a nested rule.
            if (st & (IN_COMMENT | NESTED_SEL | AT_PENDING)) == 0
                && !value
                && in_decl(st)
                && !c.is_whitespace()
                && !matches!(c, ';' | '{' | '}' | '/' | '"' | '\'' | '!')
                && (c == '&' || opens_rule(s.rest()))
            {
                st |= NESTED_SEL;
            }
            let decl = in_decl(st) && (st & NESTED_SEL) == 0;
            if (st & IN_COMMENT) != 0 {
                let closed = s.skip_past("*/");
                push_token(out, start, s.pos(), TokenKind::Comment);
                if !closed {
                    return LineState::from_frame(st);
                }
                st &= !IN_COMMENT;
            } else if c.is_whitespace() {
                s.bump();
            } else if s.eat("/*") {
                push_token(out, start, s.pos(), TokenKind::Comment);
                st |= IN_COMMENT;
            } else if c == '"' || c == '\'' {
                s.bump();
                push_token(out, start, s.pos(), TokenKind::String);
                s.eat_string_body(quote_text(c), true, out);
            } else if c == '{' {
                s.bump();
                push_token(out, start, s.pos(), TokenKind::Punctuation);
                st = open_block(st);
            } else if c == '}' {
                s.bump();
                push_token(out, start, s.pos(), TokenKind::Punctuation);
                st = close_block(st);
            } else if c == ';' {
                s.bump();
                push_token(out, start, s.pos(), TokenKind::Punctuation);
                st &= !(VALUE | AT_PENDING | NESTED_SEL);
            } else if c == ':' {
                s.bump();
                if value || (st & AT_PENDING) != 0 {
                    push_token(out, start, s.pos(), TokenKind::Punctuation);
                } else if decl {
                    st |= VALUE;
                    push_token(out, start, s.pos(), TokenKind::Punctuation);
                } else {
                    // Pseudo-class or pseudo-element: `:hover`, `::before`.
                    s.eat(":");
                    s.eat_ident();
                    push_token(out, start, s.pos(), TokenKind::Tag);
                }
            } else if c == '@' {
                s.bump();
                s.eat_ident();
                push_token(out, start, s.pos(), TokenKind::Keyword);
                st |= AT_PENDING;
            } else if c == '#' {
                s.bump();
                s.eat_while(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
                let kind = if value {
                    TokenKind::Number
                } else {
                    TokenKind::Tag
                };
                push_token(out, start, s.pos(), kind);
            } else if c == '!' {
                s.bump();
                s.eat_while(char::is_whitespace);
                s.eat_ident();
                push_token(out, start, s.pos(), TokenKind::Keyword);
            } else if c.is_ascii_digit()
                || (matches!(c, '+' | '-' | '.')
                    && s.peek_nth(1).is_some_and(|d| d.is_ascii_digit()))
            {
                if c == '+' || c == '-' {
                    s.bump();
                }
                if s.peek() == Some('.') {
                    s.bump();
                }
                s.eat_number();
                if !s.eat("%") {
                    s.eat_ident();
                }
                push_token(out, start, s.pos(), TokenKind::Number);
            } else if c == '.' && !value && !decl {
                s.bump();
                s.eat_while(|ch| ch.is_alphanumeric() || ch == '-' || ch == '_');
                push_token(out, start, s.pos(), TokenKind::Tag);
            } else if is_ident_start(c)
                || (c == '-' && s.peek_nth(1).is_some_and(|d| is_ident_start(d) || d == '-'))
            {
                s.bump();
                s.eat_while(|ch| ch == '-' || is_ident_continue(ch));
                let word = s.line().get(start..s.pos()).unwrap_or("");
                let call = s.peek() == Some('(');
                let kind = if value {
                    call.then_some(TokenKind::Function)
                } else if decl {
                    Some(TokenKind::Property)
                } else if (st & AT_PENDING) != 0 {
                    matches!(word, "and" | "not" | "only" | "or").then_some(TokenKind::Keyword)
                } else if call {
                    Some(TokenKind::Function)
                } else {
                    Some(TokenKind::Tag)
                };
                if let Some(kind) = kind {
                    push_token(out, start, s.pos(), kind);
                }
            } else if c == '&' && (st & NESTED_SEL) != 0 {
                s.bump();
                push_token(out, start, s.pos(), TokenKind::Tag);
            } else {
                s.bump();
                let kind = match c {
                    '(' | ')' | '[' | ']' | ',' => Some(TokenKind::Punctuation),
                    '>' | '+' | '~' | '*' | '/' | '=' | '|' | '-' => Some(TokenKind::Operator),
                    _ => None,
                };
                if let Some(kind) = kind {
                    push_token(out, start, s.pos(), kind);
                }
            }
        }
        LineState::from_frame(st)
    }
}

/// Whether the text reaches a `{` before a `;`, `}`, quote or `(`: the start of
/// a nested rule rather than a declaration. Only looks at the rest of the line.
fn opens_rule(rest: &str) -> bool {
    for b in rest.bytes() {
        match b {
            b'{' => return true,
            b';' | b'}' | b'"' | b'\'' | b'(' => return false,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::super::tokenize_all;
    use super::*;

    fn kinds(line: &str) -> Vec<(String, TokenKind)> {
        tokenize_all(&CssHighlighter, line)[0]
            .iter()
            .map(|t| (line.get(t.start..t.end).unwrap_or("").to_owned(), t.kind))
            .collect()
    }

    #[test]
    fn selectors_and_properties() {
        let k = kinds(".a #b, div:hover { color: red; }");
        assert!(k.contains(&(".a".to_owned(), TokenKind::Tag)));
        assert!(k.contains(&("#b".to_owned(), TokenKind::Tag)));
        assert!(k.contains(&("div:hover".to_owned(), TokenKind::Tag)));
        assert!(k.contains(&("color".to_owned(), TokenKind::Property)));
    }

    #[test]
    fn values_numbers_colors_and_important() {
        let k = kinds("a { margin: 10px 1.5em 50% #fff !important; }");
        assert!(k.contains(&("10px".to_owned(), TokenKind::Number)));
        assert!(k.contains(&("1.5em".to_owned(), TokenKind::Number)));
        assert!(k.contains(&("50%".to_owned(), TokenKind::Number)));
        assert!(k.contains(&("#fff".to_owned(), TokenKind::Number)));
        assert!(k.contains(&("!important".to_owned(), TokenKind::Keyword)));
    }

    #[test]
    fn functions_in_values() {
        let k = kinds("a { background: url(x.png) var(--c); }");
        assert!(k.contains(&("url".to_owned(), TokenKind::Function)));
        assert!(k.contains(&("var".to_owned(), TokenKind::Function)));
    }

    #[test]
    fn strings_and_escapes() {
        let k = kinds(r#"a[title="x\"y"] { content: "ok"; }"#);
        assert!(k.contains(&("\\\"".to_owned(), TokenKind::Escape)));
        assert!(k.contains(&("\"ok\"".to_owned(), TokenKind::String)));
    }

    #[test]
    fn block_comment_and_declaration_state_carry_across_lines() {
        let lines = tokenize_all(&CssHighlighter, "/* a\nb */ p { }");
        assert_eq!(lines[0][0].kind, TokenKind::Comment);
        assert_eq!(lines[1][0].kind, TokenKind::Comment);
        assert!(lines[1].iter().any(|t| t.kind == TokenKind::Tag));

        let decl = tokenize_all(&CssHighlighter, "a {\n  color: red;\n}\nb { }");
        assert_eq!(decl[1][0].kind, TokenKind::Property);
        assert_eq!(decl[2][0].kind, TokenKind::Punctuation);
        assert_eq!(decl[3][0].kind, TokenKind::Tag);
    }

    #[test]
    fn unicode_does_not_panic() {
        let k = kinds("a::before { content: \"é\"; } /* ü */");
        assert!(k.contains(&("a::before".to_owned(), TokenKind::Tag)));
        assert!(k.contains(&("/* ü */".to_owned(), TokenKind::Comment)));
    }

    #[test]
    fn nested_rule_selectors_are_not_declarations() {
        let k = kinds("a { &:hover { color: red } }");
        assert!(k.contains(&("&:hover".to_owned(), TokenKind::Tag)));
        assert!(k.contains(&("color".to_owned(), TokenKind::Property)));
        let k = kinds("a { b:hover { color: red } .c > d { margin: 0 } }");
        assert!(k.contains(&("b:hover".to_owned(), TokenKind::Tag)));
        assert!(k.contains(&(".c".to_owned(), TokenKind::Tag)));
        assert!(k.contains(&("margin".to_owned(), TokenKind::Property)));
        // A declaration is still a declaration.
        let k = kinds("a { color: red; b: c }");
        assert!(k.contains(&("b".to_owned(), TokenKind::Property)));
    }

    #[test]
    fn deep_nesting_stays_balanced() {
        let open = "{".repeat(17);
        let close = "}".repeat(16);
        let text = format!("{open}\n{close}\ncolor: red;");
        let lines = tokenize_all(&CssHighlighter, &text);
        // One block is still open: the declaration is a property.
        assert_eq!(lines[2][0].kind, TokenKind::Property);
        let all = format!("{open}{}", "}".repeat(17));
        let mut out = Vec::new();
        let end = CssHighlighter.tokenize_line(&all, LineState::default(), &mut out);
        assert_eq!(end, LineState::default());
    }
}
