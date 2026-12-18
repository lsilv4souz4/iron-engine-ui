//! # iron-text: the text models (rich text and syntax highlighting)
//!
//! Two models without widgets. The rich text lives at the crate root; the
//! incremental syntax highlighter (20 built-in languages, custom
//! highlighters, a theme palette) is the [`syntax`] module.
//!
//! ## Rich text, the model
//!
//! Span model ([`RichText`] → [`Block`] → [`Span`] with [`SpanStyle`]),
//! import/export of an HTML subset ([`RichText::from_html`],
//! [`RichText::to_html`]; own tolerant parser that never executes anything),
//! the CommonMark + GFM parser and exporter ([`RichText::from_markdown`],
//! [`RichText::to_markdown`], [`markdown_to_html`]) and the pure text
//! commands of the Markdown editor toolbar ([`apply_markdown_command`]).
//!
//! Nothing here draws. The widgets (`Md3RichText`, `Md3Markdown`, `Md3MarkdownEditor`) stay in
//! `iron-components-document`, in its `rich_text` module, which re-exports
//! this crate's model; `iron_components::widgets::rich_text` keeps the old
//! path to that module.
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), and `iron-engine-core`
//! (localized alert titles).

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

/// Incremental syntax highlighting, one line at a time: `Highlighter`,
/// `SyntaxCache`, `SyntaxPalette` and the built-in languages.
pub mod syntax;

mod html;
mod html_filter;
mod markdown;
mod markdown_commands;
mod policy;

pub use policy::{ContentPolicy, HtmlMode};

// Serves iron-components: the document editor rebuilds code blocks.
#[doc(hidden)]
pub use markdown::code_block_with_text;
#[doc(hidden)]
pub use markdown::{commonmark_to_html, commonmark_to_html_with_policy};
pub use markdown::{markdown_to_html, markdown_to_html_with_policy};
// Serves iron-components: `Md3Markdown` reuses the previous parse.
#[doc(hidden)]
pub use markdown::{
    to_rich_text_reusing, to_rich_text_reusing_with_policy, update_rich_text_reusing_with_policy,
    ParseMemo,
};
pub use markdown_commands::{apply_markdown_command, MarkdownCommand};

/// Alignment of a table cell (GFM).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CellAlign {
    #[default]
    /// No alignment set.
    None,
    /// Left-aligned.
    Left,
    /// Centered.
    Center,
    /// Right-aligned.
    Right,
}

/// Language of a fenced code block (```` ```rust ````): short name
/// stored inline (up to 23 bytes), so that [`BlockKind`] stays `Copy`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CodeLang {
    len: u8,
    bytes: [u8; 23],
}

impl CodeLang {
    /// Stores `name` (cut to 23 bytes at a character boundary).
    pub fn new(name: &str) -> Self {
        let mut end = name.len().min(23);
        while end > 0 && !name.is_char_boundary(end) {
            end -= 1;
        }
        let mut bytes = [0u8; 23];
        if let (Some(dst), Some(src)) = (bytes.get_mut(..end), name.as_bytes().get(..end)) {
            dst.copy_from_slice(src);
        }
        Self {
            len: end as u8,
            bytes,
        }
    }
    /// Language name as text (empty if none).
    pub fn as_str(&self) -> &str {
        self.bytes
            .get(..usize::from(self.len))
            .and_then(|b| std::str::from_utf8(b).ok())
            .unwrap_or("")
    }
    /// Whether there is no language.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Corresponding highlight language (name or extension).
    pub fn language(&self) -> crate::syntax::Language {
        use crate::syntax::Language;
        let name = self.as_str();
        Language::from_name(name).unwrap_or_else(|| Language::from_extension(name))
    }
}

impl std::fmt::Debug for CodeLang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CodeLang({:?})", self.as_str())
    }
}

/// Color of a span: a theme role (follows theme changes) or a fixed color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ColorRole {
    /// Primary role.
    Primary,
    /// Secondary role.
    Secondary,
    /// Tertiary role.
    Tertiary,
    /// Error role.
    Error,
    /// On-surface role.
    OnSurface,
    /// On-surface-variant role.
    OnSurfaceVariant,
    /// Outline role.
    Outline,
    /// Fixed color (for example coming from `style="color:#c00"`).
    Custom(md3_design::color::Argb),
    /// Color of a syntax-highlight category (theme palette).
    Token(crate::syntax::TokenKind),
}

