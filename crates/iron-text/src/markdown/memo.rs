//! Reuse of the analysis between versions of the same document.
//!
//! The block phase runs in full (it is linear and cheap); what costs is the inline
//! phase and the highlighting of fenced code. Both depend only on the text of the
//! leaf (and, for inlines, on the document's link definitions and on the GFM
//! mode). During [`to_rich_text_reusing`], each leaf looks up the result of the
//! previous version by its text; whatever was not used in this analysis is dropped from
//! memory at the end.
//!
//! A document that grows at the end (a reply streaming in) also keeps its
//! blocks. [`update_rich_text_reusing_with_policy`] remembers where the text can
//! be cut (the start of the last top-level block, after a blank line) and, while
//! the text before the cut does not change, reads again only from there.

use super::*;
use crate::Span;
use std::cell::RefCell;
use std::collections::HashMap;

/// Results stored from the previous analysis (see the module).
#[derive(Debug, Default)]
pub struct ParseMemo {
    inlines: HashMap<(String, bool, bool), Vec<Inline>>,
    code: HashMap<(String, String), Vec<Span>>,
    /// Keys used in the analysis in progress (the rest is dropped at the end).
    used_inlines: Vec<(String, bool, bool)>,
    used_code: Vec<(String, String)>,
    /// Leaves analyzed again (inline or highlighting) in the last analysis.
    pub(crate) misses: usize,
    /// The settled start of the document, for the next update.
    settled: Option<Settled>,
    /// Bytes of source read by the last analysis.
    reread: usize,
    /// Spans of the first changed block kept by the last update.
    kept_spans: usize,
}

/// The start of the document that text written later cannot change.
#[derive(Debug)]
struct Settled {
    /// The source up to the cut (a line start).
    head: String,
    /// Blocks made from `head` (with `open`, the blocks before the
    /// paragraph it cuts, which is the next block).
    blocks: usize,
    /// Policy of the analysis.
    policy: crate::ContentPolicy,
    /// The cut is inside the last top-level paragraph, still open.
    open: Option<Open>,
}

/// A cut inside a top-level paragraph still being written.
#[derive(Debug)]
struct Open {
    /// Where the paragraph starts in `head` (a cut between top-level blocks).
    start: usize,
    /// The paragraph line before the cut, as the block reader keeps it.
    seed: String,
    /// Spans of the paragraph's block made from `head`: the first `spans`,
    /// the last of them with `last_len` bytes.
    spans: usize,
    last_len: usize,
}

impl ParseMemo {
    /// Bytes of source read by the last analysis: the whole text, or only
    /// what follows the settled start when the update could keep it.
    pub fn reread(&self) -> usize {
        self.reread
    }
    /// After an update that changed the document from block `first`,
    /// how many spans at the start of that block it kept as they were (the
    /// last paragraph of a reply growing: all but the last few).
    pub fn kept_spans(&self) -> usize {
        self.kept_spans
    }
}

#[cfg(test)]
impl ParseMemo {
    /// Stored results.
    pub(crate) fn len(&self) -> usize {
        self.inlines.len() + self.code.len()
    }
}

iron_thread_store::thread_store! {
    static ACTIVE: RefCell<Option<ParseMemo>> = const { RefCell::new(None) };
}

/// Like `to_rich_text`, reusing from `memo` the inlines and the highlighting
/// of leaves whose text did not change. Same result as reading with the HTML
/// mode `Text` (embedded HTML kept as raw source, as the document editor needs
/// it: it must write the HTML back unchanged).
pub fn to_rich_text_reusing(markdown: &str, memo: &mut ParseMemo) -> crate::RichText {
    let text_only = crate::ContentPolicy::default().with_html_mode(crate::HtmlMode::Text);
    to_rich_text_reusing_with_policy(markdown, memo, &text_only)
}

/// Like [`to_rich_text_reusing`] with the rules of `policy` (links, images,
/// embedded HTML, extended autolink): the same result as
/// `RichText::from_markdown_with_policy(markdown, policy)`. The memory only
/// holds what the reader finds before the policy acts, so the same `memo` can
/// be kept when the policy changes.
pub fn to_rich_text_reusing_with_policy(
    markdown: &str,
    memo: &mut ParseMemo,
    policy: &crate::ContentPolicy,
) -> crate::RichText {
    memo.settled = None;
    memo.reread = markdown.len();
    with_memo(memo, || to_rich_text_with_policy(markdown, policy))
}

