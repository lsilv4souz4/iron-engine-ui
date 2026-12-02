//! Markdown. The state is one frame: the low byte is the kind of code block
//! (1 = backtick fence, 2 = tilde fence) and the bits above it are the length
//! of the opening fence, which a closing fence must reach. Headings, lists,
//! quotes and inline code are recognized line by line; emphasis and links stay
//! in the same span.

use super::{push_token, Highlighter, LineScanner, LineState, Token, TokenKind};

/// Markdown tokenizer.
#[derive(Debug, Clone, Copy, Default)]
pub struct MarkdownHighlighter;

const IN_TICK_FENCE: u32 = 1;
const IN_TILDE_FENCE: u32 = 2;
const FENCE_KIND_MASK: u32 = 0xFF;
const FENCE_LEN_SHIFT: u32 = 8;

impl Highlighter for MarkdownHighlighter {
    fn name(&self) -> &str {
        "Markdown"
    }

    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        let whole = line.len();
        let top = state.top();
        let kind = top & FENCE_KIND_MASK;
        if kind == IN_TICK_FENCE || kind == IN_TILDE_FENCE {
            let fence = if kind == IN_TICK_FENCE { '`' } else { '~' };
            let open_len = usize::try_from(top >> FENCE_LEN_SHIFT).unwrap_or(0);
            if is_closing_fence(line, fence, open_len) {
                push_token(out, 0, whole, TokenKind::Punctuation);
                return LineState::default();
            }
            push_token(out, 0, whole, TokenKind::Code);
            return state;
        }
        let trimmed = line.trim_start();
        if let Some((fence, len)) = opening_fence(line) {
            push_token(out, 0, whole, TokenKind::Punctuation);
            return fence_state(fence, len);
        }
        if is_heading(trimmed) {
            push_token(out, 0, whole, TokenKind::Heading);
            return LineState::default();
        }
        if is_rule(line) {
            push_token(out, 0, whole, TokenKind::Punctuation);
            return LineState::default();
        }
        let mut s = LineScanner::new(line);
        s.eat_while(|c| c == ' ' || c == '\t');
        while s.starts_with(">") {
            let p = s.pos();
            s.bump();
            push_token(out, p, s.pos(), TokenKind::Punctuation);
            s.eat_while(|c| c == ' ');
        }
        list_marker(&mut s, out);
        inline(&mut s, out);
        LineState::default()
    }
}

/// ATX heading: 1 to 6 `#` followed by a space or the end of the line.
fn is_heading(trimmed: &str) -> bool {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    (1..=6).contains(&hashes)
        && trimmed
            .get(hashes..)
            .is_none_or(|r| r.is_empty() || r.starts_with(' '))
}

/// Horizontal rule: three or more `-`, `*` or `_` (spaces allowed).
fn is_rule(line: &str) -> bool {
    let t = line.trim();
    let Some(mark) = t.chars().next() else {
        return false;
    };
    if !matches!(mark, '-' | '*' | '_') {
        return false;
    }
    let mut n = 0;
    for c in t.chars() {
        if c == mark {
            n += 1;
        } else if !c.is_whitespace() {
            return false;
        }
    }
    n >= 3
}

