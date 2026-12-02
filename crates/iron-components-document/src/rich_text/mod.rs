//! # Rich text
//!
//! Span model ([`RichText`] → [`Block`] → [`Span`] with [`SpanStyle`]),
//! import/export of an HTML subset ([`RichText::from_html`],
//! [`RichText::to_html`]; own tolerant parser that never executes anything)
//! and the [`Md3RichText`] widget (line wrapping, focusable links, selection and
//! copy).
//!
//! The model, the Markdown parser and the editor text commands live in the
//! `iron-rich-text` crate and are re-exported here at their old paths;
//! this module keeps the widgets, their layout and their painting.

pub(crate) mod layout;
mod markdown_alert;
mod markdown_widget;
pub(crate) mod paint;
mod widget;

pub(crate) use iron_text::code_block_with_text;
#[doc(hidden)]
pub use iron_text::commonmark_to_html;
pub use iron_text::{
    apply_markdown_command, markdown_to_html, markdown_to_html_with_policy, Block, BlockKind,
    CellAlign, CodeLang, ColorRole, ContentPolicy, HtmlMode, MarkdownAlert, MarkdownCommand,
    RichPos, RichText, Span, SpanStyle,
};
pub(crate) use markdown_widget::markdown_image;
pub use markdown_widget::{ImageResolver, MarkdownLayout, Md3Markdown, Md3MarkdownEditor};
pub use widget::Md3RichText;

/// The one rule for a document read again from its source (Markdown or HTML)
/// when the source or the content policy changes: a document whose source did
/// not change is not read again (`changed` is false, no work at rest), and the
/// new document is handed back only when it differs from `current`. Every
/// place that re-reads a source uses this rule.
pub(crate) fn reread_if_changed<T: PartialEq>(
    changed: bool,
    current: &T,
    read: impl FnOnce() -> T,
) -> Option<T> {
    if !changed {
        return None;
    }
    let next = read();
    (next != *current).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::reread_if_changed;
    use std::cell::Cell;

    #[test]
    fn unchanged_source_is_never_read_again() {
        let reads = Cell::new(0);
        let out = reread_if_changed(false, &"doc".to_owned(), || {
            reads.set(reads.get() + 1);
            "other".to_owned()
        });
        assert_eq!(out, None);
        assert_eq!(reads.get(), 0, "no source change: no re-read");
    }

    #[test]
    fn changed_source_is_read_once_and_applied_only_when_it_differs() {
        let reads = Cell::new(0);
        let read = |next: &'static str| {
            reads.set(reads.get() + 1);
            next.to_owned()
        };
        let current = "doc".to_owned();
        assert_eq!(
            reread_if_changed(true, &current, || read("new")),
            Some("new".to_owned()),
            "a different result is applied"
        );
        assert_eq!(reads.get(), 1, "read once");
        assert_eq!(
            reread_if_changed(true, &current, || read("doc")),
            None,
            "the same result is not applied"
        );
        assert_eq!(reads.get(), 2);
    }
}
