//! HTML subset of rich text: own tolerant parser and export.
//!
//! The parser is a single scan over the text: it never fails, never executes
//! anything, ignores `script`/`style`/`head`/`title` and comments, decodes
//! entities and treats unknown tags as transparent (the content is kept).

use super::{
    Block, BlockKind, CellAlign, CodeLang, ColorRole, ContentPolicy, RichText, Span, SpanStyle,
};

// ---------------------------------------------------------------- entidades

fn named_entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "laquo" => '«',
        "raquo" => '»',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "bull" => '•',
        "middot" => '·',
        "deg" => '°',
        "euro" => '€',
        "times" => '×',
        // The Latin-1 names (accents, symbols) come from the sorted table
        // shared with the Markdown reader.
        _ => return crate::markdown::entities::latin1_entity(name),
    })
}

/// Decodes `&name;`, `&#123;` and `&#x1F600;`; whatever is not an entity stays
/// literal.
pub(crate) fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp + 1..];
        // Only the first 11 bytes can hold the name, so the search stops
        // there: a run of `&` does not scan to the end of the text.
        let semi = tail.bytes().take(11).position(|b| b == b';');
        let decoded = semi.and_then(|i| {
            let name = &tail[..i];
            let c = if let Some(num) = name.strip_prefix('#') {
                // Only digits: `parse` would also take a leading `+`.
                let value = match num.strip_prefix(['x', 'X']) {
                    Some(hex) if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
                        u32::from_str_radix(hex, 16).ok()
                    }
                    Some(_) => None,
                    None if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) => {
                        num.parse::<u32>().ok()
                    }
                    None => None,
                }?;
                // Null and surrogates become U+FFFD (as browsers do).
                Some(
                    char::from_u32(value)
                        .filter(|c| *c != '\0')
                        .unwrap_or('\u{fffd}'),
                )
            } else {
                named_entity(name)
            }?;
            Some((c, i))
        });
        match decoded {
            Some((c, i)) => {
                out.push(c);
                rest = &tail[i + 1..];
            }
            None => {
                out.push('&');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn escape_text(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            _ => out.push(c),
        }
    }
}