/// Brings `doc` up to date with `markdown` in place and returns the index
/// of the first block that changed (`None`: the same document). `doc` must be
/// what the previous call with this `memo` left (or any document after a call
/// to [`to_rich_text_reusing_with_policy`] or a new `memo`). The result is the
/// one of [`to_rich_text_reusing_with_policy`].
///
/// While the text before the last top-level block that can still change is
/// the same (a reply streaming in), only that block and what follows it are
/// read again, and only those blocks are compared and replaced: each piece
/// costs in proportion to itself, not to the whole document. A document with
/// link definitions, raw blocks (front matter, footnotes, HTML read as text)
/// or NUL characters is read in full, as before.
pub fn update_rich_text_reusing_with_policy(
    markdown: &str,
    memo: &mut ParseMemo,
    policy: &crate::ContentPolicy,
    doc: &mut crate::RichText,
) -> Option<usize> {
    // Front matter is a raw block decided by its closing line, however far.
    let settles = !(markdown.starts_with("---") || markdown.starts_with("+++"));
    memo.kept_spans = 0;
    let mut kept = memo.settled.take().filter(|s| {
        settles
            && s.policy == *policy
            && s.blocks <= doc.blocks.len()
            && markdown.starts_with(s.head.as_str())
    });
    if let Some(s) = kept.as_mut() {
        if let Some(open) = s.open.take() {
            let start = open.start;
            if let Some(first) = update_open(markdown, memo, policy, doc, s, open) {
                memo.settled = kept;
                return first;
            }
            // The paragraph changed in a way its cut cannot follow (a setext
            // underline, a table): read it again from its start.
            s.head.truncate(start);
        }
    }
    let (mut head, base, kept_policy) = match kept {
        Some(s) => (s.head, s.blocks, Some(s.policy)),
        None => (String::new(), 0, None),
    };
    let tail = markdown.get(head.len()..).unwrap_or("");
    let read = with_memo(memo, || match super::rich::streamed(tail, policy, None) {
        Some(read) => Ok(read),
        None => Err(to_rich_text_with_policy(markdown, policy)),
    });
    match read {
        Ok(read) => {
            memo.reread = tail.len();
            let first = replace_from(doc, base, read.blocks);
            if settles {
                let start = head.len() + read.cut;
                let policy = kept_policy.unwrap_or_else(|| policy.clone());
                memo.settled = Some(match read.para {
                    // The last paragraph can be cut inside.
                    Some((para, cut)) => {
                        head.push_str(tail.get(..cut.at).unwrap_or(""));
                        Settled {
                            head,
                            blocks: base + para,
                            policy,
                            open: Some(Open {
                                start,
                                seed: cut.seed,
                                spans: cut.spans,
                                last_len: cut.last_len,
                            }),
                        }
                    }
                    None => {
                        head.push_str(tail.get(..read.cut).unwrap_or(""));
                        Settled {
                            head,
                            blocks: base + read.cut_blocks,
                            policy,
                            open: None,
                        }
                    }
                });
            }
            first
        }
        Err(full) => {
            memo.reread = markdown.len();
            replace_from(doc, 0, full.blocks)
        }
    }
}

