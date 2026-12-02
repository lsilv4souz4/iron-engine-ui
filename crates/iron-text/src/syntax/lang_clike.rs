//! Syntax languages similar to C (C, C++, C#, Java, Go, Kotlin, Swift,
//! PHP) and shell (Bash), with a table-configurable tokenizer, and YAML.
//!
//! Line state (one frame per language, never mixed between languages):
//! - `IN_BLOCK`: inside a `/* */` comment;
//! - `IN_RAW`: inside a Go raw string (backticks, may span lines);
//! - `IN_TRIPLE`: inside a `"""` text block (may span lines);
//! - `IN_RAW_PAREN`: inside a C++ raw string `R"(...)"` (may span lines);
//! - `IN_VERBATIM`: inside a C# verbatim string `@"..."` (may span lines);
//! - here-document body (Bash `<<WORD`, PHP `<<<WORD`): `HEREDOC` with a flag
//!   and a 24-bit hash of the marker (the marker text is not kept; only the
//!   first here-document opened on a line is tracked);
//! - `$((...))` arithmetic stays on its line (its `#` is not a comment);
//! - YAML: `BLOCK_SCALAR` with the parent key column in the low bits, while
//!   inside a `|` or `>` block scalar; `YAML_DQ` and `YAML_SQ` inside a quoted
//!   string that spans lines.

use super::{
    is_ident_continue, is_ident_start, punct_kind, push_token, quote_text, Highlighter,
    LineScanner, LineState, Token, TokenKind,
};

const IN_BLOCK: u32 = 1;
const IN_RAW: u32 = 2;
const IN_TRIPLE: u32 = 3;
const IN_RAW_PAREN: u32 = 4;
const IN_VERBATIM: u32 = 5;
const BLOCK_SCALAR: u32 = 0x8000_0000;
/// Inside a here-document body. The top frame then holds `HEREDOC`, a flag
/// (`HEREDOC_INDENT` or `HEREDOC_PHP`) and a 24-bit hash of the marker word
/// (see [`marker_hash`]); the marker text itself is not stored.
const HEREDOC: u32 = 0x4000_0000;
const HEREDOC_INDENT: u32 = 0x2000_0000;
const HEREDOC_PHP: u32 = 0x1000_0000;
const HEREDOC_HASH: u32 = 0x00FF_FFFF;

/// Here-document syntax of a language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Heredoc {
    /// No here-documents.
    Absent,
    /// Bash: `<<WORD`, `<<-WORD`, `<<'WORD'`; the marker ends the body alone on its line.
    Shell,
    /// PHP: `<<<WORD`; the marker may be indented and code may follow it.
    Php,
}

/// 24-bit FNV-1a hash of a here-document marker. The state keeps only this
/// summary, so a line whose word hashes the same is taken as the marker.
fn marker_hash(word: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in word.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    (hash ^ (hash >> 24)) & HEREDOC_HASH
}

/// If `line` closes the here-document of frame `frame`, the byte offset just
/// after the marker word; `None` otherwise.
fn heredoc_close(line: &str, frame: u32) -> Option<usize> {
    let php = frame & HEREDOC_PHP != 0;
    let body = if php {
        line.trim_start()
    } else if frame & HEREDOC_INDENT != 0 {
        line.trim_start_matches('\t')
    } else {
        line
    };
    let word_len = body
        .find(|c: char| !is_ident_continue(c))
        .unwrap_or(body.len());
    let word = body.get(..word_len)?;
    if word.is_empty() || marker_hash(word) != frame & HEREDOC_HASH {
        return None;
    }
    if !php && word_len != body.len() {
        return None;
    }
    Some(line.len() - body.len() + word_len)
}

/// Tokenizer for a language of the C family or shell, described by a table.
#[derive(Debug, Clone, Copy)]
pub struct CLikeHighlighter {
    name: &'static str,
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    constants: &'static [&'static str],
    /// `//` and `/* */` (C family) or `#` (shell).
    hash_comments: bool,
    /// `#include`, `#define`... as an attribute (C, C++, C#).
    preprocessor: bool,
    /// `@Annotation` as an attribute (Java, Kotlin, Swift, C# do not).
    annotations: bool,
    /// `$name` as a property (PHP, Bash).
    dollar_vars: bool,
    /// Backtick delimits a string (Go, Kotlin no; shell yes).
    backtick_strings: bool,
    /// Backtick delimits a raw string that may span lines (Go).
    multiline_backtick: bool,
    /// `"""` delimits a text block that may span lines (Kotlin, Java, Swift, C#).
    triple_quotes: bool,
    /// Text blocks take escapes (Java, Swift); Kotlin and C# raw ones do not.
    triple_escapes: bool,
    /// `R"(` ... `)"` raw string that may span lines (C++).
    raw_paren: bool,
    /// `@"` ... `"` verbatim string that may span lines; `""` is a quote (C#).
    verbatim_strings: bool,
    /// Here-document syntax (Bash, PHP).
    heredoc: Heredoc,
}

