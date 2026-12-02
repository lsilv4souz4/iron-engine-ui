use crate::BlockKind;

use super::*;

/// Reads with the HTML mode `Text` (embedded HTML kept as raw source).
fn text_mode(md: &str) -> crate::RichText {
    let policy = ContentPolicy::default().with_html_mode(crate::HtmlMode::Text);
    to_rich_text_with_policy(md, &policy)
}

#[test]
fn basic_blocks() {
    assert_eq!(
        commonmark_to_html("# Hi\n\ntext *em* **st**\n"),
        "<h1>Hi</h1>\n<p>text <em>em</em> <strong>st</strong></p>\n"
    );
    assert_eq!(
        commonmark_to_html("- a\n- b\n"),
        "<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n"
    );
    assert_eq!(
        commonmark_to_html("> q\n"),
        "<blockquote>\n<p>q</p>\n</blockquote>\n"
    );
    assert_eq!(
        commonmark_to_html("```rust\nfn x() {}\n```\n"),
        "<pre><code class=\"language-rust\">fn x() {}\n</code></pre>\n"
    );
}

#[test]
fn links_and_refs() {
    assert_eq!(
        commonmark_to_html("[a](/u \"t\") [b]\n\n[b]: /v\n"),
        "<p><a href=\"/u\" title=\"t\">a</a> <a href=\"/v\">b</a></p>\n"
    );
    assert_eq!(
        commonmark_to_html("<https://x.org> ![i](p.png)\n"),
        "<p><a href=\"https://x.org\">https://x.org</a> <img src=\"p.png\" alt=\"i\" /></p>\n"
    );
}

#[test]
fn gfm_table_strike_task() {
    let html = markdown_to_html("| a | b |\n|:-|-:|\n| 1 | 2 |\n\n~~x~~\n\n- [x] done\n");
    assert!(html.contains("<th align=\"left\">a</th>"), "{html}");
    assert!(html.contains("<td align=\"right\">2</td>"), "{html}");
    assert!(html.contains("<del>x</del>"), "{html}");
    assert!(html.contains("checked"), "{html}");
}

#[test]
fn rich_text_conversion() {
    let doc =
        to_rich_text("# T\n\n- a\n  - b\n\n```rust\nlet x = 1;\n```\n\n---\n\n![alt](img.png)\n");
    let kinds: Vec<BlockKind> = doc.blocks.iter().map(|b| b.kind).collect();
    assert_eq!(kinds[0], BlockKind::Heading(1));
    assert!(matches!(
        kinds[1],
        BlockKind::ListItem { ordered: false, .. }
    ));
    assert_eq!(doc.blocks[2].depth, 1);
    assert!(matches!(kinds[3], BlockKind::FencedCode(l) if l.as_str() == "rust"));
    assert!(doc.blocks[3].spans.iter().any(|s| s.style.color.is_some()));
    assert_eq!(kinds[4], BlockKind::Rule);
    assert_eq!(doc.blocks[5].image_src(), Some("img.png"));
}

#[test]
fn markdown_round_trip() {
    let src = "# Title\n\nSome **bold** and *it* and `code` and [link](https://x.org).\n\n- one\n- two\n    - nested\n\n1. a\n2. b\n\n> quote\n\n```rust\nfn main() {}\n```\n\n---\n\n| h1 | h2 |\n| :-- | --: |\n| a | b |\n\n- [x] task\n";
    let doc = to_rich_text(src);
    let md = export(&doc);
    let again = to_rich_text(&md);
    assert_eq!(doc, again, "\n{md}");
}

#[test]
fn hostile_input_never_panics() {
    let samples = [
            "[[[[[[[[[[",
            "*_*_*_*_**__**",
            "> > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > > x",
            "- - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - x",
            "`````",
            "&#xFFFFFFFF; &#0; &bogus;",
            "[a](<b) ![",
            "|||\n|-|-|\n|",
            "\t\t- \t> \t```",
            "\u{0}\r\n\r",
        ];
    for s in samples {
        let _ = markdown_to_html(s);
        let doc = to_rich_text(s);
        let _ = export(&doc);
    }
    let deep = "*".repeat(5000) + "a" + &"*".repeat(5000);
    let _ = markdown_to_html(&deep);
    let brackets = "[".repeat(3000) + &"]".repeat(3000);
    let _ = markdown_to_html(&brackets);
}

