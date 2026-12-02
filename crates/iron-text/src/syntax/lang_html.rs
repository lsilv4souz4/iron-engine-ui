//! HTML and XML. The bottom frame holds the mode in its low 3 bits: 1 =
//! `<!-- -->` comment; 2 = inside a tag; 3 and 4 = attribute value in double
//! and single quotes; 5 = right after `=` inside the tag. Bits 3 and up say
//! which element the open tag is (1 = `<script>`, 2 = `<style>`).
//!
//! Embedded languages: once the start tag of a `<script>` or `<style>` closes,
//! the line state becomes a stack whose bottom frame is a marker
//! (`EMBED_JS` or `EMBED_CSS`) and whose frames above it belong to the
//! embedded highlighter. Each line, the HTML highlighter looks for the closing
//! tag, gives the text before it to the JavaScript or CSS highlighter and, when
//! the tag is found, goes back to plain HTML. The markers are values the
//! embedded highlighters never use as frames of their own: JavaScript reads an
//! unknown top frame as plain code, and CSS (a bit field in one frame) only
//! receives the frame above the marker.

use super::lang_css::CssHighlighter;
use super::lang_js::JsHighlighter;
use super::{push_token, Highlighter, LineScanner, LineState, Token, TokenKind};

/// HTML tokenizer.
#[derive(Debug, Clone, Copy, Default)]
pub struct HtmlHighlighter;

const TEXT: u32 = 0;
const COMMENT: u32 = 1;
const TAG: u32 = 2;
const DQ: u32 = 3;
const SQ: u32 = 4;
const AFTER_EQ: u32 = 5;
const MODE_MASK: u32 = 7;
const ELEM_SHIFT: u32 = 3;
const ELEM_SCRIPT: u32 = 1;
const ELEM_STYLE: u32 = 2;
/// Bottom frame while inside `<script>` content.
const EMBED_JS: u32 = 32;
/// Bottom frame while inside `<style>` content.
const EMBED_CSS: u32 = 33;

impl Highlighter for HtmlHighlighter {
    fn name(&self) -> &str {
        "HTML"
    }

    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        let mut s = LineScanner::new(line);
        let mut embedded = embedded_marker(state).map(|m| (m, state));
        let (mut mode, mut elem) = match embedded {
            Some(_) => (TEXT, 0),
            None => (state.top() & MODE_MASK, state.top() >> ELEM_SHIFT),
        };
        while !s.at_end() || embedded.is_some() {
            if let Some((marker, es)) = embedded {
                let from = s.pos();
                let rest = s.rest();
                let close = find_close(rest, marker == EMBED_JS);
                let seg = rest.get(..close.unwrap_or(rest.len())).unwrap_or("");
                let next = embed_segment(seg, from, marker, es, out);
                let Some(at) = close else {
                    return next;
                };
                s.eat(rest.get(..at).unwrap_or(""));
                embedded = None;
                mode = TEXT;
                elem = 0;
                continue;
            }
            let start = s.pos();
            match mode {
                COMMENT => {
                    let closed = s.skip_past("-->");
                    push_token(out, start, s.pos(), TokenKind::Comment);
                    if !closed {
                        return LineState::from_frame(COMMENT);
                    }
                    mode = TEXT;
                }
                DQ | SQ => {
                    let quote = if mode == DQ { "\"" } else { "'" };
                    let closed = s.skip_past(quote);
                    push_token(out, start, s.pos(), TokenKind::String);
                    if !closed {
                        return LineState::from_frame(mode | (elem << ELEM_SHIFT));
                    }
                    mode = TAG;
                }
                TAG => {
                    let self_closing = s.eat("/>");
                    if self_closing || s.eat(">") {
                        push_token(out, start, s.pos(), TokenKind::Punctuation);
                        mode = TEXT;
                        if !self_closing {
                            let marker = match elem {
                                ELEM_SCRIPT => EMBED_JS,
                                ELEM_STYLE => EMBED_CSS,
                                _ => 0,
                            };
                            if marker != 0 {
                                embedded = Some((marker, LineState::from_frame(marker)));
                            }
                        }
                        elem = 0;
                    } else if s.peek() == Some('=') {
                        s.bump();
                        push_token(out, start, s.pos(), TokenKind::Operator);
                        mode = AFTER_EQ;
                    } else if s.eat_while(is_attr_char) > 0 {
                        push_token(out, start, s.pos(), TokenKind::Attribute);
                    } else {
                        s.bump();
                    }
                }
                AFTER_EQ => match s.peek() {
                    Some(c) if c.is_whitespace() => {
                        s.bump();
                    }
                    Some(c @ ('"' | '\'')) => {
                        s.bump();
                        push_token(out, start, s.pos(), TokenKind::String);
                        mode = if c == '"' { DQ } else { SQ };
                    }
                    Some('>') => {
                        mode = TAG;
                    }
                    Some(_) if s.starts_with("/>") => {
                        mode = TAG;
                    }
                    Some(_) => {
                        s.eat_while(|c| !c.is_whitespace() && c != '>');
                        push_token(out, start, s.pos(), TokenKind::String);
                        mode = TAG;
                    }
                    None => {}
                },
                _ => {
                    if s.starts_with("<!--") {
                        s.eat("<!--");
                        push_token(out, start, s.pos(), TokenKind::Comment);
                        mode = COMMENT;
                    } else if s.starts_with("<!") {
                        s.eat_while(|c| c != '>');
                        s.eat(">");
                        push_token(out, start, s.pos(), TokenKind::Keyword);
                    } else if s.starts_with("</")
                        || (s.starts_with("<")
                            && s.peek_nth(1).is_some_and(|c| c.is_ascii_alphabetic()))
                    {
                        s.eat("<");
                        let closing = s.eat("/");
                        let name_start = s.pos();
                        s.eat_while(|c| {
                            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')
                        });
                        let name = s.line().get(name_start..s.pos()).unwrap_or("");
                        elem = if closing {
                            0
                        } else if name.eq_ignore_ascii_case("script") {
                            ELEM_SCRIPT
                        } else if name.eq_ignore_ascii_case("style") {
                            ELEM_STYLE
                        } else {
                            0
                        };
                        push_token(out, start, s.pos(), TokenKind::Tag);
                        mode = TAG;
                    } else if s.starts_with("&") {
                        let rest = s.rest();
                        let n = rest
                            .bytes()
                            .skip(1)
                            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'#')
                            .count();
                        if n > 0 && rest.get(n + 1..).is_some_and(|r| r.starts_with(';')) {
                            s.eat(rest.get(..n + 2).unwrap_or(""));
                            push_token(out, start, s.pos(), TokenKind::Escape);
                        } else {
                            s.bump();
                        }
                    } else if s.starts_with("<") {
                        s.bump();
                    } else {
                        s.eat_while(|c| c != '<' && c != '&');
                    }
                }
            }
        }
        LineState::from_frame(mode | (elem << ELEM_SHIFT))
    }
}

