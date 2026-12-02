use super::*;
use crate::html::{Builder, Lexer, Tok};
use crate::{
    Block, BlockKind, CodeLang, ColorRole, HtmlMode, MarkdownAlert, RichText, Span, SpanStyle,
};

// ======================================================================
// RichText
// ======================================================================

pub(super) fn token_spans(lang: &CodeLang, text: &str) -> Vec<Span> {
    use crate::syntax::{segments, TokenKind};
    let language = lang.language();
    let hl = language.highlighter();
    let mut state = hl.initial_state();
    let mut spans: Vec<Span> = Vec::new();
    let mut push = |text: &str, color: Option<ColorRole>| {
        if text.is_empty() {
            return;
        }
        if let Some(last) = spans.last_mut() {
            if last.style.color == color {
                last.text.push_str(text);
                return;
            }
        }
        let mut span = Span::new(text).code();
        span.style.color = color;
        spans.push(span);
    };
    let lines: Vec<&str> = text.split('\n').collect();
    for (i, line) in lines.iter().enumerate() {
        let mut tokens = Vec::new();
        state = hl.tokenize_line(line, state, &mut tokens);
        for (range, kind) in segments(line, &tokens) {
            let color = (kind != TokenKind::Text).then_some(ColorRole::Token(kind));
            push(line.get(range).unwrap_or(""), color);
        }
        if i + 1 < lines.len() {
            push("\n", None);
        }
    }
    if spans.is_empty() {
        spans.push(Span::new("").code());
    }
    spans
}

/// Code block highlighted by language.
pub(crate) fn code_block(lang: &str, text: &str) -> Block {
    let text = text.strip_suffix('\n').unwrap_or(text);
    let lang = CodeLang::new(lang);
    if lang.is_empty() {
        return Block::code(text);
    }
    Block {
        kind: BlockKind::FencedCode(lang),
        spans: memo_code(lang.as_str(), text, || token_spans(&lang, text)),
        depth: 0,
    }
}

/// The code block `kind` (fenced or indented) with the text `text`
/// as is (without stripping the trailing line break) and the language highlighting; `depth` is the
/// depth of the block. For the editor: each edit inside the block
/// redoes it entirely.
pub fn code_block_with_text(kind: BlockKind, text: &str, depth: u8) -> Block {
    let spans = match kind {
        BlockKind::FencedCode(lang) if !lang.is_empty() => token_spans(&lang, text),
        _ => vec![Span::new(text).code()],
    };
    Block { kind, spans, depth }
}