/// GitHub alerts (`> [!NOTE]` etc.), marker case-insensitive,
/// alone on the first line of a top-level quote.
#[test]
fn github_alerts_parse_case_insensitive() {
    use crate::{MarkdownAlert, RichText};
    let cases = [
        ("NOTE", MarkdownAlert::Note),
        ("tip", MarkdownAlert::Tip),
        ("Important", MarkdownAlert::Important),
        ("WARNING", MarkdownAlert::Warning),
        ("caution", MarkdownAlert::Caution),
    ];
    for (marker, kind) in cases {
        let doc = RichText::from_markdown(&format!("> [!{marker}]\n> Corpo *um*\n"));
        assert_eq!(doc.blocks.len(), 1, "{marker}");
        assert_eq!(doc.blocks[0].kind, BlockKind::Alert(kind), "{marker}");
        assert_eq!(doc.blocks[0].text(), "Corpo um");
        assert_eq!(MarkdownAlert::from_marker(marker), Some(kind));
    }
    // Several paragraphs and a list in the same alert: one block.
    let doc = RichText::from_markdown("> [!TIP]\n> Um.\n>\n> - dois\n");
    assert_eq!(doc.blocks.len(), 1);
    assert_eq!(doc.blocks[0].kind, BlockKind::Alert(MarkdownAlert::Tip));
    assert!(doc.blocks[0].text().contains("Um.") && doc.blocks[0].text().contains("dois"));
    // Not alerts: a plain quote, text on the marker line, an unknown type
    // and a quote inside a list.
    for md in [
        "> nota comum\n",
        "> [!NOTE] texto na mesma linha\n",
        "> [!OUTRO]\n> x\n",
        "- > [!NOTE]\n  > x\n",
    ] {
        let doc = RichText::from_markdown(md);
        assert!(
            !doc.blocks
                .iter()
                .any(|b| matches!(b.kind, BlockKind::Alert(_))),
            "{md:?}"
        );
    }
    // Round trip through the exported Markdown.
    let doc = RichText::from_markdown("> [!CAUTION]\n> Não apague.\n");
    assert_eq!(RichText::from_markdown(&doc.to_markdown()), doc);
}

#[test]
fn github_alerts_to_html() {
    assert_eq!(
        markdown_to_html("> [!NOTE]\n> Hi\n"),
        "<div class=\"markdown-alert markdown-alert-note\">\n\
         <p class=\"markdown-alert-title\">Note</p>\n<p>Hi</p>\n</div>\n"
    );
    assert_eq!(
        markdown_to_html("> [!warning]\n> a\n>\n> b\n"),
        "<div class=\"markdown-alert markdown-alert-warning\">\n\
         <p class=\"markdown-alert-title\">Warning</p>\n<p>a</p>\n<p>b</p>\n</div>\n"
    );
    // Marker only: a title without a body.
    assert_eq!(
        markdown_to_html("> [!TIP]\n"),
        "<div class=\"markdown-alert markdown-alert-tip\">\n\
         <p class=\"markdown-alert-title\">Tip</p>\n</div>\n"
    );
    // Plain CommonMark does not know alerts.
    assert_eq!(
        commonmark_to_html("> [!NOTE]\n> Hi\n"),
        "<blockquote>\n<p>[!NOTE]\nHi</p>\n</blockquote>\n"
    );
}

fn long_markdown(paragraph: &str) -> String {
    let mut doc = String::new();
    for s in 0..40 {
        doc.push_str(&format!(
            "## Seção {s}\n\nTexto **forte** e [link](https://e.com/{s}).\n\n- item {s}\n- *outro*\n\n```rust\nfn f{s}() {{}}\n```\n\n"
        ));
        if s == 20 {
            doc.push_str(paragraph);
            doc.push_str("\n\n");
        }
        if s % 10 == 0 {
            doc.push_str("> citação\n\n| a | b |\n|---|---|\n| 1 | **2** |\n\n");
        }
    }
    doc
}

