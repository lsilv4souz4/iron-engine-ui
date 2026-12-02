//! One rule for link destinations in every reader and writer of the crate
//!
//! Blocked schemes must not come out as an `href` in HTML, nor as the link of
//! a rich-text span. The allowed ones (`http`, `https`, `mailto`, `tel` and
//! relative links) must come out unchanged. Each test covers one path:
//!
//! - Markdown to HTML: `markdown_to_html` and `commonmark_to_html`;
//! - Markdown to rich text: `RichText::from_markdown`;
//! - HTML to rich text: `RichText::from_html`;
//! - rich text to HTML: `RichText::to_html`.
//!
//! Each test checks every destination and collects all the problems, so one
//! failure message lists every destination that breaks the rule.
use iron_text::{commonmark_to_html, markdown_to_html, Block, RichText, Span};

/// A Markdown-to-HTML converter of the crate.
type Converter = fn(&str) -> String;

/// Destinations that must never come out as a link.
const BLOCKED: [&str; 6] = [
    "javascript:alert(1)",
    "vbscript:msgbox(1)",
    "data:text/html,hola",
    "file:///c:/x.txt",
    "ms-msdt:id",
    "search-ms:query",
];

/// Destinations that must come out exactly as written.
const ALLOWED: [&str; 6] = [
    "https://exemplo.com/a",
    "http://exemplo.com/",
    "mailto:pessoa@exemplo.com",
    "tel:+5511999999999",
    "/caminho/relativo",
    "pagina.html",
];

/// The destinations of every link in a rich-text document.
fn link_destinations(doc: &RichText) -> Vec<String> {
    doc.blocks
        .iter()
        .flat_map(|block| block.spans.iter())
        .filter_map(|span| span.style.link.clone())
        .collect()
}

fn href_attr(dest: &str) -> String {
    format!("href=\"{dest}\"")
}

#[test]
fn markdown_to_html_emits_only_allowed_link_schemes() {
    let converters: [(&str, Converter); 2] = [
        ("markdown_to_html", markdown_to_html),
        ("commonmark_to_html", commonmark_to_html),
    ];
    let mut problems = Vec::new();
    for (name, convert) in converters {
        for dest in BLOCKED {
            let html = convert(&format!("[x]({dest})"));
            if html.contains("href") {
                problems.push(format!("{name}: blocked {dest:?} came out as {html:?}"));
            }
        }
        for dest in ALLOWED {
            let html = convert(&format!("[x]({dest})"));
            if !html.contains(&href_attr(dest)) {
                problems.push(format!("{name}: allowed {dest:?} lost its href: {html:?}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn markdown_to_rich_text_keeps_only_allowed_link_schemes() {
    let mut problems = Vec::new();
    for dest in BLOCKED {
        let links = link_destinations(&RichText::from_markdown(&format!("[x]({dest})")));
        if !links.is_empty() {
            problems.push(format!(
                "from_markdown: blocked {dest:?} kept as link {links:?}"
            ));
        }
    }
    for dest in ALLOWED {
        let links = link_destinations(&RichText::from_markdown(&format!("[x]({dest})")));
        if !links.iter().any(|link| link == dest) {
            problems.push(format!(
                "from_markdown: allowed {dest:?} lost its link: {links:?}"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn html_to_rich_text_keeps_only_allowed_link_schemes() {
    let mut problems = Vec::new();
    for dest in BLOCKED {
        let links = link_destinations(&RichText::from_html(&format!("<a href=\"{dest}\">x</a>")));
        if !links.is_empty() {
            problems.push(format!(
                "from_html: blocked {dest:?} kept as link {links:?}"
            ));
        }
    }
    for dest in ALLOWED {
        let links = link_destinations(&RichText::from_html(&format!("<a href=\"{dest}\">x</a>")));
        if !links.iter().any(|link| link == dest) {
            problems.push(format!(
                "from_html: allowed {dest:?} lost its link: {links:?}"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn rich_text_to_html_emits_only_allowed_link_schemes() {
    let linked =
        |dest: &str| RichText::from_blocks([Block::paragraph([Span::new("x").link(dest)])]);
    let mut problems = Vec::new();
    for dest in BLOCKED {
        let html = linked(dest).to_html();
        if html.contains("href") {
            problems.push(format!("to_html: blocked {dest:?} came out as {html:?}"));
        }
    }
    for dest in ALLOWED {
        let html = linked(dest).to_html();
        if !html.contains(&href_attr(dest)) {
            problems.push(format!("to_html: allowed {dest:?} lost its href: {html:?}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// The allowed destinations are guarded on their own, so they stay active
// while the blocked-scheme tests above are ignored (allowed links come
// out the same before and after the fix).

#[test]
fn markdown_to_html_keeps_allowed_link_destinations() {
    let converters: [(&str, Converter); 2] = [
        ("markdown_to_html", markdown_to_html),
        ("commonmark_to_html", commonmark_to_html),
    ];
    let mut problems = Vec::new();
    for (name, convert) in converters {
        for dest in ALLOWED {
            let html = convert(&format!("[x]({dest})"));
            if !html.contains(&href_attr(dest)) {
                problems.push(format!("{name}: allowed {dest:?} lost its href: {html:?}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn markdown_to_rich_text_keeps_allowed_link_destinations() {
    let mut problems = Vec::new();
    for dest in ALLOWED {
        let links = link_destinations(&RichText::from_markdown(&format!("[x]({dest})")));
        if !links.iter().any(|link| link == dest) {
            problems.push(format!(
                "from_markdown: allowed {dest:?} lost its link: {links:?}"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn html_to_rich_text_keeps_allowed_link_destinations() {
    let mut problems = Vec::new();
    for dest in ALLOWED {
        let links = link_destinations(&RichText::from_html(&format!("<a href=\"{dest}\">x</a>")));
        if !links.iter().any(|link| link == dest) {
            problems.push(format!(
                "from_html: allowed {dest:?} lost its link: {links:?}"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn rich_text_to_html_keeps_allowed_link_destinations() {
    let linked =
        |dest: &str| RichText::from_blocks([Block::paragraph([Span::new("x").link(dest)])]);
    let mut problems = Vec::new();
    for dest in ALLOWED {
        let html = linked(dest).to_html();
        if !html.contains(&href_attr(dest)) {
            problems.push(format!("to_html: allowed {dest:?} lost its href: {html:?}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