const C_TYPES: &[&str] = &[
    "void", "char", "short", "int", "long", "float", "double", "signed", "unsigned", "bool",
    "size_t", "int8_t", "int16_t", "int32_t", "int64_t", "uint8_t", "uint16_t", "uint32_t",
    "uint64_t", "FILE",
];
const C_KEYWORDS: &[&str] = &[
    "auto", "break", "case", "const", "continue", "default", "do", "else", "enum", "extern", "for",
    "goto", "if", "inline", "register", "restrict", "return", "sizeof", "static", "struct",
    "switch", "typedef", "union", "volatile", "while",
];
const CPP_KEYWORDS: &[&str] = &[
    "auto",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "constexpr",
    "consteval",
    "const_cast",
    "continue",
    "co_await",
    "co_return",
    "co_yield",
    "decltype",
    "default",
    "delete",
    "do",
    "dynamic_cast",
    "else",
    "enum",
    "explicit",
    "export",
    "extern",
    "final",
    "for",
    "friend",
    "goto",
    "if",
    "inline",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "operator",
    "override",
    "private",
    "protected",
    "public",
    "reinterpret_cast",
    "return",
    "sizeof",
    "static",
    "static_assert",
    "static_cast",
    "struct",
    "switch",
    "template",
    "this",
    "throw",
    "try",
    "typedef",
    "typename",
    "union",
    "using",
    "virtual",
    "volatile",
    "while",
    "concept",
    "requires",
];
const CPP_TYPES: &[&str] = &[
    "void",
    "char",
    "short",
    "int",
    "long",
    "float",
    "double",
    "signed",
    "unsigned",
    "bool",
    "size_t",
    "wchar_t",
    "char8_t",
    "char16_t",
    "char32_t",
    "string",
    "vector",
    "map",
    "unique_ptr",
    "shared_ptr",
    "int32_t",
    "int64_t",
    "uint8_t",
    "uint32_t",
    "uint64_t",
];
const C_CONSTANTS: &[&str] = &["true", "false", "NULL", "nullptr"];

const CSHARP_KEYWORDS: &[&str] = &[
    "abstract",
    "as",
    "async",
    "await",
    "base",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delegate",
    "do",
    "else",
    "enum",
    "event",
    "explicit",
    "extern",
    "finally",
    "fixed",
    "for",
    "foreach",
    "get",
    "goto",
    "if",
    "implicit",
    "in",
    "init",
    "interface",
    "internal",
    "is",
    "lock",
    "namespace",
    "new",
    "operator",
    "out",
    "override",
    "params",
    "partial",
    "private",
    "protected",
    "public",
    "readonly",
    "record",
    "ref",
    "return",
    "sealed",
    "set",
    "sizeof",
    "stackalloc",
    "static",
    "struct",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "unsafe",
    "using",
    "var",
    "virtual",
    "volatile",
    "when",
    "where",
    "while",
    "yield",
];
const CSHARP_TYPES: &[&str] = &[
    "bool", "byte", "sbyte", "char", "decimal", "double", "float", "int", "uint", "long", "ulong",
    "short", "ushort", "object", "string", "void", "dynamic", "nint", "nuint",
];
const NULL_CONSTANTS: &[&str] = &["true", "false", "null"];

const JAVA_KEYWORDS: &[&str] = &[
    "abstract",
    "assert",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "interface",
    "native",
    "new",
    "package",
    "permits",
    "private",
    "protected",
    "public",
    "record",
    "return",
    "sealed",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "var",
    "volatile",
    "while",
    "yield",
];
const JAVA_TYPES: &[&str] = &[
    "boolean", "byte", "char", "double", "float", "int", "long", "short", "void",
];

const GO_KEYWORDS: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "type",
    "var",
];
const GO_TYPES: &[&str] = &[
    "bool",
    "byte",
    "complex64",
    "complex128",
    "error",
    "float32",
    "float64",
    "int",
    "int8",
    "int16",
    "int32",
    "int64",
    "rune",
    "string",
    "uint",
    "uint8",
    "uint16",
    "uint32",
    "uint64",
    "uintptr",
    "any",
];
const GO_CONSTANTS: &[&str] = &["true", "false", "nil", "iota"];

const KOTLIN_KEYWORDS: &[&str] = &[
    "abstract",
    "annotation",
    "as",
    "break",
    "by",
    "catch",
    "class",
    "companion",
    "const",
    "constructor",
    "continue",
    "data",
    "do",
    "else",
    "enum",
    "external",
    "final",
    "finally",
    "for",
    "fun",
    "get",
    "if",
    "import",
    "in",
    "infix",
    "init",
    "inline",
    "inner",
    "interface",
    "internal",
    "is",
    "lateinit",
    "object",
    "open",
    "operator",
    "out",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "reified",
    "return",
    "sealed",
    "set",
    "super",
    "suspend",
    "this",
    "throw",
    "try",
    "typealias",
    "val",
    "var",
    "vararg",
    "when",
    "where",
    "while",
];
const KOTLIN_TYPES: &[&str] = &[
    "Any", "Boolean", "Byte", "Char", "Double", "Float", "Int", "Long", "Nothing", "Short",
    "String", "Unit",
];

const SWIFT_KEYWORDS: &[&str] = &[
    "actor",
    "as",
    "associatedtype",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "continue",
    "default",
    "defer",
    "deinit",
    "do",
    "else",
    "enum",
    "extension",
    "fallthrough",
    "fileprivate",
    "final",
    "for",
    "func",
    "guard",
    "if",
    "import",
    "in",
    "init",
    "inout",
    "internal",
    "is",
    "let",
    "mutating",
    "open",
    "operator",
    "override",
    "private",
    "protocol",
    "public",
    "repeat",
    "rethrows",
    "return",
    "self",
    "Self",
    "some",
    "static",
    "struct",
    "subscript",
    "super",
    "switch",
    "throw",
    "throws",
    "try",
    "typealias",
    "var",
    "weak",
    "where",
    "while",
];
const SWIFT_TYPES: &[&str] = &[
    "Bool",
    "Character",
    "Double",
    "Float",
    "Int",
    "String",
    "UInt",
    "Void",
    "Array",
    "Dictionary",
    "Optional",
    "Set",
];
const SWIFT_CONSTANTS: &[&str] = &["true", "false", "nil"];

