//! # Incremental syntax highlighting
//!
//! A tokenization structure of its own, per line, with no third-party crates:
//!
//! - `Highlighter`: tokenizes **one** line starting from an opaque
//!   `LineState` (open block comment, multi-line string...) and returns the
//!   state at the end of the line. Custom languages implement this trait and
//!   enter through `Language::Custom`.
//! - `SyntaxCache`: stores tokens and states per line. An edit marks only
//!   the changed lines; `SyntaxCache::ensure` re-tokenizes from the
//!   first dirty line and stops as soon as the end state converges with what
//!   was already stored (the next line starts in the same state as before).
//!   Typing a character costs O(changed lines); only an opened `/*`, for
//!   example, propagates as far as the state changes.
//! - `SyntaxPalette`: the color of each `TokenKind`, taken from the theme roles.
//!
//! Built-in languages: plain text, Rust, JSON, TOML, Markdown,
//! JavaScript/TypeScript, Python, SQL, HTML/XML, CSS, C, C++, C#, Java, Go,
//! Kotlin, Swift, PHP, Bash and YAML.
//!
//! **Depends on:** `md3-design` (theme colors for `SyntaxPalette`).
//! `iron_components::widgets::syntax` re-exports everything at the old path.

use std::sync::Arc;

mod lang_clike;
mod lang_css;
mod lang_html;
mod lang_js;
mod lang_json;
mod lang_markdown;
mod lang_python;
mod lang_rust;
mod lang_sql;
mod lang_toml;

pub use lang_clike::{CLikeHighlighter, YamlHighlighter};
pub use lang_css::CssHighlighter;
pub use lang_html::HtmlHighlighter;
pub use lang_js::JsHighlighter;
pub use lang_json::JsonHighlighter;
pub use lang_markdown::MarkdownHighlighter;
pub use lang_python::PythonHighlighter;
pub use lang_rust::RustHighlighter;
pub use lang_sql::SqlHighlighter;
pub use lang_toml::TomlHighlighter;

/// Category of a token. New categories may appear (`non_exhaustive`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum TokenKind {
    /// Plain text (also the default for stretches without a token).
    #[default]
    Text,
    /// Reserved word of the language.
    Keyword,
    /// Type name.
    Type,
    /// Function name.
    Function,
    /// Text literal.
    String,
    /// Numeric literal.
    Number,
    /// Comment.
    Comment,
    /// Operator.
    Operator,
    /// Punctuation and delimiters.
    Punctuation,
    /// `true`, `null`, uppercase constants.
    Constant,
    /// Attributes, decorators, annotations (`#[derive]`, `@x`, `attr=`).
    Attribute,
    /// Tag name (HTML) or selector (CSS).
    Tag,
    /// Key/property (JSON, TOML, CSS).
    Property,
    /// Heading (Markdown, TOML section).
    Heading,
    /// Emphasized text (Markdown).
    Emphasis,
    /// Bold text (Markdown).
    Strong,
    /// Link (Markdown).
    Link,
    /// Inline code (Markdown).
    Code,
    /// Escape sequence inside a string.
    Escape,
    /// Invalid or unrecognized stretch.
    Invalid,
}

/// A token: a range of **bytes** of the line and its category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Token {
    /// Start position of the token, in bytes within the line.
    pub start: usize,
    /// End position (exclusive) of the token, in bytes within the line.
    pub end: usize,
    /// Category of the token, used to choose the color.
    pub kind: TokenKind,
}

impl Token {
    /// Creates a token with the range `start..end` and the category `kind`.
    pub const fn new(start: usize, end: usize, kind: TokenKind) -> Self {
        Self { start, end, kind }
    }
}

/// Number of frames a [`LineState`] can hold.
pub const LINE_STATE_DEPTH: usize = 5;

/// Opaque state at the end of a line (each language encodes its own).
/// `LineState::default()` is the initial state of a document.
///
/// The state is a stack of at most [`LINE_STATE_DEPTH`] frames, each a number
/// the language defines (open block comment, inside a template, inside `${`...).
/// It is `Copy`, 8 bytes, has no heap allocation, and compares and hashes by
/// value.
///
/// Frame `0` means "no frame": the empty stack reads as frame `0`, and pushing
/// `0` changes nothing. A language with a single level of state uses only the
/// top frame: [`LineState::from_frame`] builds it and [`LineState::top`] reads
/// it, and `from_frame(0)` equals `LineState::default()`.
///
/// The top frame is a full `u32`; the frames below it take one byte each (the
/// cache stores two states per line, so the size matters). A frame that is
/// buried by [`LineState::push`] must therefore be between `1` and `255`.
///
/// When the stack is full, or the top frame is too large to bury,
/// [`LineState::push`] does nothing and returns `false`; it never panics. The
/// language decides how to degrade (the built-in ones treat the construct as
/// plain text or forget it at the end of the line).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LineState {
    /// The top frame; `0` when the stack is empty.
    top: u32,
    /// Frames under the top, from the bottom, filled without gaps: the first
    /// zero byte ends the used part, so equal stacks have equal bytes.
    below: [u8; LINE_STATE_DEPTH - 1],
}

impl LineState {
    /// State with one frame (`0` gives the initial state).
    pub const fn from_frame(frame: u32) -> Self {
        Self {
            top: frame,
            below: [0; LINE_STATE_DEPTH - 1],
        }
    }

    /// Top frame; `0` when the stack is empty.
    pub const fn top(&self) -> u32 {
        self.top
    }

    /// Number of frames in use.
    pub fn depth(&self) -> usize {
        if self.top == 0 {
            0
        } else {
            1 + self.below.iter().take_while(|b| **b != 0).count()
        }
    }

    /// Whether the stack is empty (the initial state).
    pub const fn is_initial(&self) -> bool {
        self.top == 0
    }

    /// Pushes `frame`. Returns `false` and leaves the state unchanged when
    /// the stack already has [`LINE_STATE_DEPTH`] frames or when the current
    /// top frame is above `255` and cannot be buried. Pushing `0` changes
    /// nothing and returns `true`.
    pub fn push(&mut self, frame: u32) -> bool {
        if frame == 0 {
            return true;
        }
        if self.top == 0 {
            self.top = frame;
            return true;
        }
        let Ok(buried) = u8::try_from(self.top) else {
            return false;
        };
        match self.below.iter_mut().find(|b| **b == 0) {
            Some(slot) => {
                *slot = buried;
                self.top = frame;
                true
            }
            None => false,
        }
    }

