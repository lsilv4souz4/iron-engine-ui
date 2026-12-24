use super::inline::match_entity;
use crate::{Block, BlockKind, CellAlign, RichText, Span, SpanStyle};

// ======================================================================
// Export to Markdown
// ======================================================================

pub(super) fn escape_md(text: &str, at_line_start: bool, in_table: bool, out: &mut String) {
    let mut line_start = at_line_start;
    // Digits seen since the line start, while nothing else was seen.
    let mut only_digits = at_line_start;
    let mut digits = 0_usize;
    for (at, c) in text.char_indices() {
        if line_start && matches!(c, '#' | '>' | '-' | '+' | '=') {
            out.push('\\');
        }
        // `1.` or `1)` after a line break would open a list inside a
        // paragraph, so the marker is escaped.
        if only_digits && digits > 0 && matches!(c, '.' | ')') {
            out.push('\\');
        }
        match c {
            '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '~' => {
                out.push('\\');
                out.push(c);
            }
            // The reader decodes an entity such as `&amp;` back into text,
            // so an ampersand that starts one is written as `\&`.
            '&' if match_entity(text.get(at..).unwrap_or("")).is_some() => out.push_str("\\&"),
            '|' if in_table => out.push_str("\\|"),
            '\n' => {
                if in_table {
                    out.push(' ');
                } else {
                    out.push_str("\\\n");
                }
            }
            _ => out.push(c),
        }
        if c == '\n' {
            line_start = true;
            only_digits = true;
            digits = 0;
        } else {
            line_start = false;
            if only_digits && c.is_ascii_digit() {
                digits += 1;
            } else {
                only_digits = false;
            }
        }
    }
}

pub(super) fn export_text(text: &str, at_start: bool, in_table: bool, out: &mut String) {
    // Writes the digits of "1." at the start without duplicating them.
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    if at_start
        && digits > 0
        && text
            .get(digits..)
            .is_some_and(|r| r.starts_with('.') || r.starts_with(')'))
    {
        out.push_str(text.get(..digits).unwrap_or(""));
        out.push('\\');
        escape_md(text.get(digits..).unwrap_or(""), false, in_table, out);
    } else {
        let mut tmp = String::new();
        escape_md(text, at_start, in_table, &mut tmp);
        out.push_str(&tmp);
    }
}

pub(super) fn spans_md(spans: &[Span], in_table: bool, out: &mut String) {
    let mut i = 0;
    let start_len = out.len();
    while i < spans.len() {
        let Some(span) = spans.get(i) else {
            break;
        };
        // Adjacent spans with the same link become one link.
        if let Some(href) = &span.style.link {
            let mut j = i;
            while spans
                .get(j)
                .is_some_and(|s| s.style.link.as_ref() == Some(href))
            {
                j += 1;
            }
            out.push('[');
            let group = spans.get(i..j).unwrap_or_default();
            for (k, s) in group.iter().enumerate() {
                let mut plain_style = s.clone();
                plain_style.style.link = None;
                let follow = match group.get(k + 1) {
                    Some(next) => first_out(next),
                    None => Some(']'),
                };
                span_md(&plain_style, false, in_table, follow, out);
            }
            out.push_str("](");
            // A `(` is encoded too, or the reader closes the destination early.
            out.push_str(
                &href
                    .replace(' ', "%20")
                    .replace('(', "%28")
                    .replace(')', "%29"),
            );
            out.push(')');
            i = j;
            continue;
        }
        let at_start = out.len() == start_len || out.ends_with('\n');
        let follow = spans.get(i + 1).and_then(first_out);
        span_md(span, at_start, in_table, follow, out);
        i += 1;
    }
}

/// The first character that the span writes to the Markdown output. It tells
/// the next span's marks whether a letter or digit touches them.
fn first_out(span: &Span) -> Option<char> {
    let st = &span.style;
    if st.link.is_some() {
        return Some('[');
    }
    if st.code && !st.raw {
        return Some('`');
    }
    if !st.raw && !wrap_of(st).is_empty() {
        return Some('*');
    }
    span.text.chars().next()
}

/// The marks of bold, italic and strike, outermost first.
fn wrap_of(st: &SpanStyle) -> String {
    let mut wrap = String::new();
    if st.is_bold() {
        wrap.push_str("**");
    }
    if st.italic {
        wrap.push('*');
    }
    if st.strike {
        wrap.push_str("~~");
    }
    wrap
}

/// Punctuation or symbol: not a letter, digit or space.
fn is_punct_like(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace()
}