pub(crate) fn escape_attr(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

// ---------------------------------------------------------------- tokens

#[derive(Debug, PartialEq)]
pub(crate) enum Tok<'a> {
    Text(&'a str),
    Start {
        name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    },
    End(String),
}

/// Byte offset of the first ASCII case-insensitive match of `needle` (lowercase
/// ASCII) in `hay`. The offset is a character boundary because the first byte
/// of the match is ASCII.
fn find_ascii_ci(hay: &str, needle: &str) -> Option<usize> {
    let n = needle.as_bytes();
    let first = *n.first()?;
    let bytes = hay.as_bytes();
    let mut from = 0;
    while let Some(off) = bytes
        .get(from..)?
        .iter()
        .position(|b| b.to_ascii_lowercase() == first)
    {
        let at = from + off;
        let window = bytes.get(at..at + n.len())?;
        if window.eq_ignore_ascii_case(n) {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

pub(crate) struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    /// Embedded mode (HTML inside Markdown): `iframe`, `object`, `head`,
    /// `title`, `template` and `noscript` are ordinary elements, so the text
    /// inside a filtered one stays; `script` and `style` give their content
    /// as one `Text` token (raw text) instead of hiding it, so the caller
    /// decides.
    embedded: bool,
    /// Raw-text element whose content is being read (embedded mode).
    raw_text: Option<&'static str>,
}

impl<'a> Lexer<'a> {
    /// The reader of [`RichText::from_html`](crate::RichText::from_html).
    pub(crate) fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            embedded: false,
            raw_text: None,
        }
    }

    /// The reader of HTML inside Markdown (see the field `embedded`).
    pub(crate) fn embedded(src: &'a str) -> Self {
        Self {
            embedded: true,
            ..Self::new(src)
        }
    }

    fn rest(&self) -> &'a str {
        self.src.get(self.pos..).unwrap_or("")
    }

    /// Advances to after `needle` (ASCII case-insensitive) or to the end.
    ///
    /// `needle` must be lowercase ASCII. The search compares in place: it
    /// never copies the rest of the text.
    fn skip_past(&mut self, needle: &str) {
        let rest = self.rest();
        self.pos += match find_ascii_ci(rest, needle) {
            Some(i) => i + needle.len(),
            None => rest.len(),
        };
    }

    fn name(&mut self) -> String {
        let rest = self.rest();
        let len = rest
            .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .unwrap_or(rest.len());
        self.pos += len;
        rest[..len].to_ascii_lowercase()
    }

    fn skip_ws(&mut self) {
        let rest = self.rest();
        self.pos += rest.len() - rest.trim_start().len();
    }

    fn attrs(&mut self) -> (Vec<(String, String)>, bool) {
        let mut attrs = Vec::new();
        loop {
            self.skip_ws();
            let rest = self.rest();
            if rest.is_empty() {
                return (attrs, false);
            }
            if let Some(after) = rest.strip_prefix("/>") {
                self.pos = self.src.len() - after.len();
                return (attrs, true);
            }
            if rest.starts_with('>') {
                self.pos += 1;
                return (attrs, false);
            }
            if rest.starts_with('/') {
                self.pos += 1;
                continue;
            }
            let len = rest
                .find(|c: char| c.is_whitespace() || c == '=' || c == '>' || c == '/')
                .unwrap_or(rest.len())
                .max(rest.chars().next().map_or(1, char::len_utf8));
            let key = rest[..len].to_ascii_lowercase();
            self.pos += len;
            self.skip_ws();
            let mut value = String::new();
            if self.rest().starts_with('=') {
                self.pos += 1;
                self.skip_ws();
                let rest = self.rest();
                match rest.chars().next() {
                    Some(q @ ('"' | '\'')) => {
                        let body = &rest[1..];
                        let end = body.find(q).unwrap_or(body.len());
                        value = decode_entities(&body[..end]);
                        self.pos += 1 + end + usize::from(end < body.len());
                    }
                    _ => {
                        let end = rest
                            .find(|c: char| c.is_whitespace() || c == '>')
                            .unwrap_or(rest.len());
                        value = decode_entities(&rest[..end]);
                        self.pos += end;
                    }
                }
            }
            attrs.push((key, value));
        }
    }

    /// Next token, skipping comments, declarations and raw-text elements.
    ///
    /// A loop, not a recursion: a run of skipped constructs (`<!---->` or
    /// `<script></script>` repeated 200 thousand times) must not grow the
    /// stack.
    pub(crate) fn next_token(&mut self) -> Option<Tok<'a>> {
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return None;
            }
            if let Some(name) = self.raw_text {
                // Raw text: everything up to the closing tag is one text.
                let at = find_ascii_ci(rest, &format!("</{name}")).unwrap_or(rest.len());
                if at == 0 {
                    self.raw_text = None;
                } else {
                    self.pos += at;
                    return Some(Tok::Text(&rest[..at]));
                }
            }
            if !rest.starts_with('<') {
                let len = rest.find('<').unwrap_or(rest.len());
                self.pos += len;
                return Some(Tok::Text(&rest[..len]));
            }
            let after = &rest[1..];
            if after.starts_with("!--") {
                self.pos += 4;
                self.skip_past("-->");
                continue;
            }
            if after.starts_with('!') || after.starts_with('?') {
                self.skip_past(">");
                continue;
            }
            if let Some(end) = after.strip_prefix('/') {
                if end.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    self.pos += 2;
                    let name = self.name();
                    self.skip_past(">");
                    return Some(Tok::End(name));
                }
            }
            if after.starts_with(|c: char| c.is_ascii_alphabetic()) {
                self.pos += 1;
                let name = self.name();
                let (attrs, self_closing) = self.attrs();
                if self.embedded {
                    if !self_closing {
                        self.raw_text = match name.as_str() {
                            "script" => Some("script"),
                            "style" => Some("style"),
                            _ => None,
                        };
                    }
                    return Some(Tok::Start {
                        name,
                        attrs,
                        self_closing,
                    });
                }
                // Raw text that never becomes content.
                if matches!(
                    name.as_str(),
                    "script"
                        | "style"
                        | "head"
                        | "title"
                        | "template"
                        | "noscript"
                        | "iframe"
                        | "object"
                ) && !self_closing
                {
                    self.skip_past(&format!("</{name}"));
                    self.skip_past(">");
                    continue;
                }
                return Some(Tok::Start {
                    name,
                    attrs,
                    self_closing,
                });
            }
            // A lone `<` is text.
            self.pos += 1;
            return Some(Tok::Text(&rest[..1]));
        }
    }
}

// ---------------------------------------------------------------- cores

fn hex(s: &str) -> Option<md3_design::color::Argb> {
    let digits: Vec<u8> = s
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    let (r, g, b) = match digits.as_slice() {
        [r, g, b] => (r * 17, g * 17, b * 17),
        [r1, r0, g1, g0, b1, b0] => (r1 * 16 + r0, g1 * 16 + g0, b1 * 16 + b0),
        _ => return None,
    };
    Some(md3_design::color::Argb::from_rgb(r, g, b))
}