    /// Removes and returns the top frame (`None` when the stack is empty).
    pub fn pop(&mut self) -> Option<u32> {
        if self.top == 0 {
            return None;
        }
        let popped = self.top;
        self.top = self
            .below
            .iter_mut()
            .rev()
            .find(|b| **b != 0)
            .map_or(0, |slot| u32::from(std::mem::take(slot)));
        Some(popped)
    }

    /// Replaces the top frame (`0` pops it).
    pub fn set_top(&mut self, frame: u32) {
        if frame == 0 {
            self.pop();
        } else {
            self.top = frame;
        }
    }
}

/// Tokenizer of a language, line by line.
///
/// Contract: tokens come out in order, without overlap, within the line and on
/// character boundaries; stretches without a token are [`TokenKind::Text`]. The
/// result may only depend on `line` and `state` (which is what allows reusing
/// lines). Tokens that break the contract are discarded by the cache and never
/// cause a panic.
pub trait Highlighter: Send + Sync {
    /// Readable name ("Rust", "JSON"...).
    fn name(&self) -> &str;
    /// State of the first line.
    fn initial_state(&self) -> LineState {
        LineState::default()
    }
    /// Tokenizes `line` starting at `state`; returns the state at the end of the line.
    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState;
}

/// Plain text: no tokens.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlainHighlighter;

impl Highlighter for PlainHighlighter {
    fn name(&self) -> &str {
        "Plain text"
    }
    fn tokenize_line(&self, _: &str, state: LineState, _: &mut Vec<Token>) -> LineState {
        state
    }
}

/// One row of the language table seen by the tests: language, name, aliases
/// and extensions.
#[cfg(test)]
type LanguageRow = (
    Language,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

/// The one list of built-in languages. Each row gives the variant, the
/// canonical name, the accepted aliases, the file extensions and the
/// highlighter (a `static` created by the row). From the rows the macro
/// generates the `Language` enum, the highlighter choice, the lookup by
/// extension and the lookup by name or alias. A row missing any column does
/// not compile. The first row must be `PlainText`, the default.
macro_rules! language_table {
    (
        $(
            $(#[$doc:meta])*
            $variant:ident {
                name: $name:literal,
                aliases: [$($alias:literal),* $(,)?],
                extensions: [$($ext:literal),* $(,)?],
                highlighter: $static:ident : $hl_ty:ty = $hl_init:expr
            }
        ),+ $(,)?
    ) => {
        $(
            static $static: $hl_ty = $hl_init;
        )+

        /// Highlight language. `Custom` accepts any [`Highlighter`].
        #[derive(Clone, Default)]
        #[non_exhaustive]
        pub enum Language {
            $(
                $(#[$doc])*
                $variant,
            )+
            /// User-supplied highlighter, for languages outside the list.
            Custom(Arc<dyn Highlighter>),
        }

        impl Language {
            /// Tokenizer of the language.
            pub fn highlighter(&self) -> &dyn Highlighter {
                match self {
                    $( Self::$variant => &$static, )+
                    Self::Custom(h) => h.as_ref(),
                }
            }

            /// Language by file extension (no dot, case-insensitive).
            pub fn from_extension(ext: &str) -> Self {
                let ext = ext.to_ascii_lowercase();
                $(
                    let extensions: &[&str] = &[$($ext),*];
                    if extensions.contains(&ext.as_str()) {
                        return Self::$variant;
                    }
                )+
                Self::PlainText
            }

            /// Language by canonical name or alias (case-insensitive), such as
            /// the name written after a code fence (```` ```bash ````).
            /// `None` when the table does not know the name.
            pub(crate) fn from_name(name: &str) -> Option<Self> {
                let name = name.to_ascii_lowercase();
                $(
                    if matches!(name.as_str(), $name $(| $alias)*) {
                        return Some(Self::$variant);
                    }
                )+
                None
            }

            /// Every row of the table: language, name, aliases, extensions.
            #[cfg(test)]
            pub(crate) fn table_rows() -> Vec<LanguageRow> {
                let mut rows = Vec::new();
                $(
                    let aliases: &'static [&'static str] = &[$($alias),*];
                    let extensions: &'static [&'static str] = &[$($ext),*];
                    rows.push((Self::$variant, $name, aliases, extensions));
                )+
                rows
            }
        }
    };
}

language_table! {
    /// Simple text, with no syntax highlighting.
    #[default]
    PlainText {
        name: "plain text",
        aliases: ["text", "txt"],
        extensions: [],
        highlighter: PLAIN: PlainHighlighter = PlainHighlighter
    },
    /// Rust language.
    Rust {
        name: "rust",
        aliases: [],
        extensions: ["rs"],
        highlighter: RUST: RustHighlighter = RustHighlighter
    },
    /// JSON.
    Json {
        name: "json",
        aliases: [],
        extensions: ["json", "jsonc"],
        highlighter: JSON: JsonHighlighter = JsonHighlighter
    },
    /// TOML.
    Toml {
        name: "toml",
        aliases: [],
        extensions: ["toml"],
        highlighter: TOML: TomlHighlighter = TomlHighlighter
    },
    /// Markdown.
    Markdown {
        name: "markdown",
        aliases: [],
        extensions: ["md", "markdown"],
        highlighter: MARKDOWN: MarkdownHighlighter = MarkdownHighlighter
    },
    /// JavaScript.
    JavaScript {
        name: "javascript",
        aliases: ["node"],
        extensions: ["js", "mjs", "cjs", "jsx"],
        highlighter: JAVASCRIPT: JsHighlighter = JsHighlighter::javascript()
    },
    /// TypeScript.
    TypeScript {
        name: "typescript",
        aliases: [],
        extensions: ["ts", "tsx", "mts", "cts"],
        highlighter: TYPESCRIPT: JsHighlighter = JsHighlighter::typescript()
    },
    /// Python.
    Python {
        name: "python",
        aliases: ["python3"],
        extensions: ["py", "pyi"],
        highlighter: PYTHON: PythonHighlighter = PythonHighlighter
    },
    /// SQL.
    Sql {
        name: "sql",
        aliases: [],
        extensions: ["sql"],
        highlighter: SQL: SqlHighlighter = SqlHighlighter
    },
    /// HTML.
    Html {
        name: "html",
        aliases: [],
        extensions: ["html", "htm", "xhtml", "xml", "svg"],
        highlighter: HTML: HtmlHighlighter = HtmlHighlighter
    },
    /// CSS.
    Css {
        name: "css",
        aliases: [],
        extensions: ["css"],
        highlighter: CSS: CssHighlighter = CssHighlighter
    },
    /// C.
    C {
        name: "c",
        aliases: [],
        extensions: ["c", "h"],
        highlighter: C: CLikeHighlighter = CLikeHighlighter::c()
    },
    /// C++.
    Cpp {
        name: "cpp",
        aliases: ["c++"],
        extensions: ["cpp", "cc", "cxx", "hpp", "hh", "hxx"],
        highlighter: CPP: CLikeHighlighter = CLikeHighlighter::cpp()
    },
    /// C#.
    CSharp {
        name: "csharp",
        aliases: [],
        extensions: ["cs"],
        highlighter: CSHARP: CLikeHighlighter = CLikeHighlighter::csharp()
    },
    /// Java.
    Java {
        name: "java",
        aliases: [],
        extensions: ["java"],
        highlighter: JAVA: CLikeHighlighter = CLikeHighlighter::java()
    },
    /// Go.
    Go {
        name: "go",
        aliases: ["golang"],
        extensions: ["go"],
        highlighter: GO: CLikeHighlighter = CLikeHighlighter::go()
    },
    /// Kotlin.
    Kotlin {
        name: "kotlin",
        aliases: [],
        extensions: ["kt", "kts"],
        highlighter: KOTLIN: CLikeHighlighter = CLikeHighlighter::kotlin()
    },
    /// Swift.
    Swift {
        name: "swift",
        aliases: [],
        extensions: ["swift"],
        highlighter: SWIFT: CLikeHighlighter = CLikeHighlighter::swift()
    },
    /// PHP.
    Php {
        name: "php",
        aliases: [],
        extensions: ["php"],
        highlighter: PHP: CLikeHighlighter = CLikeHighlighter::php()
    },
    /// Bash and POSIX shells.
    Bash {
        name: "bash",
        aliases: ["sh", "shell"],
        extensions: ["sh", "bash", "zsh"],
        highlighter: BASH: CLikeHighlighter = CLikeHighlighter::bash()
    },
    /// YAML.
    Yaml {
        name: "yaml",
        aliases: [],
        extensions: ["yaml", "yml"],
        highlighter: YAML: YamlHighlighter = YamlHighlighter
    },
}

impl std::fmt::Debug for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Language({})", self.highlighter().name())
    }
}