/// Editing a paragraph re-analyzes (inlines and highlighting) only the edited
/// leaf; the others come from the previous analysis. The memory keeps only what the
/// last version used.
#[test]
fn editing_one_paragraph_reparses_only_that_leaf() {
    let mut memo = ParseMemo::default();
    let first = to_rich_text_reusing(&long_markdown("Antes."), &mut memo);
    assert_eq!(first, text_mode(&long_markdown("Antes.")));
    assert!(memo.misses > 150, "first analysis: {}", memo.misses);
    let edited = long_markdown("Antes, com *uma* palavra a mais.");
    let doc = to_rich_text_reusing(&edited, &mut memo);
    assert_eq!(memo.misses, 1, "only the edited paragraph");
    assert_eq!(doc, text_mode(&edited));
    // With no change, nothing is parsed again; the memo does not grow.
    let entries = memo.len();
    to_rich_text_reusing(&edited, &mut memo);
    assert_eq!((memo.misses, memo.len()), (0, entries));
}

/// The viewer reads with the default policy (embedded HTML on), and a
/// keystroke must still re-analyze only the edited leaf, with the same result as
/// a fresh read.
#[test]
fn reuse_also_works_with_embedded_html_on() {
    let policy = crate::ContentPolicy::default();
    let mut memo = ParseMemo::default();
    let text = long_markdown("Antes <b>x</b>.");
    let first = to_rich_text_reusing_with_policy(&text, &mut memo, &policy);
    assert_eq!(first, to_rich_text_with_policy(&text, &policy));
    let edited = long_markdown("Antes <b>x</b> e <i>y</i>.");
    let doc = to_rich_text_reusing_with_policy(&edited, &mut memo, &policy);
    assert_eq!(memo.misses, 1, "only the edited paragraph");
    assert_eq!(doc, to_rich_text_with_policy(&edited, &policy));
}

/// The result with the memory is always that of the analysis from scratch, including
/// with link definitions (which change the meaning of `[x][ref]` across the whole
/// document: with them, the inlines are not reused).
#[test]
fn reusing_parse_matches_fresh_parse() {
    let texts = [
        long_markdown("Primeiro."),
        long_markdown("Primeiro [ref] e [x][ref]."),
        long_markdown("Primeiro [ref] e [x][ref].\n\n[ref]: https://r.com \"T\""),
        long_markdown("Primeiro [ref].\n\n[ref]: https://outro.com"),
        long_markdown("```python\nprint('x')\n```"),
        long_markdown("~~riscado~~ e - [x] tarefa"),
        String::new(),
        long_markdown("Fim."),
    ];
    let mut memo = ParseMemo::default();
    for text in &texts {
        assert_eq!(
            to_rich_text_reusing(text, &mut memo),
            text_mode(text),
            "{text:.40}"
        );
    }
}

/// Document with what the model does not represent (front matter,
/// footnote and link definitions, block HTML and comment).
const RAW_DOC: &str = "---\ntitle: Notas\ntags: [a, b]\n---\n\n# Título\n\nNota[^1] e [ref] com <sub>2</sub>.\n\n[^1]: rodapé\n    com continuação\n[^nota]: outra\n\n<!-- comentário\nem duas linhas -->\n\n<div align=\"center\">\n  <img src=\"x.png\">\n</div>\n\n[ref]: https://example.com \"Título\"\n\nFim.\n";

/// `[^1]` does not become a link with an invented destination (before, the definition
/// `[^1]: rodapé` became a link definition and the reference came out as
/// `[^1](rodap%C3%A9)`); the reference stays as it is.
#[test]
fn footnote_reference_stays_verbatim() {
    let md = export(&to_rich_text("Nota[^1].\n\n[^1]: rodapé\n"));
    assert!(md.starts_with("Nota[^1]."), "{md}");
    assert!(!md.contains("]("), "{md}");
    assert!(md.contains("[^1]: rodapé"), "{md}");
    let doc = to_rich_text("Nota[^1].");
    assert!(doc.links().is_empty());
}