impl ColorRole {
    /// Color resolved in the scheme.
    pub fn resolve(self, s: &md3_design::color::DynamicScheme) -> md3_design::color::Argb {
        match self {
            Self::Primary => s.primary,
            Self::Secondary => s.secondary,
            Self::Tertiary => s.tertiary,
            Self::Error => s.error,
            Self::OnSurface => s.on_surface,
            Self::OnSurfaceVariant => s.on_surface_variant,
            Self::Outline => s.outline,
            Self::Custom(c) => c,
            Self::Token(kind) => crate::syntax::SyntaxPalette::from_scheme(s).color(kind),
        }
    }
    /// CSS name of the role (`--md-sys-color-<name>`), `None` for `Custom`.
    pub fn css_name(self) -> Option<&'static str> {
        Some(match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
            Self::Tertiary => "tertiary",
            Self::Error => "error",
            Self::OnSurface => "on-surface",
            Self::OnSurfaceVariant => "on-surface-variant",
            Self::Outline => "outline",
            Self::Custom(_) => return None,
            Self::Token(kind) => {
                use crate::syntax::TokenKind as K;
                match kind {
                    K::Keyword | K::Tag | K::Heading | K::Strong => "primary",
                    K::Type | K::Link | K::Emphasis => "tertiary",
                    K::Function | K::Property => "secondary",
                    K::String | K::Code => "on-tertiary-container",
                    K::Number | K::Constant | K::Escape | K::Invalid => "error",
                    K::Comment | K::Operator | K::Punctuation => "on-surface-variant",
                    K::Attribute => "on-primary-container",
                    _ => "on-surface",
                }
            }
        })
    }
    /// Role by CSS name (inverse of [`css_name`](Self::css_name)).
    pub fn from_css_name(name: &str) -> Option<Self> {
        Some(match name {
            "primary" => Self::Primary,
            "secondary" => Self::Secondary,
            "tertiary" => Self::Tertiary,
            "error" => Self::Error,
            "on-surface" => Self::OnSurface,
            "on-surface-variant" => Self::OnSurfaceVariant,
            "outline" => Self::Outline,
            _ => return None,
        })
    }
}

/// Style of a span.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct SpanStyle {
    /// Font weight (100..=900); `0` uses the block's weight.
    pub weight: u16,
    /// Italic.
    pub italic: bool,
    /// Underline.
    pub underline: bool,
    /// Strikethrough.
    pub strike: bool,
    /// Text color, or `None` for the default color.
    pub color: Option<ColorRole>,
    /// Inline code (tonal background).
    pub code: bool,
    /// Link destination; the text becomes a focusable link.
    pub link: Option<String>,
    /// Raw span: Markdown or HTML that the model does not represent (HTML
    /// embedded such as `<sub>`, comments, footnote reference
    /// `[^1]`). It appears as the source text and comes out in Markdown as is,
    /// without escapes. Text typed next to it does not inherit this mark.
    pub raw: bool,
}

impl SpanStyle {
    /// `true` when the effective weight is bold (≥ 600).
    pub fn is_bold(&self) -> bool {
        self.weight >= 600
    }
}

/// Span of text with a style.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Span {
    /// Span text.
    pub text: String,
    /// Span style.
    pub style: SpanStyle,
}

impl Span {
    /// Span without style.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: SpanStyle::default(),
        }
    }
    /// Applies bold (weight 700).
    pub fn bold(mut self) -> Self {
        self.style.weight = 700;
        self
    }
    /// Sets the font weight (limited to 1000).
    pub fn weight(mut self, weight: u16) -> Self {
        self.style.weight = weight.min(1000);
        self
    }
    /// Applies italic.
    pub fn italic(mut self) -> Self {
        self.style.italic = true;
        self
    }
    /// Applies underline.
    pub fn underline(mut self) -> Self {
        self.style.underline = true;
        self
    }
    /// Applies strikethrough.
    pub fn strike(mut self) -> Self {
        self.style.strike = true;
        self
    }
    /// Applies the role color `color`.
    pub fn color(mut self, color: ColorRole) -> Self {
        self.style.color = Some(color);
        self
    }
    /// Marks the span as inline code.
    pub fn code(mut self) -> Self {
        self.style.code = true;
        self
    }
    /// Makes the span a link to `href`.
    pub fn link(mut self, href: impl Into<String>) -> Self {
        self.style.link = Some(href.into());
        self
    }
}

