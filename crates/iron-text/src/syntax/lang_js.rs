//! JavaScript and TypeScript. The line state is a stack: a frame for a block
//! comment, one for a template literal (backtick), one for the code inside
//! `${...}` and one per `{` opened there. Templates nest inside `${...}` as far
//! as the stack allows (`LINE_STATE_DEPTH` frames).

use super::{
    punct_kind, push_token, quote_text, Highlighter, LineScanner, LineState, Token, TokenKind,
};

/// JavaScript or TypeScript tokenizer.
#[derive(Debug, Clone, Copy, Default)]
pub struct JsHighlighter {
    typescript: bool,
}

impl JsHighlighter {
    /// JavaScript.
    pub const fn javascript() -> Self {
        Self { typescript: false }
    }
    /// TypeScript (extra keywords and types).
    pub const fn typescript() -> Self {
        Self { typescript: true }
    }
}

/// Frames of the line state (the bottom of the stack is plain code).
const IN_BLOCK: u32 = 1;
const IN_TEMPLATE: u32 = 2;
/// Code inside `${...}` of a template (the template frame is below it).
const IN_INTERPOLATION: u32 = 3;
/// A `{` opened inside `${...}` and not yet closed.
const IN_BRACE: u32 = 4;

const KEYWORDS: &[&str] = &[
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "return",
    "super",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "async",
    "await",
    "of",
    "static",
    "get",
    "set",
    "from",
    "as",
];
const TS_KEYWORDS: &[&str] = &[
    "interface",
    "type",
    "enum",
    "implements",
    "namespace",
    "declare",
    "abstract",
    "readonly",
    "private",
    "protected",
    "public",
    "keyof",
    "infer",
    "is",
    "never",
    "unknown",
    "any",
];
const TS_TYPES: &[&str] = &["string", "number", "boolean", "object", "symbol", "bigint"];
const CONSTANTS: &[&str] = &["true", "false", "null", "undefined", "NaN", "Infinity"];

impl JsHighlighter {
    /// Category of a word; `call` indicates `word(`.
    fn word_kind(&self, word: &str, call: bool) -> Option<TokenKind> {
        let ts = self.typescript;
        if KEYWORDS.contains(&word) || (ts && TS_KEYWORDS.contains(&word)) {
            Some(TokenKind::Keyword)
        } else if ts && TS_TYPES.contains(&word) {
            Some(TokenKind::Type)
        } else if CONSTANTS.contains(&word) {
            Some(TokenKind::Constant)
        } else if word.starts_with(|c: char| c.is_ascii_uppercase()) {
            Some(TokenKind::Type)
        } else if call {
            Some(TokenKind::Function)
        } else {
            None
        }
    }
}

