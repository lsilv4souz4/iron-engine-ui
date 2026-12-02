use super::*;
use crate::{CellAlign, MarkdownAlert};

// ======================================================================
// Parsed document
// ======================================================================

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MdBlock {
    Paragraph(Vec<Inline>),
    Heading(u8, Vec<Inline>),
    Code(String, String),
    Rule,
    Quote(Vec<MdBlock>),
    /// GitHub alert (`> [!NOTE]`), without the marker line.
    Alert(MarkdownAlert, Vec<MdBlock>),
    List {
        ordered: bool,
        start: u32,
        tight: bool,
        items: Vec<(Option<bool>, Vec<MdBlock>)>,
    },
    /// HTML block (CommonMark types 1 to 7): the literal text of the block, and the type.
    Html(String, u8),
    Table {
        aligns: Vec<CellAlign>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
}

pub(crate) fn parse(text: &str, gfm: bool, html: bool) -> Vec<MdBlock> {
    parse_seeded(text, gfm, html, &mut RefMap::new())
}

/// Like [`parse`], with the link definitions `seed` already known (those
/// of the document's raw blocks).
///
/// The seed is lent to the parser, not copied: a document with many link
/// definitions has many Markdown segments, and a copy per segment made the
/// cost grow with the square of the document. The definitions found
/// in `text` are taken out again, so `seed` is unchanged on return.
pub(super) fn parse_seeded(text: &str, gfm: bool, html: bool, seed: &mut RefMap) -> Vec<MdBlock> {
    let mut parser = BlockParser::new(gfm, html);
    parser.refs = std::mem::take(seed);
    let (nodes, mut refs, added) = parser.run(text);
    let blocks = convert(&nodes, 0, &refs, gfm, html, 0);
    for label in &added {
        refs.remove(label);
    }
    *seed = refs;
    blocks
}

/// Where a streamed text can be cut: the byte offset of a line start
/// and the number of blocks before it.
pub(super) type Cut = (usize, usize);

/// [`parse`] for streaming. `None` when the text defines links (they act
/// on the whole document, so it must be read in full). Otherwise the blocks
/// and, when a blank line comes before the last top-level block, where the
/// text can be cut: the byte offset of the line where that block starts and
/// the number of blocks before it. Text written after the cut changes nothing
/// before it: every earlier top-level block is already closed, and reading
/// from the cut alone gives the same blocks as reading the whole text.
pub(super) fn parse_streamed(
    text: &str,
    gfm: bool,
    html: bool,
    seed: Option<usize>,
) -> Option<Streamed> {
    let mut parser = BlockParser::new(gfm, html);
    parser.seeded = seed.is_some();
    let (mut nodes, refs, added) = parser.run(text);
    if !refs.is_empty() || !added.is_empty() {
        return None;
    }
    let top = nodes
        .first()
        .map(|d| d.children.clone())
        .unwrap_or_default();
    let starts = line_starts(text);
    let cut = match top.as_slice() {
        [.., _, last] => nodes.get(*last).and_then(|n| {
            let line = n.start_line.checked_sub(1)?;
            let start = *starts.get(line)?;
            let before = text.get(*starts.get(line.checked_sub(1)?)?..start)?;
            is_blank(before).then_some((start, top.len() - 1))
        }),
        _ => None,
    };
    // The paragraph read in two parts. With a seed it is the first block
    // (the seed line is its first line, read before: only what follows it is
    // read here); otherwise the last block, when nothing before it can change.
    let para = match seed {
        Some(seed) => {
            let first = *top.first()?;
            let node = nodes.get(first)?;
            let line = text.get(..seed)?;
            let ok = node.kind == Kind::Paragraph
                && node.start_line == 1
                && node.content.len() > seed + 1
                && node.content.get(..seed) == Some(line)
                && node.content.get(seed..=seed) == Some("\n");
            if !ok {
                return None;
            }
            Some((0, first, seed + 1))
        }
        None => {
            let index = top.len().checked_sub(1)?;
            let last = *top.last()?;
            let node = nodes.get(last)?;
            // A paragraph that starts with `[` may still turn out to be a
            // link definition (its title can close lines later).
            let settled_before = index == 0 || cut.is_some_and(|(_, head)| head == index);
            (node.kind == Kind::Paragraph && settled_before && !node.content.starts_with('['))
                .then_some((index, last, 0))
        }
    };
    let Some((index, node, skip)) = para else {
        return Some(split_at_cut(&mut nodes, &top, cut, &refs, gfm, html, None));
    };
    let paragraph = nodes.get(node)?;
    let content = paragraph.content.get(skip..)?;
    let is_last = top.last() == Some(&node);
    let (items, inline_cut) = if is_last {
        InlineParser::new(trim_ws(content), &refs, gfm, html).parse_with_cut()
    } else {
        (
            InlineParser::new(trim_ws(content), &refs, gfm, html).parse(),
            None,
        )
    };
    // The line of the cut: lines of the paragraph before it, then its offset.
    // The block reader keeps each line without its indentation, so the
    // subject starts where the content does and its lines are the lines of
    // the paragraph (after the seed line, with a seed).
    let open = inline_cut.and_then(|(item, at)| {
        if content.starts_with([' ', '\t', '\n', '\r']) {
            return None;
        }
        let line_end = at.checked_sub(1)?;
        let before = content.get(..line_end)?;
        let seed_line = before.get(before.rfind('\n').map_or(0, |p| p + 1)..)?;
        let line_in_para = before.matches('\n').count() + 1 + usize::from(skip > 0);
        let start = *starts.get(paragraph.start_line.checked_sub(1)? + line_in_para)?;
        Some((item, start, seed_line.to_owned()))
    });
    let mut blocks = split_at_cut(&mut nodes, &top, cut, &refs, gfm, html, Some(node));
    // The paragraph left out above goes at its place, in one or two parts.
    let at = index.min(blocks.blocks.len());
    let (parts, open) = match open {
        Some((item, start, seed_line)) => {
            let mut head = items;
            let tail = head.split_off(item.min(head.len()));
            (
                vec![MdBlock::Paragraph(head), MdBlock::Paragraph(tail)],
                Some(ParaCut {
                    at: start,
                    seed: seed_line,
                }),
            )
        }
        None => (vec![MdBlock::Paragraph(items)], None),
    };
    let count = parts.len();
    blocks.blocks.splice(at..at, parts);
    if let (Some((_, head)), Some((_, settled))) = (cut, blocks.cut.as_mut()) {
        if index < head {
            *settled += count;
        }
    }
    blocks.para = Some((at, open));
    Some(blocks)
}

/// What [`parse_streamed`] read.
pub(super) struct Streamed {
    /// The blocks; the paragraph of `para` is in one or two of them.
    pub(super) blocks: Vec<MdBlock>,
    /// Where the text can be cut between top-level blocks.
    pub(super) cut: Option<Cut>,
    /// The index of the paragraph read apart (with a seed, only what
    /// follows the seed line) and, when it is cut, where: then `blocks[i]`
    /// holds the inlines before the cut and `blocks[i + 1]` the rest.
    pub(super) para: Option<(usize, Option<ParaCut>)>,
}

/// Where the reading of a paragraph still being written can start
/// again (see [`InlineParser::parse_with_cut`]).
#[derive(Debug, Clone)]
pub(super) struct ParaCut {
    /// Byte offset, in the text read, of the line where the next reading starts.
    pub(super) at: usize,
    /// The paragraph line before it, as the block reader keeps it.
    pub(super) seed: String,
}

/// The top-level blocks `top` of `nodes` without `skip`, with the number of
/// blocks before the `cut` (as blocks, not nodes).
fn split_at_cut(
    nodes: &mut [Node],
    top: &[usize],
    cut: Option<Cut>,
    refs: &RefMap,
    gfm: bool,
    html: bool,
    skip: Option<usize>,
) -> Streamed {
    let (head, tail) = top.split_at(cut.map_or(0, |(_, head)| head).min(top.len()));
    let mut read = |part: &[usize]| {
        if let Some(doc) = nodes.first_mut() {
            doc.children = part.iter().copied().filter(|n| Some(*n) != skip).collect();
        }
        convert(nodes, 0, refs, gfm, html, 0)
    };
    let mut blocks = read(head);
    let settled = blocks.len();
    blocks.extend(read(tail));
    Streamed {
        blocks,
        cut: cut.map(|(byte, _)| (byte, settled)),
        para: None,
    }
}

/// Byte offset where each line starts, split as `BlockParser::run` splits them.
fn line_starts(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        out.push(i);
        let rest = bytes.get(i..).unwrap_or(&[]);
        match rest.iter().position(|b| matches!(b, b'\n' | b'\r')) {
            Some(p) => {
                let crlf = rest.get(p..p + 2) == Some(&b"\r\n"[..]);
                i += p + if crlf { 2 } else { 1 };
            }
            None => break,
        }
    }
    out
}