/// The embedded-content marker at the bottom of `state`, if any.
fn embedded_marker(state: LineState) -> Option<u32> {
    let mut bottom = state.top();
    if state.depth() > 1 {
        let mut probe = state;
        while let Some(frame) = probe.pop() {
            bottom = frame;
        }
    }
    matches!(bottom, EMBED_JS | EMBED_CSS).then_some(bottom)
}

/// Offset of the closing `</script` (or `</style`) tag in `rest`, if present.
fn find_close(rest: &str, script: bool) -> Option<usize> {
    let name = if script { "script" } else { "style" }.as_bytes();
    let bytes = rest.as_bytes();
    let mut from = 0;
    while let Some(i) = bytes.get(from..)?.iter().position(|b| *b == b'<') {
        let at = from + i;
        if bytes.get(at + 1) == Some(&b'/') {
            let matches_name = bytes
                .get(at + 2..at + 2 + name.len())
                .is_some_and(|w| w.eq_ignore_ascii_case(name));
            let ends_name = bytes
                .get(at + 2 + name.len())
                .is_none_or(|b| !b.is_ascii_alphanumeric());
            if matches_name && ends_name {
                return Some(at);
            }
        }
        from = at + 1;
    }
    None
}

/// Runs the embedded highlighter over `seg` (the text of the line from byte
/// `from`) and returns the state of the line stack after it.
fn embed_segment(
    seg: &str,
    from: usize,
    marker: u32,
    state: LineState,
    out: &mut Vec<Token>,
) -> LineState {
    if seg.is_empty() {
        return state;
    }
    // The embedded highlighter works with offsets from 0 and may merge its
    // first token into the last one in `out`: a sentinel that no token can
    // touch prevents it, and the new tokens are shifted afterwards.
    let mark = out.len();
    if from > 0 {
        out.push(Token::new(usize::MAX, usize::MAX, TokenKind::Text));
    }
    let next = if marker == EMBED_JS {
        JsHighlighter::javascript().tokenize_line(seg, state, out)
    } else {
        let inner = if state.depth() > 1 {
            LineState::from_frame(state.top())
        } else {
            LineState::default()
        };
        let after = CssHighlighter.tokenize_line(seg, inner, out);
        let mut next = LineState::from_frame(marker);
        next.push(after.top());
        next
    };
    if from > 0 {
        out.remove(mark);
        for t in out.iter_mut().skip(mark) {
            t.start += from;
            t.end += from;
        }
    }
    next
}

/// Attribute name characters (anything that is not a delimiter).
fn is_attr_char(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, '=' | '>' | '/' | '"' | '\'' | '<')
}

#[cfg(test)]
mod tests {
    use super::super::tokenize_all;
    use super::*;