impl From<&str> for Span {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl From<String> for Span {
    fn from(text: String) -> Self {
        Self::new(text)
    }
}

/// Kind of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum BlockKind {
    #[default]
    /// Plain paragraph (default).
    Paragraph,
    /// Heading of level 1..=6.
    Heading(u8),
    /// List item; `ordered` numbers it (`number` is the displayed number).
    ListItem {
        /// Whether the list is numbered.
        ordered: bool,
        /// Displayed number, when numbered.
        number: u32,
    },
    /// Quote.
    Quote,
    /// Preformatted code block (spaces preserved).
    CodeBlock,
    /// Fenced code block with language (spans already highlighted).
    FencedCode(CodeLang),
    /// Horizontal rule (thematic break).
    Rule,
    /// Block image: the span text is the alternative text and the `link`
    /// of the first span is the image source.
    Image,
    /// Task list item (GFM `- [x]`).
    TaskItem {
        /// Whether the task is checked.
        checked: bool,
    },
    /// Table cell (GFM). Consecutive cells form the table; column
    /// 0 starts a new row.
    TableCell {
        /// Column index, starting from zero.
        column: u16,
        /// Whether the cell is a header cell.
        header: bool,
        /// Column alignment.
        align: CellAlign,
    },
    /// GitHub alert (`> [!NOTE]`, `[!TIP]`, `[!IMPORTANT]`,
    /// `[!WARNING]`, `[!CAUTION]`). One block per alert: the spans are the
    /// whole body (paragraphs separated by line breaks; lists and
    /// code inside the alert become text lines). The title comes from
    /// [`MarkdownAlert::title`], in the interface language.
    Alert(MarkdownAlert),
    /// Markdown block that the model does not represent, stored as the
    /// source text: front matter (`---` at the start of the document),
    /// footnote definitions (`[^1]: …`) and link definitions (`[x]: url`), block
    /// HTML and comments (`<!-- … -->`). It appears as source text,
    /// is not edited as rich text (protected in `Md3DocumentEditor` of
    /// `iron-components`) and comes out in Markdown byte for byte.
    Raw,
}

/// Kind of a GitHub alert in Markdown. Colors come only from theme
/// roles ([`MarkdownAlert::color_role`]); the kind is also conveyed by the icon,
/// the title and the accessible name, because screen readers do not read color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MarkdownAlert {
    /// `[!NOTE]`: useful information that the reader should notice.
    Note,
    /// `[!TIP]`: advice for doing something better.
    Tip,
    /// `[!IMPORTANT]`: essential information.
    Important,
    /// `[!WARNING]`: immediate attention to avoid problems.
    Warning,
    /// `[!CAUTION]`: risk or negative consequence of an action.
    Caution,
}

impl MarkdownAlert {
    /// All kinds, in declaration order.
    pub const ALL: [MarkdownAlert; 5] = [
        Self::Note,
        Self::Tip,
        Self::Important,
        Self::Warning,
        Self::Caution,
    ];

    /// Markdown marker, in uppercase (`"NOTE"` for `[!NOTE]`).
    pub fn marker(self) -> &'static str {
        match self {
            Self::Note => "NOTE",
            Self::Tip => "TIP",
            Self::Important => "IMPORTANT",
            Self::Warning => "WARNING",
            Self::Caution => "CAUTION",
        }
    }

    /// Kind by marker, case-insensitive (`"note"` → `Note`).
    pub fn from_marker(marker: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|k| k.marker().eq_ignore_ascii_case(marker))
    }

    /// Suffix of the GitHub CSS class (`markdown-alert-note`).
    pub fn css_name(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Tip => "tip",
            Self::Important => "important",
            Self::Warning => "warning",
            Self::Caution => "caution",
        }
    }

    /// Title of the alert in the language of `strings`.
    pub fn title(self, strings: &iron_engine_core::locale::UiStrings) -> &'static str {
        match self {
            Self::Note => strings.md_alert_note,
            Self::Tip => strings.md_alert_tip,
            Self::Important => strings.md_alert_important,
            Self::Warning => strings.md_alert_warning,
            Self::Caution => strings.md_alert_caution,
        }
    }

    /// Name of the icon's Material Symbol.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Note => "info",
            Self::Tip => "lightbulb",
            Self::Important => "feedback",
            Self::Warning => "warning",
            Self::Caution => "report",
        }
    }

    /// Theme role of the border, icon and title: `primary` (note),
    /// `tertiary` (tip), `secondary` (important) and `error` (warning and
    /// caution; caution also has the `error_container` background).
    pub fn color_role(self) -> md3_design::ColorRole {
        use md3_design::ColorRole;
        match self {
            Self::Note => ColorRole::Primary,
            Self::Tip => ColorRole::Tertiary,
            Self::Important => ColorRole::Secondary,
            Self::Warning | Self::Caution => ColorRole::Error,
        }
    }

    /// Theme role of the box background: `error_container` for caution,
    /// `surface_container_low` for the others.
    pub fn background_role(self) -> md3_design::ColorRole {
        use md3_design::ColorRole;
        match self {
            Self::Caution => ColorRole::ErrorContainer,
            _ => ColorRole::SurfaceContainerLow,
        }
    }
}