/// `follow` is the first character written after this span, if any. It
/// decides whether the marks can close or open next to a letter.
pub(super) fn span_md(
    span: &Span,
    at_start: bool,
    in_table: bool,
    follow: Option<char>,
    out: &mut String,
) {
    let st = &span.style;
    let text = span.text.as_str();
    if st.raw {
        // A raw span comes out as it is (no escapes, no marks).
        out.push_str(text);
        return;
    }
    // Four or more spaces at the start of a paragraph line read back as a
    // code block, so they are written as character references (C-minor).
    let spaces = text.len() - text.trim_start_matches(' ').len();
    if at_start && !st.code && spaces >= 4 {
        out.push_str(&"&#32;".repeat(spaces));
        let rest = Span {
            text: text.get(spaces..).unwrap_or("").to_owned(),
            style: st.clone(),
        };
        span_md(&rest, false, in_table, follow, out);
        return;
    }
    let wrap = wrap_of(st);
    if st.code {
        let run = longest_run(text, '`') + 1;
        let fence = "`".repeat(run);
        // The reader strips one space from each side of a code span whose
        // text has spaces at both ends, so such text gets one extra pair.
        let pad = text.starts_with('`')
            || text.ends_with('`')
            || (text.starts_with(' ') && text.ends_with(' ') && !text.trim_matches(' ').is_empty());
        // The marks go outside the fence, so bold code keeps its bold.
        out.push_str(&wrap);
        out.push_str(&fence);
        if pad {
            out.push(' ');
        }
        out.push_str(&text.replace('\n', " "));
        if pad {
            out.push(' ');
        }
        out.push_str(&fence);
        out.push_str(&wrap.chars().rev().collect::<String>());
        return;
    }
    let lead = text.len() - text.trim_start().len();
    let trail = text.len() - text.trim_end().len();
    let core = text.trim();
    if core.is_empty() || wrap.is_empty() {
        export_text(text, at_start, in_table, out);
        return;
    }
    // A closing `**` after punctuation is not right-flanking when a letter
    // follows it, so punctuation at the edge of the core is written outside
    // the marks in that case. An opening mark after a letter needs the same
    //. The punctuation is then not bold; the rest of the span is.
    let prev_alnum = out.chars().last().is_some_and(char::is_alphanumeric);
    let follow_alnum = follow.is_some_and(char::is_alphanumeric);
    let lead_len = if prev_alnum {
        core.len() - core.trim_start_matches(is_punct_like).len()
    } else {
        0
    };
    let rest = core.get(lead_len..).unwrap_or("");
    let trail_len = if follow_alnum {
        rest.len() - rest.trim_end_matches(is_punct_like).len()
    } else {
        0
    };
    let mid = rest.get(..rest.len() - trail_len).unwrap_or("");
    if mid.is_empty() {
        export_text(text, at_start, in_table, out);
        return;
    }
    let lead_ws = text.get(..lead).unwrap_or("");
    let trail_ws = text.get(text.len() - trail..).unwrap_or("");
    let lead_punct = core.get(..lead_len).unwrap_or("");
    let trail_punct = rest.get(rest.len() - trail_len..).unwrap_or("");
    out.push_str(lead_ws);
    export_text(lead_punct, at_start && lead_ws.is_empty(), in_table, out);
    out.push_str(&wrap);
    export_text(mid, false, in_table, out);
    out.push_str(&wrap.chars().rev().collect::<String>());
    export_text(trail_punct, false, in_table, out);
    out.push_str(trail_ws);
}