/// Limited CSS color: `#rgb`, `#rrggbb`, `rgb(r, g, b)`, a few names and
/// `var(--md-sys-color-<role>)`.
pub(crate) fn parse_color(value: &str) -> Option<ColorRole> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(h) = v.strip_prefix('#') {
        return hex(h).map(ColorRole::Custom);
    }
    if let Some(inner) = v.strip_prefix("var(--md-sys-color-") {
        return ColorRole::from_css_name(inner.trim_end_matches(')').trim());
    }
    if let Some(inner) = v.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<u8> = inner
            .split(',')
            .map(|p| p.trim().parse::<u8>().ok())
            .collect::<Option<_>>()?;
        return match parts.as_slice() {
            [r, g, b] => Some(ColorRole::Custom(md3_design::color::Argb::from_rgb(
                *r, *g, *b,
            ))),
            _ => None,
        };
    }
    let rgb = match v.as_str() {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "red" => (255, 0, 0),
        "green" => (0, 128, 0),
        "blue" => (0, 0, 255),
        "gray" | "grey" => (128, 128, 128),
        "orange" => (255, 165, 0),
        "purple" => (128, 0, 128),
        "yellow" => (255, 255, 0),
        _ => return None,
    };
    Some(ColorRole::Custom(md3_design::color::Argb::from_rgb(
        rgb.0, rgb.1, rgb.2,
    )))
}

pub(crate) fn style_color(style: &str) -> Option<ColorRole> {
    style.split(';').find_map(|decl| {
        let (prop, value) = decl.split_once(':')?;
        (prop.trim().eq_ignore_ascii_case("color"))
            .then(|| parse_color(value))
            .flatten()
    })
}

// ---------------------------------------------------------------- parser

/// Maximum nesting of open inline elements (`<b>`, `<a>`, `<span>`, ...). Each
/// open element holds a copy of the style, and each unmatched closing tag
/// searches the stack, so the stack is bounded: 128 is far above real
/// documents (a few levels) and equals the inline nesting limit of the
/// Markdown reader. An element opened past the limit is ignored: its tag is
/// dropped and its content stays as text with the style of the innermost open
/// element. The reader never fails.
const MAX_INLINE_DEPTH: usize = 128;

pub(crate) struct Builder<'p> {
    policy: &'p ContentPolicy,
    doc: RichText,
    cur: Option<Block>,
    inline: Vec<(String, SpanStyle)>,
    lists: Vec<(bool, u32)>,
    in_li: usize,
    quote: u8,
    pre: u8,
    heading: Option<u8>,
    /// Column of the next `td`/`th` in the current row.
    column: u16,
    /// Open cell: its column and whether it is a header cell.
    cell: Option<(u16, bool)>,
    /// Checkbox of the list item being read: `Some(checked)`.
    task: Option<bool>,
    /// Language named by `<code class="language-x">` inside `<pre>`.
    code_lang: Option<String>,
}

/// Value of attribute `key`, if the tag has it.
fn attr_value<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// Language named by a `language-x` token of a class attribute, if any.
fn language_of_class(class: &str) -> Option<String> {
    class
        .split_whitespace()
        .find_map(|token| token.strip_prefix("language-"))
        .filter(|lang| !lang.is_empty())
        .map(str::to_owned)
}

