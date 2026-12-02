//! Embedded HTML: the rules of the policy applied to the
//! HTML blocks and the raw inline HTML of a parsed document.
//!
//! The Markdown reader only finds the HTML (`MdBlock::Html`, `Inline::Html`)
//! and keeps it as written. This pass runs before any output is made, so the
//! HTML writer and the rich-text reader see only what the policy allows. It
//! uses the HTML filter of the crate (`html_filter.rs`), which reads with the
//! crate's own HTML reader.

use super::*;
use crate::html_filter::{filter_block, HtmlFilter};

/// Filters the HTML of `blocks` in place. `permissive` lets every well-formed
/// element and attribute through (rich text of the `Raw` mode: the link rule
/// and the removal of `script` and `style` stay). With `keep_inert`, the
/// blocks that are only a comment, instruction, declaration or CDATA are
/// left as written (rich text keeps them as raw source, as it always did).
pub(super) fn filter_html(
    blocks: &mut [MdBlock],
    policy: &ContentPolicy,
    permissive: bool,
    keep_inert: bool,
) {
    for block in blocks {
        match block {
            MdBlock::Paragraph(items) | MdBlock::Heading(_, items) => {
                filter_leaf(items, policy, permissive);
            }
            MdBlock::Quote(body) | MdBlock::Alert(_, body) => {
                filter_html(body, policy, permissive, keep_inert);
            }
            MdBlock::List { items, .. } => {
                for (_, body) in items {
                    filter_html(body, policy, permissive, keep_inert);
                }
            }
            MdBlock::Table { rows, .. } => {
                for cell in rows.iter_mut().flatten() {
                    filter_leaf(cell, policy, permissive);
                }
            }
            MdBlock::Html(src, kind) => {
                if !(keep_inert && is_inert(*kind)) {
                    *src = filter_block(src, policy, permissive);
                }
            }
            MdBlock::Code(..) | MdBlock::Rule => {}
        }
    }
}

/// Types 2 to 5 (comment, instruction, declaration, CDATA) hold no element.
pub(super) fn is_inert(kind: u8) -> bool {
    (2..=5).contains(&kind)
}

/// Filters the inline HTML of one paragraph, heading or table cell: the tags
/// are balanced inside the leaf, and the text between a dropped `script` or
/// `style` and its end tag is dropped.
fn filter_leaf(items: &mut Vec<Inline>, policy: &ContentPolicy, permissive: bool) {
    let mut filter = HtmlFilter::new(policy, permissive);
    filter_inlines(items, &mut filter, 0);
    let mut closers = String::new();
    filter.finish(&mut closers);
    if !closers.is_empty() {
        items.push(Inline::Html(closers));
    }
}

fn filter_inlines(items: &mut Vec<Inline>, filter: &mut HtmlFilter, depth: usize) {
    if depth > MAX_DEPTH * 2 {
        items.clear();
        return;
    }
    let old = std::mem::take(items);
    for item in old {
        match item {
            Inline::Html(tag) => {
                let mut out = String::new();
                filter.feed(&tag, &mut out);
                if !out.is_empty() {
                    items.push(Inline::Html(out));
                }
            }
            _ if filter.is_hidden() => {}
            Inline::Emph(mut c) => {
                filter_inlines(&mut c, filter, depth + 1);
                items.push(Inline::Emph(c));
            }
            Inline::Strong(mut c) => {
                filter_inlines(&mut c, filter, depth + 1);
                items.push(Inline::Strong(c));
            }
            Inline::Strike(mut c) => {
                filter_inlines(&mut c, filter, depth + 1);
                items.push(Inline::Strike(c));
            }
            Inline::Link {
                dest,
                title,
                mut children,
            } => {
                filter_inlines(&mut children, filter, depth + 1);
                items.push(Inline::Link {
                    dest,
                    title,
                    children,
                });
            }
            Inline::Image {
                dest,
                title,
                mut children,
            } => {
                filter_inlines(&mut children, filter, depth + 1);
                items.push(Inline::Image {
                    dest,
                    title,
                    children,
                });
            }
            other => items.push(other),
        }
    }
}