impl Highlighter for JsHighlighter {
    fn name(&self) -> &str {
        if self.typescript {
            "TypeScript"
        } else {
            "JavaScript"
        }
    }

    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        let mut s = LineScanner::new(line);
        let mut st = state;
        // True when the last token ends an operand (`a`, `1`, `)`): a `/` is
        // then division. A line starts with no operand, so `/` may open a regex.
        let mut operand = false;
        'resume: loop {
            match st.top() {
                IN_BLOCK => {
                    let start = s.pos();
                    let closed = s.skip_past("*/");
                    push_token(out, start, s.pos(), TokenKind::Comment);
                    if !closed {
                        return st;
                    }
                    st.pop();
                    continue;
                }
                IN_TEMPLATE => {
                    match scan_template(&mut s, out) {
                        TemplateEnd::Closed => {
                            st.pop();
                            operand = true;
                        }
                        TemplateEnd::Interpolation => {
                            // Code after `${` starts a new expression.
                            operand = false;
                            // With a full stack the push fails and the rest
                            // of the line stays template text.
                            st.push(IN_INTERPOLATION);
                        }
                        TemplateEnd::LineEnd => return st,
                    }
                    continue;
                }
                _ => {}
            }
            // Plain code: the common case stays in this tight loop and only
            // leaves it when a block comment or a template needs the state.
            while let Some(c) = s.peek() {
                let start = s.pos();
                // A regex literal closed on this line, if `/` can start one.
                let regex = if c == '/' && !operand {
                    regex_len(s.rest())
                } else {
                    None
                };
                if c.is_whitespace() {
                    s.bump();
                } else if s.starts_with("//") {
                    s.eat_line_comment(start, out);
                } else if s.eat("/*") {
                    let closed = s.skip_past("*/");
                    push_token(out, start, s.pos(), TokenKind::Comment);
                    if !closed {
                        // With a full stack the comment is not remembered.
                        st.push(IN_BLOCK);
                        return st;
                    }
                } else if let Some(len) = regex {
                    // The whole literal is one string token; its backticks are text.
                    let literal = s.rest().get(..len).unwrap_or("");
                    s.eat(literal);
                    push_token(out, start, s.pos(), TokenKind::String);
                    operand = true;
                } else if c == '"' || c == '\'' {
                    operand = true;
                    s.bump();
                    push_token(out, start, s.pos(), TokenKind::String);
                    s.eat_string_body(quote_text(c), true, out);
                } else if c == '`' {
                    operand = true;
                    s.bump();
                    push_token(out, start, s.pos(), TokenKind::String);
                    if st.push(IN_TEMPLATE) {
                        continue 'resume;
                    }
                    // Full stack: the template ends with the line.
                    scan_template(&mut s, out);
                } else if c == '@' {
                    operand = false;
                    s.bump();
                    let kind = if s.eat_ident().is_some() {
                        TokenKind::Attribute
                    } else {
                        TokenKind::Operator
                    };
                    push_token(out, start, s.pos(), kind);
                } else if c.is_ascii_digit() {
                    operand = true;
                    s.eat_number();
                    s.eat("n");
                    push_token(out, start, s.pos(), TokenKind::Number);
                } else if c == '$' {
                    // `$` starts an identifier, as in `$el` and `$(...)`.
                    s.bump();
                    s.eat_while(|ch| ch == '$' || ch.is_alphanumeric() || ch == '_');
                    let word = s.line().get(start..s.pos()).unwrap_or("");
                    let call = s.peek() == Some('(');
                    let kind = self.word_kind(word, call);
                    operand = kind != Some(TokenKind::Keyword);
                    if let Some(kind) = kind {
                        push_token(out, start, s.pos(), kind);
                    }
                } else if let Some(word) = s.eat_ident() {
                    let call = s.peek() == Some('(');
                    let kind = self.word_kind(word, call);
                    operand = kind != Some(TokenKind::Keyword) || word == "this";
                    if let Some(kind) = kind {
                        push_token(out, start, s.pos(), kind);
                    }
                } else {
                    s.bump();
                    // Braces matter only inside `${...}` (a non-empty stack).
                    let top = if matches!(c, '{' | '}') { st.top() } else { 0 };
                    if c == '{' && (top == IN_INTERPOLATION || top == IN_BRACE) {
                        // Counts braces inside `${...}`. With a full stack the
                        // count is lost and the next `}` ends the interpolation.
                        st.push(IN_BRACE);
                    } else if c == '}' && (top == IN_BRACE || top == IN_INTERPOLATION) {
                        st.pop();
                        if top == IN_INTERPOLATION {
                            push_token(out, start, s.pos(), TokenKind::Punctuation);
                            continue 'resume;
                        }
                    }
                    let kind = punct_kind(c);
                    operand = matches!(c, ')' | ']' | '}');
                    if let Some(kind) = kind {
                        push_token(out, start, s.pos(), kind);
                    }
                }
            }
            return st;
        }
    }
}

/// Longest regex body looked for; bounds the scan so that a line full of `/`
/// costs `O(line * REGEX_MAX_BYTES)` and not quadratic time.
const REGEX_MAX_BYTES: usize = 512;

/// Byte length of the regex literal `/body/flags` at the start of `rest`, or
/// `None` when it does not close on this line within `REGEX_MAX_BYTES` (then
/// `/` is an operator). A `/` inside a `[...]` class or after `\` does not
/// close it.
fn regex_len(rest: &str) -> Option<usize> {
    let body = rest.get(1..)?;
    let mut in_class = false;
    let mut escaped = false;
    for (i, c) in body.char_indices() {
        if i > REGEX_MAX_BYTES {
            return None;
        }
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '[' => in_class = true,
            ']' => in_class = false,
            '/' if !in_class => {
                let flags: usize = body
                    .get(i + 1..)?
                    .chars()
                    .take_while(char::is_ascii_alphabetic)
                    .map(char::len_utf8)
                    .sum();
                return Some(1 + i + 1 + flags);
            }
            _ => {}
        }
    }
    None
}