impl PartialEq for Language {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Custom(a), Self::Custom(b)) => Arc::ptr_eq(a, b),
            (Self::Custom(_), _) | (_, Self::Custom(_)) => false,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

/// Highlight colors, taken from the scheme roles (they follow theme changes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxPalette {
    /// Color of plain text.
    pub text: md3_design::color::Argb,
    /// Color of reserved words.
    pub keyword: md3_design::color::Argb,
    /// Color of type names.
    pub type_name: md3_design::color::Argb,
    /// Color of function names.
    pub function: md3_design::color::Argb,
    /// Color of text literals.
    pub string: md3_design::color::Argb,
    /// Color of numeric literals.
    pub number: md3_design::color::Argb,
    /// Color of comments.
    pub comment: md3_design::color::Argb,
    /// Color of operators.
    pub operator: md3_design::color::Argb,
    /// Color of attributes.
    pub attribute: md3_design::color::Argb,
    /// Color of tags.
    pub tag: md3_design::color::Argb,
    /// Color of properties.
    pub property: md3_design::color::Argb,
    /// Color of headings (Markdown).
    pub heading: md3_design::color::Argb,
    /// Color of links.
    pub link: md3_design::color::Argb,
    /// Color of invalid stretches.
    pub invalid: md3_design::color::Argb,
}

impl SyntaxPalette {
    /// Default palette: MD3 accent roles (primary, secondary,
    /// tertiary, error) and the surface variants.
    pub fn from_scheme(s: &md3_design::color::DynamicScheme) -> Self {
        Self {
            text: s.on_surface,
            keyword: s.primary,
            type_name: s.tertiary,
            function: s.secondary,
            string: s.on_tertiary_container,
            number: s.error,
            comment: s.on_surface_variant,
            operator: s.on_surface_variant,
            attribute: s.on_primary_container,
            tag: s.primary,
            property: s.secondary,
            heading: s.primary,
            link: s.tertiary,
            invalid: s.error,
        }
    }
    /// Color of a category.
    pub fn color(&self, kind: TokenKind) -> md3_design::color::Argb {
        match kind {
            TokenKind::Keyword => self.keyword,
            TokenKind::Type => self.type_name,
            TokenKind::Function => self.function,
            TokenKind::String | TokenKind::Code => self.string,
            TokenKind::Number | TokenKind::Constant | TokenKind::Escape => self.number,
            TokenKind::Comment => self.comment,
            TokenKind::Operator | TokenKind::Punctuation => self.operator,
            TokenKind::Attribute => self.attribute,
            TokenKind::Tag => self.tag,
            TokenKind::Property => self.property,
            TokenKind::Heading | TokenKind::Strong => self.heading,
            TokenKind::Link | TokenKind::Emphasis => self.link,
            TokenKind::Invalid => self.invalid,
            TokenKind::Text => self.text,
        }
    }
}

/// Utility for writing tokenizers: a byte cursor over the line.
#[derive(Debug)]
pub struct LineScanner<'a> {
    line: &'a str,
    pos: usize,
}