const PHP_KEYWORDS: &[&str] = &[
    "abstract",
    "and",
    "as",
    "break",
    "case",
    "catch",
    "class",
    "clone",
    "const",
    "continue",
    "declare",
    "default",
    "do",
    "echo",
    "else",
    "elseif",
    "enum",
    "extends",
    "final",
    "finally",
    "fn",
    "for",
    "foreach",
    "function",
    "global",
    "if",
    "implements",
    "include",
    "instanceof",
    "interface",
    "match",
    "namespace",
    "new",
    "or",
    "print",
    "private",
    "protected",
    "public",
    "readonly",
    "require",
    "require_once",
    "return",
    "static",
    "switch",
    "throw",
    "trait",
    "try",
    "use",
    "while",
    "yield",
];
const PHP_TYPES: &[&str] = &[
    "array", "bool", "callable", "float", "int", "iterable", "mixed", "object", "string", "void",
];

const BASH_KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "in", "function", "return", "local", "export", "readonly", "declare", "select", "break",
    "continue", "exit", "source", "alias", "unset", "shift", "trap", "echo", "cd", "set",
];
const BASH_CONSTANTS: &[&str] = &["true", "false"];

impl CLikeHighlighter {
    const fn c_family(
        name: &'static str,
        keywords: &'static [&'static str],
        types: &'static [&'static str],
        constants: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            keywords,
            types,
            constants,
            hash_comments: false,
            preprocessor: false,
            annotations: false,
            dollar_vars: false,
            backtick_strings: false,
            multiline_backtick: false,
            triple_quotes: false,
            triple_escapes: false,
            raw_paren: false,
            verbatim_strings: false,
            heredoc: Heredoc::Absent,
        }
    }

    /// C.
    pub const fn c() -> Self {
        Self {
            preprocessor: true,
            ..Self::c_family("C", C_KEYWORDS, C_TYPES, C_CONSTANTS)
        }
    }
    /// C++.
    pub const fn cpp() -> Self {
        Self {
            preprocessor: true,
            raw_paren: true,
            ..Self::c_family("C++", CPP_KEYWORDS, CPP_TYPES, C_CONSTANTS)
        }
    }
    /// C#.
    pub const fn csharp() -> Self {
        Self {
            preprocessor: true,
            triple_quotes: true,
            verbatim_strings: true,
            ..Self::c_family("C#", CSHARP_KEYWORDS, CSHARP_TYPES, NULL_CONSTANTS)
        }
    }
    /// Java.
    pub const fn java() -> Self {
        Self {
            annotations: true,
            triple_quotes: true,
            triple_escapes: true,
            ..Self::c_family("Java", JAVA_KEYWORDS, JAVA_TYPES, NULL_CONSTANTS)
        }
    }
    /// Go.
    pub const fn go() -> Self {
        Self {
            multiline_backtick: true,
            ..Self::c_family("Go", GO_KEYWORDS, GO_TYPES, GO_CONSTANTS)
        }
    }
    /// Kotlin.
    pub const fn kotlin() -> Self {
        Self {
            annotations: true,
            triple_quotes: true,
            ..Self::c_family("Kotlin", KOTLIN_KEYWORDS, KOTLIN_TYPES, NULL_CONSTANTS)
        }
    }
    /// Swift.
    pub const fn swift() -> Self {
        Self {
            annotations: true,
            triple_quotes: true,
            triple_escapes: true,
            ..Self::c_family("Swift", SWIFT_KEYWORDS, SWIFT_TYPES, SWIFT_CONSTANTS)
        }
    }
    /// PHP.
    pub const fn php() -> Self {
        Self {
            dollar_vars: true,
            heredoc: Heredoc::Php,
            ..Self::c_family("PHP", PHP_KEYWORDS, PHP_TYPES, NULL_CONSTANTS)
        }
    }
    /// Bash and POSIX shells.
    pub const fn bash() -> Self {
        Self {
            hash_comments: true,
            dollar_vars: true,
            backtick_strings: true,
            heredoc: Heredoc::Shell,
            ..Self::c_family("Bash", BASH_KEYWORDS, &[], BASH_CONSTANTS)
        }
    }

    fn word_kind(&self, word: &str, call: bool) -> Option<TokenKind> {
        if self.keywords.contains(&word) {
            Some(TokenKind::Keyword)
        } else if self.types.contains(&word) {
            Some(TokenKind::Type)
        } else if self.constants.contains(&word) {
            Some(TokenKind::Constant)
        } else if !self.hash_comments && word.starts_with(|c: char| c.is_ascii_uppercase()) {
            Some(TokenKind::Type)
        } else if call {
            Some(TokenKind::Function)
        } else {
            None
        }
    }
}