pub(super) fn inlines(s: &str, refs: &RefMap, gfm: bool, html: bool) -> Vec<Inline> {
    memo_inlines(s, refs, gfm, html, || {
        InlineParser::new(trim_ws(s), refs, gfm, html).parse()
    })
}

pub(super) fn convert(
    nodes: &[Node],
    n: usize,
    refs: &RefMap,
    gfm: bool,
    html: bool,
    depth: usize,
) -> Vec<MdBlock> {
    let mut out = Vec::new();
    let Some(node) = nodes.get(n) else {
        return out;
    };
    if depth > MAX_DEPTH + 4 {
        return out;
    }
    for &c in &node.children {
        let Some(child) = nodes.get(c) else {
            continue;
        };
        match &child.kind {
            Kind::Paragraph => {
                out.push(MdBlock::Paragraph(inlines(&child.content, refs, gfm, html)))
            }
            Kind::Heading(l) => out.push(MdBlock::Heading(
                *l,
                inlines(&child.content, refs, gfm, html),
            )),
            Kind::Code(_, info) => out.push(MdBlock::Code(info.clone(), child.content.clone())),
            Kind::Rule => out.push(MdBlock::Rule),
            Kind::Html(t) => out.push(MdBlock::Html(child.content.clone(), *t)),
            Kind::Quote => {
                let mut body = convert(nodes, c, refs, gfm, html, depth + 1);
                match alert_marker(nodes, child, gfm && depth == 0) {
                    Some((kind, rest)) => {
                        // The first block is the paragraph with the marker.
                        let tail = body.split_off(1.min(body.len()));
                        let mut blocks = Vec::new();
                        if !rest.trim().is_empty() {
                            blocks.push(MdBlock::Paragraph(inlines(&rest, refs, gfm, html)));
                        }
                        blocks.extend(tail);
                        out.push(MdBlock::Alert(kind, blocks));
                    }
                    None => out.push(MdBlock::Quote(body)),
                }
            }
            Kind::List(data) => {
                let items = child
                    .children
                    .iter()
                    .map(|&it| {
                        let task = match nodes.get(it).map(|x| &x.kind) {
                            Some(Kind::Item(_, t)) => *t,
                            _ => None,
                        };
                        (task, convert(nodes, it, refs, gfm, html, depth + 1))
                    })
                    .collect();
                out.push(MdBlock::List {
                    ordered: data.ordered,
                    start: data.start,
                    tight: data.tight,
                    items,
                });
            }
            Kind::Table(aligns, rows) => out.push(MdBlock::Table {
                aligns: aligns.clone(),
                rows: rows
                    .iter()
                    .map(|r| {
                        r.iter()
                            .map(|cell| inlines(cell, refs, gfm, html))
                            .collect()
                    })
                    .collect(),
            }),
            Kind::Document | Kind::Item(..) => {}
        }
    }
    out
}

/// GitHub alert marker (`[!NOTE]`, case-insensitive)
/// alone on the first line of the first paragraph of the quote `quote`.
/// Returns the kind and the rest of the paragraph. Only valid with `enabled` (GFM, top
/// level of the document, as on GitHub).
fn alert_marker(nodes: &[Node], quote: &Node, enabled: bool) -> Option<(MarkdownAlert, String)> {
    if !enabled {
        return None;
    }
    let first = nodes.get(*quote.children.first()?)?;
    if !matches!(first.kind, Kind::Paragraph) {
        return None;
    }
    let (line, rest) = first
        .content
        .split_once('\n')
        .unwrap_or((&first.content, ""));
    let marker = line.trim().strip_prefix("[!")?.strip_suffix(']')?;
    Some((MarkdownAlert::from_marker(marker)?, rest.to_owned()))
}