pub(super) fn spans_of(items: &[Inline], style: &SpanStyle, out: &mut Vec<Span>, depth: usize) {
    if depth > MAX_DEPTH * 2 {
        return;
    }
    let push = |text: &str, style: &SpanStyle, out: &mut Vec<Span>| {
        if text.is_empty() {
            return;
        }
        if let Some(last) = out.last_mut() {
            if &last.style == style {
                last.text.push_str(text);
                return;
            }
        }
        out.push(Span {
            text: text.to_owned(),
            style: style.clone(),
        });
    };
    // Inline HTML tags (already filtered by the policy) style what follows
    // them, up to their end tag, inside this list of inlines.
    let outer = style;
    let mut tags: Vec<(String, SpanStyle)> = Vec::new();
    for item in items {
        let style = tags.last().map_or(outer, |(_, s)| s);
        match item {
            Inline::Html(src) => {
                let mut lexer = Lexer::embedded(src);
                while let Some(tok) = lexer.next_token() {
                    let current = tags.last().map_or(outer, |(_, s)| s).clone();
                    match tok {
                        Tok::Start {
                            name,
                            attrs,
                            self_closing,
                        } => match name.as_str() {
                            "br" => push("\n", &current, out),
                            "img" => {
                                let src = attrs.iter().find(|(k, _)| k == "src");
                                let alt = attrs.iter().find(|(k, _)| k == "alt");
                                if let Some((_, src)) = src.filter(|(_, v)| !v.is_empty()) {
                                    // As a Markdown image: the model has no image
                                    // span inside a paragraph.
                                    let mut s = current.clone();
                                    s.raw = true;
                                    let alt = alt.map_or("", |(_, v)| v.as_str());
                                    push(&format!("![{alt}]({src})"), &s, out);
                                }
                            }
                            _ if self_closing || tags.len() >= MAX_DEPTH * 2 => {}
                            _ => {
                                if let Some(next) =
                                    Builder::inline_style(&name, &attrs, &current, &|_| true)
                                {
                                    tags.push((name, next));
                                }
                            }
                        },
                        Tok::End(name) => {
                            if let Some(at) = tags.iter().rposition(|(n, _)| *n == name) {
                                tags.truncate(at);
                            }
                        }
                        Tok::Text(_) => {}
                    }
                }
            }
            Inline::Text(t) => push(t, style, out),
            Inline::Raw(t) => {
                let mut s = style.clone();
                s.raw = true;
                push(t, &s, out);
            }
            Inline::Code(t) => {
                let mut s = style.clone();
                s.code = true;
                push(t, &s, out);
            }
            Inline::SoftBreak => push(" ", style, out),
            Inline::HardBreak => push("\n", style, out),
            Inline::Emph(c) => {
                let mut s = style.clone();
                s.italic = true;
                spans_of(c, &s, out, depth + 1);
            }
            Inline::Strong(c) => {
                let mut s = style.clone();
                s.weight = 700;
                spans_of(c, &s, out, depth + 1);
            }
            Inline::Strike(c) => {
                let mut s = style.clone();
                s.strike = true;
                spans_of(c, &s, out, depth + 1);
            }
            Inline::Link { dest, children, .. } => {
                let mut s = style.clone();
                s.link = Some(dest.clone());
                spans_of(children, &s, out, depth + 1);
            }
            Inline::Image { dest, children, .. } => {
                // The model has no image span inside a paragraph, so the image
                // is kept as its source text: it is written back as an image,
                // not as a link.
                let mut s = style.clone();
                s.raw = true;
                let alt = plain(children);
                push(&format!("![{alt}]({dest})"), &s, out);
            }
        }
    }
}

pub(super) fn to_spans(items: &[Inline]) -> Vec<Span> {
    let mut out = Vec::new();
    spans_of(items, &SpanStyle::default(), &mut out, 0);
    out
}

#[derive(Clone, Copy)]
pub(super) struct Ctx<'a> {
    quote: u8,
    list: u8,
    policy: &'a ContentPolicy,
}

pub(super) fn depth_u8(n: u8) -> u8 {
    n.min(31)
}