impl Highlighter for CLikeHighlighter {
    fn name(&self) -> &str {
        self.name
    }

    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        let mut s = LineScanner::new(line);
        // A line that starts inside a string is string text, never a directive.
        let inside_string = matches!(state.top(), IN_RAW | IN_TRIPLE);
        match state.top() {
            IN_BLOCK => {
                let start = s.pos();
                let closed = s.skip_past("*/");
                push_token(out, start, s.pos(), TokenKind::Comment);
                if !closed {
                    return LineState::from_frame(IN_BLOCK);
                }
            }
            IN_RAW => {
                let start = s.pos();
                let closed = s.skip_past("`");
                push_token(out, start, s.pos(), TokenKind::String);
                if !closed {
                    return LineState::from_frame(IN_RAW);
                }
            }
            IN_TRIPLE => {
                if !s.eat_string_body("\"\"\"", self.triple_escapes, out) {
                    return LineState::from_frame(IN_TRIPLE);
                }
            }
            IN_RAW_PAREN => {
                let start = s.pos();
                let closed = s.skip_past(")\"");
                push_token(out, start, s.pos(), TokenKind::String);
                if !closed {
                    return LineState::from_frame(IN_RAW_PAREN);
                }
            }
            IN_VERBATIM => {
                let start = s.pos();
                let closed = skip_verbatim(&mut s);
                push_token(out, start, s.pos(), TokenKind::String);
                if !closed {
                    return LineState::from_frame(IN_VERBATIM);
                }
            }
            // Here-document body: text, up to the line that closes it.
            top if top & HEREDOC != 0 => match heredoc_close(line, top) {
                Some(end) => {
                    push_token(out, 0, end, TokenKind::String);
                    while s.pos() < end {
                        s.bump();
                    }
                }
                None => {
                    push_token(out, 0, line.len(), TokenKind::String);
                    return LineState::from_frame(top);
                }
            },
            _ => {}
        }
        if self.preprocessor && !inside_string && line.trim_start().starts_with('#') {
            s.eat_while(char::is_whitespace);
            let start = s.pos();
            s.bump();
            s.eat_ident();
            push_token(out, start, s.pos(), TokenKind::Attribute);
        }
        // Unclosed parentheses of an arithmetic expansion `$((...))` on this line.
        let mut arith: u32 = 0;
        // Here-document opened on this line (only the first one is tracked).
        let mut opened: Option<u32> = None;
        while let Some(c) = s.peek() {
            let start = s.pos();
            if c.is_whitespace() {
                s.bump();
            } else if (self.hash_comments && arith == 0 && c == '#')
                || (!self.hash_comments && s.starts_with("//"))
            {
                s.eat_line_comment(start, out);
            } else if !self.hash_comments && s.eat("/*") {
                let closed = s.skip_past("*/");
                push_token(out, start, s.pos(), TokenKind::Comment);
                if !closed {
                    return LineState::from_frame(IN_BLOCK);
                }
            } else if self.raw_paren && s.starts_with("R\"(") {
                s.eat("R\"(");
                let closed = s.skip_past(")\"");
                push_token(out, start, s.pos(), TokenKind::String);
                if !closed {
                    return LineState::from_frame(IN_RAW_PAREN);
                }
            } else if self.verbatim_strings && s.starts_with("@\"") {
                s.eat("@\"");
                let closed = skip_verbatim(&mut s);
                push_token(out, start, s.pos(), TokenKind::String);
                if !closed {
                    return LineState::from_frame(IN_VERBATIM);
                }
            } else if self.triple_quotes && s.starts_with("\"\"\"") {
                s.eat("\"\"\"");
                push_token(out, start, s.pos(), TokenKind::String);
                if !s.eat_string_body("\"\"\"", self.triple_escapes, out) {
                    return LineState::from_frame(IN_TRIPLE);
                }
            } else if self.multiline_backtick && c == '`' {
                s.bump();
                let closed = s.skip_past("`");
                push_token(out, start, s.pos(), TokenKind::String);
                if !closed {
                    return LineState::from_frame(IN_RAW);
                }
            } else if self.heredoc == Heredoc::Shell && s.starts_with("<<") && !s.starts_with("<<<")
            {
                // `<<WORD`, `<<-WORD` (leading tabs allowed in the body), `<<'WORD'`.
                s.eat("<<");
                let indented = s.eat("-");
                push_token(out, start, s.pos(), TokenKind::Operator);
                let mark = s.pos();
                let quoted = s.eat("'") || s.eat("\"");
                if let Some(word) = s.eat_ident() {
                    if quoted {
                        let _ = s.eat("'") || s.eat("\"");
                    }
                    push_token(out, mark, s.pos(), TokenKind::String);
                    if opened.is_none() {
                        let indent = if indented { HEREDOC_INDENT } else { 0 };
                        opened = Some(HEREDOC | indent | marker_hash(word));
                    }
                }
            } else if let Some(word) = php_opener(s.rest()).filter(|_| self.heredoc == Heredoc::Php)
            {
                // `<<<WORD` opens a PHP heredoc; nothing but spaces follows it.
                s.eat("<<<");
                push_token(out, start, s.pos(), TokenKind::Operator);
                s.skip_to_end();
                if opened.is_none() {
                    opened = Some(HEREDOC | HEREDOC_PHP | marker_hash(word));
                }
            } else if c == '"' || c == '\'' || (c == '`' && self.backtick_strings) {
                s.bump();
                push_token(out, start, s.pos(), TokenKind::String);
                let quote = match c {
                    '"' => "\"",
                    '\'' => "'",
                    _ => "`",
                };
                // Shell single quotes take no escapes; C-family ones do.
                let escapes = match c {
                    '"' => true,
                    '\'' => !self.hash_comments,
                    _ => false,
                };
                s.eat_string_body(quote, escapes, out);
            } else if c == '@' && self.annotations {
                s.bump();
                s.eat_ident();
                push_token(out, start, s.pos(), TokenKind::Attribute);
            } else if self.hash_comments && s.starts_with("$((") {
                // Arithmetic: `#` is base notation here (`2#101`), not a comment.
                s.eat("$((");
                push_token(out, start, start + 1, TokenKind::Property);
                push_token(out, start + 1, s.pos(), TokenKind::Punctuation);
                arith = 2;
            } else if c == '$' && self.dollar_vars {
                s.bump();
                if s.peek()
                    .is_some_and(|c| matches!(c, '#' | '?' | '@' | '*' | '!' | '-' | '0'..='9'))
                {
                    // Special parameters: `$#`, `$?`, `$1`... take one character.
                    s.bump();
                } else if !s.eat("{") {
                    s.eat_ident();
                } else {
                    s.eat_while(|c| c != '}');
                    s.eat("}");
                }
                push_token(out, start, s.pos(), TokenKind::Property);
            } else if c.is_ascii_digit() {
                s.eat_number();
                s.eat_while(|c| {
                    matches!(c, 'u' | 'U' | 'l' | 'L' | 'f' | 'F' | 'm' | 'M' | 'd' | 'D')
                });
                push_token(out, start, s.pos(), TokenKind::Number);
            } else if let Some(word) = s.eat_ident() {
                let call = s.peek() == Some('(');
                if let Some(kind) = self.word_kind(word, call) {
                    push_token(out, start, s.pos(), kind);
                }
            } else {
                s.bump();
                if arith > 0 {
                    match c {
                        '(' => arith += 1,
                        ')' => arith -= 1,
                        _ => {}
                    }
                }
                let kind = match c {
                    '#' if arith > 0 => Some(TokenKind::Operator),
                    _ => punct_kind(c),
                };
                if let Some(kind) = kind {
                    push_token(out, start, s.pos(), kind);
                }
            }
        }
        match opened {
            Some(frame) => LineState::from_frame(frame),
            None => LineState::default(),
        }
    }
}

