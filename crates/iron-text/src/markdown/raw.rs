//! Whatever the rich-text model does not represent stays raw.
//!
//! Before the block analysis, the text is split into Markdown chunks and
//! **raw blocks**: front matter (`---` … `---` at the start of the document),
//! footnote definitions (`[^1]: …`, with their continuation lines),
//! link definitions (`[x]: url "title"`), block HTML (CommonMark types 1 to 7,
//! including `<!-- … -->` comments). A raw block only
//! starts at the top level, at the start of a block (start of the document,
//! after a blank line, an ATX heading or the end of a code
//! fence) and at column 0; inside fenced code nothing is raw. Raw blocks
//! become [`BlockKind::Raw`](crate::BlockKind::Raw) with the
//! source text; the Markdown chunks go on to the common parser,
//! with the link definitions of the raw blocks valid across the whole document.
//!
//! Also here: the recognition of embedded HTML and of footnote references
//! inside paragraphs (they become raw spans, see
//! [`SpanStyle::raw`](crate::SpanStyle::raw)).

use super::*;
use std::ops::Range;

/// A chunk of the document: byte range in the source text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Segment {
    /// Plain Markdown (whole lines, with the `\n`).
    Markdown(Range<usize>),
    /// Raw block (without the trailing `\n`).
    Raw(Range<usize>),
}

/// Tags of CommonMark type 6 HTML blocks.
pub(super) const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

/// Tags of type 1 HTML blocks (they end at the closing tag).
const RAW_TEXT_TAGS: &[&str] = &["pre", "script", "style", "textarea"];

/// How a raw block ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// On the line that contains the text (inclusive).
    Contains(&'static str),
    /// At the closing tag of one of the [`RAW_TEXT_TAGS`].
    CloseTag,
    /// Before the next blank line.
    Blank,
    /// Footnote: before a blank line followed by a line without
    /// 4-space indentation.
    Footnote,
}

/// Tag name at the start of `s` (letters, digits and `-`), in lowercase.
pub(super) fn tag_name(s: &str) -> Option<(String, usize)> {
    let first = s.chars().next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    let n = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(s.len());
    Some((s.get(..n)?.to_ascii_lowercase(), n))
}

/// Length of an opening tag (`<a b="c">`, `<br/>`) or of a
/// closing tag (`</a>`) at the start of `s`, or 0.
pub(super) fn tag_len(s: &str) -> usize {
    tag_scan(s).unwrap_or(0)
}

/// [`tag_len`], or why there is no tag: `Err(true)` when the text ended
/// before the tag could (text written later may complete it), `Err(false)`
/// when a character rules it out.
pub(super) fn tag_scan(s: &str) -> Result<usize, bool> {
    let Some(rest) = s.strip_prefix('<') else {
        return Err(false);
    };
    if let Some(close) = rest.strip_prefix('/') {
        let Some((_, n)) = tag_name(close) else {
            return Err(close.is_empty());
        };
        let after = close.get(n..).unwrap_or("");
        let ws = after.len() - after.trim_start().len();
        return match after.get(ws..) {
            Some(a) if a.starts_with('>') => Ok(2 + n + ws + 1),
            Some(a) => Err(a.is_empty()),
            None => Err(false),
        };
    }
    let Some((_, n)) = tag_name(rest) else {
        return Err(rest.is_empty());
    };
    let mut i = 1 + n;
    let bytes = s.as_bytes();
    loop {
        let ws = s.get(i..).map_or(0, |r| {
            r.len() - r.trim_start_matches([' ', '\t', '\n']).len()
        });
        match bytes.get(i + ws) {
            None => return Err(true),
            Some(b'>') => return Ok(i + ws + 1),
            Some(b'/') if bytes.get(i + ws + 1) == Some(&b'>') => return Ok(i + ws + 2),
            Some(b'/') if i + ws + 1 == bytes.len() => return Err(true),
            Some(c) if ws > 0 && (c.is_ascii_alphabetic() || matches!(c, b'_' | b':')) => {
                // Attribute: a name and, maybe, `= value`.
                i += ws;
                while bytes.get(i).is_some_and(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, b'_' | b':' | b'.' | b'-')
                }) {
                    i += 1;
                }
                let save = i;
                let ws = s.get(i..).map_or(0, |r| {
                    r.len() - r.trim_start_matches([' ', '\t', '\n']).len()
                });
                if bytes.get(i + ws) != Some(&b'=') {
                    i = save;
                    continue;
                }
                i += ws + 1;
                let ws = s.get(i..).map_or(0, |r| {
                    r.len() - r.trim_start_matches([' ', '\t', '\n']).len()
                });
                i += ws;
                match bytes.get(i) {
                    Some(q @ (b'"' | b'\'')) => {
                        let Some(end) = s.get(i + 1..).and_then(|r| r.find(char::from(*q))) else {
                            return Err(true);
                        };
                        i += end + 2;
                    }
                    Some(_) => {
                        let start = i;
                        while bytes.get(i).is_some_and(|c| {
                            !c.is_ascii_whitespace()
                                && !matches!(c, b'"' | b'\'' | b'=' | b'<' | b'>' | b'`')
                        }) {
                            i += 1;
                        }
                        if i == start {
                            return Err(false);
                        }
                    }
                    None => return Err(true),
                }
            }
            _ => return Err(false),
        }
    }
}