/// Raw blocks come out byte for byte and the second pass equals the
/// first.
#[test]
fn raw_blocks_round_trip_byte_for_byte() {
    let doc = text_mode(RAW_DOC);
    let raws: Vec<String> = doc
        .blocks
        .iter()
        .filter(|b| b.kind == BlockKind::Raw)
        .map(|b| b.text())
        .collect();
    assert_eq!(
        raws,
        [
            "---\ntitle: Notas\ntags: [a, b]\n---",
            "[^1]: rodapé\n    com continuação\n[^nota]: outra",
            "<!-- comentário\nem duas linhas -->",
            "<div align=\"center\">\n  <img src=\"x.png\">\n</div>",
            "[ref]: https://example.com \"Título\"",
        ]
    );
    let first = export(&doc);
    for raw in &raws {
        assert!(first.contains(raw.as_str()), "{raw:?} em\n{first}");
    }
    assert!(
        first.contains("Nota[^1] e [ref](https://example.com) com <sub>2</sub>."),
        "{first}"
    );
    let second = export(&text_mode(&first));
    assert_eq!(first, second);
    assert_eq!(text_mode(&first), text_mode(&second));
}

/// What looks like a raw block but does not start a block (middle of a paragraph,
/// inside fenced code, indented in a list) stays what it was.
#[test]
fn raw_detection_only_at_top_level_block_starts() {
    let src = "Texto\n<!-- no meio -->\n\n```html\n<div>\n\n<!-- x -->\n```\n\n- item\n\n  <div>dentro</div>\n";
    let doc = text_mode(src);
    assert!(
        doc.blocks.iter().all(|b| b.kind != BlockKind::Raw),
        "{doc:?}"
    );
    let first = export(&doc);
    assert_eq!(export(&text_mode(&first)), first);
}

#[test]
fn bounded_searches_keep_entities_autolinks_and_raw_html() {
    // Entity: `;` at the limit of 32 name bytes works, one more does not.
    let name33 = format!("&{};", "a".repeat(33));
    assert_eq!(
        commonmark_to_html(&name33),
        format!("<p>&amp;{}</p>\n", "a".repeat(33) + ";")
    );
    assert_eq!(
        commonmark_to_html("&copy; &#35; &#x22;"),
        "<p>© # &quot;</p>\n"
    );
    // Autolinks stop at `<`, space and `>`.
    assert_eq!(
        commonmark_to_html("<http://a.b/c>"),
        "<p><a href=\"http://a.b/c\">http://a.b/c</a></p>\n"
    );
    assert_eq!(
        commonmark_to_html("<http://a b>"),
        "<p>&lt;http://a b&gt;</p>\n"
    );
    assert_eq!(
        commonmark_to_html("<<a@b.co>"),
        "<p>&lt;<a href=\"mailto:a@b.co\">a@b.co</a></p>\n"
    );
    // Embedded HTML: an unclosed comment is text, a closed one later is found.
    let doc = crate::RichText::from_markdown("x <!-- a <!-- b");
    assert_eq!(doc.plain_text(), "x <!-- a <!-- b");
    let doc = crate::RichText::from_markdown("x <!-- a <!-- b --> y");
    assert!(doc.plain_text().ends_with(" y"));
    // Several definitions in one paragraph all register (offset, no copies).
    let html = commonmark_to_html("[a]: /1\n[b]: /2\n[c]: /3\n\n[a] [b] [c]\n");
    assert_eq!(
        html,
        "<p><a href=\"/1\">a</a> <a href=\"/2\">b</a> <a href=\"/3\">c</a></p>\n"
    );
}

/// A Latin-1 letter such as `ª` is not punctuation, so the star
/// after `foo` is a left-flanking opener and emphasis starts.
#[test]
fn c17_latin1_letter_after_star_can_open_emphasis() {
    assert_eq!(
        commonmark_to_html("foo*ª bar*\n"),
        "<p>foo<em>ª bar</em></p>\n"
    );
}

/// Over the whole Latin-1 band, `is_punct` is true exactly for
/// the characters of Unicode categories P and S (ª º ² µ ¹ ¼ ½ ¾ and the soft
/// hyphen are not punctuation).
#[test]
fn c17_latin1_punctuation_is_exactly_categories_p_and_s() {
    use super::inline::is_punct;
    const PUNCT_OR_SYMBOL: &str = "¡¢£¤¥¦§¨©«¬®¯°±´¶·¸»¿×÷";
    let got: String = (0xA1_u32..=0xFF)
        .filter_map(char::from_u32)
        .filter(|&c| is_punct(c))
        .collect();
    assert_eq!(got, PUNCT_OR_SYMBOL);
}
