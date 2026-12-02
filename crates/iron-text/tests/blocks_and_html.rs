//! Block reader and HTML reader/exporter, one test per finding.
//!
//! Every test builds its own input and reads only its own output, so no test
//! depends on another one or on their order.

use iron_text::{markdown_to_html, Block, BlockKind, ContentPolicy, HtmlMode, RichText};

/// Raw spans and raw blocks are what the HTML mode `Text` keeps.
fn text_mode(md: &str) -> RichText {
    RichText::from_markdown_with_policy(
        md,
        &ContentPolicy::default().with_html_mode(HtmlMode::Text),
    )
}

/// Texts of the table cells of a document, in order.
fn cell_texts(doc: &RichText) -> Vec<String> {
    doc.blocks
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::TableCell { .. }))
        .map(Block::text)
        .collect()
}

// ------------------------------------------------------------------ blocks

/// A GFM table ends at the first line that starts another block, not only
/// at a blank line. The heading line must become a heading.
#[test]
fn c1_table_ends_before_heading_line() {
    let html = markdown_to_html("| a | b |\n| - | - |\n| 1 | 2 |\n# Título");
    assert!(html.contains("<h1>Título</h1>"), "got: {html}");
}

/// The same for a block quote line.
#[test]
fn c1_table_ends_before_quote_line() {
    let html = markdown_to_html("| a | b |\n| - | - |\n| 1 | 2 |\n> q");
    assert!(html.contains("<blockquote>"), "got: {html}");
    assert!(!html.contains("<td>&gt; q"), "got: {html}");
}

/// The same for a code fence line.
#[test]
fn c1_table_ends_before_fence_line() {
    let html = markdown_to_html("| a | b |\n| - | - |\n| 1 | 2 |\n```\ncódigo\n```");
    assert!(!html.contains("```"), "got: {html}");
    assert!(html.contains("<code"), "got: {html}");
}

/// The same for a list item line.
#[test]
fn c1_table_ends_before_list_item_line() {
    let html = markdown_to_html("| a | b |\n| - | - |\n| 1 | 2 |\n- x");
    assert!(html.contains("<li>x</li>"), "got: {html}");
    assert!(!html.contains("<td>- x"), "got: {html}");
}

/// `<!-->` and `<!--->` are complete HTML comments (CommonMark 0.31), so
/// each one is a raw span with its own source text.
#[test]
fn c15_short_comment_forms_are_inline_comments() {
    for (source, comment) in [("a<!-->b", "<!-->"), ("a<!--->b", "<!--->")] {
        let doc = text_mode(source);
        let raw: Vec<String> = doc
            .blocks
            .iter()
            .flat_map(|b| b.spans.iter())
            .filter(|s| s.style.raw)
            .map(|s| s.text.clone())
            .collect();
        assert_eq!(raw, [comment], "{source}");
    }
}

/// In a table cell, `\|` is an escaped pipe even after a
/// backslash (`a \\| b` is one cell). Checked against the GFM text in
/// `tests/spec/gfm-spec.txt`, which defines only `\|`.
#[test]
fn c16_escaped_pipe_after_backslash_stays_in_its_cell() {
    let doc = RichText::from_markdown("| a \\\\| b | c |\n| - | - |\n| 1 | 2 |");
    let cells = cell_texts(&doc);
    assert_eq!(cells.len(), 4, "cells: {cells:?}");
    assert!(
        cells.first().is_some_and(|c| c.contains('|')),
        "cells: {cells:?}"
    );
}

/// Minor: a document whose line ends are only CR still has its raw
/// blocks recognized.
#[test]
fn cr_only_line_ends_start_a_raw_block() {
    let doc = RichText::from_markdown("<!-- x\r-->\rdepois");
    assert_eq!(doc.blocks.len(), 2, "blocks: {}", doc.blocks.len());
    assert!(matches!(
        doc.blocks.first().map(|b| &b.kind),
        Some(BlockKind::Raw)
    ));
    assert_eq!(
        doc.blocks.get(1).map(Block::text).as_deref(),
        Some("depois")
    );
}

// ------------------------------------------------------------------ HTML

/// A rule (`<hr>`) survives the import of HTML.
#[test]
fn c12_rule_survives_html_import() {
    let doc = RichText::from_html("<p>a</p><hr><p>b</p>");
    assert!(
        doc.blocks.iter().any(|b| matches!(b.kind, BlockKind::Rule)),
        "blocks: {}",
        doc.blocks.len()
    );
}