/// May the embedded HTML that [`html_inline_len_memo`] did not find at
/// the start of `s` still come with text written after `s`?
pub(super) fn html_inline_open(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('<') else {
        return false;
    };
    // A comment, instruction, declaration or CDATA waits for its closer,
    // however far (taken as open for any `<!` and `<?`, a safe superset).
    rest.is_empty() || rest.starts_with(['!', '?']) || tag_scan(s) == Err(true)
}

/// Length of the embedded HTML at the start of `s` (opening or
/// closing tag, comment, instruction `<?…?>`, declaration `<!X…>` or
/// `<![CDATA[…]]>`), or 0.
#[cfg(test)]
pub(super) fn html_inline_len(s: &str) -> usize {
    html_inline_len_memo(s, &mut CloseMemo::default())
}

/// For each closer of an embedded-HTML construct, the length of the text after
/// the opener in the last search that found no closer (0: none failed yet).
/// The reader only moves forward, so a later search over a shorter rest of
/// the same text cannot find it either; remembering the failure keeps a run
/// of unclosed `<!--` linear.
#[derive(Debug, Default)]
pub(super) struct CloseMemo {
    comment: usize,
    instruction: usize,
    cdata: usize,
    declaration: usize,
}

/// `rest.find(close)`, skipped when `slot` already says there is no closer.
fn find_close(rest: &str, close: &str, slot: &mut usize) -> Option<usize> {
    if rest.len() <= *slot {
        return None;
    }
    let found = rest.find(close);
    if found.is_none() {
        *slot = rest.len();
    }
    found
}

/// Like `html_inline_len`, for the rests of one text read from the start to
/// the end with the same `memo`.
pub(super) fn html_inline_len_memo(s: &str, memo: &mut CloseMemo) -> usize {
    if let Some(rest) = s.strip_prefix("<!--") {
        // CommonMark 0.31: `<!-->` and `<!--->` are complete comments.
        if rest.starts_with('>') {
            return 5;
        }
        if rest.starts_with("->") {
            return 6;
        }
        return find_close(rest, "-->", &mut memo.comment).map_or(0, |i| 4 + i + 3);
    }
    if let Some(rest) = s.strip_prefix("<?") {
        return find_close(rest, "?>", &mut memo.instruction).map_or(0, |i| 2 + i + 2);
    }
    if let Some(rest) = s.strip_prefix("<![CDATA[") {
        return find_close(rest, "]]>", &mut memo.cdata).map_or(0, |i| 9 + i + 3);
    }
    if let Some(rest) = s.strip_prefix("<!") {
        if rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return find_close(rest, ">", &mut memo.declaration).map_or(0, |i| 2 + i + 1);
        }
    }
    tag_len(s)
}