impl Builder<'_> {
    fn style(&self) -> SpanStyle {
        self.inline
            .last()
            .map(|(_, s)| s.clone())
            .unwrap_or_default()
    }

    fn context_block(&mut self) -> Block {
        let depth;
        let kind = if let Some((column, header)) = self.cell {
            depth = 0;
            BlockKind::TableCell {
                column,
                header,
                align: CellAlign::default(),
            }
        } else if self.in_li > 0 && !self.lists.is_empty() {
            // Saturates: a plain `as u8` wrapped 256 lists back to depth 0.
            depth = u8::try_from(self.lists.len().saturating_sub(1)).unwrap_or(u8::MAX);
            let (ordered, number) = self.lists.last().copied().unwrap_or((false, 0));
            match self.task.take() {
                // A checkbox at the start of the item makes it a task.
                Some(checked) => BlockKind::TaskItem { checked },
                None => BlockKind::ListItem { ordered, number },
            }
        } else if let Some(level) = self.heading {
            depth = 0;
            BlockKind::Heading(level)
        } else if self.pre > 0 {
            depth = 0;
            match &self.code_lang {
                Some(lang) => BlockKind::FencedCode(CodeLang::new(lang)),
                None => BlockKind::CodeBlock,
            }
        } else if self.quote > 0 {
            depth = self.quote - 1;
            BlockKind::Quote
        } else {
            depth = 0;
            BlockKind::Paragraph
        };
        Block {
            kind,
            spans: Vec::new(),
            depth,
        }
    }

    fn append(&mut self, text: &str, style: SpanStyle) {
        if text.is_empty() {
            return;
        }
        if self.cur.is_none() {
            let block = self.context_block();
            self.cur = Some(block);
        }
        if let Some(block) = &mut self.cur {
            match block.spans.last_mut() {
                Some(last) if last.style == style => last.text.push_str(text),
                _ => block.spans.push(Span {
                    text: text.to_owned(),
                    style,
                }),
            }
        }
    }

    fn text(&mut self, raw: &str) {
        let decoded = decode_entities(raw);
        let style = self.style();
        if self.pre > 0 {
            self.append(&decoded, style);
            return;
        }
        // Spaces collapse into one, which takes the style of the text where
        // they appeared (as in a browser); never at the start of the block.
        let mut words = String::new();
        for c in decoded.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                let last = words.chars().last().or_else(|| {
                    self.cur
                        .as_ref()
                        .and_then(|b| b.spans.last())
                        .and_then(|s| s.text.chars().last())
                });
                if last.is_some_and(|l| l != ' ' && l != '\n') {
                    words.push(' ');
                }
            } else {
                words.push(c);
            }
        }
        self.append(&words, style);
    }

    fn line_break(&mut self) {
        let style = self.style();
        self.append("\n", style);
    }

    fn flush(&mut self) {
        if let Some(mut block) = self.cur.take() {
            if matches!(block.kind, BlockKind::FencedCode(_)) {
                // Highlighted as a Markdown fence is (the spans of a code block are highlighted).
                let text: String = block.spans.iter().map(|s| s.text.as_str()).collect();
                block = crate::markdown::code_block_with_text(block.kind, &text, block.depth);
            }
            if !matches!(block.kind, BlockKind::CodeBlock | BlockKind::FencedCode(_)) {
                // Breaks and spaces at the end of the block do not count.
                while let Some(last) = block.spans.last_mut() {
                    let trimmed = last.text.trim_end_matches([' ', '\n']).len();
                    last.text.truncate(trimmed);
                    if last.text.is_empty() {
                        block.spans.pop();
                    } else {
                        break;
                    }
                }
            } else if let Some(last) = block.spans.last_mut() {
                if last.text.ends_with('\n') {
                    last.text.pop();
                }
            }
            if !block.spans.is_empty() {
                self.doc.blocks.push(block);
            }
        }
    }

    fn push_inline(&mut self, name: &str, attrs: &[(String, String)]) -> bool {
        let policy = self.policy;
        let base = self.style();
        let Some(style) = Self::inline_style(name, attrs, &base, &|href| policy.allows_link(href))
        else {
            return false;
        };
        self.inline.push((name.to_owned(), style));
        true
    }

    /// The style an inline element `name` gives on top of `base`, or `None`
    /// for an element without style. `link_ok` is the link rule applied to
    /// `href`. Shared with the Markdown reader (inline HTML).
    pub(crate) fn inline_style(
        name: &str,
        attrs: &[(String, String)],
        base: &SpanStyle,
        link_ok: &dyn Fn(&str) -> bool,
    ) -> Option<SpanStyle> {
        let mut style = base.clone();
        let attr = |key: &str| {
            attrs
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
        };
        match name {
            "b" | "strong" => style.weight = 700,
            "i" | "em" | "cite" | "var" => style.italic = true,
            "u" | "ins" => style.underline = true,
            "s" | "strike" | "del" => style.strike = true,
            "code" | "kbd" | "samp" | "tt" => style.code = true,
            "a" => {
                // The link rule is the policy's; an empty one is no link.
                style.link = attr("href")
                    .map(str::trim)
                    .filter(|href| !href.is_empty() && link_ok(href))
                    .map(str::to_owned);
                if let Some(color) = attr("style").and_then(style_color) {
                    style.color = Some(color);
                }
            }
            "span" | "font" => {
                let color = attr("style")
                    .and_then(style_color)
                    .or_else(|| attr("color").and_then(parse_color));
                if let Some(color) = color {
                    style.color = Some(color);
                }
            }
            _ => return None,
        }
        Some(style)
    }

    /// Whether the inline stack is full (see `MAX_INLINE_DEPTH`).
    fn inline_full(&self) -> bool {
        self.inline.len() >= MAX_INLINE_DEPTH
    }

    fn pop_inline(&mut self, name: &str) {
        if let Some(i) = self.inline.iter().rposition(|(n, _)| n == name) {
            self.inline.truncate(i);
        }
    }

    fn start(&mut self, name: &str, attrs: &[(String, String)], self_closing: bool) {
        match name {
            "br" => self.line_break(),
            // A rule and an image are blocks of their own; they
            // used to be only a flush, so they vanished from the imported document.
            "hr" => {
                self.flush();
                self.heading = None;
                self.doc.blocks.push(Block::rule());
            }
            "img" => {
                self.flush();
                self.heading = None;
                let src = attr_value(attrs, "src")
                    .map(str::trim)
                    .filter(|src| !src.is_empty());
                let alt = attr_value(attrs, "alt").unwrap_or("");
                match src {
                    // One image rule for every path: a refused
                    // destination leaves the alternative text.
                    Some(src) if self.policy.allows_image(src) => {
                        self.doc.blocks.push(Block::image(src, alt));
                    }
                    Some(_) if !alt.is_empty() => {
                        self.doc.blocks.push(Block::paragraph([alt]));
                    }
                    _ => {}
                }
            }
            // A checkbox inside a list item is a task item, as in Markdown.
            "input" => {
                self.flush();
                self.heading = None;
                let checkbox = attr_value(attrs, "type")
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("checkbox"));
                if checkbox && self.in_li > 0 {
                    self.task = Some(attrs.iter().any(|(k, _)| k == "checked"));
                }
            }
            "meta" | "link" => {
                self.flush();
                self.heading = None;
            }
            // A block tag ends an open heading: `<h1>a<p>b` gives
            // a heading and a paragraph.
            "p" | "div" | "section" | "article" | "header" | "footer" | "main" | "nav"
            | "aside" | "figure" | "figcaption" | "dt" | "dd" | "table" => {
                self.flush();
                self.heading = None;
            }
            "tr" => {
                self.flush();
                self.heading = None;
                self.column = 0;
                self.cell = None;
            }
            // Each cell is its own block; the cells of a row do not join
            // into one.
            "td" | "th" => {
                self.flush();
                self.heading = None;
                self.cell = Some((self.column, name == "th"));
                self.column = self.column.saturating_add(1);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = name[1..].parse().ok();
            }
            "ul" | "ol" => {
                self.flush();
                let start = attrs
                    .iter()
                    .find(|(k, _)| k == "start")
                    .and_then(|(_, v)| v.trim().parse::<u32>().ok())
                    .unwrap_or(1);
                self.lists.push((name == "ol", start.saturating_sub(1)));
            }
            "li" => {
                self.flush();
                self.task = None;
                if self.lists.is_empty() {
                    self.lists.push((false, 0));
                }
                if let Some((true, n)) = self.lists.last_mut() {
                    *n = n.saturating_add(1);
                }
                self.in_li += 1;
            }
            "blockquote" => {
                self.flush();
                self.quote = self.quote.saturating_add(1);
            }
            "pre" => {
                self.flush();
                self.pre = self.pre.saturating_add(1);
            }
            _ => {
                // Past the limit the tag is dropped and its content stays
                // as text with the style of the innermost open element.
                // `<code class="language-x">` inside `<pre>` names the block's language.
                if name == "code" && self.pre > 0 {
                    self.code_lang = attr_value(attrs, "class").and_then(language_of_class);
                }
                if !self_closing && !self.inline_full() {
                    self.push_inline(name, attrs);
                }
            }
        }
    }

    fn end(&mut self, name: &str) {
        match name {
            "td" | "th" => {
                self.flush();
                self.cell = None;
            }
            "p" | "div" | "section" | "article" | "header" | "footer" | "main" | "nav"
            | "aside" | "figure" | "figcaption" | "tr" | "dt" | "dd" | "table" => {
                self.flush();
                self.cell = None;
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = None;
            }
            "ul" | "ol" => {
                self.flush();
                self.lists.pop();
                self.in_li = self.in_li.min(self.lists.len());
            }
            "li" => {
                self.flush();
                self.task = None;
                self.in_li = self.in_li.saturating_sub(1);
            }
            "blockquote" => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            "pre" => {
                self.flush();
                self.pre = self.pre.saturating_sub(1);
                self.code_lang = None;
            }
            _ => self.pop_inline(name),
        }
    }
}