pub(super) fn longest_run(text: &str, c: char) -> usize {
    let mut best = 0;
    let mut cur = 0;
    for ch in text.chars() {
        if ch == c {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

pub(super) fn is_list(kind: BlockKind) -> bool {
    matches!(
        kind,
        BlockKind::ListItem { .. } | BlockKind::TaskItem { .. }
    )
}

/// Same list kind (ordered or not): consecutive items stay together.
pub(super) fn same_list(a: BlockKind, b: BlockKind) -> bool {
    let ordered = |k| matches!(k, BlockKind::ListItem { ordered: true, .. });
    is_list(a) && is_list(b) && ordered(a) == ordered(b)
}

pub(crate) fn export(doc: &RichText) -> String {
    let mut out = String::new();
    let mut prev: Option<BlockKind> = None;
    let mut i = 0;
    let blocks = &doc.blocks;
    while let Some(block) = blocks.get(i) {
        if let Some(p) = prev {
            let tight = same_list(p, block.kind)
                || (matches!(p, BlockKind::TableCell { .. })
                    && matches!(block.kind, BlockKind::TableCell { .. }));
            out.push_str(if tight { "\n" } else { "\n\n" });
            if p == BlockKind::Quote && block.kind == BlockKind::Quote {
                // Consecutive quotes continue in the same quote.
                out.pop();
                out.push_str(">\n");
            }
        }
        let indent = "    ".repeat(usize::from(block.depth));
        match block.kind {
            BlockKind::Heading(l) => {
                out.push_str(&"#".repeat(usize::from(l.clamp(1, 6))));
                out.push(' ');
                // A heading is one line, so a line break inside it becomes a
                // space and does not end the heading.
                let one_line: Vec<Span> = block
                    .spans
                    .iter()
                    .map(|s| {
                        let mut s = s.clone();
                        s.text = s.text.replace('\n', " ");
                        s
                    })
                    .collect();
                let mut body = String::new();
                spans_md(&one_line, false, &mut body);
                // A `#` at the end of the text would be read as the closing
                // run of the heading, so it is escaped.
                let core_len = body.trim_end_matches(' ').len();
                if body.get(..core_len).is_some_and(|c| c.ends_with('#')) {
                    body.insert(core_len - 1, '\\');
                }
                out.push_str(&body);
            }
            BlockKind::ListItem { ordered, number } => {
                out.push_str(&indent);
                if ordered {
                    out.push_str(&format!("{number}. "));
                } else {
                    out.push_str("- ");
                }
                spans_md(&block.spans, false, &mut out);
            }
            BlockKind::TaskItem { checked } => {
                out.push_str(&indent);
                out.push_str(if checked { "- [x] " } else { "- [ ] " });
                spans_md(&block.spans, false, &mut out);
            }
            BlockKind::Quote => {
                let prefix = "> ".repeat(usize::from(block.depth) + 1);
                let mut body = String::new();
                spans_md(&block.spans, false, &mut body);
                for (k, line) in body.split('\n').enumerate() {
                    if k > 0 {
                        out.push('\n');
                    }
                    out.push_str(&prefix);
                    out.push_str(line);
                }
            }
            BlockKind::Alert(kind) => {
                out.push_str("> [!");
                out.push_str(kind.marker());
                out.push(']');
                let mut body = String::new();
                spans_md(&block.spans, false, &mut body);
                if !body.is_empty() {
                    for line in body.split('\n') {
                        out.push_str("\n> ");
                        out.push_str(line);
                    }
                }
            }
            BlockKind::CodeBlock | BlockKind::FencedCode(_) => {
                let text = block.text();
                let fence = "`".repeat((longest_run(&text, '`') + 1).max(3));
                let lang = match block.kind {
                    BlockKind::FencedCode(l) => l.as_str().to_owned(),
                    _ => String::new(),
                };
                let ind = indent.as_str();
                out.push_str(ind);
                out.push_str(&fence);
                out.push_str(&lang);
                out.push('\n');
                for line in text.split('\n') {
                    out.push_str(ind);
                    out.push_str(line);
                    out.push('\n');
                }
                out.push_str(ind);
                out.push_str(&fence);
            }
            BlockKind::Rule => out.push_str("---"),
            // The raw block goes out byte by byte.
            BlockKind::Raw => out.push_str(&block.text()),
            BlockKind::Image => {
                out.push_str(&indent);
                out.push_str("![");
                export_text(&block.text(), false, false, &mut out);
                out.push_str("](");
                out.push_str(&block.image_src().unwrap_or("").replace(' ', "%20"));
                out.push(')');
            }
            BlockKind::TableCell { .. } => {
                // The whole table at once.
                let start = i;
                let mut rows: Vec<Vec<&Block>> = Vec::new();
                let mut aligns: Vec<CellAlign> = Vec::new();
                while let Some(b) = blocks.get(i) {
                    let BlockKind::TableCell { column, align, .. } = b.kind else {
                        break;
                    };
                    if column == 0 || rows.is_empty() {
                        rows.push(Vec::new());
                    }
                    if rows.len() == 1 {
                        aligns.push(align);
                    }
                    if let Some(r) = rows.last_mut() {
                        r.push(b);
                    }
                    i += 1;
                }
                let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
                aligns.resize(cols, CellAlign::None);
                for (r, row) in rows.iter().enumerate() {
                    if r > 0 {
                        out.push('\n');
                    }
                    out.push('|');
                    for c in 0..cols {
                        out.push(' ');
                        if let Some(cell) = row.get(c) {
                            spans_md(&cell.spans, true, &mut out);
                        }
                        out.push_str(" |");
                    }
                    if r == 0 {
                        out.push_str("\n|");
                        for a in &aligns {
                            out.push_str(match a {
                                CellAlign::Left => " :-- |",
                                CellAlign::Center => " :-: |",
                                CellAlign::Right => " --: |",
                                CellAlign::None => " --- |",
                            });
                        }
                    }
                }
                prev = blocks.get(start).map(|b| b.kind);
                if i == start {
                    i += 1;
                }
                continue;
            }
            _ => {
                out.push_str(&indent);
                let mut body = String::new();
                spans_md(&block.spans, false, &mut body);
                out.push_str(&body.replace("\\\n", &format!("\\\n{indent}")));
            }
        }
        prev = Some(block.kind);
        i += 1;
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}