impl<'a> LineScanner<'a> {
    /// Creates a cursor positioned at the start of the line `line`.
    pub fn new(line: &'a str) -> Self {
        Self { line, pos: 0 }
    }
    /// Current position of the cursor, in bytes.
    pub fn pos(&self) -> usize {
        self.pos
    }
    /// The whole line being analyzed.
    pub fn line(&self) -> &'a str {
        self.line
    }
    /// Whether the cursor reached the end of the line.
    pub fn at_end(&self) -> bool {
        self.pos >= self.line.len()
    }
    /// Rest of the line from the cursor.
    pub fn rest(&self) -> &'a str {
        self.line.get(self.pos..).unwrap_or("")
    }
    /// Next character without advancing the cursor.
    pub fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }
    /// The `n`-th character ahead (0 = `peek`).
    pub fn peek_nth(&self, n: usize) -> Option<char> {
        self.rest().chars().nth(n)
    }
    /// Whether the rest of the line starts with `s`.
    pub fn starts_with(&self, s: &str) -> bool {
        self.rest().starts_with(s)
    }
    /// Same as `starts_with`, ignoring ASCII case.
    pub fn starts_with_ignore_case(&self, s: &str) -> bool {
        self.rest()
            .get(..s.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(s))
    }
    /// Advances one character.
    pub fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }
    /// Advances over `s` if the line continues with it.
    pub fn eat(&mut self, s: &str) -> bool {
        if self.starts_with(s) {
            self.pos += s.len();
            true
        } else {
            false
        }
    }
    /// Advances past the first `end` on the line; returns `true` if it was
    /// found. Without a match the cursor ends at the end of the line.
    #[inline]
    pub fn skip_past(&mut self, end: &str) -> bool {
        while !self.at_end() {
            if self.eat(end) {
                return true;
            }
            self.bump();
        }
        false
    }
    /// Advances over the first entry of `options` that the line starts with,
    /// and returns it. Callers list longer entries first (`<<=` before `<`).
    #[inline]
    pub fn eat_first_of(&mut self, options: &[&'static str]) -> Option<&'static str> {
        let op = options.iter().copied().find(|op| self.starts_with(op))?;
        self.pos += op.len();
        Some(op)
    }
    /// Advances while `pred` holds; returns how many bytes it moved.
    pub fn eat_while(&mut self, mut pred: impl FnMut(char) -> bool) -> usize {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if !pred(c) {
                break;
            }
            self.pos += c.len_utf8();
        }
        self.pos - start
    }
    /// Goes to the end of the line.
    pub fn skip_to_end(&mut self) {
        self.pos = self.line.len();
    }
    /// Identifier (`[A-Za-z_][A-Za-z0-9_]*`, Unicode letters included).
    pub fn eat_ident(&mut self) -> Option<&'a str> {
        let start = self.pos;
        match self.peek() {
            Some(c) if is_ident_start(c) => {}
            _ => return None,
        }
        self.eat_while(is_ident_continue);
        self.line.get(start..self.pos)
    }
    /// Number: decimal, `0x`/`0b`/`0o`, fraction, exponent and `_` separator.
    pub fn eat_number(&mut self) -> bool {
        let start = self.pos;
        if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
            return false;
        }
        if self.starts_with("0x") || self.starts_with("0X") {
            self.pos += 2;
            self.eat_while(|c| c.is_ascii_hexdigit() || c == '_');
        } else if self.starts_with("0b") || self.starts_with("0o") {
            self.pos += 2;
            self.eat_while(|c| c.is_ascii_digit() || c == '_');
        } else {
            self.eat_while(|c| c.is_ascii_digit() || c == '_');
            if self.peek() == Some('.') && self.peek_nth(1).is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
                self.eat_while(|c| c.is_ascii_digit() || c == '_');
            }
            if matches!(self.peek(), Some('e' | 'E')) {
                let save = self.pos;
                self.pos += 1;
                if matches!(self.peek(), Some('+' | '-')) {
                    self.pos += 1;
                }
                if self.eat_while(|c| c.is_ascii_digit()) == 0 {
                    self.pos = save;
                }
            }
        }
        self.pos > start
    }
    /// A number followed by an identifier-like suffix (`10u8`, `1.5f32`,
    /// `0x1F_i64`). The caller has checked that the cursor is on a digit.
    #[inline]
    pub fn eat_number_with_suffix(&mut self) {
        self.eat_number();
        self.eat_ident();
    }
    /// Line comment: goes to the end of the line and emits one `Comment` token
    /// that starts at `start` (the caller's token start, before the marker).
    #[inline]
    pub fn eat_line_comment(&mut self, start: usize, out: &mut Vec<Token>) {
        self.skip_to_end();
        push_token(out, start, self.pos(), TokenKind::Comment);
    }
    /// String body up to `quote` (the cursor already passed the opening quote),
    /// emitting `\x` escapes as [`TokenKind::Escape`] when `escapes`.
    /// Returns `true` if the string closed on this line.
    pub fn eat_string_body(&mut self, quote: &str, escapes: bool, out: &mut Vec<Token>) -> bool {
        let mut seg = self.pos;
        while !self.at_end() {
            if self.starts_with(quote) {
                self.pos += quote.len();
                push_token(out, seg, self.pos, TokenKind::String);
                return true;
            }
            if escapes && self.peek() == Some('\\') {
                push_token(out, seg, self.pos, TokenKind::String);
                let esc = self.pos;
                self.pos += 1;
                self.bump();
                push_token(out, esc, self.pos, TokenKind::Escape);
                seg = self.pos;
                continue;
            }
            self.bump();
        }
        push_token(out, seg, self.pos, TokenKind::String);
        false
    }
}

/// Text of the quote that opens a string: `"` for a double quote, `'` for any
/// other character (callers pass only `"` or `'`).
#[inline]
pub(crate) fn quote_text(c: char) -> &'static str {
    if c == '"' {
        "\""
    } else {
        "'"
    }
}

/// Kind of a one-character punctuation or operator shared by the C-family and
/// JavaScript highlighters; `None` for any other character.
#[inline]
pub(crate) fn punct_kind(c: char) -> Option<TokenKind> {
    match c {
        '(' | ')' | '[' | ']' | '{' | '}' | ';' | ',' | '.' => Some(TokenKind::Punctuation),
        '+' | '-' | '*' | '/' | '%' | '=' | '<' | '>' | '!' | '&' | '|' | '^' | '~' | '?' | ':' => {
            Some(TokenKind::Operator)
        }
        _ => None,
    }
}

/// Whether `c` may start an identifier.
pub fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