pub(crate) fn parse(html: &str) -> RichText {
    parse_with(html, &ContentPolicy::default())
}

pub(crate) fn parse_with(html: &str, policy: &ContentPolicy) -> RichText {
    let mut lexer = Lexer::new(html);
    let mut b = Builder {
        policy,
        doc: RichText::new(),
        cur: None,
        inline: Vec::new(),
        lists: Vec::new(),
        in_li: 0,
        quote: 0,
        pre: 0,
        heading: None,
        column: 0,
        cell: None,
        task: None,
        code_lang: None,
    };
    let mut pre_start = false;
    while let Some(tok) = lexer.next_token() {
        match tok {
            Tok::Text(raw) => {
                // A break right after `<pre>` does not count (as in HTML).
                let raw = if pre_start {
                    raw.strip_prefix("\r\n")
                        .or_else(|| raw.strip_prefix('\n'))
                        .unwrap_or(raw)
                } else {
                    raw
                };
                pre_start = false;
                b.text(raw);
            }
            Tok::Start {
                name,
                attrs,
                self_closing,
            } => {
                pre_start = name == "pre";
                b.start(&name, &attrs, self_closing);
            }
            Tok::End(name) => {
                pre_start = false;
                b.end(&name);
            }
        }
    }
    b.flush();
    b.doc
}