pub(super) fn rich_blocks(blocks: &[MdBlock], ctx: Ctx, out: &mut Vec<Block>) {
    for b in blocks {
        match b {
            MdBlock::Paragraph(items) => {
                if let [Inline::Image { dest, children, .. }] = items.as_slice() {
                    out.push(Block::image(dest.clone(), plain(children)).with_depth(ctx.list));
                    continue;
                }
                let spans = to_spans(items);
                let block = if ctx.quote > 0 {
                    Block {
                        kind: BlockKind::Quote,
                        spans,
                        depth: depth_u8(ctx.quote - 1),
                    }
                } else {
                    Block {
                        kind: BlockKind::Paragraph,
                        spans,
                        depth: depth_u8(ctx.list),
                    }
                };
                out.push(block);
            }
            MdBlock::Heading(l, items) => out.push(Block {
                kind: BlockKind::Heading(*l),
                spans: to_spans(items),
                depth: 0,
            }),
            MdBlock::Code(info, text) => {
                let lang = info.split_whitespace().next().unwrap_or("");
                out.push(code_block(lang, text).with_depth(ctx.list));
            }
            MdBlock::Rule => out.push(Block::rule()),
            MdBlock::Html(src, kind) => html_block(src, *kind, ctx, out),
            MdBlock::Alert(kind, c) => out.push(alert_block(*kind, c)),
            MdBlock::Quote(c) => rich_blocks(
                c,
                Ctx {
                    quote: ctx.quote.saturating_add(1),
                    ..ctx
                },
                out,
            ),
            MdBlock::List {
                ordered,
                start,
                items,
                ..
            } => {
                for (i, (task, item)) in items.iter().enumerate() {
                    let kind = match task {
                        Some(checked) => BlockKind::TaskItem { checked: *checked },
                        None => BlockKind::ListItem {
                            ordered: *ordered,
                            number: if *ordered {
                                start.saturating_add(i as u32)
                            } else {
                                0
                            },
                        },
                    };
                    let inner = Ctx {
                        quote: 0,
                        list: ctx.list.saturating_add(1),
                        policy: ctx.policy,
                    };
                    let (first, rest) = match item.split_first() {
                        Some((MdBlock::Paragraph(p), rest)) => (to_spans(p), rest),
                        _ => (Vec::new(), item.as_slice()),
                    };
                    out.push(Block {
                        kind,
                        spans: first,
                        depth: depth_u8(ctx.list),
                    });
                    rich_blocks(rest, inner, out);
                }
            }
            MdBlock::Table { aligns, rows } => {
                for (r, row) in rows.iter().enumerate() {
                    for (c, cell) in row.iter().enumerate() {
                        out.push(Block::table_cell(
                            c.min(u16::MAX as usize) as u16,
                            r == 0,
                            aligns.get(c).copied().unwrap_or_default(),
                            to_spans(cell),
                        ));
                    }
                }
            }
        }
    }
}

/// An HTML block (already filtered by the policy) as blocks of the model,
/// read by the crate's HTML reader. A comment, instruction or declaration
/// stays a raw block, as before.
fn html_block(src: &str, kind: u8, ctx: Ctx, out: &mut Vec<Block>) {
    if is_inert(kind) {
        out.push(Block::raw(src.to_owned()));
        return;
    }
    for mut block in crate::html::parse_with(src, ctx.policy).blocks {
        if ctx.quote > 0 && block.kind == BlockKind::Paragraph {
            block.kind = BlockKind::Quote;
            block.depth = depth_u8(ctx.quote - 1);
        } else if ctx.list > 0 {
            block.depth = depth_u8(block.depth.saturating_add(ctx.list));
        }
        out.push(block);
    }
}

pub(crate) fn to_rich_text(markdown: &str) -> RichText {
    to_rich_text_with_policy(markdown, &crate::ContentPolicy::default())
}

pub(crate) fn to_rich_text_with_policy(markdown: &str, policy: &crate::ContentPolicy) -> RichText {
    // Raw blocks first; the rest goes on to the common parser.
    // With embedded HTML on the HTML blocks are not raw blocks: the
    // block reader finds them (also inside quotes and lists), and the policy
    // decides what they become.
    let mode = policy.html_mode();
    let html = mode != HtmlMode::Text;
    let segments = raw::split(markdown, html);
    let mut refs = raw::raw_refs(markdown, &segments);
    let mut blocks = Vec::new();
    for segment in &segments {
        match segment {
            raw::Segment::Markdown(range) => {
                let mut parsed = parse_seeded(
                    markdown.get(range.clone()).unwrap_or(""),
                    true,
                    html,
                    &mut refs,
                );
                // The autolink goes first: what it makes is checked by the
                // link rule below, like any other link.
                if policy.extended_autolink() {
                    autolink_blocks(&mut parsed);
                }
                // Images follow the image rule of the policy, like HTML output.
                restrict_links(&mut parsed, policy);
                match mode {
                    HtmlMode::Sanitized => filter_html(&mut parsed, policy, false, true),
                    HtmlMode::Raw => filter_html(&mut parsed, policy, true, true),
                    HtmlMode::Text => {}
                }
                let ctx = Ctx {
                    quote: 0,
                    list: 0,
                    policy,
                };
                rich_blocks(&parsed, ctx, &mut blocks);
            }
            raw::Segment::Raw(range) => {
                let source = markdown.get(range.clone()).unwrap_or("");
                blocks.push(Block::raw(source.replace("\r\n", "\n")));
            }
        }
    }
    RichText { blocks }
}