    fn kinds(line: &str) -> Vec<(String, TokenKind)> {
        tokenize_all(&HtmlHighlighter, line)[0]
            .iter()
            .map(|t| (line.get(t.start..t.end).unwrap_or("").to_owned(), t.kind))
            .collect()
    }

    #[test]
    fn tags_attributes_and_values() {
        let k = kinds(r#"<a href="x">t</a>"#);
        assert!(k.contains(&("<a".to_owned(), TokenKind::Tag)));
        assert!(k.contains(&("href".to_owned(), TokenKind::Attribute)));
        assert!(k.contains(&("\"x\"".to_owned(), TokenKind::String)));
        assert!(k.contains(&("</a".to_owned(), TokenKind::Tag)));
    }

    #[test]
    fn comments_span_lines() {
        let lines = tokenize_all(&HtmlHighlighter, "<!-- a\nb -->c");
        assert_eq!(lines[0][0].kind, TokenKind::Comment);
        assert_eq!(lines[1].len(), 1);
        assert_eq!(lines[1][0].kind, TokenKind::Comment);
    }

    #[test]
    fn doctype_and_entities() {
        assert_eq!(
            kinds("<!DOCTYPE html>"),
            vec![("<!DOCTYPE html>".to_owned(), TokenKind::Keyword)]
        );
        let e = kinds("a &amp; &#169; b");
        assert!(e.contains(&("&amp;".to_owned(), TokenKind::Escape)));
        assert!(e.contains(&("&#169;".to_owned(), TokenKind::Escape)));
    }

    #[test]
    fn tag_spans_lines() {
        let lines = tokenize_all(&HtmlHighlighter, "<div\n  class=\"a\nb\">");
        assert_eq!(lines[0][0].kind, TokenKind::Tag);
        assert_eq!(lines[1][0].kind, TokenKind::Attribute);
        assert_eq!(lines[2][0].kind, TokenKind::String);
        assert_eq!(
            lines[2].last().map(|t| t.kind),
            Some(TokenKind::Punctuation)
        );
    }

    #[test]
    fn unicode_does_not_panic() {
        let k = kinds("<p>ação &amp; ü</p> <é>");
        assert!(k.contains(&("&amp;".to_owned(), TokenKind::Escape)));
        assert!(k.contains(&("</p".to_owned(), TokenKind::Tag)));
    }

    fn kind_of(line: &[Token], text: &str, word: &str) -> Option<TokenKind> {
        line.iter()
            .find(|t| text.get(t.start..t.end) == Some(word))
            .map(|t| t.kind)
    }

    #[test]
    fn script_content_uses_the_javascript_highlighter() {
        let text = "<script>\nif (a<b) {\nx = 1;\n}\n</script>\n<p>ok</p>";
        let lines = tokenize_all(&HtmlHighlighter, text);
        let src: Vec<&str> = text.split('\n').collect();
        assert_eq!(kind_of(&lines[1], src[1], "if"), Some(TokenKind::Keyword));
        assert!(!lines[1].iter().any(|t| t.kind == TokenKind::Tag));
        assert_eq!(kind_of(&lines[2], src[2], "1"), Some(TokenKind::Number));
        assert!(!lines[2].iter().any(|t| t.kind == TokenKind::Attribute));
        assert_eq!(kind_of(&lines[4], src[4], "</script"), Some(TokenKind::Tag));
        // Back to HTML after the closing tag.
        assert_eq!(kind_of(&lines[5], src[5], "<p"), Some(TokenKind::Tag));
    }

    #[test]
    fn style_content_uses_the_css_highlighter() {
        let text = "<style>\na < b { color: red }\n</style><i>";
        let lines = tokenize_all(&HtmlHighlighter, text);
        let src: Vec<&str> = text.split('\n').collect();
        assert_eq!(
            kind_of(&lines[1], src[1], "color"),
            Some(TokenKind::Property)
        );
        assert_eq!(kind_of(&lines[2], src[2], "</style"), Some(TokenKind::Tag));
        assert_eq!(kind_of(&lines[2], src[2], "<i"), Some(TokenKind::Tag));
    }

    #[test]
    fn embedded_code_on_the_tag_line_and_template_across_lines() {
        let text = "<script type=\"x\">let a = `\n</p> ${1}\n`; </SCRIPT>";
        let lines = tokenize_all(&HtmlHighlighter, text);
        let src: Vec<&str> = text.split('\n').collect();
        assert_eq!(kind_of(&lines[0], src[0], "let"), Some(TokenKind::Keyword));
        // `</p>` is template text, not a tag, while the template is open.
        assert!(!lines[1].iter().any(|t| t.kind == TokenKind::Tag));
        assert_eq!(kind_of(&lines[2], src[2], "</SCRIPT"), Some(TokenKind::Tag));
    }

    #[test]
    fn self_closing_script_tag_does_not_embed() {
        let lines = tokenize_all(&HtmlHighlighter, "<script src=\"a.js\"/>\n<b>");
        assert_eq!(lines[1][0].kind, TokenKind::Tag);
    }
}
