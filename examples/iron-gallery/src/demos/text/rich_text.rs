//! "Rich text" page: imported HTML, a document built through the API, and
//! selection.
//!
//! Uses only the public API (`iron_engine_ui::prelude`). Rich text is static:
//! a selection exists only while the user drags.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section, Playground, GAP_SECTION};

/// HTML samples of the playground: label and source.
const PLAYGROUND_HTML: [(&str, &str); 3] = [
    (
        "Paragraph",
        "<p>Text with <b>bold</b> and a <a href=\"https://m3.material.io\">link</a>.</p>",
    ),
    ("List", "<ul><li>First item</li><li>Second item</li></ul>"),
    ("Quote", "<blockquote>A highlighted quote.</blockquote>"),
];

/// Rich text playground: imported sample and text selection.
pub fn build_rich_text_playground() -> Box<dyn Widget> {
    let sample = Signal::new(0usize);
    let selectable = Signal::new(true);
    let key = move || {
        (
            sample.try_get().unwrap_or(0),
            selectable.try_get().unwrap_or(true),
        )
    };
    let labels = PLAYGROUND_HTML.map(|(label, _)| tr(label));
    Playground::new(key, |&(index, selectable)| {
        let html = PLAYGROUND_HTML.get(index).map_or("", |s| s.1);
        Box::new(Md3RichText::from_html(html).with_selectable(selectable))
    })
    .select(tr("Example"), &labels, sample)
    .switch(tr("Selectable"), selectable)
    .code(move || {
        let (index, selectable) = key();
        let html = PLAYGROUND_HTML.get(index).map_or("", |s| s.1);
        format!("let doc = Md3RichText::from_html({html:?}).with_selectable({selectable});")
    })
    .build()
}
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new("rich_text",rich_text_demo,GallerySection::Components,"Documents and code","Rich text","Imported and exported HTML, a document built through the API, focusable links and selectable text.","let doc = Md3RichText::from_html(\"<h2>Title</h2><p><b>Bold</b> and a <a href=\\\"https://m3.material.io\\\">link</a></p>\")\n    .with_on_link(|href| println!(\"{href}\"));\nlet text = Md3Text::new(\"Copy with Ctrl+C\").with_selectable(true);\nlet html = RichText::from_blocks(blocks).to_html();").with_playground(build_rich_text_playground);

/// "Rich text" page: imported HTML, a document built through the API,
/// selectable text, and export to HTML.
pub fn rich_text_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(section(tr("Imported from HTML"), "", Md3RichText::from_html(
        r#"<h2>Rich text</h2>
<p>Text with <b>bold</b>, <i>italic</i>, <u>underline</u>, <s>strikethrough</s> and <code>code</code>.
Theme color: <span style="color:var(--md-sys-color-tertiary)">tertiary</span>.
See the <a href="https://m3.material.io">Material guide</a>.</p>
<ul>
  <li>First item
    <ul><li>Nested subitem</li></ul>
  </li>
  <li>Second item</li>
</ul>
<ol><li>Step one</li><li>Step two</li></ol>
<blockquote>A highlighted quote.</blockquote>
<pre>fn main() {
    println!("hi");
}</pre>"#,
    )
    .with_on_link(|href| println!("link: {href}"))));

    let doc = RichText::from_blocks([
        RichBlock::heading(3, ["Summary"]),
        RichBlock::paragraph([
            RichSpan::new("Destaque: "),
            RichSpan::new("primary")
                .bold()
                .color(RichColorRole::Primary),
            RichSpan::new(" and a "),
            RichSpan::new("link").link("https://m3.material.io"),
            RichSpan::new("."),
        ]),
        RichBlock::bullet(["Incremental highlighting"]),
        RichBlock::numbered(2, ["Rich text"]),
        RichBlock::quote(["All in screen space."]),
        RichBlock::code("let x = 1;"),
    ]);
    let exported = doc.to_html();
    col.add_child(section(
        tr("Built with the API"),
        "",
        Md3RichText::new(doc).with_on_link(|href| println!("link: {href}")),
    ));

    let mut selection = column(GAP_SECTION);
    selection.add_child(
        Md3RichText::from_html("<p>This paragraph can be selected with the mouse.</p>")
            .with_selectable(true),
    );
    selection.add_child(Md3Text::new(tr("Select and copy with Ctrl+C")).with_selectable(true));
    col.add_child(section(tr("Selection and copy"), "", selection));

    col.add_child(section(
        tr("Exported with to_html()"),
        "",
        Md3Text::new(exported).with_selectable(true),
    ));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn rich_text_playground_builds_and_lays_out() {
        let mut root = build_rich_text_playground();
        let mut frame = Frame::default();
        frame.draw(&mut root);
        assert!(frame.text.iter().any(|t| t.text == "Properties"));
    }
}