// ---------------------------------------------------------------- export

pub(crate) fn color_css(color: ColorRole) -> String {
    match color.css_name() {
        Some(name) => format!("var(--md-sys-color-{name})"),
        None => match color {
            ColorRole::Custom(c) => format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()),
            _ => String::new(),
        },
    }
}

fn export_spans(spans: &[Span], in_code_block: bool, policy: &ContentPolicy, out: &mut String) {
    for span in spans {
        let s = &span.style;
        let mut close: Vec<&str> = Vec::new();
        // A destination the policy refuses is written as plain text.
        if let Some(href) = s.link.as_ref().filter(|href| policy.allows_link(href)) {
            out.push_str("<a href=\"");
            escape_attr(href, out);
            out.push_str("\">");
            close.push("</a>");
        }
        if s.is_bold() {
            out.push_str("<strong>");
            close.push("</strong>");
        }
        if s.italic {
            out.push_str("<em>");
            close.push("</em>");
        }
        if s.underline {
            out.push_str("<u>");
            close.push("</u>");
        }
        if s.strike {
            out.push_str("<s>");
            close.push("</s>");
        }
        if s.code && !in_code_block {
            out.push_str("<code>");
            close.push("</code>");
        }
        if let Some(color) = s.color {
            out.push_str("<span style=\"color:");
            out.push_str(&color_css(color));
            out.push_str("\">");
            close.push("</span>");
        }
        if in_code_block {
            escape_text(&span.text, out);
        } else {
            for (i, line) in span.text.split('\n').enumerate() {
                if i > 0 {
                    out.push_str("<br>");
                }
                escape_text(line, out);
            }
        }
        for tag in close.iter().rev() {
            out.push_str(tag);
        }
    }
}

pub(crate) fn export(doc: &RichText) -> String {
    export_with(doc, &ContentPolicy::default())
}

