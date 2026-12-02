//! The content policy and the obfuscated spellings of blocked schemes
//!
//! The default policy lets through only `http`, `https`, `mailto`, `tel` and
//! relative links; an app can change that with a `ContentPolicy`. A blocked
//! destination becomes text (the label stays) and is never an `href`.
use iron_text::{
    markdown_to_html, markdown_to_html_with_policy, Block, ContentPolicy, RichText, Span,
};

/// The destinations of every link in a rich-text document.
fn link_destinations(doc: &RichText) -> Vec<String> {
    doc.blocks
        .iter()
        .flat_map(|block| block.spans.iter())
        .filter_map(|span| span.style.link.clone())
        .collect()
}

#[test]
fn blocked_link_keeps_its_label_as_text() {
    assert_eq!(
        markdown_to_html("[click *me*](javascript:alert(1))"),
        "<p>click <em>me</em></p>\n"
    );
    let doc = RichText::from_markdown("[click](vbscript:x)");
    assert_eq!(doc.plain_text(), "click");
    assert!(link_destinations(&doc).is_empty());
    assert_eq!(
        RichText::from_html("<a href=\"data:,x\">label</a>").plain_text(),
        "label"
    );
    let linked = RichText::from_blocks([Block::paragraph([Span::new("label").link("file:///x")])]);
    assert_eq!(linked.to_html(), "<p>label</p>");
}

#[test]
fn app_can_allow_file_and_it_comes_out() {
    let policy = ContentPolicy::default().allow_link_scheme("file");
    let md = "[x](file:///c:/x.txt)";
    let html = "<a href=\"file:///c:/x.txt\">x</a>";
    // Default: blocked on every path.
    assert!(!markdown_to_html(md).contains("href"));
    assert!(link_destinations(&RichText::from_markdown(md)).is_empty());
    assert!(link_destinations(&RichText::from_html(html)).is_empty());
    // Allowed by the app: every path lets it out.
    assert!(markdown_to_html_with_policy(md, &policy).contains("href=\"file:///c:/x.txt\""));
    assert_eq!(
        link_destinations(&RichText::from_markdown_with_policy(md, &policy)),
        ["file:///c:/x.txt"]
    );
    let doc = RichText::from_html_with_policy(html, &policy);
    assert_eq!(link_destinations(&doc), ["file:///c:/x.txt"]);
    assert!(doc
        .to_html_with_policy(&policy)
        .contains("href=\"file:///c:/x.txt\""));
    assert!(!doc.to_html().contains("href"));
    // The others stay blocked.
    assert!(!markdown_to_html_with_policy("[x](javascript:a)", &policy).contains("href"));
}

#[test]
fn app_can_allow_its_own_scheme_or_restrict_the_list() {
    let own = ContentPolicy::default().allow_link_scheme("MyApp:");
    assert!(markdown_to_html_with_policy("[x](myapp://open/1)", &own)
        .contains("href=\"myapp://open/1\""));
    assert!(!markdown_to_html("[x](myapp://open/1)").contains("href"));
    let only_https = ContentPolicy::default().with_link_schemes(["https"]);
    assert!(!markdown_to_html_with_policy("[x](http://a.b)", &only_https).contains("href"));
    assert!(markdown_to_html_with_policy("[x](https://a.b)", &only_https).contains("href"));
    let no_relative = ContentPolicy::default().with_relative_links(false);
    assert!(!markdown_to_html_with_policy("[x](/a)", &no_relative).contains("href"));
}

#[test]
fn images_follow_the_rule_only_where_they_become_links() {
    // Rich text shows an image as a link span: a blocked one is its alt text.
    let doc = RichText::from_markdown("![logo](javascript:alert(1))");
    assert!(link_destinations(&doc).is_empty());
    assert_eq!(doc.plain_text(), "logo");
    let ok = RichText::from_markdown("![logo](pic.png)");
    assert_eq!(link_destinations(&ok), ["pic.png"]);
}

/// Obfuscated spellings of `javascript:` as a Markdown destination.
const OBFUSCATED_MARKDOWN: [&str; 8] = [
    "java&#x73;cript:alert(1)",
    "java&#115;cript:alert(1)",
    "JaVaScRiPt:alert(1)",
    "&#106;avascript:alert(1)",
    "javascript&colon;alert(1)",
    "java&Tab;script:alert(1)",
    "javascript&#58;alert(1)",
    "&#x6A;&#x61;vascript:alert(1)",
];

#[test]
fn obfuscated_schemes_in_markdown_never_become_links() {
    for dest in OBFUSCATED_MARKDOWN {
        let md = format!("[x]({dest})");
        let html = markdown_to_html(&md);
        assert!(!html.contains("href"), "{dest:?} -> {html:?}");
        let links = link_destinations(&RichText::from_markdown(&md));
        assert!(links.is_empty(), "{dest:?} -> {links:?}");
    }
    // Angle-bracket destinations, autolinks, references and leading spaces.
    for md in [
        "[x](<javascript:alert(1)>)",
        "<javascript:alert(1)>",
        "[x][r]\n\n[r]: javascript:alert(1)",
        "[x]( javascript:alert(1))",
    ] {
        assert!(!markdown_to_html(md).contains("href"), "{md:?}");
        assert!(
            link_destinations(&RichText::from_markdown(md)).is_empty(),
            "{md:?}"
        );
    }
}

#[test]
fn obfuscated_schemes_in_html_and_rich_text_never_become_links() {
    let raw = [
        " JaVa\tScRiPt:alert(1)",
        "java\nscript:alert(1)",
        "\u{1}\u{2}javascript:alert(1)",
        "java&#x73;cript:alert(1)",
        "java&#115;cript:alert(1)",
        "javascript&colon;alert(1)",
        "java&Tab;script:alert(1)",
        "  vbscript:x",
        "DATA:text/html,x",
    ];
    for dest in raw {
        let doc = RichText::from_html(&format!("<a href=\"{dest}\">x</a>"));
        assert!(link_destinations(&doc).is_empty(), "from_html {dest:?}");
        // Straight into a span: the writer decides on its own.
        let linked = RichText::from_blocks([Block::paragraph([Span::new("x").link(dest)])]);
        assert!(!linked.to_html().contains("href"), "to_html {dest:?}");
    }
}

#[test]
fn rule_does_not_block_what_is_relative() {
    for dest in ["?q=a:b", "#a:b", "/a:b", "./a:b", "//host/x", "a%3Ab"] {
        let html = markdown_to_html(&format!("[x]({dest})"));
        assert!(html.contains("href"), "{dest:?} -> {html:?}");
    }
}