/// The update of a document whose last top-level paragraph is cut
/// inside (`open`): reads only from the cut line on, with the line before it
/// as the paragraph's first line (the seed), and grows the paragraph's block
/// in place. `None` when the reading cannot follow the cut (nothing is
/// changed then); otherwise what [`update_rich_text_reusing_with_policy`]
/// returns, with `settled` brought up to date.
///
/// Why the result is the one of a full reading: the text before the cut does
/// not change (it is the start of `head`) and its blocks are settled. Block
/// level: the seed line is read as a paragraph line whatever it holds (it was
/// one), and every later line is read as in the full text, after a line of
/// an open top-level paragraph; a line that would reach back into the lines
/// before the cut (a setext underline, a table delimiter row under the seed
/// line) turns the seeded paragraph into something else, and then this
/// returns `None`. Inline level: the cut was taken where no construct was
/// open (see `InlineParser::parse_with_cut`), so the inlines of the
/// paragraph are those before the cut followed by those of the text after
/// it, and so are its spans (no embedded HTML before the cut).
fn update_open(
    markdown: &str,
    memo: &mut ParseMemo,
    policy: &crate::ContentPolicy,
    doc: &mut crate::RichText,
    settled: &mut Settled,
    open: Open,
) -> Option<Option<usize>> {
    let tail = markdown.get(settled.head.len()..)?;
    let para = settled.blocks;
    let block = doc.blocks.get(para)?;
    let kept_ok = block.kind == crate::BlockKind::Paragraph
        && block.spans.len() >= open.spans
        && open.spans.checked_sub(1).is_none_or(|last| {
            block
                .spans
                .get(last)
                .is_some_and(|s| s.text.is_char_boundary(open.last_len))
        });
    if !kept_ok {
        return None;
    }
    let prefix = open.seed.len() + 1;
    let mut text = String::with_capacity(prefix + tail.len());
    text.push_str(&open.seed);
    text.push('\n');
    text.push_str(tail);
    let read = with_memo(memo, || {
        super::rich::streamed(&text, policy, Some(open.seed.len()))
    })?;
    let mut blocks = read.blocks.into_iter();
    let grown = blocks
        .next()
        .filter(|b| b.kind == crate::BlockKind::Paragraph)?;
    memo.reread = tail.len();
    let block = doc.blocks.get_mut(settled.blocks)?;
    // The paragraph keeps its spans before the cut and takes the new ones.
    let from = open.spans.saturating_sub(1);
    let old = block.spans.get(from..).unwrap_or(&[]).to_vec();
    block.spans.truncate(open.spans);
    if let Some(last) = block.spans.last_mut() {
        last.text.truncate(open.last_len);
    }
    let mut next = None;
    match read.para {
        Some((0, cut)) => {
            // The new cut: the spans before it, then the rest.
            let mut spans = grown.spans.into_iter();
            let mut before: Vec<Span> = spans.by_ref().take(cut.spans).collect();
            let mut after = Vec::new();
            if let Some(last) = before.last_mut() {
                if last.text.is_char_boundary(cut.last_len) {
                    let rest = last.text.split_off(cut.last_len);
                    after.push(Span {
                        text: rest,
                        style: last.style.clone(),
                    });
                }
            }
            super::rich::push_spans(&mut block.spans, before);
            next = Some((
                cut.at.saturating_sub(prefix),
                cut.seed,
                block.spans.len(),
                block.spans.last().map_or(0, |s| s.text.len()),
            ));
            super::rich::push_spans(&mut block.spans, after.into_iter().chain(spans));
        }
        _ => super::rich::push_spans(&mut block.spans, grown.spans),
    }
    let changed = block.spans.get(from..).unwrap_or(&[]) != old.as_slice();
    let rest = replace_from(doc, settled.blocks + 1, blocks.collect());
    if changed {
        memo.kept_spans = from;
    }
    // Where the next update starts: after the blocks of a cut between blocks (the
    // paragraph ended), at the new cut, or at the old one.
    if read.cut >= prefix {
        settled
            .head
            .push_str(tail.get(..read.cut - prefix).unwrap_or(""));
        settled.blocks += read.cut_blocks;
    } else if let Some((at, seed, spans, last_len)) = next {
        settled.head.push_str(tail.get(..at).unwrap_or(""));
        settled.open = Some(Open {
            start: open.start,
            seed,
            spans,
            last_len,
        });
    } else {
        settled.open = Some(open);
    }
    Some(if changed { Some(para) } else { rest })
}

/// Puts `blocks` in place of the blocks of `doc` from `from` on; the index of
/// the first block that changed (`None`: none did).
fn replace_from(
    doc: &mut crate::RichText,
    from: usize,
    blocks: Vec<crate::Block>,
) -> Option<usize> {
    let old = doc.blocks.get(from..).unwrap_or(&[]);
    let same = old.iter().zip(&blocks).take_while(|(a, b)| a == b).count();
    if same == old.len() && same == blocks.len() {
        return None;
    }
    let first = from + same;
    doc.blocks.truncate(first);
    doc.blocks.extend(blocks.into_iter().skip(same));
    Some(first)
}

