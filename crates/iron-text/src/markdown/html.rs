use super::*;
use crate::{CellAlign, HtmlMode};

// ======================================================================
// HTML (the format of the CommonMark reference outputs)
// ======================================================================

pub(super) fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

pub(super) fn cr(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

pub(super) fn html_inlines(items: &[Inline], out: &mut String) {
    for item in items {
        match item {
            Inline::Text(t) | Inline::Raw(t) => esc(t, out),
            // Already filtered by the policy (or as it came, in `Raw` mode).
            Inline::Html(t) => out.push_str(t),
            Inline::Code(t) => {
                out.push_str("<code>");
                esc(t, out);
                out.push_str("</code>");
            }
            Inline::SoftBreak => out.push('\n'),
            Inline::HardBreak => out.push_str("<br />\n"),
            Inline::Emph(c) => {
                out.push_str("<em>");
                html_inlines(c, out);
                out.push_str("</em>");
            }
            Inline::Strong(c) => {
                out.push_str("<strong>");
                html_inlines(c, out);
                out.push_str("</strong>");
            }
            Inline::Strike(c) => {
                out.push_str("<del>");
                html_inlines(c, out);
                out.push_str("</del>");
            }
            Inline::Link {
                dest,
                title,
                children,
            } => {
                out.push_str("<a href=\"");
                esc(dest, out);
                out.push('"');
                if !title.is_empty() {
                    out.push_str(" title=\"");
                    esc(title, out);
                    out.push('"');
                }
                out.push('>');
                html_inlines(children, out);
                out.push_str("</a>");
            }
            Inline::Image {
                dest,
                title,
                children,
            } => {
                out.push_str("<img src=\"");
                esc(dest, out);
                out.push_str("\" alt=\"");
                esc(&plain(children), out);
                out.push('"');
                if !title.is_empty() {
                    out.push_str(" title=\"");
                    esc(title, out);
                    out.push('"');
                }
                out.push_str(" />");
            }
        }
    }
}

/// Plain text of inlines (alternative text of images).
pub(crate) fn plain(items: &[Inline]) -> String {
    let mut s = String::new();
    for item in items {
        match item {
            Inline::Text(t) | Inline::Code(t) | Inline::Raw(t) => s.push_str(t),
            Inline::SoftBreak | Inline::HardBreak => s.push('\n'),
            // A tag is not part of the text.
            Inline::Html(_) => {}
            Inline::Emph(c) | Inline::Strong(c) | Inline::Strike(c) => s.push_str(&plain(c)),
            Inline::Link { children, .. } | Inline::Image { children, .. } => {
                s.push_str(&plain(children));
            }
        }
    }
    s
}

pub(super) fn html_blocks(blocks: &[MdBlock], tight: bool, out: &mut String) {
    for b in blocks {
        match b {
            MdBlock::Paragraph(i) => {
                if tight {
                    html_inlines(i, out);
                } else {
                    cr(out);
                    out.push_str("<p>");
                    html_inlines(i, out);
                    out.push_str("</p>");
                    cr(out);
                }
            }
            MdBlock::Heading(l, i) => {
                cr(out);
                out.push_str(&format!("<h{l}>"));
                html_inlines(i, out);
                out.push_str(&format!("</h{l}>"));
                cr(out);
            }
            MdBlock::Code(info, text) => {
                cr(out);
                out.push_str("<pre><code");
                if let Some(word) = info.split_whitespace().next() {
                    out.push_str(" class=\"language-");
                    esc(word, out);
                    out.push('"');
                }
                out.push('>');
                esc(text, out);
                out.push_str("</code></pre>");
                cr(out);
            }
            MdBlock::Rule => {
                cr(out);
                out.push_str("<hr />");
                cr(out);
            }
            // Already filtered by the policy (or as it came, in `Raw` mode).
            MdBlock::Html(src, _) => {
                if !src.is_empty() {
                    cr(out);
                    out.push_str(src);
                    cr(out);
                }
            }
            MdBlock::Quote(c) => {
                cr(out);
                out.push_str("<blockquote>");
                cr(out);
                html_blocks(c, false, out);
                cr(out);
                out.push_str("</blockquote>");
                cr(out);
            }
            MdBlock::Alert(kind, c) => {
                // GitHub format; the title comes out in English, as there.
                cr(out);
                out.push_str("<div class=\"markdown-alert markdown-alert-");
                out.push_str(kind.css_name());
                out.push_str("\">");
                cr(out);
                out.push_str("<p class=\"markdown-alert-title\">");
                esc(
                    kind.title(iron_engine_core::locale::UiStrings::of(
                        iron_engine_core::locale::Locale::EnUs,
                    )),
                    out,
                );
                out.push_str("</p>");
                cr(out);
                html_blocks(c, false, out);
                cr(out);
                out.push_str("</div>");
                cr(out);
            }
            MdBlock::List {
                ordered,
                start,
                tight,
                items,
            } => {
                cr(out);
                if *ordered {
                    if *start == 1 {
                        out.push_str("<ol>");
                    } else {
                        out.push_str(&format!("<ol start=\"{start}\">"));
                    }
                } else {
                    out.push_str("<ul>");
                }
                cr(out);
                for (task, item) in items {
                    out.push_str("<li>");
                    if let Some(checked) = task {
                        out.push_str(if *checked {
                            "<input checked=\"\" disabled=\"\" type=\"checkbox\" /> "
                        } else {
                            "<input disabled=\"\" type=\"checkbox\" /> "
                        });
                    }
                    html_blocks(item, *tight, out);
                    out.push_str("</li>");
                    cr(out);
                }
                out.push_str(if *ordered { "</ol>" } else { "</ul>" });
                cr(out);
            }
            MdBlock::Table { aligns, rows } => {
                cr(out);
                out.push_str("<table>\n");
                for (r, row) in rows.iter().enumerate() {
                    if r == 0 {
                        out.push_str("<thead>\n");
                    } else if r == 1 {
                        out.push_str("<tbody>\n");
                    }
                    out.push_str("<tr>\n");
                    let tag = if r == 0 { "th" } else { "td" };
                    for (c, cell) in row.iter().enumerate() {
                        out.push('<');
                        out.push_str(tag);
                        match aligns.get(c) {
                            Some(CellAlign::Left) => out.push_str(" align=\"left\""),
                            Some(CellAlign::Center) => out.push_str(" align=\"center\""),
                            Some(CellAlign::Right) => out.push_str(" align=\"right\""),
                            _ => {}
                        }
                        out.push('>');
                        html_inlines(cell, out);
                        out.push_str(&format!("</{tag}>\n"));
                    }
                    out.push_str("</tr>\n");
                    if r == 0 {
                        out.push_str("</thead>\n");
                    }
                }
                if rows.len() > 1 {
                    out.push_str("</tbody>\n");
                }
                out.push_str("</table>\n");
            }
        }
    }
}

/// Converts Markdown to HTML (CommonMark with tables, strikethrough and tasks of
/// GFM), in the format of the specification's reference outputs. Raw HTML
/// in the Markdown (blocks and inline) is read by the HTML mode of the default
/// [`ContentPolicy`]: sanitized (see [`crate::HtmlMode`]).
pub fn markdown_to_html(markdown: &str) -> String {
    markdown_to_html_with_policy(markdown, &ContentPolicy::default())
}

/// Like [`markdown_to_html`] with the rules of `policy`: a link whose
/// destination the policy refuses comes out as its label, without `<a>`, and
/// embedded HTML follows the HTML mode, elements and attributes of the
/// policy (`Text`: escaped text; `Sanitized`: only what the policy allows,
/// rewritten by the crate's HTML filter; `Raw`: as it came).
pub fn markdown_to_html_with_policy(markdown: &str, policy: &ContentPolicy) -> String {
    render_html(markdown, true, policy)
}

fn render_html(markdown: &str, gfm: bool, policy: &ContentPolicy) -> String {
    let mode = policy.html_mode();
    let mut out = String::new();
    let mut blocks = parse(markdown, gfm, mode != HtmlMode::Text);
    if gfm && policy.extended_autolink() {
        autolink_blocks(&mut blocks);
    }
    restrict_links(&mut blocks, policy);
    if mode == HtmlMode::Sanitized {
        filter_html(&mut blocks, policy, false, false);
    }
    html_blocks(&blocks, false, &mut out);
    out
}

/// CommonMark only (no GFM extensions), for conformance with the spec. It
/// uses the default policy, like [`markdown_to_html`].
#[doc(hidden)]
pub fn commonmark_to_html(markdown: &str) -> String {
    commonmark_to_html_with_policy(markdown, &ContentPolicy::default())
}

/// [`commonmark_to_html`] with the link rule of `policy` (the conformance
/// suite uses it for the made-up schemes of the specification's examples).
#[doc(hidden)]
pub fn commonmark_to_html_with_policy(markdown: &str, policy: &ContentPolicy) -> String {
    render_html(markdown, false, policy)
}