/// Whether `c` may continue an identifier.
pub fn is_ident_continue(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// Appends a token (ignores empty ones; merges with the previous one of the same
/// category when contiguous).
pub fn push_token(out: &mut Vec<Token>, start: usize, end: usize, kind: TokenKind) {
    if end <= start {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.kind == kind && last.end == start {
            last.end = end;
            return;
        }
    }
    out.push(Token::new(start, end, kind));
}

/// Tokenizes a whole text at once (tests and exports).
pub fn tokenize_all(highlighter: &dyn Highlighter, text: &str) -> Vec<Vec<Token>> {
    let mut state = highlighter.initial_state();
    text.split('\n')
        .map(|line| {
            let mut out = Vec::new();
            state = highlighter.tokenize_line(line, state, &mut out);
            sanitize(line, &mut out);
            out
        })
        .collect()
}

/// Removes tokens that break the contract (out of order, outside the line, off
/// a character boundary).
fn sanitize(line: &str, tokens: &mut Vec<Token>) {
    let mut cursor = 0;
    tokens.retain(|t| {
        let ok = t.start >= cursor
            && t.end > t.start
            && t.end <= line.len()
            && line.is_char_boundary(t.start)
            && line.is_char_boundary(t.end);
        if ok {
            cursor = t.end;
        }
        ok
    });
}

fn line_hash(line: &str) -> u64 {
    // FNV-1a 64 with the length mixed in.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ line.len() as u64;
    for b in line.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // Bit 0 is kept clear: `Entry` uses it as the dirty flag.
    h & !1
}

/// One cached line. The line hash and the "dirty" flag share one word (bit 0
/// is the flag), which keeps the entry at 48 bytes with two line states.
#[derive(Debug, Clone)]
struct Entry {
    /// Line hash with bit 0 cleared, or-ed with the dirty flag in bit 0.
    key: u64,
    start: LineState,
    end: LineState,
    tokens: Vec<Token>,
}

impl Entry {
    fn new(line: &str) -> Self {
        Self {
            key: line_hash(line) | 1,
            start: LineState::default(),
            end: LineState::default(),
            tokens: Vec::new(),
        }
    }

    fn dirty(&self) -> bool {
        self.key & 1 != 0
    }

    fn set_dirty(&mut self, dirty: bool) {
        self.key = (self.key & !1) | u64::from(dirty);
    }

    /// Whether the line hash `h` (see [`line_hash`]) is this entry's.
    fn matches(&self, h: u64) -> bool {
        self.key & !1 == h
    }

    /// Replaces the line hash, keeping the dirty flag.
    fn set_hash(&mut self, h: u64) {
        self.key = h | (self.key & 1);
    }
}

/// Incremental per-line token cache (see the module).
#[derive(Debug, Clone, Default)]
pub struct SyntaxCache {
    entries: Vec<Entry>,
    /// Lines before this index are consistent.
    first_dirty: usize,
    /// Lines marked dirty (new content or uncertain start state).
    dirty_count: usize,
    /// Last line whose start state may have changed without being dirty
    /// (the first line kept after a replaced stretch).
    check_until: Option<usize>,
    tokenized: u64,
}

impl SyntaxCache {
    /// Creates an empty token set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of known lines.
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    /// Whether there are no tokens.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Total lines tokenized since creation (cost metric).
    pub fn tokenized_lines(&self) -> u64 {
        self.tokenized
    }

    /// Forgets everything (language change).
    pub fn invalidate_all(&mut self) {
        self.entries.clear();
        self.first_dirty = 0;
        self.dirty_count = 0;
        self.check_until = None;
    }

    fn mark_dirty(&mut self, index: usize) {
        if let Some(e) = self.entries.get_mut(index) {
            if !e.dirty() {
                e.set_dirty(true);
                self.dirty_count += 1;
            }
            self.first_dirty = self.first_dirty.min(index);
        }
    }

    /// Aligns the cache with `lines` by common prefix/suffix (hash of each
    /// line): only the middle lines, which changed, become dirty.
    pub fn sync<S: AsRef<str>>(&mut self, lines: &[S]) {
        let (n, m) = (lines.len(), self.entries.len());
        let mut p = 0;
        while p < n
            && p < m
            && lines
                .get(p)
                .zip(self.entries.get(p))
                .is_some_and(|(l, e)| e.matches(line_hash(l.as_ref())))
        {
            p += 1;
        }
        if p == n && p == m {
            return;
        }
        let mut s = 0;
        while s < n - p
            && s < m - p
            && lines
                .get(n - 1 - s)
                .zip(self.entries.get(m - 1 - s))
                .is_some_and(|(l, e)| e.matches(line_hash(l.as_ref())))
        {
            s += 1;
        }
        // Middle part: a one-step greedy diff (reuses equal lines across
        // several small edits made without a `sync` in between).
        let old: Vec<Entry> = self.entries.drain(p..m - s).collect();
        let new_hashes: Vec<u64> = lines
            .get(p..n - s)
            .unwrap_or(&[])
            .iter()
            .map(|l| line_hash(l.as_ref()))
            .collect();
        let mut middle = Vec::with_capacity(new_hashes.len());
        let (mut i, mut j) = (0, 0);
        let mut old_iter: Vec<Option<Entry>> = old.into_iter().map(Some).collect();
        let mut removed_dirty = 0;
        let mut added_dirty = 0;
        while let Some(&h) = new_hashes.get(j) {
            let Some(line) = lines.get(p + j) else {
                break;
            };
            let same = |k: usize, h: u64| {
                old_iter
                    .get(k)
                    .and_then(Option::as_ref)
                    .is_some_and(|e| e.matches(h))
            };
            if same(i, h) {
                if let Some(e) = old_iter.get_mut(i).and_then(|slot| slot.take()) {
                    middle.push(e);
                }
                i += 1;
                j += 1;
            } else if same(i + 1, h) {
                if old_iter
                    .get_mut(i)
                    .and_then(|slot| slot.take())
                    .is_some_and(|e| e.dirty())
                {
                    removed_dirty += 1;
                }
                i += 1;
            } else {
                let mut entry = Entry::new(line.as_ref());
                entry.set_hash(h);
                middle.push(entry);
                added_dirty += 1;
                if i < old_iter.len() && !same(i, new_hashes.get(j + 1).copied().unwrap_or(0)) {
                    if old_iter
                        .get_mut(i)
                        .and_then(|slot| slot.take())
                        .is_some_and(|e| e.dirty())
                    {
                        removed_dirty += 1;
                    }
                    i += 1;
                }
                j += 1;
            }
        }
        removed_dirty += old_iter.iter().flatten().filter(|e| e.dirty()).count();
        self.entries.splice(p..p, middle);
        self.dirty_count = self.dirty_count + added_dirty - removed_dirty;
        self.first_dirty = self.first_dirty.min(p);
        // The first line kept after the replaced part may start in a different
        // state now: `ensure` does not stop before it checks that line.
        let boundary = n - s;
        let shifted = self.check_until.map(|c| {
            if c >= m - s {
                c + n - m
            } else if c >= p {
                boundary
            } else {
                c
            }
        });
        self.check_until = Some(shifted.map_or(boundary, |c| c.max(boundary)));
    }

    /// Applies a known line change: lines `start..old_end` of the cached
    /// document became `lines[start..new_end]`. Same result as [`Self::sync`]
    /// without hashing every line (only the new lines are hashed). An
    /// inconsistent change (bounds or lengths that do not match the cache)
    /// falls back to [`Self::sync`].
    pub fn apply_change<S: AsRef<str>>(
        &mut self,
        lines: &[S],
        start: usize,
        old_end: usize,
        new_end: usize,
    ) {
        let m = self.entries.len();
        let coherent = start <= old_end
            && start <= new_end
            && old_end <= m
            && new_end <= lines.len()
            && lines.len() + old_end == m + new_end;
        let Some(fresh) = lines.get(start..new_end).filter(|_| coherent) else {
            self.sync(lines);
            return;
        };
        let removed_dirty = self
            .entries
            .get(start..old_end)
            .map_or(0, |old| old.iter().filter(|e| e.dirty()).count());
        self.entries
            .splice(start..old_end, fresh.iter().map(|l| Entry::new(l.as_ref())));
        self.dirty_count = self.dirty_count + fresh.len() - removed_dirty;
        self.first_dirty = self.first_dirty.min(start);
        // Same as `sync`: the first line kept after the replaced part may
        // start in a different state.
        let boundary = new_end;
        let shifted = self.check_until.map(|c| {
            if c >= old_end {
                c + new_end - old_end
            } else if c >= start {
                boundary
            } else {
                c
            }
        });
        self.check_until = Some(shifted.map_or(boundary, |c| c.max(boundary)));
    }

    /// Ensures consistent tokens for lines `0..upto`, re-tokenizing only
    /// from the first dirty line until the state converges.
    pub fn ensure<S: AsRef<str>>(&mut self, lines: &[S], upto: usize, hl: &dyn Highlighter) {
        let upto = upto.min(self.entries.len()).min(lines.len());
        let mut i = self.first_dirty;
        if i >= upto {
            return;
        }
        let mut state = match i.checked_sub(1).and_then(|prev| self.entries.get(prev)) {
            Some(prev) => prev.end,
            None => hl.initial_state(),
        };
        while i < upto {
            let (Some(entry), Some(src)) = (self.entries.get_mut(i), lines.get(i)) else {
                break;
            };
            if entry.dirty() || entry.start != state {
                if entry.dirty() {
                    entry.set_dirty(false);
                    self.dirty_count -= 1;
                }
                let line = src.as_ref();
                entry.tokens.clear();
                entry.start = state;
                entry.end = hl.tokenize_line(line, state, &mut entry.tokens);
                sanitize(line, &mut entry.tokens);
                self.tokenized += 1;
            } else if self.dirty_count == 0 && self.check_until.is_none_or(|c| i >= c) {
                // It converged and no other line is dirty: everything is consistent.
                self.first_dirty = self.entries.len();
                self.check_until = None;
                return;
            }
            state = entry.end;
            i += 1;
        }
        self.first_dirty = i;
        if self.entries.get(i).is_some_and(|e| e.start != state) {
            self.mark_dirty(i);
            self.first_dirty = i;
        }
    }

    /// Synchronizes and ensures lines `0..upto` (shortcut for `sync` + `ensure`).
    pub fn highlight<S: AsRef<str>>(&mut self, lines: &[S], upto: usize, hl: &dyn Highlighter) {
        self.sync(lines);
        self.ensure(lines, upto, hl);
    }

    /// Tokens of the line (empty if not yet tokenized or outside the cache).
    pub fn tokens(&self, line: usize) -> &[Token] {
        self.entries
            .get(line)
            .filter(|e| !e.dirty())
            .map_or(&[], |e| e.tokens.as_slice())
    }
}

/// Segments `(byte range, category)` that cover the whole line,
/// filling gaps with [`TokenKind::Text`].
pub fn segments(line: &str, tokens: &[Token]) -> Vec<(std::ops::Range<usize>, TokenKind)> {
    let mut out = Vec::with_capacity(tokens.len() * 2 + 1);
    let mut cursor = 0;
    for t in tokens {
        if t.start < cursor || t.end > line.len() {
            continue;
        }
        if t.start > cursor {
            out.push((cursor..t.start, TokenKind::Text));
        }
        out.push((t.start..t.end, t.kind));
        cursor = t.end;
    }
    if cursor < line.len() {
        out.push((cursor..line.len(), TokenKind::Text));
    }
    out
}

/// Whether the line has right-to-left script characters (Hebrew,
/// Arabic...). The editor draws such lines whole in a single color, so as not to
/// break the bidi order of the text engine.
pub fn has_rtl(line: &str) -> bool {
    line.chars().any(|c| {
        matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// `/*` opens and `*/` closes a block; state 1 means "inside the block".
    #[derive(Default)]
    struct Block(AtomicUsize);
    impl Highlighter for Block {
        fn name(&self) -> &str {
            "block"
        }
        fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
            self.0.fetch_add(1, Ordering::Relaxed);
            let mut inside = state.top() == 1;
            let mut s = LineScanner::new(line);
            let mut seg = 0;
            while !s.at_end() {
                if !inside && s.starts_with("/*") {
                    seg = s.pos();
                    s.eat("/*");
                    inside = true;
                } else if inside && s.eat("*/") {
                    push_token(out, seg, s.pos(), TokenKind::Comment);
                    inside = false;
                } else {
                    s.bump();
                }
            }
            if inside {
                push_token(out, seg, s.pos(), TokenKind::Comment);
            }
            LineState::from_frame(u32::from(inside))
        }
    }

    #[test]
    fn line_state_is_small_copy_and_canonical() {
        assert_eq!(std::mem::size_of::<LineState>(), 8);
        assert!(std::mem::size_of::<Entry>() <= 48);
        assert_eq!(LineState::from_frame(0), LineState::default());
        assert!(LineState::default().is_initial());
        assert_eq!(LineState::default().top(), 0);
        let mut a = LineState::default();
        assert!(a.push(0));
        assert_eq!(a, LineState::default());
        assert!(a.push(7));
        assert_eq!(a, LineState::from_frame(7));
        // Push then pop returns to an equal state (canonical zero slots).
        let before = a;
        assert!(a.push(2));
        assert!(a.push(3));
        assert_eq!((a.top(), a.depth()), (3, 3));
        assert_eq!(a.pop(), Some(3));
        assert_eq!(a.pop(), Some(2));
        assert_eq!(a, before);
        assert_eq!(a.pop(), Some(7));
        assert_eq!(a.pop(), None);
        assert_eq!(a, LineState::default());
        a.set_top(9);
        assert_eq!(a, LineState::from_frame(9));
        a.set_top(0);
        assert!(a.is_initial());
    }

    #[test]
    fn full_line_state_refuses_push_without_panicking() {
        let mut s = LineState::default();
        for i in 1..=LINE_STATE_DEPTH {
            assert!(s.push(u32::try_from(i).unwrap_or(1)));
        }
        let full = s;
        assert_eq!(s.depth(), LINE_STATE_DEPTH);
        assert!(!s.push(99));
        assert_eq!(s, full, "a refused push leaves the state unchanged");
        // Draining returns every frame in order.
        for i in (1..=LINE_STATE_DEPTH).rev() {
            assert_eq!(s.pop(), u32::try_from(i).ok());
        }
        assert_eq!(s.pop(), None);
        // A top frame above 255 cannot be buried: the push is refused.
        let mut big = LineState::from_frame(256);
        assert!(!big.push(1));
        assert_eq!(big, LineState::from_frame(256));
        let mut ok = LineState::from_frame(255);
        assert!(ok.push(1));
        assert_eq!(ok.pop(), Some(1));
        assert_eq!(ok.top(), 255);
    }

    #[test]
    fn deep_js_nesting_degrades_without_panicking() {
        let hl = Language::JavaScript.highlighter();
        let text = "`${`${`${`${`${`${`${`${`${`${ 1 }`}`}`}`}`}`}`}`}`}`}`\nlet a = 1;";
        let lines = tokenize_all(hl, text);
        assert_eq!(lines.len(), 2);
        let (mut deep, mut braces) = (String::new(), String::new());
        for _ in 0..40 {
            deep.push_str("`${");
            braces.push('{');
        }
        let lines = tokenize_all(hl, &format!("{deep}\n{braces}\nlet a = 1;\n`"));
        assert_eq!(lines.len(), 4);
    }

    fn doc(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("let x{i} = {i};")).collect()
    }

    #[test]
    fn typing_retokenizes_only_the_edited_line() {
        let hl = Block::default();
        let mut lines = doc(10_000);
        let mut cache = SyntaxCache::new();
        cache.highlight(&lines, lines.len(), &hl);
        assert_eq!(cache.tokenized_lines(), 10_000);
        lines[5_000].push('x');
        cache.highlight(&lines, lines.len(), &hl);
        assert_eq!(cache.tokenized_lines(), 10_001);
    }

    #[test]
    fn opening_a_block_propagates_until_closed() {
        let hl = Block::default();
        let mut lines = doc(100);
        let mut cache = SyntaxCache::new();
        cache.highlight(&lines, 100, &hl);
        lines[10] = "/* open".into();
        lines[20] = "close */".into();
        cache.highlight(&lines, 100, &hl);
        // 10..=20 re-tokenized (11 lines), plus 20 was also edited; 21 converges.
        assert_eq!(cache.tokenized_lines(), 100 + 11);
        assert_eq!(cache.tokens(15)[0].kind, TokenKind::Comment);
        assert!(cache.tokens(21).is_empty());
    }

    #[test]
    fn inserting_and_removing_lines_keeps_suffix() {
        let hl = Block::default();
        let mut lines = doc(1_000);
        let mut cache = SyntaxCache::new();
        cache.highlight(&lines, 1_000, &hl);
        lines.insert(500, "new".into());
        cache.highlight(&lines, lines.len(), &hl);
        assert_eq!(cache.tokenized_lines(), 1_001);
        lines.remove(500);
        lines.remove(10);
        cache.highlight(&lines, lines.len(), &hl);
        assert_eq!(cache.tokenized_lines(), 1_001);
        assert_eq!(cache.len(), 999);
    }

    #[test]
    fn lazy_ensure_only_tokenizes_visible_prefix() {
        let hl = Block::default();
        let lines = doc(10_000);
        let mut cache = SyntaxCache::new();
        cache.highlight(&lines, 40, &hl);
        assert_eq!(cache.tokenized_lines(), 40);
        cache.highlight(&lines, 80, &hl);
        assert_eq!(cache.tokenized_lines(), 80);
    }

    #[test]
    fn bad_tokens_are_dropped_not_panicking() {
        struct Bad;
        impl Highlighter for Bad {
            fn name(&self) -> &str {
                "bad"
            }
            fn tokenize_line(&self, _: &str, s: LineState, out: &mut Vec<Token>) -> LineState {
                out.push(Token::new(0, 999, TokenKind::Keyword));
                out.push(Token::new(1, 2, TokenKind::Keyword));
                s
            }
        }
        let mut cache = SyntaxCache::new();
        cache.highlight(&["é"], 1, &Bad);
        assert!(cache.tokens(0).is_empty());
    }

    #[test]
    fn segments_cover_the_line() {
        let segs = segments("ab cd", &[Token::new(3, 5, TokenKind::Keyword)]);
        assert_eq!(
            segs,
            vec![(0..3, TokenKind::Text), (3..5, TokenKind::Keyword)]
        );
    }

    /// Every built-in language (the rows of the table, without `Custom`).
    fn all_languages() -> Vec<Language> {
        Language::table_rows()
            .into_iter()
            .map(|(lang, _, _, _)| lang)
            .collect()
    }

    /// Names, aliases and extensions each resolve to their own row, and no
    /// key is written in two rows (the table is the only list).
    #[test]
    fn language_table_keys_resolve_to_their_row_and_do_not_repeat() {
        let rows = Language::table_rows();
        let mut names = std::collections::BTreeSet::new();
        let mut exts = std::collections::BTreeSet::new();
        for (lang, name, aliases, extensions) in &rows {
            for key in std::iter::once(*name).chain(aliases.iter().copied()) {
                assert!(names.insert(key), "name or alias {key:?} is in two rows");
                assert_eq!(Language::from_name(key), Some(lang.clone()), "{key:?}");
            }
            for ext in extensions.iter().copied() {
                assert!(exts.insert(ext), "extension {ext:?} is in two rows");
                assert_eq!(Language::from_extension(ext), lang.clone(), "{ext:?}");
            }
        }
    }

    /// Every prefix and suffix of hostile lines, in every language: no panic,
    /// no endless loop, tokens inside the contract.
    #[test]
    fn every_language_survives_hostile_input() {
        let corpus = [
            r##"/* "a\" 'b' `c${d}` r#"x"# """ ''' <!-- --> */ // # -- é 👩‍💻 ש"##,
            "<a href='x' b=\"y\">&amp; </a> @media { .c:hover { color: #fff !important; } }",
            "[[t]] k = 1979-05-27T07:32:00Z 0x1F 1e-3 10n ```rs **b** _i_ [l](u)",
            "\\ \\\\ ' \" ` \u{0} \t } ] ) { [ ( ;:,.=+-*/%<>!&|^~?",
        ];
        for lang in all_languages() {
            let hl = lang.highlighter();
            for line in corpus {
                for (i, _) in line.char_indices() {
                    for piece in [&line[i..], &line[..i]] {
                        let mut state = hl.initial_state();
                        for _ in 0..3 {
                            let mut out = Vec::new();
                            state = hl.tokenize_line(piece, state, &mut out);
                            let mut kept = out.clone();
                            sanitize(piece, &mut kept);
                            assert_eq!(kept.len(), out.len(), "{lang:?} {piece:?}");
                        }
                    }
                }
            }
        }
    }

    /// The incremental cache equals a full re-tokenization after edits.
    #[test]
    fn incremental_equals_full_for_all_languages() {
        let text = "fn a() { /* x\n y */ let s = \"q\n w\"; }\n\"\"\"py\nend\"\"\"\n<!-- c\n--> ```\ncode\n```\n'''t\n'''";
        for lang in all_languages() {
            let hl = lang.highlighter();
            let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
            let mut cache = SyntaxCache::new();
            cache.highlight(&lines, lines.len(), hl);
            for step in 0..lines.len() * 3 {
                let at = (step * 7) % lines.len();
                match step % 3 {
                    0 => lines[at].insert_str(0, "/*"),
                    1 => lines.insert(at, "\"\"\" */ -->".into()),
                    _ => {
                        lines.remove(at);
                    }
                }
                cache.highlight(&lines, lines.len(), hl);
                let full = tokenize_all(hl, &lines.join("\n"));
                for (i, toks) in full.iter().enumerate() {
                    assert_eq!(
                        cache.tokens(i),
                        toks.as_slice(),
                        "{lang:?} step {step} line {i}"
                    );
                }
            }
        }
    }

    /// Decision 5: `apply_change` (only the replaced stretch, several replacements
    /// together between two `ensure`s, a partial `ensure` at times) gives the same
    /// tokens as re-tokenizing everything from scratch, under random edits.
    #[test]
    fn apply_change_equals_full_retokenization_on_random_edits() {
        use iron_engine_core::text::edit::LineChange;
        let pieces = [
            "/*", "*/", "\"", "'", "\"\"\"", "<!--", "-->", "#", "//", "x", " ", "```", "{",
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        for lang in all_languages() {
            let hl = lang.highlighter();
            let mut lines: Vec<String> = (0..40).map(|i| format!("l{i} = 1")).collect();
            let mut cache = SyntaxCache::new();
            cache.highlight(&lines, lines.len(), hl);
            for step in 0..300 {
                let mut pending: Option<LineChange> = None;
                for _ in 0..=next(3) {
                    let at = next(lines.len());
                    let change = match next(4) {
                        0 => {
                            let piece = pieces[next(pieces.len())];
                            let line = &mut lines[at];
                            let pos = (0..=line.len())
                                .filter(|&b| line.is_char_boundary(b))
                                .nth(next(line.len() + 1))
                                .unwrap_or(0);
                            line.insert_str(pos, piece);
                            LineChange {
                                start: at,
                                old_end: at + 1,
                                new_end: at + 1,
                            }
                        }
                        1 => {
                            let k = 1 + next(3);
                            for j in 0..k {
                                lines.insert(at, pieces[next(pieces.len())].repeat(j + 1));
                            }
                            LineChange {
                                start: at,
                                old_end: at,
                                new_end: at + k,
                            }
                        }
                        2 if lines.len() > 3 => {
                            let end = (at + 1 + next(3)).min(lines.len());
                            lines.drain(at..end);
                            LineChange {
                                start: at,
                                old_end: end,
                                new_end: at,
                            }
                        }
                        _ => {
                            lines[at] = pieces[next(pieces.len())].to_owned();
                            LineChange {
                                start: at,
                                old_end: at + 1,
                                new_end: at + 1,
                            }
                        }
                    };
                    pending = Some(pending.map_or(change, |p| p.then(change)));
                }
                if let Some(c) = pending {
                    cache.apply_change(&lines, c.start, c.old_end, c.new_end);
                }
                let upto = if step % 5 == 0 {
                    next(lines.len())
                } else {
                    lines.len()
                };
                cache.ensure(&lines, upto, hl);
                let full = tokenize_all(hl, &lines.join("\n"));
                for (i, toks) in full.iter().enumerate().take(upto) {
                    assert_eq!(
                        cache.tokens(i),
                        toks.as_slice(),
                        "{lang:?} step {step} line {i}"
                    );
                }
                assert_eq!(cache.len(), lines.len());
            }
        }
    }
}