/// Length of a footnote reference (`[^label]`, without
/// spaces or brackets in the label) at the start of `s`, or 0.
pub(super) fn footnote_ref_len(s: &str) -> usize {
    let Some(rest) = s.strip_prefix("[^") else {
        return 0;
    };
    let n = rest
        .find(|c: char| c == ']' || c == '[' || c.is_whitespace())
        .unwrap_or(rest.len());
    if n > 0 && rest.get(n..).is_some_and(|r| r.starts_with(']')) {
        n + 3
    } else {
        0
    }
}

/// How the raw block that starts at line `line` (column 0) ends, if
/// one starts.
fn raw_start(line: &str, html: bool) -> Option<End> {
    if line.starts_with("[^") {
        let n = footnote_ref_len(line);
        return (n > 0 && line.get(n..).is_some_and(|r| r.starts_with(':')))
            .then_some(End::Footnote);
    }
    if html {
        // Embedded HTML is read by the block reader, not kept raw.
        return None;
    }
    let rest = line.strip_prefix('<')?;
    if rest.starts_with("!--") {
        return Some(End::Contains("-->"));
    }
    if rest.starts_with('?') {
        return Some(End::Contains("?>"));
    }
    if rest.starts_with("![CDATA[") {
        return Some(End::Contains("]]>"));
    }
    if rest.starts_with('!')
        && rest
            .get(1..)
            .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_alphabetic()))
    {
        return Some(End::Contains(">"));
    }
    let closing = rest.starts_with('/');
    let (name, n) = tag_name(rest.strip_prefix('/').unwrap_or(rest))?;
    let after = rest.get(usize::from(closing) + n..).unwrap_or("");
    let boundary =
        after.is_empty() || after.starts_with([' ', '\t', '>']) || after.starts_with("/>");
    if !closing
        && RAW_TEXT_TAGS.contains(&name.as_str())
        && (after.is_empty() || after.starts_with([' ', '\t', '>']))
    {
        return Some(End::CloseTag);
    }
    if BLOCK_TAGS.contains(&name.as_str()) && boundary {
        return Some(End::Blank);
    }
    // Type 7: a complete tag alone on the line.
    let len = tag_len(line);
    (len > 0
        && line.get(len..).is_some_and(|r| r.trim().is_empty())
        && !RAW_TEXT_TAGS.contains(&name.as_str()))
    .then_some(End::Blank)
}

/// Does line `line` close the block that ends at `end`?
fn closes(line: &str, end: End) -> bool {
    match end {
        End::Contains(text) => line.contains(text),
        End::CloseTag => {
            let lower = line.to_ascii_lowercase();
            RAW_TEXT_TAGS
                .iter()
                .any(|t| lower.contains(&format!("</{t}>")))
        }
        End::Blank | End::Footnote => false,
    }
}

fn is_blank_line(line: &str) -> bool {
    line.trim().is_empty()
}

/// Code fence (```` ``` ```` or `~~~`, up to 3 spaces of indentation): the
/// character and the length.
fn fence_of(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let ch = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = t.chars().take_while(|c| *c == ch).count();
    (n >= 3).then_some((ch, n))
}