/// Columns of indentation (a tab counts as 4; an approximation of tab stops).
fn indent_columns(line: &str) -> usize {
    line.chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

/// Opening fence: three or more backticks or tildes, indented at most 3
/// columns (more is an indented code block). A backtick fence's info string
/// may not contain a backtick, so ```` ```x``` ```` is inline code.
fn opening_fence(line: &str) -> Option<(char, usize)> {
    if indent_columns(line) > 3 {
        return None;
    }
    let t = line.trim_start();
    let byte = *t.as_bytes().first()?;
    if byte != b'`' && byte != b'~' {
        return None;
    }
    let len = t.bytes().take_while(|&b| b == byte).count();
    if len < 3 || (byte == b'`' && t.get(len..)?.contains('`')) {
        return None;
    }
    Some((char::from(byte), len))
}

/// State after an opening fence of `len` characters of `fence`. A fence longer
/// than the 24 bits kept in the state is closed by a run of that clamped length.
fn fence_state(fence: char, len: usize) -> LineState {
    let kind = if fence == '`' {
        IN_TICK_FENCE
    } else {
        IN_TILDE_FENCE
    };
    let len = u32::try_from(len)
        .unwrap_or(u32::MAX)
        .min(u32::MAX >> FENCE_LEN_SHIFT);
    LineState::from_frame(kind | (len << FENCE_LEN_SHIFT))
}

/// Closing fence: only `fence` characters (and spaces), at least `min_len` of
/// them, indented at most 3 columns.
fn is_closing_fence(line: &str, fence: char, min_len: usize) -> bool {
    if indent_columns(line) > 3 {
        return false;
    }
    let t = line.trim();
    let rest = t.trim_start_matches(fence);
    t.len() - rest.len() >= min_len && rest.trim().is_empty()
}

/// List marker (`-`, `*`, `+`, `1.`, `1)`) at the start, followed by a space.
fn list_marker(s: &mut LineScanner<'_>, out: &mut Vec<Token>) {
    let start = s.pos();
    if matches!(s.peek(), Some('-' | '*' | '+')) && s.peek_nth(1) == Some(' ') {
        s.bump();
        push_token(out, start, s.pos(), TokenKind::Keyword);
        return;
    }
    let rest = s.rest();
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0
        && rest
            .get(digits..)
            .is_some_and(|r| r.starts_with(". ") || r.starts_with(") "))
    {
        s.eat(rest.get(..digits + 1).unwrap_or(""));
        push_token(out, start, s.pos(), TokenKind::Keyword);
    }
}

/// Line markup: code, emphasis, bold, links and autolinks.
fn inline(s: &mut LineScanner<'_>, out: &mut Vec<Token>) {
    while !s.at_end() {
        let start = s.pos();
        let rest = s.rest();
        if rest.starts_with('`') {
            let n = rest.bytes().take_while(|&b| b == b'`').count();
            let after = rest.get(n..).unwrap_or("");
            match closing_ticks(after, n) {
                Some(end) => {
                    s.eat(rest.get(..n + end).unwrap_or(""));
                    push_token(out, start, s.pos(), TokenKind::Code);
                }
                None => {
                    s.eat(rest.get(..n).unwrap_or(""));
                }
            }
        } else if rest.starts_with('\\') {
            s.bump();
            s.bump();
        } else if rest.starts_with("**") || (rest.starts_with("__") && !prev_is_alnum(s)) {
            let d = rest.get(..2).unwrap_or("**");
            let found = rest
                .get(2..)
                .and_then(|body| body.find(d).filter(|&i| i > 0));
            match found {
                Some(i) => {
                    s.eat(rest.get(..2 + i + 2).unwrap_or(""));
                    push_token(out, start, s.pos(), TokenKind::Strong);
                }
                None => {
                    s.eat(d);
                }
            }
        } else if rest.starts_with('*') || (rest.starts_with('_') && !prev_is_alnum(s)) {
            let d = rest.get(..1).unwrap_or("*");
            let body = rest.get(1..).unwrap_or("");
            let found = body
                .find(d)
                .filter(|&i| i > 0 && !body.starts_with(char::is_whitespace));
            match found {
                Some(i) => {
                    s.eat(rest.get(..1 + i + 1).unwrap_or(""));
                    push_token(out, start, s.pos(), TokenKind::Emphasis);
                }
                None => {
                    s.eat(d);
                }
            }
        } else if rest.starts_with('[') {
            match link_parts(rest) {
                Some((close, cp)) => {
                    push_token(out, start, start + 1, TokenKind::Punctuation);
                    push_token(out, start + 1, start + close, TokenKind::Link);
                    push_token(
                        out,
                        start + close,
                        start + close + 1,
                        TokenKind::Punctuation,
                    );
                    push_token(
                        out,
                        start + close + 1,
                        start + close + 2,
                        TokenKind::Punctuation,
                    );
                    push_token(out, start + close + 2, start + cp, TokenKind::String);
                    push_token(out, start + cp, start + cp + 1, TokenKind::Punctuation);
                    s.eat(rest.get(..cp + 1).unwrap_or(""));
                }
                None => {
                    s.bump();
                }
            }
        } else if rest.starts_with('<') {
            match rest.find('>') {
                Some(end) if is_autolink(rest.get(1..end).unwrap_or("")) => {
                    s.eat(rest.get(..end + 1).unwrap_or(""));
                    push_token(out, start, s.pos(), TokenKind::Link);
                }
                _ => {
                    s.bump();
                }
            }
        } else {
            s.bump();
        }
    }
}

/// In `[text](url)`: returns (index of the `]`, index of the `)`), relative to `rest`.
fn link_parts(rest: &str) -> Option<(usize, usize)> {
    let close = rest.find(']')?;
    let after = rest.get(close + 1..)?;
    if !after.starts_with('(') {
        return None;
    }
    let paren = after.find(')')?;
    Some((close, close + 1 + paren))
}

/// Position right after the next block of exactly `n` backticks in `rest`.
fn closing_ticks(rest: &str, n: usize) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'`' {
            let run = bytes
                .get(i..)
                .map_or(0, |tail| tail.iter().take_while(|&&c| c == b'`').count());
            if run == n {
                return Some(i + run);
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

/// The character before the cursor is a letter or digit (underscore does not open emphasis).
fn prev_is_alnum(s: &LineScanner<'_>) -> bool {
    s.line()
        .get(..s.pos())
        .and_then(|p| p.chars().next_back())
        .is_some_and(char::is_alphanumeric)
}

fn is_autolink(inner: &str) -> bool {
    !inner.is_empty() && !inner.contains(' ') && (inner.contains("://") || inner.contains('@'))
}

#[cfg(test)]
mod tests {
    use super::super::tokenize_all;
    use super::*;

    fn kinds(line: &str) -> Vec<(String, TokenKind)> {
        tokenize_all(&MarkdownHighlighter, line)[0]
            .iter()
            .map(|t| (line.get(t.start..t.end).unwrap_or("").to_owned(), t.kind))
            .collect()
    }

    #[test]
    fn headings_lists_and_rules() {
        assert_eq!(
            kinds("# Título"),
            vec![("# Título".to_owned(), TokenKind::Heading)]
        );
        assert!(kinds("- item").contains(&("-".to_owned(), TokenKind::Keyword)));
        assert!(kinds("1. one").contains(&("1.".to_owned(), TokenKind::Keyword)));
        assert_eq!(
            kinds("---"),
            vec![("---".to_owned(), TokenKind::Punctuation)]
        );
    }

    #[test]
    fn inline_code_strong_and_emphasis() {
        let k = kinds("a `x` **b** *c* __d__");
        assert!(k.contains(&("`x`".to_owned(), TokenKind::Code)));
        assert!(k.contains(&("**b**".to_owned(), TokenKind::Strong)));
        assert!(k.contains(&("*c*".to_owned(), TokenKind::Emphasis)));
        assert!(k.contains(&("__d__".to_owned(), TokenKind::Strong)));
    }

    #[test]
    fn links_and_autolinks() {
        let k = kinds("[site](https://x.dev) and <https://a.b>");
        assert!(k.contains(&("site".to_owned(), TokenKind::Link)));
        assert!(k.contains(&("https://x.dev".to_owned(), TokenKind::String)));
        assert!(k.contains(&("<https://a.b>".to_owned(), TokenKind::Link)));
    }

    #[test]
    fn fenced_code_spans_lines() {
        let lines = tokenize_all(&MarkdownHighlighter, "```rust\nlet x = 1;\n```");
        assert_eq!(lines[0][0].kind, TokenKind::Punctuation);
        assert_eq!(lines[1][0].kind, TokenKind::Code);
        assert_eq!(lines[2][0].kind, TokenKind::Punctuation);
    }

    #[test]
    fn unicode_does_not_panic() {
        let k = kinds("Ação `çã` **é** ü");
        assert!(k.contains(&("`çã`".to_owned(), TokenKind::Code)));
        assert!(k.contains(&("**é**".to_owned(), TokenKind::Strong)));
    }

    #[test]
    fn indented_fence_is_not_a_fence() {
        // A4a: four spaces make an indented code block, not a fence.
        let lines = tokenize_all(&MarkdownHighlighter, "    ```\nabc\n```");
        assert!(lines[1].iter().all(|t| t.kind != TokenKind::Code));
    }

    #[test]
    fn backtick_info_string_is_not_a_fence() {
        // A4b: ```x``` on one line is inline code, not an opening fence.
        let lines = tokenize_all(&MarkdownHighlighter, "```x``` y\nabc");
        assert!(lines[0].contains(&Token::new(0, 7, TokenKind::Code)));
        assert!(lines[1].iter().all(|t| t.kind != TokenKind::Code));
    }

    #[test]
    fn fence_closes_only_with_a_run_as_long() {
        // A4c: a fence of four backticks is closed only by four or more.
        let lines = tokenize_all(&MarkdownHighlighter, "````\n```\nabc\n````");
        assert_eq!(lines[2].first().map(|t| t.kind), Some(TokenKind::Code));
        assert_eq!(
            lines[3].first().map(|t| t.kind),
            Some(TokenKind::Punctuation)
        );
    }
}