/// PHP heredoc opener `<<<WORD`, `<<<'WORD'` or `<<<"WORD"` with nothing after
/// it but spaces. Returns the marker word.
fn php_opener(rest: &str) -> Option<&str> {
    let text = rest.strip_prefix("<<<")?.trim_start_matches([' ', '\t']);
    let text = text.strip_prefix(['\'', '"']).unwrap_or(text);
    let word_len = text
        .find(|c: char| !is_ident_continue(c))
        .unwrap_or(text.len());
    let word = text.get(..word_len)?;
    let tail = text.get(word_len..)?;
    let tail = tail.strip_prefix(['\'', '"']).unwrap_or(tail);
    if word.starts_with(is_ident_start) && tail.trim().is_empty() {
        Some(word)
    } else {
        None
    }
}

/// Advances over the body of a C# verbatim string: `""` is a quote and a
/// backslash is plain text. Returns `true` after the closing quote.
fn skip_verbatim(s: &mut LineScanner<'_>) -> bool {
    while !s.at_end() {
        if s.eat("\"\"") {
            continue;
        }
        if s.eat("\"") {
            return true;
        }
        s.bump();
    }
    false
}

/// YAML. No state between lines: keys, scalar values and comments.
#[derive(Debug, Clone, Copy, Default)]
pub struct YamlHighlighter;

const YAML_CONSTANTS: &[&str] = &["true", "false", "null", "yes", "no", "on", "off", "~"];
/// Inside a double-quoted or single-quoted YAML string that spans lines.
const YAML_DQ: u32 = 0x4000_0000;
const YAML_SQ: u32 = 0x4000_0001;

impl Highlighter for YamlHighlighter {
    fn name(&self) -> &str {
        "YAML"
    }

    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        // Inside a block scalar: indented lines (and blank ones) are text.
        if state.top() & BLOCK_SCALAR != 0 {
            let parent = usize::try_from(state.top() & !BLOCK_SCALAR).unwrap_or(0);
            let body = line.trim_start_matches(' ');
            let indent = line.len() - body.len();
            if body.trim().is_empty() {
                return state;
            }
            if indent > parent {
                push_token(out, indent, line.len(), TokenKind::String);
                return state;
            }
            // A less indented line ends the block; it is read as usual below.
        }
        let mut s = LineScanner::new(line);
        if let Some((quote, escapes)) = yaml_quote(state.top()) {
            // The rest of a quoted string begun on an earlier line comes first.
            if !s.eat_string_body(quote, escapes, out) {
                return state;
            }
            return yaml_values(line, &mut s, out, LineState::default());
        }
        s.eat_while(char::is_whitespace);
        if s.starts_with("---") || s.starts_with("...") {
            let start = s.pos();
            s.skip_to_end();
            push_token(out, start, s.pos(), TokenKind::Punctuation);
            return LineState::default();
        }
        while s.starts_with("- ") || s.rest() == "-" {
            let start = s.pos();
            s.bump();
            push_token(out, start, s.pos(), TokenKind::Punctuation);
            s.eat_while(char::is_whitespace);
        }
        let key_column = s.pos();
        // Key: text up to `:` followed by a space or the end, outside quotes.
        let rest = s.rest();
        if !rest.starts_with(['"', '\'', '#']) {
            if let Some(colon) = key_end(rest) {
                let start = s.pos();
                push_token(out, start, start + colon, TokenKind::Property);
                push_token(
                    out,
                    start + colon,
                    start + colon + 1,
                    TokenKind::Punctuation,
                );
                for _ in rest.get(..=colon).unwrap_or("").chars() {
                    s.bump();
                }
            }
        }
        // `key: |` or `- >-` opens a block scalar whose body is more indented
        // than the key column.
        let next = if opens_block_scalar(line.get(s.pos()..).unwrap_or("")) {
            let column = u32::try_from(key_column).unwrap_or(u32::MAX >> 1);
            LineState::from_frame(BLOCK_SCALAR | column)
        } else {
            LineState::default()
        };
        yaml_values(line, &mut s, out, next)
    }
}