/// How [`scan_template`] stopped.
enum TemplateEnd {
    /// The closing backtick was found.
    Closed,
    /// A `${` was found; the scanner is right after it.
    Interpolation,
    /// The line ended inside the template text.
    LineEnd,
}

/// Template literal text up to the closing backtick or the next `${`
/// (which becomes punctuation).
fn scan_template(s: &mut LineScanner<'_>, out: &mut Vec<Token>) -> TemplateEnd {
    let mut seg = s.pos();
    while !s.at_end() {
        if s.eat("`") {
            push_token(out, seg, s.pos(), TokenKind::String);
            return TemplateEnd::Closed;
        }
        if s.starts_with("\\") {
            push_token(out, seg, s.pos(), TokenKind::String);
            let esc = s.pos();
            s.bump();
            s.bump();
            push_token(out, esc, s.pos(), TokenKind::Escape);
            seg = s.pos();
        } else if s.starts_with("${") {
            push_token(out, seg, s.pos(), TokenKind::String);
            let at = s.pos();
            s.eat("${");
            push_token(out, at, s.pos(), TokenKind::Punctuation);
            return TemplateEnd::Interpolation;
        } else {
            s.bump();
        }
    }
    push_token(out, seg, s.pos(), TokenKind::String);
    TemplateEnd::LineEnd
}

#[cfg(test)]
mod tests {
    use super::super::tokenize_all;
    use super::*;

    fn kinds(hl: &JsHighlighter, line: &str) -> Vec<(String, TokenKind)> {
        tokenize_all(hl, line)[0]
            .iter()
            .map(|t| (line.get(t.start..t.end).unwrap_or("").to_owned(), t.kind))
            .collect()
    }

    #[test]
    fn keywords_functions_constants_and_types() {
        let js = JsHighlighter::javascript();
        let k = kinds(&js, "const x = foo(null) + Bar;");
        assert!(k.contains(&("const".into(), TokenKind::Keyword)));
        assert!(k.contains(&("foo".into(), TokenKind::Function)));
        assert!(k.contains(&("null".into(), TokenKind::Constant)));
        assert!(k.contains(&("Bar".into(), TokenKind::Type)));
        let ts = JsHighlighter::typescript();
        let t = kinds(&ts, "interface A { n: number }");
        assert!(t.contains(&("interface".into(), TokenKind::Keyword)));
        assert!(t.contains(&("number".into(), TokenKind::Type)));
        assert!(!kinds(&js, "let n: number")
            .iter()
            .any(|(_, k)| *k == TokenKind::Type));
    }