/// Runs `read` with `memo` active; keeps in it only what this analysis used.
fn with_memo<T>(memo: &mut ParseMemo, read: impl FnOnce() -> T) -> T {
    let mut taken = std::mem::take(memo);
    taken.misses = 0;
    ACTIVE.with(|a| *a.borrow_mut() = Some(taken));
    let out = read();
    if let Some(mut done) = ACTIVE.with(|a| a.borrow_mut().take()) {
        let used: std::collections::HashSet<_> = done.used_inlines.drain(..).collect();
        done.inlines.retain(|k, _| used.contains(k));
        let used: std::collections::HashSet<_> = done.used_code.drain(..).collect();
        done.code.retain(|k, _| used.contains(k));
        *memo = done;
    }
    out
}

/// Inlines of `s`: from the active memory when there are no link definitions
/// (with definitions, the result depends on them; always analyzes).
pub(super) fn memo_inlines(
    s: &str,
    refs: &RefMap,
    gfm: bool,
    html: bool,
    parse: impl FnOnce() -> Vec<Inline>,
) -> Vec<Inline> {
    // The result depends on the text, the GFM mode and the embedded-HTML mode (all in the key).
    if !refs.is_empty() {
        return parse();
    }
    let key = (s.to_owned(), gfm, html);
    let hit = ACTIVE.with(|a| {
        let mut a = a.borrow_mut();
        let memo = a.as_mut()?;
        let found = memo.inlines.get(&key).cloned();
        if found.is_some() {
            memo.used_inlines.push(key.clone());
        }
        Some(found)
    });
    match hit {
        None => parse(),
        Some(Some(found)) => found,
        Some(None) => {
            // The memory is no longer borrowed: the analysis may call again.
            let parsed = parse();
            ACTIVE.with(|a| {
                if let Some(memo) = a.borrow_mut().as_mut() {
                    memo.misses += 1;
                    memo.used_inlines.push(key.clone());
                    memo.inlines.insert(key, parsed.clone());
                }
            });
            parsed
        }
    }
}