/// Quote and escape rule of a YAML quoted-string frame, if `frame` is one.
fn yaml_quote(frame: u32) -> Option<(&'static str, bool)> {
    match frame {
        YAML_DQ => Some(("\"", true)),
        YAML_SQ => Some(("'", false)),
        _ => None,
    }
}

/// The values after a key (or `-`): quoted strings, comments and plain words.
/// `next` is the state to return unless a quoted string leaves the line open.
fn yaml_values(
    line: &str,
    s: &mut LineScanner<'_>,
    out: &mut Vec<Token>,
    mut next: LineState,
) -> LineState {
    while let Some(c) = s.peek() {
        let start = s.pos();
        if c.is_whitespace() {
            s.bump();
        } else if c == '#' {
            s.eat_line_comment(start, out);
        } else if c == '"' || c == '\'' {
            s.bump();
            push_token(out, start, s.pos(), TokenKind::String);
            if !s.eat_string_body(quote_text(c), c == '"', out) {
                next = LineState::from_frame(if c == '"' { YAML_DQ } else { YAML_SQ });
            }
        } else if c == '&' || c == '*' {
            s.bump();
            s.eat_while(|c| !c.is_whitespace());
            push_token(out, start, s.pos(), TokenKind::Attribute);
        } else if matches!(c, '[' | ']' | '{' | '}' | ',' | '|' | '>') {
            s.bump();
            push_token(out, start, s.pos(), TokenKind::Punctuation);
        } else {
            s.eat_while(|c| !c.is_whitespace() && c != '#' && c != ',');
            let word = line.get(start..s.pos()).unwrap_or("");
            let kind = if YAML_CONSTANTS.iter().any(|k| word.eq_ignore_ascii_case(k)) {
                TokenKind::Constant
            } else if is_yaml_number(word) {
                TokenKind::Number
            } else {
                TokenKind::String
            };
            push_token(out, start, s.pos(), kind);
        }
    }
    next
}

/// Whether `text` (what follows a key or a `-`) opens a block scalar: `|` or
/// `>`, optional indentation and chomping indicators, then nothing or a comment.
fn opens_block_scalar(text: &str) -> bool {
    let Some(tail) = text.trim_start().strip_prefix(['|', '>']) else {
        return false;
    };
    let tail = tail.trim_start_matches(|c: char| c == '+' || c == '-' || c.is_ascii_digit());
    tail.trim().is_empty()
        || (tail.starts_with(char::is_whitespace) && tail.trim_start().starts_with('#'))
}

/// Whether a plain YAML word is a decimal number. Rust's `f64` parser also
/// takes `inf`, `nan` and `infinity`, which are plain strings in YAML.
fn is_yaml_number(word: &str) -> bool {
    let digits = word.strip_prefix(['+', '-']).unwrap_or(word);
    digits.starts_with(|c: char| c.is_ascii_digit() || c == '.') && word.parse::<f64>().is_ok()
}