/// What [`streamed`] read.
pub(super) struct StreamRead {
    /// Blocks of the text, as `to_rich_text_with_policy` makes them (with a
    /// seed, the first one holds only the spans after the seed line).
    pub(super) blocks: Vec<Block>,
    /// Where the text can be cut (byte offset of a line start; 0: nowhere).
    pub(super) cut: usize,
    /// Number of `blocks` before the cut.
    pub(super) cut_blocks: usize,
    /// The paragraph that can be cut inside: its index in `blocks`
    /// and where.
    pub(super) para: Option<(usize, SpanCut)>,
}

/// Where a paragraph still being written can be read again from.
#[derive(Debug, Clone)]
pub(super) struct SpanCut {
    /// Byte offset of the line start, in the text read.
    pub(super) at: usize,
    /// The paragraph line before it, as the block reader keeps it.
    pub(super) seed: String,
    /// Spans of the paragraph's block made before `at` (the last one may
    /// continue after it, merged with the first span of the rest)...
    pub(super) spans: usize,
    /// ... and the length of the text of the last one before `at`.
    pub(super) last_len: usize,
}

/// Appends `spans` to `out`, merging a span with the one before it when they
/// have the same style (as `spans_of` builds them).
pub(super) fn push_spans(out: &mut Vec<Span>, spans: impl IntoIterator<Item = Span>) {
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.style == span.style => last.text.push_str(&span.text),
            _ => out.push(span),
        }
    }
}

/// `to_rich_text_with_policy` for a text that is plain Markdown (no raw
/// block, no link definition, no NUL); `None` otherwise. Also tells where the
/// text can be cut (see `parse_streamed`). With `seed`, the first line
/// of `text` (`seed` bytes) continues a top-level paragraph read before, and
/// the first block holds the spans of that paragraph after the seed line.
pub(super) fn streamed(
    text: &str,
    policy: &crate::ContentPolicy,
    seed: Option<usize>,
) -> Option<StreamRead> {
    if text.contains('\0') {
        return None;
    }
    let mode = policy.html_mode();
    let html = mode != HtmlMode::Text;
    match raw::split(text, html).as_slice() {
        [] if text.is_empty() => {
            return Some(StreamRead {
                blocks: Vec::new(),
                cut: 0,
                cut_blocks: 0,
                para: None,
            })
        }
        [raw::Segment::Markdown(range)] if *range == (0..text.len()) => {}
        _ => return None,
    }
    let read = parse_streamed(text, true, html, seed)?;
    let mut parsed = read.blocks;
    if policy.extended_autolink() {
        autolink_blocks(&mut parsed);
    }
    restrict_links(&mut parsed, policy);
    match mode {
        HtmlMode::Sanitized => filter_html(&mut parsed, policy, false, true),
        HtmlMode::Raw => filter_html(&mut parsed, policy, true, true),
        HtmlMode::Text => {}
    }
    let (cut, head) = read.cut.unwrap_or((0, 0));
    let ctx = || Ctx {
        quote: 0,
        list: 0,
        policy,
    };
    // The paragraph read apart: in one part (with a seed, or when cut) its
    // spans are made here, the parts merged as `spans_of` merges them; a
    // whole paragraph without a seed goes through `rich_blocks` (it may be
    // an image).
    let (para, para_cut) = match read.para {
        Some((at, cut)) if seed.is_some() || cut.is_some() => (Some(at), cut),
        _ => (None, None),
    };
    let mut blocks = Vec::new();
    let mut found = None;
    let mut cut_blocks = 0;
    let mut i = 0;
    while let Some(block) = parsed.get(i) {
        // A cut between blocks is never between the two parts of a paragraph.
        if i == head {
            cut_blocks = blocks.len();
        }
        if Some(i) != para {
            rich_blocks(std::slice::from_ref(block), ctx(), &mut blocks);
            i += 1;
            continue;
        }
        let mut spans = match block {
            MdBlock::Paragraph(items) => to_spans(items),
            _ => Vec::new(),
        };
        if let (Some(c), Some(MdBlock::Paragraph(rest))) = (&para_cut, parsed.get(i + 1)) {
            let at = SpanCut {
                at: c.at,
                seed: c.seed.clone(),
                spans: spans.len(),
                last_len: spans.last().map_or(0, |s| s.text.len()),
            };
            found = Some((blocks.len(), at));
            push_spans(&mut spans, to_spans(rest));
            i += 1;
        }
        blocks.push(Block {
            kind: BlockKind::Paragraph,
            spans,
            depth: 0,
        });
        i += 1;
    }
    Some(StreamRead {
        blocks,
        cut,
        cut_blocks,
        para: found,
    })
}