/// Splits `text` into Markdown chunks and raw blocks (see the module).
pub(super) fn split(text: &str, html: bool) -> Vec<Segment> {
    // Lines: (start, end without the break, end with the break). The break is
    // LF, CRLF or a lone CR (CommonMark 2.1).
    let mut lines: Vec<(usize, usize, usize)> = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '\n' || c == '\r' {
            let mut full = i + 1;
            if c == '\r' && chars.peek().is_some_and(|&(_, next)| next == '\n') {
                chars.next();
                full += 1;
            }
            lines.push((start, i, full));
            start = full;
        }
    }
    if start < text.len() {
        lines.push((start, text.len(), text.len()));
    }
    let line = |i: usize| -> &str {
        lines
            .get(i)
            .and_then(|&(s, e, _)| text.get(s..e))
            .unwrap_or("")
    };
    let mut out = Vec::new();
    let mut md_start = 0;
    let mut i = 0;
    let mut fence: Option<(char, usize)> = None;
    let mut block_start = true;
    let push_raw = |out: &mut Vec<Segment>, md_start: usize, from: usize, to: usize| {
        let (Some(&(s, _, _)), Some(&(_, e, _))) = (lines.get(from), lines.get(to)) else {
            return;
        };
        if md_start < s {
            out.push(Segment::Markdown(md_start..s));
        }
        out.push(Segment::Raw(s..e));
    };
    // Front matter.
    if line(0).trim_end() == "---" {
        if let Some(close) = (1..lines.len()).find(|&j| matches!(line(j).trim_end(), "---" | "..."))
        {
            push_raw(&mut out, md_start, 0, close);
            md_start = lines.get(close).map_or(text.len(), |l| l.2);
            i = close + 1;
        }
    }
    while i < lines.len() {
        let l = line(i);
        if let Some((ch, n)) = fence {
            if fence_of(l).is_some_and(|(c, m)| c == ch && m >= n)
                && l.trim().chars().all(|c| c == ch)
            {
                fence = None;
                block_start = true;
            }
            i += 1;
            continue;
        }
        if let Some(f) = fence_of(l) {
            fence = Some(f);
            i += 1;
            continue;
        }
        let start_here = block_start && !l.starts_with([' ', '\t']);
        let end = if start_here { raw_start(l, html) } else { None };
        let found = match end {
            Some(end) => raw_end(i, end, &line, lines.len()),
            None if start_here && l.starts_with('[') => ref_defs_end(i, text, &lines),
            None => None,
        };
        if let Some(last) = found {
            push_raw(&mut out, md_start, i, last);
            md_start = lines.get(last).map_or(text.len(), |l| l.2);
            i = last + 1;
            block_start = true;
            continue;
        }
        block_start = is_blank_line(l) || l.trim_start_matches(' ').starts_with('#');
        i += 1;
    }
    if md_start < text.len() || out.is_empty() {
        out.push(Segment::Markdown(md_start..text.len()));
    }
    out
}

/// Last line of the raw block that starts at line `first`.
fn raw_end<'a>(
    first: usize,
    end: End,
    line: &impl Fn(usize) -> &'a str,
    count: usize,
) -> Option<usize> {
    match end {
        End::Contains(_) | End::CloseTag => {
            // The closer counts after the opener (on the same line too).
            let opener = line(first);
            let skip = match end {
                End::Contains("-->") => 4,
                End::Contains(_) => 2,
                _ => 1,
            };
            if closes(opener.get(skip..).unwrap_or(""), end) {
                return Some(first);
            }
            Some(
                (first + 1..count)
                    .find(|&j| closes(line(j), end))
                    .unwrap_or(count.saturating_sub(1)),
            )
        }
        End::Blank => Some(
            (first + 1..count)
                .find(|&j| is_blank_line(line(j)))
                .map_or(count.saturating_sub(1), |j| j - 1),
        ),
        End::Footnote => {
            let mut last = first;
            let mut j = first + 1;
            while j < count {
                let l = line(j);
                if !is_blank_line(l) {
                    last = j;
                    j += 1;
                    continue;
                }
                // Blank lines: the note continues if the next line with text is
                // indented by 4 spaces (or a tab).
                let next = (j..count).find(|&k| !is_blank_line(line(k)));
                match next {
                    Some(k) if line(k).starts_with("    ") || line(k).starts_with('\t') => {
                        last = k;
                        j = k + 1;
                    }
                    _ => break,
                }
            }
            Some(last)
        }
    }
}