/// An image (`<img>`) survives the import of HTML with its source.
#[test]
fn c12_image_survives_html_import() {
    let doc = RichText::from_html(r#"<p>a</p><img src="logo.png" alt="Logo">"#);
    assert!(
        doc.blocks
            .iter()
            .any(|b| matches!(b.kind, BlockKind::Image) && b.image_src() == Some("logo.png")),
        "blocks: {}",
        doc.blocks.len()
    );
}

/// Each `<td>` is its own cell; the cells of a row do not join.
#[test]
fn c12_table_cells_stay_separate_on_html_import() {
    let doc = RichText::from_html("<table><tr><td>a</td><td>b</td></tr></table>");
    assert_eq!(cell_texts(&doc), ["a", "b"]);
}

/// The Latin-1 named entities of HTML decode (accents and symbols).
#[test]
fn c13_latin1_named_entities_decode() {
    let doc = RichText::from_html("<p>&Ccedil;&eacute;&ntilde;&yuml;&szlig;&frac12;&iexcl;</p>");
    assert_eq!(doc.plain_text().trim(), "Çéñÿß½¡");
}

/// A sentence with accents, as in pt-BR, comes out right.
#[test]
fn c13_portuguese_accents_decode() {
    let doc = RichText::from_html("<p>cora&ccedil;&atilde;o &eacute;</p>");
    assert_eq!(doc.plain_text().trim(), "coração é");
}

/// List nesting past 255 saturates the depth instead of wrapping to 0.
#[test]
fn c18_list_depth_saturates_past_255() {
    let html = format!("{}<li>x</li>{}", "<ul>".repeat(257), "</ul>".repeat(257));
    let doc = RichText::from_html(&html);
    let item = doc
        .blocks
        .iter()
        .find(|b| matches!(b.kind, BlockKind::ListItem { .. }));
    assert_eq!(item.map(|b| b.depth), Some(u8::MAX));
}

/// A heading without `</h1>` ends at the next block.
#[test]
fn c19_open_heading_closes_at_next_block() {
    let doc = RichText::from_html("<h1>a<p>b</p>");
    let second = doc.blocks.get(1);
    assert!(
        matches!(second.map(|b| &b.kind), Some(BlockKind::Paragraph)),
        "blocks: {}",
        doc.blocks.len()
    );
    assert_eq!(second.map(Block::text).as_deref(), Some("b"));
}

/// A numeric entity takes only digits: `&#+65;` stays literal.
#[test]
fn c20_numeric_entity_accepts_only_digits() {
    let doc = RichText::from_html("<p>&#+65;&#x+41;</p>");
    assert_eq!(doc.plain_text().trim(), "&#+65;&#x+41;");
}

/// Minor: a nested list is exported inside its item, so no `</li>`
/// closes before the inner `<ul>` (the rich-text exporter, `RichText::to_html`).
#[test]
fn nested_list_export_keeps_the_inner_list_inside_its_item() {
    let html = RichText::from_markdown("- a\n  - b").to_html();
    assert!(!html.contains("</li><ul>"), "got: {html}");
    assert!(html.contains("<li>a"), "got: {html}");
}

// ------------------------------------------------------- HTML, more cases

/// A checkbox inside `<li>` is a task item, checked or
/// not, as the Markdown task list already is.
#[test]
fn c12_checkbox_in_list_item_imports_as_task_item() {
    let doc = RichText::from_html(
        r#"<ul><li><input type="checkbox"> pagar</li><li><input type="checkbox" checked> feito</li></ul>"#,
    );
    let tasks: Vec<bool> = doc
        .blocks
        .iter()
        .filter_map(|b| match b.kind {
            BlockKind::TaskItem { checked } => Some(checked),
            _ => None,
        })
        .collect();
    assert_eq!(tasks, [false, true], "blocks: {}", doc.blocks.len());
}

/// `<pre><code class="language-x">` keeps the language
/// x on the imported code block.
#[test]
fn c12_code_language_survives_html_import() {
    let doc = RichText::from_html(r#"<pre><code class="language-rust">fn main() {}</code></pre>"#);
    assert!(
        doc.blocks
            .iter()
            .any(|b| matches!(&b.kind, BlockKind::FencedCode(l) if l.as_str() == "rust")),
        "blocks: {}",
        doc.blocks.len()
    );
}