impl BlockKind {
    /// Code block (with or without language).
    pub fn is_code(self) -> bool {
        matches!(self, Self::CodeBlock | Self::FencedCode(_))
    }
    /// Raw block ([`BlockKind::Raw`]), protected from editing as rich
    /// text.
    pub fn is_raw(self) -> bool {
        matches!(self, Self::Raw)
    }
    /// Preformatted text (code or raw block): spaces and line breaks
    /// preserved and its own background.
    // Serves iron-components: layout and paint of code and raw blocks.
    #[doc(hidden)]
    pub fn is_preformatted(self) -> bool {
        self.is_code() || self.is_raw()
    }
}

/// Block: paragraph, heading, list item, quote or code.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Block {
    /// Block kind.
    pub kind: BlockKind,
    /// Text spans of the block, in order.
    pub spans: Vec<Span>,
    /// Nesting depth (lists inside lists, quotes).
    pub depth: u8,
}

impl Block {
    /// Creates a block of kind `kind` with the given spans.
    pub fn new(kind: BlockKind, spans: impl IntoIterator<Item = impl Into<Span>>) -> Self {
        Self {
            kind,
            spans: spans.into_iter().map(Into::into).collect(),
            depth: 0,
        }
    }
    /// Paragraph with the given spans.
    pub fn paragraph(spans: impl IntoIterator<Item = impl Into<Span>>) -> Self {
        Self::new(BlockKind::Paragraph, spans)
    }
    /// Heading of level `level` (limited to 1 to 6).
    pub fn heading(level: u8, spans: impl IntoIterator<Item = impl Into<Span>>) -> Self {
        Self::new(BlockKind::Heading(level.clamp(1, 6)), spans)
    }
    /// Unnumbered list item.
    pub fn bullet(spans: impl IntoIterator<Item = impl Into<Span>>) -> Self {
        Self::new(
            BlockKind::ListItem {
                ordered: false,
                number: 0,
            },
            spans,
        )
    }
    /// Numbered list item with number `number`.
    pub fn numbered(number: u32, spans: impl IntoIterator<Item = impl Into<Span>>) -> Self {
        Self::new(
            BlockKind::ListItem {
                ordered: true,
                number,
            },
            spans,
        )
    }
    /// GitHub alert of kind `kind` with the body `spans`.
    pub fn alert(kind: MarkdownAlert, spans: impl IntoIterator<Item = impl Into<Span>>) -> Self {
        Self::new(BlockKind::Alert(kind), spans)
    }
    /// Quote block.
    pub fn quote(spans: impl IntoIterator<Item = impl Into<Span>>) -> Self {
        Self::new(BlockKind::Quote, spans)
    }
    /// Preformatted code block with `text`.
    pub fn code(text: impl Into<String>) -> Self {
        Self::new(BlockKind::CodeBlock, [Span::new(text).code()])
    }
    /// Fenced code with language, highlighted by the own tokenizers.
    pub fn fenced_code(lang: &str, text: &str) -> Self {
        markdown::code_block(lang, text)
    }
    /// Raw block with the source text `source` (see [`BlockKind::Raw`]).
    pub fn raw(source: impl Into<String>) -> Self {
        let mut span = Span::new(source);
        span.style.raw = true;
        Self::new(BlockKind::Raw, [span])
    }
    /// Horizontal rule.
    pub fn rule() -> Self {
        Self::new(BlockKind::Rule, std::iter::empty::<Span>())
    }
    /// Block image (`src` is resolved by the app; `alt` is the text).
    pub fn image(src: impl Into<String>, alt: impl Into<String>) -> Self {
        Self::new(BlockKind::Image, [Span::new(alt).link(src)])
    }
    /// Task list item.
    pub fn task(checked: bool, spans: impl IntoIterator<Item = impl Into<Span>>) -> Self {
        Self::new(BlockKind::TaskItem { checked }, spans)
    }
    /// Table cell.
    pub fn table_cell(
        column: u16,
        header: bool,
        align: CellAlign,
        spans: impl IntoIterator<Item = impl Into<Span>>,
    ) -> Self {
        Self::new(
            BlockKind::TableCell {
                column,
                header,
                align,
            },
            spans,
        )
    }
    /// Source of a [`BlockKind::Image`] block.
    pub fn image_src(&self) -> Option<&str> {
        match self.kind {
            BlockKind::Image => self.spans.first().and_then(|s| s.style.link.as_deref()),
            _ => None,
        }
    }
    /// Sets the nesting depth.
    pub fn with_depth(mut self, depth: u8) -> Self {
        self.depth = depth;
        self
    }
    /// Plain text of the block (concatenated spans).
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
    /// Length in bytes of the block text.
    pub fn len(&self) -> usize {
        self.spans.iter().map(|s| s.text.len()).sum()
    }
    /// Whether the block has no text.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Position in rich text: block and byte offset in the block's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct RichPos {
    /// Block index.
    pub block: usize,
    /// Byte offset within the block's text.
    pub offset: usize,
}