/// Highlighting of the code `text` in `lang`, from the active memory when available.
pub(super) fn memo_code(
    lang: &str,
    text: &str,
    highlight: impl FnOnce() -> Vec<Span>,
) -> Vec<Span> {
    let key = (lang.to_owned(), text.to_owned());
    let hit = ACTIVE.with(|a| {
        let mut a = a.borrow_mut();
        let memo = a.as_mut()?;
        let found = memo.code.get(&key).cloned();
        if found.is_some() {
            memo.used_code.push(key.clone());
        }
        Some(found)
    });
    match hit {
        None => highlight(),
        Some(Some(found)) => found,
        Some(None) => {
            let spans = highlight();
            ACTIVE.with(|a| {
                if let Some(memo) = a.borrow_mut().as_mut() {
                    memo.misses += 1;
                    memo.used_code.push(key.clone());
                    memo.code.insert(key, spans.clone());
                }
            });
            spans
        }
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;
    use crate::{ContentPolicy, HtmlMode, RichText};

    /// Lists, fenced code and tables cut anywhere, link definitions that
    /// arrive late, front matter, raw HTML, footnotes, CRLF and lone CR.
    const TEXTS: &[&str] = &[
        "# Title\n\nIntro with *emphasis* and a [link](https://example.com).\n\n- one\n- two\n\n- three loose\n\nAfter list.\n\n```rust\nfn main() {\n\n    println!(\"hi\");\n}\n```\n\n| a | b |\n|---|:-:|\n| 1 | 2 |\n| 3 | 4 |\n\nEnd.\n",
        "1. first\n2. second\n   - nested\n\n   - nested loose\n3. third\n\n> quote line\ncontinued lazily\n\n> another\n\n    indented code\n\n    more code\n\nText\n===\n\nSetext two\n---\n\n* [ ] task\n* [x] done\n\n10) ten\n\n- other list\n",
        "See [the docs][d] and [x].\n\nMore text.\n\n[d]: https://example.com \"Title\"\n[x]: /x\n\nAfter [d].\n",
        "<div>\n\n*md inside*\n\n</div>\n\n<!-- comment\n\nstill comment -->\n\nText <span>inline</span> and <b>bold</b>.\n\n<script>\nlet a = 1;\n\n</script>\n\nAfter.\n",
        "---\ntitle: x\n\nbody: y\n---\n\nParagraph.\n\n---\n\nAfter rule.\n",
        "Line one\r\n\r\n- a\r\n- b\r\n\r\nTail\r\n\r\n```\r\ncode\r\n\r\n```\r\nend\rlone\r\rcr\n",
        "Text[^1] here.\n\n[^1]: The note\n    continued.\n\nAfter.\n",
        "Olá — ação **negrito**\n\nÇedilha `código` ✓\n\n| x |\n|---|\n| ü |\n\n> [!NOTE]\n> Corpo.\n\n![img](a.png)\n\n~~riscado~~ www.example.com\n",
        "Para *one\n\ntwo* `open\n\nclose` [a\n\nb](c)\n\n~~~\nfence ~~~ open\n\n   ~~~\n\n- a\n\n  b\n\n      code in item\n- c\n\nend\n",
    ];

    fn stream(text: &str, step: usize, policy: &ContentPolicy) {
        let mut memo = ParseMemo::default();
        let mut doc = RichText { blocks: Vec::new() };
        let mut end = 0;
        while end < text.len() {
            end = (end + step).min(text.len());
            while !text.is_char_boundary(end) {
                end += 1;
            }
            let so_far = text.get(..end).unwrap_or("");
            let before = doc.blocks.clone();
            let first = update_rich_text_reusing_with_policy(so_far, &mut memo, policy, &mut doc);
            let full = to_rich_text_with_policy(so_far, policy);
            assert_eq!(doc, full, "step {step}: {so_far:?}");
            match first {
                None => assert_eq!(before, doc.blocks, "{so_far:?}"),
                Some(f) => {
                    assert_eq!(before.get(..f), doc.blocks.get(..f), "{so_far:?}");
                    assert_ne!(before.get(f..), doc.blocks.get(f..), "{so_far:?}");
                }
            }
        }
    }

    /// The update in place gives, after every piece, the blocks of a
    /// full reading of the text so far.
    #[test]
    fn streamed_update_matches_the_full_reading() {
        let policies = [
            ContentPolicy::default(),
            ContentPolicy::default().with_html_mode(HtmlMode::Text),
            ContentPolicy::default().with_html_mode(HtmlMode::Raw),
        ];
        for text in TEXTS {
            for step in [1usize, 2, 5, 13, 40] {
                for policy in &policies {
                    stream(text, step, policy);
                }
            }
        }
    }

    /// Streaming paragraphs, lists, code and tables reads again only the
    /// last block and the new piece, however long the document.
    #[test]
    fn streamed_update_reads_only_the_open_block() {
        let full: String = (0..200)
            .map(|i| match i % 4 {
                0 => format!("## Section {i}\n\nParagraph {i} with **bold**.\n\n"),
                1 => format!("- item {i}a\n- item {i}b\n\n"),
                2 => format!("```rust\nlet x{i} = {i};\n```\n\n"),
                _ => format!("| a | b |\n|---|---|\n| {i} | x |\n\n"),
            })
            .collect();
        let policy = ContentPolicy::default();
        let mut memo = ParseMemo::default();
        let mut doc = RichText { blocks: Vec::new() };
        let mut end = 0;
        while end < full.len() {
            end = (end + 40).min(full.len());
            update_rich_text_reusing_with_policy(
                full.get(..end).unwrap_or(""),
                &mut memo,
                &policy,
                &mut doc,
            );
            assert!(
                memo.reread() <= 120,
                "read {} bytes at {end}",
                memo.reread()
            );
        }
        assert_eq!(doc, to_rich_text_with_policy(&full, &policy));
    }

    /// One line of a long paragraph, with inline constructs that open
    /// on one line and close lines later (emphasis, strikethrough, code
    /// spans, link text, embedded HTML), hard breaks of both kinds, escapes,
    /// entities, autolinks, a `<` that never closes and a footnote reference.
    fn rich_line(i: usize) -> String {
        match i % 13 {
            0 => format!("Line {i} with **bold**, `code` and *em*."),
            1 => format!("A [link {i}](https://example.com/{i}) and <https://auto.example/{i}>."),
            2 => format!("Escaped \\* star {i}, \\_ under, &amp; and &copy; entities"),
            3 => format!("Hard break of two spaces {i}  "),
            4 => format!("Backslash hard break {i}\\"),
            5 => format!("Open *emphasis {i} and __strong"),
            6 => format!("closes here* and__ ~~strike {i}"),
            7 => format!("ends~~ then a `code span {i} that"),
            8 => format!("crosses lines {i}` and [link text that"),
            9 => format!("crosses](https://example.com/s{i}) www.example.com/{i} m{i}@example.com"),
            10 => format!("Tab\there {i}: a < b, x<y, <b>bold {i}</b> and a <span"),
            11 => format!("class=\"c{i}\">span</span> ![img {i}](i{i}.png) and [^{i}] note"),
            _ => format!("*lone {i} and _under_score_ and ***triple*** **a*b**"),
        }
    }

    /// Long paragraphs (no blank line) that a reply streams in, with
    /// what may still change their start: a lone `*`, a code span opener
    /// with its closer far below, a setext underline or a table under them,
    /// lines that end them (heading, list, fence, quote, rule, HTML block)
    /// and lines that look like they would but do not, a start that becomes
    /// a link definition, CRLF, lone CR and indented lines.
    fn long_paragraphs() -> Vec<String> {
        let lines = |from: usize, n: usize| -> String {
            (from..from + n).map(|i| rich_line(i) + "\n").collect()
        };
        let plain = |n: usize| -> String {
            (0..n)
                .map(|i| format!("plain line {i} of words\n"))
                .collect()
        };
        vec![
            lines(0, 26),
            format!("Start *a lone star\n{}z* closes it.\n", plain(12)),
            format!("Start `a lone tick\n{}z` closes it.\n", plain(12)),
            format!("A [bracket\n{}z](https://example.com) closes it.\n", plain(8)),
            format!("{}===\nAfter.\n", lines(0, 8)),
            format!("{}---\nAfter.\n", plain(8)),
            format!("{}| a | b |\n|---|---|\n| 1 | 2 |\n", plain(8)),
            format!("{}a | b | c\n--- | ---\n--- | --- | ---\nmore\n", plain(5)),
            format!(
                "{}# Heading\n{}- item\n2. not a list\n1. a list\n{}```\ncode\n```\n{}> quote\n{}_ _\n_ _ _\n{}<div>\nblock\n</div>\n",
                plain(5),
                plain(4),
                plain(3),
                plain(3),
                plain(2),
                plain(2)
            ),
            format!("[a]:\n/url\n{}", plain(6)),
            format!("[a]: /url 'title\n{}end' \nafter\n", plain(4)),
            format!("[a] is not\n{}[b]: /x mid paragraph\n", plain(6)),
            plain(10).replace('\n', "\r\n") + "end\rlone\rcr\n",
            "  lead\n\tand tab\n   three\n".repeat(4) + "    four is lazy\n",
            format!("{}<!-- comment\n{}-->\n", plain(3), plain(4)),
            format!(
                "Start <b>bold\n{}</b> end, <i>italic\n{}x <script>\n{}</script> y\n",
                plain(4),
                plain(4),
                plain(3)
            ),
        ]
    }

    /// A long paragraph streamed in pieces of any size (and the
    /// constructs that open on one line and close lines later) gives, after
    /// every piece, the blocks of a full reading, in every HTML mode and with
    /// the extended autolink.
    #[test]
    fn streamed_paragraph_matches_the_full_reading() {
        let policies = [
            ContentPolicy::default(),
            ContentPolicy::default().with_html_mode(HtmlMode::Text),
            ContentPolicy::default().with_html_mode(HtmlMode::Raw),
            ContentPolicy::default().with_extended_autolink(true),
        ];
        for text in long_paragraphs() {
            for step in [1usize, 3, 7, 40] {
                for policy in &policies {
                    stream(&text, step, policy);
                }
            }
        }
    }

    /// Streaming one long paragraph (no blank line) reads again only the
    /// last lines and the new piece, however long the paragraph.
    #[test]
    fn streamed_paragraph_reads_a_bounded_tail() {
        let full: String = (0..300)
            .map(|i| format!("Sentence {i} with **bold** and `code`.\n"))
            .collect();
        for policy in [
            ContentPolicy::default(),
            ContentPolicy::default().with_html_mode(HtmlMode::Text),
        ] {
            let mut memo = ParseMemo::default();
            let mut doc = RichText { blocks: Vec::new() };
            let mut end = 0;
            while end < full.len() {
                end = (end + 40).min(full.len());
                update_rich_text_reusing_with_policy(
                    full.get(..end).unwrap_or(""),
                    &mut memo,
                    &policy,
                    &mut doc,
                );
                assert!(
                    memo.reread() <= 160,
                    "read {} bytes at {end}",
                    memo.reread()
                );
            }
            assert_eq!(doc, to_rich_text_with_policy(&full, &policy));
        }
    }
}