/// Link definitions followed from line `first`: the last line
/// of them, if the start of the paragraph is one or more definitions.
fn ref_defs_end(first: usize, text: &str, lines: &[(usize, usize, usize)]) -> Option<usize> {
    let &(start, _, _) = lines.get(first)?;
    let last_para = (first..lines.len())
        .take_while(|&j| {
            lines
                .get(j)
                .and_then(|&(s, e, _)| text.get(s..e))
                .is_some_and(|l| !is_blank_line(l))
        })
        .last()?;
    let end = lines.get(last_para).map_or(text.len(), |l| l.2);
    let para = text.get(start..end)?;
    let mut refs = RefMap::new();
    let mut used = 0;
    loop {
        let n = InlineParser::parse_reference(para.get(used..).unwrap_or(""), &mut refs, true);
        if n == 0 {
            break;
        }
        used += n;
    }
    if used == 0 {
        return None;
    }
    // The last line, consumed whole.
    (first..=last_para)
        .take_while(|&j| {
            lines
                .get(j)
                .is_some_and(|l| l.2 - start <= used || l.1 - start <= used)
        })
        .last()
}

/// Link definitions of the raw blocks of `text` (valid across the whole document).
pub(super) fn raw_refs(text: &str, segments: &[Segment]) -> RefMap {
    let mut refs = RefMap::new();
    for segment in segments {
        let Segment::Raw(range) = segment else {
            continue;
        };
        let Some(raw) = text.get(range.clone()) else {
            continue;
        };
        if raw.starts_with('[') && !raw.starts_with("[^") {
            let mut used = 0;
            let body = format!("{raw}\n");
            loop {
                let n =
                    InlineParser::parse_reference(body.get(used..).unwrap_or(""), &mut refs, true);
                if n == 0 {
                    break;
                }
                used += n;
            }
        }
    }
    refs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_missing_closer_does_not_hide_a_later_closer() {
        // The memo is per text and the reader moves forward: after a failed
        // search, a shorter rest (further on) is skipped; a closer that
        // exists is still found from every earlier opener.
        let mut memo = CloseMemo::default();
        let text = "<!-- a <!-- b";
        assert_eq!(html_inline_len_memo(text, &mut memo), 0);
        assert_eq!(
            html_inline_len_memo(text.get(7..).unwrap_or(""), &mut memo),
            0
        );
        let closed = "<!-- a <!-- b -->";
        let mut memo = CloseMemo::default();
        assert_eq!(html_inline_len_memo(closed, &mut memo), closed.len());
        assert_eq!(
            html_inline_len_memo(closed.get(7..).unwrap_or(""), &mut memo),
            closed.len() - 7
        );
        for (open, close) in [("<?", "?>"), ("<![CDATA[", "]]>"), ("<!A", ">")] {
            let mut memo = CloseMemo::default();
            let text = format!("{open}x{open}y");
            assert_eq!(html_inline_len_memo(&text, &mut memo), 0, "{text}");
            assert_eq!(
                html_inline_len_memo(text.get(open.len() + 1..).unwrap_or(""), &mut memo),
                0
            );
            // A different text needs its own memo.
            let mut memo = CloseMemo::default();
            let text = format!("{open}x{close}");
            assert_eq!(html_inline_len_memo(&text, &mut memo), text.len(), "{text}");
        }
    }

    #[test]
    fn inline_html_and_footnote_lengths() {
        assert_eq!(html_inline_len("<sub>2</sub>"), 5);
        assert_eq!(html_inline_len("</sub> x"), 6);
        assert_eq!(html_inline_len("<a href=\"x\" title='y'>"), 22);
        assert_eq!(html_inline_len("<br/>"), 5);
        assert_eq!(html_inline_len("<!-- c -->x"), 10);
        assert_eq!(html_inline_len("< a>"), 0);
        assert_eq!(html_inline_len("<a"), 0);
        assert_eq!(footnote_ref_len("[^1]."), 4);
        assert_eq!(footnote_ref_len("[^a b]"), 0);
        assert_eq!(footnote_ref_len("[^]"), 0);
    }
}