    #[test]
    fn strings_with_escapes() {
        let k = kinds(&JsHighlighter::javascript(), r#"s = "a\"b" + 'c'"#);
        assert!(k.contains(&("\\\"".into(), TokenKind::Escape)));
        assert!(k.contains(&("'c'".into(), TokenKind::String)));
    }

    #[test]
    fn numbers_and_bigint() {
        let k = kinds(&JsHighlighter::javascript(), "0x1F + 1_000 + 10n + 1.5e3");
        for n in ["0x1F", "1_000", "10n", "1.5e3"] {
            assert!(k.contains(&(n.into(), TokenKind::Number)));
        }
    }

    #[test]
    fn comments_span_lines() {
        let lines = tokenize_all(&JsHighlighter::javascript(), "a /* x\ny */ b // c");
        assert_eq!(lines[0].last().map(|t| t.kind), Some(TokenKind::Comment));
        assert_eq!(lines[1][0].kind, TokenKind::Comment);
        assert_eq!(lines[1].last().map(|t| t.kind), Some(TokenKind::Comment));
    }

    #[test]
    fn template_literal_carries_state() {
        let lines = tokenize_all(&JsHighlighter::javascript(), "let s = `ab\n${x}\ncd`;");
        assert_eq!(lines[1][0].kind, TokenKind::Punctuation);
        assert_eq!(lines[2][0].kind, TokenKind::String);
        assert_eq!(
            lines[2].last().map(|t| t.kind),
            Some(TokenKind::Punctuation)
        );
    }

    #[test]
    fn backtick_inside_interpolation_does_not_close_the_template() {
        // A6: `${ ... }` is code, and a string or template inside it must not
        // close the outer template.
        let hl = JsHighlighter::javascript();
        let k = kinds(&hl, "`a ${ f(\"`\") } b`; const x");
        assert!(k.contains(&("f".into(), TokenKind::Function)));
        assert!(k
            .iter()
            .any(|(t, kind)| t.starts_with('"') && *kind == TokenKind::String));
        assert!(k.contains(&(" b`".into(), TokenKind::String)));
        assert!(k.contains(&("const".into(), TokenKind::Keyword)));
        // Nested template inside `${}`: `c` is code (no token), not String.
        let k = kinds(&hl, "`a ${ `b ${ c } d` } e`; const y");
        assert!(!k.iter().any(|(t, _)| t.contains('c') && t.len() == 1));
        assert!(k.contains(&(" e`".into(), TokenKind::String)));
        assert!(k.contains(&("const".into(), TokenKind::Keyword)));
    }

    #[test]
    fn interpolation_code_spans_lines() {
        // A6: code on several lines inside `${ ... }` is code, not String.
        let hl = JsHighlighter::javascript();
        let lines = tokenize_all(&hl, "`${\n  foo(1)\n}`;\nconst z = 1;");
        let text = ["`${", "  foo(1)", "}`;", "const z = 1;"];
        let kind_of = |l: usize, w: &str| {
            let at = text.get(l).and_then(|t| t.find(w))?;
            lines
                .get(l)?
                .iter()
                .find(|t| t.start <= at && at < t.end)
                .map(|t| t.kind)
        };
        assert_eq!(kind_of(1, "foo"), Some(TokenKind::Function));
        assert_eq!(kind_of(1, "1"), Some(TokenKind::Number));
        assert_eq!(kind_of(2, "}"), Some(TokenKind::Punctuation));
        assert_eq!(kind_of(3, "const"), Some(TokenKind::Keyword));
        // Braces inside the interpolation do not end it early.
        let lines = tokenize_all(&hl, "`${ {a: 1}.a }`; let q");
        let last = lines[0].iter().rev().find(|t| t.kind == TokenKind::Keyword);
        assert!(last.is_some());
    }

    #[test]
    fn unicode_does_not_panic() {
        let k = kinds(&JsHighlighter::javascript(), "const ação = 'é€'; // ü 日本");
        assert!(k.contains(&("const".into(), TokenKind::Keyword)));
        assert!(k.contains(&("'é€'".into(), TokenKind::String)));
    }

    #[test]
    fn regex_with_backtick_does_not_open_template() {
        // A5: `/`/` is a regex literal; its backtick does not start a template.
        let lines = tokenize_all(&JsHighlighter::javascript(), "const r = /`/;\nconst x = 1;");
        assert!(lines[0].contains(&Token::new(10, 13, TokenKind::String)));
        assert!(lines[1].contains(&Token::new(0, 5, TokenKind::Keyword)));
    }

    #[test]
    fn division_is_not_a_regex() {
        // Guard: a `/` after an operand stays an operator.
        let k = kinds(&JsHighlighter::javascript(), "x = a / b; y = c / d");
        assert!(!k.iter().any(|(_, kind)| *kind == TokenKind::String));
    }

    #[test]
    fn dollar_alone_is_a_function_call() {
        // A14: `$` starts an identifier, as in `$(...)`.
        let k = kinds(&JsHighlighter::javascript(), "$(\"x\")");
        assert!(k.contains(&("$".into(), TokenKind::Function)));
    }

    #[test]
    fn dollar_identifier_is_one_word() {
        // A14: `$el(1)` is one identifier and a call, not `$` plus `el`.
        let k = kinds(&JsHighlighter::javascript(), "$el(1)");
        assert!(k.contains(&("$el".into(), TokenKind::Function)));
    }
}