/// Byte position of the `:` that ends a YAML key at the start of `rest`.
fn key_end(rest: &str) -> Option<usize> {
    let mut prev_space = false;
    for (i, c) in rest.char_indices() {
        if c == '#' && prev_space {
            return None;
        }
        if c == ':' {
            let next = rest.get(i + 1..).and_then(|r| r.chars().next());
            if next.is_none_or(char::is_whitespace) {
                return (i > 0).then_some(i);
            }
        }
        prev_space = c.is_whitespace();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::tokenize_all;
    use super::*;

    fn kinds(hl: &dyn Highlighter, line: &str) -> Vec<(String, TokenKind)> {
        tokenize_all(hl, line)[0]
            .iter()
            .map(|t| (line.get(t.start..t.end).unwrap_or("").to_owned(), t.kind))
            .collect()
    }

    fn has(hl: &dyn Highlighter, line: &str, text: &str, kind: TokenKind) -> bool {
        kinds(hl, line).contains(&(text.into(), kind))
    }

    #[test]
    fn each_language_marks_its_keywords_and_types() {
        let cases: [(CLikeHighlighter, &str, &str, &str); 8] = [
            (CLikeHighlighter::c(), "static int x = 0;", "static", "int"),
            (
                CLikeHighlighter::cpp(),
                "template <typename T> bool f();",
                "template",
                "bool",
            ),
            (
                CLikeHighlighter::csharp(),
                "public string Name { get; }",
                "public",
                "string",
            ),
            (
                CLikeHighlighter::java(),
                "public final int n = 1;",
                "final",
                "int",
            ),
            (
                CLikeHighlighter::go(),
                "func f(s string) error {",
                "func",
                "string",
            ),
            (
                CLikeHighlighter::kotlin(),
                "fun f(n: Int): Unit {}",
                "fun",
                "Int",
            ),
            (
                CLikeHighlighter::swift(),
                "let s: String = \"a\"",
                "let",
                "String",
            ),
            (
                CLikeHighlighter::php(),
                "function f(int $a): void {",
                "function",
                "void",
            ),
        ];
        for (hl, line, keyword, ty) in cases {
            assert!(
                has(&hl, line, keyword, TokenKind::Keyword),
                "{}: {keyword}",
                hl.name()
            );
            assert!(has(&hl, line, ty, TokenKind::Type), "{}: {ty}", hl.name());
        }
    }

    #[test]
    fn preprocessor_annotations_and_variables() {
        assert!(has(
            &CLikeHighlighter::c(),
            "#include <stdio.h>",
            "#include",
            TokenKind::Attribute
        ));
        assert!(has(
            &CLikeHighlighter::java(),
            "@Override",
            "@Override",
            TokenKind::Attribute
        ));
        assert!(has(
            &CLikeHighlighter::php(),
            "$total = 1;",
            "$total",
            TokenKind::Property
        ));
        let bash = CLikeHighlighter::bash();
        assert!(has(
            &bash,
            "echo \"$HOME\" # casa",
            "# casa",
            TokenKind::Comment
        ));
        assert!(has(
            &bash,
            "for f in ${LIST}; do",
            "${LIST}",
            TokenKind::Property
        ));
        assert!(has(&bash, "if [ -f x ]; then", "then", TokenKind::Keyword));
    }

    #[test]
    fn block_comment_carries_state() {
        let lines = tokenize_all(&CLikeHighlighter::go(), "x /* a\nb */ y");
        assert_eq!(lines[1][0].kind, TokenKind::Comment);
    }

    #[test]
    fn yaml_keys_values_and_comments() {
        let y = YamlHighlighter;
        assert!(has(&y, "name: Iron # app", "name", TokenKind::Property));
        assert!(has(&y, "name: Iron # app", "Iron", TokenKind::String));
        assert!(has(&y, "name: Iron # app", "# app", TokenKind::Comment));
        assert!(has(&y, "  - port: 8080", "8080", TokenKind::Number));
        assert!(has(&y, "debug: true", "true", TokenKind::Constant));
        assert!(has(&y, "url: \"http://a:1\"", "url", TokenKind::Property));
    }

    /// Kinds of the tokens of line `n` (0-based) of a multi-line text.
    fn line_kinds(hl: &dyn Highlighter, text: &str, n: usize) -> Vec<(String, TokenKind)> {
        let lines = tokenize_all(hl, text);
        let line = text.split('\n').nth(n).unwrap_or("");
        lines[n]
            .iter()
            .map(|t| (line.get(t.start..t.end).unwrap_or("").to_owned(), t.kind))
            .collect()
    }

    /// A1: a Go raw string (backticks) spans lines; line 2 is all string.
    #[test]
    fn go_raw_string_spans_lines() {
        let text = "s := `a\nb := 1\n// not a comment\n`";
        let line = line_kinds(&CLikeHighlighter::go(), text, 1);
        assert_eq!(line, [("b := 1".to_owned(), TokenKind::String)]);
        let line = line_kinds(&CLikeHighlighter::go(), text, 2);
        assert_eq!(line, [("// not a comment".to_owned(), TokenKind::String)]);
    }

    /// A1: triple-quoted strings span lines in Kotlin, Java, Swift and C#.
    #[test]
    fn triple_quoted_strings_span_lines() {
        let text = "x = \"\"\"a\nb // 'y\n\"\"\"";
        let cases = [
            ("Kotlin", CLikeHighlighter::kotlin()),
            ("Java", CLikeHighlighter::java()),
            ("Swift", CLikeHighlighter::swift()),
            ("C#", CLikeHighlighter::csharp()),
        ];
        for (name, hl) in cases {
            let line = line_kinds(&hl, text, 1);
            assert_eq!(
                line,
                [("b // 'y".to_owned(), TokenKind::String)],
                "{name}: line inside the text block"
            );
            let line = line_kinds(&hl, text, 2);
            assert!(
                line.iter().all(|(_, k)| *k == TokenKind::String),
                "{name}: closing line is string only: {line:?}"
            );
        }
    }

    /// A8: `$#` is the parameter count, not `$` followed by a comment.
    #[test]
    fn bash_special_parameter_is_not_a_comment() {
        let bash = CLikeHighlighter::bash();
        let line = "echo $# argumentos";
        assert!(has(&bash, line, "$#", TokenKind::Property), "{line}");
        assert!(
            !kinds(&bash, line)
                .iter()
                .any(|(_, k)| *k == TokenKind::Comment),
            "{line}: no comment"
        );
    }

    /// A9: in single quotes a backslash is not an escape; `'C:\'` closes.
    #[test]
    fn bash_single_quote_backslash_does_not_escape() {
        let bash = CLikeHighlighter::bash();
        assert!(has(&bash, "echo 'C:\\' ; ls", ";", TokenKind::Punctuation));
    }

    /// A1: a C++ raw string `R"(...)"` spans lines; `//` inside is text.
    #[test]
    fn cpp_raw_string_spans_lines() {
        let text = "auto s = R\"(a\nb // x\n)\";";
        let line = line_kinds(&CLikeHighlighter::cpp(), text, 1);
        assert_eq!(line, [("b // x".to_owned(), TokenKind::String)]);
        let line = line_kinds(&CLikeHighlighter::cpp(), text, 2);
        assert!(
            line.contains(&(";".to_owned(), TokenKind::Punctuation)),
            "{line:?}"
        );
    }

    /// A1: a C# verbatim string `@"..."` spans lines; `""` is a quote and a
    /// backslash is not an escape.
    #[test]
    fn csharp_verbatim_string_spans_lines() {
        let text = "var p = @\"C:\\dir\nb // \"\"x\nend\";";
        let line = line_kinds(&CLikeHighlighter::csharp(), text, 1);
        assert_eq!(line, [("b // \"\"x".to_owned(), TokenKind::String)]);
        let line = line_kinds(&CLikeHighlighter::csharp(), text, 2);
        assert!(
            line.contains(&(";".to_owned(), TokenKind::Punctuation)),
            "{line:?}"
        );
    }

    /// A2: a YAML block scalar (`|`) makes the indented lines text, not keys.
    #[test]
    fn yaml_block_scalar_body_is_text() {
        let text = "key: |\n  texto: com dois pontos # nao e comentario\nnext: 1";
        let body = line_kinds(&YamlHighlighter, text, 1);
        assert!(
            body.iter()
                .all(|(_, k)| *k != TokenKind::Property && *k != TokenKind::Comment),
            "block body: {body:?}"
        );
        let after = line_kinds(&YamlHighlighter, text, 2);
        assert!(
            after.contains(&("next".to_owned(), TokenKind::Property)),
            "key after the block: {after:?}"
        );
    }

    /// A16: YAML words `inf` and `nan` are strings, not numbers.
    #[test]
    fn yaml_inf_and_nan_are_not_numbers() {
        let y = YamlHighlighter;
        assert!(!has(&y, "x: inf", "inf", TokenKind::Number));
        assert!(!has(&y, "x: -infinity", "-infinity", TokenKind::Number));
        assert!(!has(&y, "x: nan", "nan", TokenKind::Number));
        assert!(has(&y, "x: -1.5e3", "-1.5e3", TokenKind::Number));
    }

    /// Item 1: inside `$((...))` a `#` is base notation (`2#101`), not a comment.
    #[test]
    fn bash_arithmetic_hash_is_not_a_comment() {
        let bash = CLikeHighlighter::bash();
        let line = "echo $((2#101 + 1)) # real comment";
        let comments: Vec<String> = kinds(&bash, line)
            .into_iter()
            .filter(|(_, k)| *k == TokenKind::Comment)
            .map(|(t, _)| t)
            .collect();
        assert_eq!(comments, ["# real comment"], "{line}");
    }

    /// Item 2: `<<EOF`, `<<-EOF` and `<<'EOF'` open a here-document whose body
    /// is text until the marker line; `<<<` is a here-string, not one.
    #[test]
    fn bash_heredoc_body_is_text_until_marker() {
        let bash = CLikeHighlighter::bash();
        let text = "cat <<EOF\necho $HOME # nao\nif x; then\nEOF\necho done";
        let body = line_kinds(&bash, text, 1);
        assert_eq!(body, [("echo $HOME # nao".to_owned(), TokenKind::String)]);
        let body = line_kinds(&bash, text, 2);
        assert_eq!(body, [("if x; then".to_owned(), TokenKind::String)]);
        let after = line_kinds(&bash, text, 4);
        assert!(
            after.contains(&("echo".to_owned(), TokenKind::Keyword)),
            "{after:?}"
        );
        let text = "cat <<-'END'\n\tfoo # x\n\tEND\necho ok";
        let body = line_kinds(&bash, text, 1);
        assert_eq!(body, [("\tfoo # x".to_owned(), TokenKind::String)]);
        let after = line_kinds(&bash, text, 3);
        assert!(
            after.contains(&("echo".to_owned(), TokenKind::Keyword)),
            "{after:?}"
        );
        let text = "x <<< y\n# c";
        let line = line_kinds(&bash, text, 1);
        assert!(
            line.contains(&("# c".to_owned(), TokenKind::Comment)),
            "{line:?}"
        );
    }

    /// Item 3: PHP `<<<EOT` opens a heredoc; the body is text until a marker
    /// line, which may be indented; the rest of the marker line is code.
    #[test]
    fn php_heredoc_body_is_text_until_marker() {
        let php = CLikeHighlighter::php();
        let text = "$a = <<<EOT\n    echo \"$x\" // nao\n  EOT;\n$b = 1;";
        let body = line_kinds(&php, text, 1);
        assert_eq!(
            body,
            [("    echo \"$x\" // nao".to_owned(), TokenKind::String)]
        );
        let close = line_kinds(&php, text, 2);
        assert!(
            close.contains(&(";".to_owned(), TokenKind::Punctuation)),
            "{close:?}"
        );
        let after = line_kinds(&php, text, 3);
        assert!(
            after.contains(&("1".to_owned(), TokenKind::Number)),
            "{after:?}"
        );
    }

    /// Item 4: a YAML double-quoted string that spans lines keeps its state;
    /// line 2 is text, so its `#` is not a comment.
    #[test]
    fn yaml_quoted_string_spans_lines() {
        let text = "x: \"a\nb # nao\nc\"\nnext: 1";
        let body = line_kinds(&YamlHighlighter, text, 1);
        assert_eq!(body, [("b # nao".to_owned(), TokenKind::String)]);
        let close = line_kinds(&YamlHighlighter, text, 2);
        assert!(
            close.iter().all(|(_, k)| *k == TokenKind::String),
            "{close:?}"
        );
        let after = line_kinds(&YamlHighlighter, text, 3);
        assert!(
            after.contains(&("next".to_owned(), TokenKind::Property)),
            "{after:?}"
        );
    }
}