impl RichPos {
    /// Creates a position in block `block` at offset `offset`.
    pub const fn new(block: usize, offset: usize) -> Self {
        Self { block, offset }
    }
}

/// Rich-text document.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct RichText {
    /// Blocks of the document, in order.
    pub blocks: Vec<Block>,
}

impl RichText {
    /// Creates an empty document.
    pub fn new() -> Self {
        Self::default()
    }
    /// One paragraph per line of `text`, without style.
    pub fn plain(text: &str) -> Self {
        Self {
            blocks: text.split('\n').map(|l| Block::paragraph([l])).collect(),
        }
    }
    /// Creates a document from blocks.
    pub fn from_blocks(blocks: impl IntoIterator<Item = Block>) -> Self {
        Self {
            blocks: blocks.into_iter().collect(),
        }
    }
    /// Appends a block (chainable).
    pub fn with_block(mut self, block: Block) -> Self {
        self.blocks.push(block);
        self
    }
    /// Appends a block at the end of the document.
    pub fn push(&mut self, block: Block) {
        self.blocks.push(block);
    }
    /// Whether the document has no text.
    pub fn is_empty(&self) -> bool {
        self.blocks.iter().all(Block::is_empty)
    }
    /// Plain text: blocks separated by `\n`, without list markers.
    pub fn plain_text(&self) -> String {
        let texts: Vec<String> = self.blocks.iter().map(Block::text).collect();
        texts.join("\n")
    }
    /// End of the document.
    pub fn end(&self) -> RichPos {
        match self.blocks.iter().enumerate().next_back() {
            Some((last, block)) => RichPos::new(last, block.len()),
            None => RichPos::default(),
        }
    }
    /// Links in document order: (block, byte range, destination).
    pub fn links(&self) -> Vec<(usize, std::ops::Range<usize>, String)> {
        self.links_from(0)
    }
    /// The links of [`links`](Self::links) in the blocks from `first` on (a
    /// link never spans two blocks).
    pub fn links_from(&self, first: usize) -> Vec<(usize, std::ops::Range<usize>, String)> {
        self.links_after(first, 0, 0)
    }
    /// The links of [`links_from`](Self::links_from) with block `first`
    /// read from its span `span` on, which starts `offset` bytes into it (no
    /// link may run into that span from the one before it). A paragraph that
    /// grows at the end lists only the links of what it gained.
    #[doc(hidden)]
    pub fn links_after(
        &self,
        first: usize,
        span: usize,
        offset: usize,
    ) -> Vec<(usize, std::ops::Range<usize>, String)> {
        let mut out: Vec<(usize, std::ops::Range<usize>, String)> = Vec::new();
        for (b, block) in self.blocks.iter().enumerate().skip(first) {
            if block.kind == BlockKind::Image {
                continue;
            }
            let (skip, mut at) = if b == first { (span, offset) } else { (0, 0) };
            for span in block.spans.iter().skip(skip) {
                let end = at + span.text.len();
                if let Some(href) = &span.style.link {
                    match out.last_mut() {
                        // Adjacent spans with the same destination form one link.
                        Some((lb, range, h)) if *lb == b && range.end == at && h == href => {
                            range.end = end;
                        }
                        _ => out.push((b, at..end, href.clone())),
                    }
                }
                at = end;
            }
        }
        out
    }
    /// Slice between two positions (in any order), preserving styles
    /// and block kinds.
    pub fn slice(&self, a: RichPos, b: RichPos) -> RichText {
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let mut out = RichText::new();
        for (index, block) in self.blocks.iter().enumerate() {
            if index < start.block || index > end.block {
                continue;
            }
            let from = if index == start.block {
                start.offset
            } else {
                0
            };
            let to = if index == end.block {
                end.offset
            } else {
                block.len()
            };
            let mut spans = Vec::new();
            let mut at = 0;
            for span in &block.spans {
                let (s0, s1) = (at, at + span.text.len());
                at = s1;
                let (lo, hi) = (from.max(s0), to.min(s1));
                if lo < hi {
                    if let Some(text) = span.text.get(lo - s0..hi - s0) {
                        spans.push(Span {
                            text: text.to_owned(),
                            style: span.style.clone(),
                        });
                    }
                }
            }
            out.blocks.push(Block {
                kind: block.kind,
                spans,
                depth: block.depth,
            });
        }
        out
    }
    /// Plain text between two positions.
    pub fn plain_text_between(&self, a: RichPos, b: RichPos) -> String {
        self.slice(a, b).plain_text()
    }
    /// Reads an HTML subset: `p`, `br`, `h1`–`h6`, `b`/`strong`,
    /// `i`/`em`, `u`, `s`/`strike`/`del`, `code`, `pre`, `a href`,
    /// `ul`/`ol`/`li`, `blockquote`, `span style="color:…"`. Unknown
    /// tags become the content's text; `script`, `style` and comments
    /// are discarded; entities are decoded. Never fails or executes
    /// anything. A link whose destination the default [`ContentPolicy`]
    /// refuses (for example `javascript:`) loses its destination.
    pub fn from_html(html: &str) -> RichText {
        html::parse(html)
    }
    /// Like [`RichText::from_html`] with the link rule of `policy`.
    pub fn from_html_with_policy(html: &str, policy: &ContentPolicy) -> RichText {
        html::parse_with(html, policy)
    }
    /// Exports the document as HTML (the same subset as `from_html`). A link
    /// the default [`ContentPolicy`] refuses is written as plain text.
    pub fn to_html(&self) -> String {
        html::export(self)
    }
    /// Like [`RichText::to_html`] with the link rule of `policy`.
    pub fn to_html_with_policy(&self, policy: &ContentPolicy) -> String {
        html::export_with(self, policy)
    }
    /// Reads Markdown (CommonMark with tables, strikethrough and task lists of
    /// GFM). Own parser. Embedded HTML is read by the HTML mode of the default
    /// [`ContentPolicy`] (sanitized: see [`HtmlMode`]). Fenced code with a
    /// known language comes out highlighted ([`ColorRole::Token`]). A link the
    /// default [`ContentPolicy`] refuses becomes plain text.
    pub fn from_markdown(markdown: &str) -> RichText {
        markdown::to_rich_text(markdown)
    }
    /// Like [`RichText::from_markdown`] with the link and HTML rules of `policy`.
    pub fn from_markdown_with_policy(markdown: &str, policy: &ContentPolicy) -> RichText {
        markdown::to_rich_text_with_policy(markdown, policy)
    }
    /// Exports the document as Markdown.
    pub fn to_markdown(&self) -> String {
        markdown::export(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slice_keeps_styles_and_blocks() {
        let doc = RichText::from_blocks([
            Block::heading(1, [Span::new("Title")]),
            Block::paragraph([Span::new("ab"), Span::new("cd").bold()]),
        ]);
        let cut = doc.slice(RichPos::new(0, 2), RichPos::new(1, 3));
        assert_eq!(cut.plain_text(), "tle\nabc");
        assert_eq!(cut.blocks[1].spans[1].style.weight, 700);
        assert_eq!(cut.blocks[0].kind, BlockKind::Heading(1));
    }

    #[test]
    fn contiguous_link_spans_merge() {
        let doc = RichText::from_blocks([Block::paragraph([
            Span::new("a").link("u"),
            Span::new("b").link("u").bold(),
            Span::new(" c"),
        ])]);
        assert_eq!(doc.links(), vec![(0, 0..2, "u".to_owned())]);
    }
}