/// An alert becomes a single block; the body is flattened into text lines.
fn alert_block(kind: MarkdownAlert, body: &[MdBlock]) -> Block {
    let mut spans = Vec::new();
    alert_spans(body, &mut spans, 0);
    Block {
        kind: BlockKind::Alert(kind),
        spans,
        depth: 0,
    }
}

/// Spans of an alert body: each block on one line; list items with
/// a marker, code as a code span, table with the cells separated
/// by `|`.
fn alert_spans(blocks: &[MdBlock], out: &mut Vec<Span>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    let plain_style = SpanStyle::default();
    let line_break = |out: &mut Vec<Span>| {
        if !out.is_empty() {
            spans_of(&[Inline::HardBreak], &plain_style, out, 0);
        }
    };
    let text = |s: &str, out: &mut Vec<Span>| {
        spans_of(&[Inline::Text(s.to_owned())], &plain_style, out, 0);
    };
    for block in blocks {
        match block {
            MdBlock::Paragraph(items) => {
                line_break(out);
                spans_of(items, &plain_style, out, 0);
            }
            MdBlock::Heading(_, items) => {
                line_break(out);
                let bold = SpanStyle {
                    weight: 700,
                    ..SpanStyle::default()
                };
                spans_of(items, &bold, out, 0);
            }
            MdBlock::Code(_, code) => {
                line_break(out);
                let code_style = SpanStyle {
                    code: true,
                    ..SpanStyle::default()
                };
                let code = code.strip_suffix('\n').unwrap_or(code);
                spans_of(&[Inline::Text(code.to_owned())], &code_style, out, 0);
            }
            MdBlock::Rule => {}
            MdBlock::Html(src, _) => {
                line_break(out);
                let content = crate::html::parse(src).plain_text();
                text(&content, out);
            }
            MdBlock::Quote(c) | MdBlock::Alert(_, c) => alert_spans(c, out, depth + 1),
            MdBlock::List {
                ordered,
                start,
                items,
                ..
            } => {
                for (i, (task, item)) in items.iter().enumerate() {
                    line_break(out);
                    let marker = match task {
                        Some(true) => "☑ ".to_owned(),
                        Some(false) => "☐ ".to_owned(),
                        None if *ordered => format!("{}. ", start.saturating_add(i as u32)),
                        None => "• ".to_owned(),
                    };
                    text(&marker, out);
                    let mut inner = Vec::new();
                    alert_spans(item, &mut inner, depth + 1);
                    for span in inner {
                        spans_of(&[Inline::Text(span.text)], &span.style, out, 0);
                    }
                }
            }
            MdBlock::Table { rows, .. } => {
                for row in rows {
                    line_break(out);
                    for (c, cell) in row.iter().enumerate() {
                        if c > 0 {
                            text(" | ", out);
                        }
                        spans_of(cell, &plain_style, out, 0);
                    }
                }
            }
        }
    }
}