pub(crate) fn export_with(doc: &RichText, policy: &ContentPolicy) -> String {
    let mut out = String::new();
    // Open lists: (ordered, depth).
    let mut lists: Vec<bool> = Vec::new();
    // Each open list has an open item, and that item ends when the list
    // closes: a nested list goes inside its parent item, so `</li>` comes
    // after the inner list, never between the outer `<ul>` and it.
    let close_lists = |lists: &mut Vec<bool>, keep: usize, out: &mut String| {
        while lists.len() > keep {
            if let Some(ordered) = lists.pop() {
                out.push_str("</li>");
                out.push_str(if ordered { "</ol>" } else { "</ul>" });
            }
        }
    };
    let mut table_open = false;
    for (index, block) in doc.blocks.iter().enumerate() {
        // Table: consecutive cells; column 0 opens a row.
        if let BlockKind::TableCell {
            column,
            header,
            align,
        } = block.kind
        {
            close_lists(&mut lists, 0, &mut out);
            if !table_open {
                out.push_str("<table>");
                table_open = true;
            }
            if column == 0 || index == 0 {
                out.push_str("<tr>");
            }
            let tag = if header { "th" } else { "td" };
            out.push('<');
            out.push_str(tag);
            match align {
                super::CellAlign::Left => out.push_str(" align=\"left\""),
                super::CellAlign::Center => out.push_str(" align=\"center\""),
                super::CellAlign::Right => out.push_str(" align=\"right\""),
                super::CellAlign::None => {}
            }
            out.push('>');
            export_spans(&block.spans, false, policy, &mut out);
            out.push_str(&format!("</{tag}>"));
            let next_starts_row = !matches!(
                doc.blocks.get(index + 1).map(|b| b.kind),
                Some(BlockKind::TableCell { column: c, .. }) if c != 0
            );
            if next_starts_row {
                out.push_str("</tr>");
            }
            continue;
        }
        if table_open {
            out.push_str("</table>");
            table_open = false;
        }
        let list_kind = match block.kind {
            BlockKind::ListItem { ordered, number } => Some((ordered, number, None)),
            BlockKind::TaskItem { checked } => Some((false, 0, Some(checked))),
            _ => None,
        };
        if let Some((ordered, number, task)) = list_kind {
            let depth = usize::from(block.depth);
            close_lists(&mut lists, depth + 1, &mut out);
            if lists.len() == depth + 1 && lists.last() != Some(&ordered) {
                close_lists(&mut lists, depth, &mut out);
            } else if lists.len() == depth + 1 {
                // The previous sibling item ends here.
                out.push_str("</li>");
            }
            while lists.len() < depth + 1 {
                if ordered && lists.len() == depth && number > 1 {
                    out.push_str(&format!("<ol start=\"{number}\">"));
                } else {
                    out.push_str(if ordered { "<ol>" } else { "<ul>" });
                }
                lists.push(ordered);
            }
            out.push_str("<li>");
            if let Some(checked) = task {
                out.push_str(if checked {
                    "<input type=\"checkbox\" checked disabled> "
                } else {
                    "<input type=\"checkbox\" disabled> "
                });
            }
            export_spans(&block.spans, false, policy, &mut out);
            continue;
        }
        close_lists(&mut lists, 0, &mut out);
        match block.kind {
            BlockKind::Heading(level) => {
                let level = level.clamp(1, 6);
                out.push_str(&format!("<h{level}>"));
                export_spans(&block.spans, false, policy, &mut out);
                out.push_str(&format!("</h{level}>"));
            }
            BlockKind::Quote => {
                for _ in 0..=block.depth {
                    out.push_str("<blockquote>");
                }
                export_spans(&block.spans, false, policy, &mut out);
                for _ in 0..=block.depth {
                    out.push_str("</blockquote>");
                }
            }
            BlockKind::FencedCode(lang) => {
                out.push_str("<pre><code class=\"language-");
                escape_attr(lang.as_str(), &mut out);
                out.push_str("\">");
                export_spans(&block.spans, true, policy, &mut out);
                out.push_str("</code></pre>");
            }
            BlockKind::Rule => out.push_str("<hr>"),
            BlockKind::Image
                if !block
                    .image_src()
                    .is_some_and(|src| policy.allows_image(src)) =>
            {
                // A destination outside the image rule is never written.
                out.push_str("<p>");
                escape_text(&block.text(), &mut out);
                out.push_str("</p>");
            }
            BlockKind::Image => {
                out.push_str("<img src=\"");
                escape_attr(block.image_src().unwrap_or(""), &mut out);
                out.push_str("\" alt=\"");
                escape_attr(&block.text(), &mut out);
                out.push_str("\">");
            }
            BlockKind::CodeBlock => {
                out.push_str("<pre><code>");
                export_spans(&block.spans, true, policy, &mut out);
                out.push_str("</code></pre>");
            }
            _ => {
                out.push_str("<p>");
                export_spans(&block.spans, false, policy, &mut out);
                out.push_str("</p>");
            }
        }
    }
    close_lists(&mut lists, 0, &mut out);
    if table_open {
        out.push_str("</table>");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_decode_and_unknown_stay_literal() {
        assert_eq!(
            decode_entities("a &amp; b &lt;&#65;&#x1F600;&bogus; &"),
            "a & b <A😀&bogus; &"
        );
        assert_eq!(decode_entities("&#0;&#xD800;"), "\u{fffd}\u{fffd}");
    }

    #[test]
    fn scripts_styles_and_comments_are_dropped() {
        let doc = parse("<p>a<script>alert(1)</script>b<style>p{}</style><!-- c -->d</p>");
        assert_eq!(doc.plain_text(), "abd");
    }

    #[test]
    fn javascript_links_lose_their_target() {
        let doc = parse("<a href=' JaVa\tScRiPt:alert(1)'>x</a><a href=\"https://a.b\">y</a>");
        assert_eq!(doc.links(), vec![(0, 1..2, "https://a.b".to_owned())]);
    }

    #[test]
    fn structure_and_inline_styles() {
        let doc = parse(
            "<h2>T</h2><p>a <b>b <i>c</i></b> <span style=\"color:#f00\">r</span><br>n</p>\
             <ul><li>x</li><li>y<ol start=3><li>z</li></ol></li></ul><blockquote>q</blockquote>\
             <pre>\n  code\n</pre>",
        );
        let kinds: Vec<BlockKind> = doc.blocks.iter().map(|b| b.kind).collect();
        assert_eq!(kinds[0], BlockKind::Heading(2));
        assert_eq!(doc.blocks[1].text(), "a b c r\nn");
        assert_eq!(doc.blocks[1].spans[1].style.weight, 700);
        assert!(doc.blocks[1].spans[2].style.italic);
        assert!(matches!(
            doc.blocks[1].spans[4].style.color,
            Some(ColorRole::Custom(_))
        ));
        assert_eq!(
            kinds[2..5],
            [
                BlockKind::ListItem {
                    ordered: false,
                    number: 0
                },
                BlockKind::ListItem {
                    ordered: false,
                    number: 0
                },
                BlockKind::ListItem {
                    ordered: true,
                    number: 3
                },
            ]
        );
        assert_eq!(doc.blocks[4].depth, 1);
        assert_eq!(kinds[5], BlockKind::Quote);
        assert_eq!(doc.blocks[6].text(), "  code");
    }

    #[test]
    fn export_round_trips() {
        let doc = RichText::from_blocks([
            Block::heading(1, [Span::new("Tí<t>le")]),
            Block::paragraph([
                Span::new("a & "),
                Span::new("b").bold().italic(),
                Span::new(" "),
                Span::new("l").link("https://x.y/?a=1&b=\"2\"").underline(),
                Span::new(" "),
                Span::new("c").color(ColorRole::Primary).strike(),
                Span::new(" "),
                Span::new("k").code(),
            ]),
            Block::bullet([Span::new("one")]),
            Block::numbered(5, [Span::new("two")]).with_depth(1),
            Block::quote([Span::new("q")]),
            Block::code("fn x() {\n  1 < 2\n}"),
        ]);
        let html = export(&doc);
        assert_eq!(parse(&html), doc, "{html}");
    }

    /// Style of the span that holds `x` after `opens` nested `<b>` and one `<i>`.
    fn italic_after(opens: usize) -> bool {
        let html = format!("{}<i>x</i>", "<b>".repeat(opens));
        let doc = parse(&html);
        doc.blocks
            .iter()
            .flat_map(|b| &b.spans)
            .find(|s| s.text.contains('x'))
            .is_some_and(|s| s.style.italic)
    }

    #[test]
    fn inline_nesting_is_limited_and_documented() {
        // One slot is left for the `<i>`: it still styles the text.
        assert!(italic_after(127));
        // The stack is full: the `<i>` is dropped and `x` stays as text.
        assert!(!italic_after(128));
        // A very deep nesting does not fail and keeps the text.
        let deep = format!("{}x{}", "<b>".repeat(100_000), "</b>".repeat(100_000));
        assert_eq!(parse(&deep).plain_text(), "x");
    }

    #[test]
    fn case_insensitive_search_finds_closers() {
        assert_eq!(find_ascii_ci("ab</SCRIPT>", "</script"), Some(2));
        assert_eq!(find_ascii_ci("é</Script", "</script"), Some(2));
        assert_eq!(find_ascii_ci("</scrip", "</script"), None);
        assert_eq!(find_ascii_ci("", "-->"), None);
        assert_eq!(parse("<ScRiPt>a</sCrIpT>b").plain_text(), "b");
    }

    #[test]
    fn entity_search_is_bounded() {
        let far = format!("&{};", "a".repeat(40));
        assert_eq!(decode_entities(&far), far);
        assert_eq!(decode_entities("&middot;&amp"), "·&amp");
    }

    #[test]
    fn hostile_input_never_panics() {
        for s in [
            "<",
            "<a",
            "<a href",
            "<a href='",
            "</",
            "&#",
            "&#x;",
            "<!--",
            "<p <b>",
            "<scr<script>",
            "<<>>",
            "é<é>é",
            "<ul><li><ol><li>",
        ] {
            let _ = parse(s);
        }
    }
}
