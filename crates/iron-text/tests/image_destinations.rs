//! One rule for image destinations: an image source
//! follows the image rule of the `ContentPolicy` in every path that writes an
//! image: Markdown to HTML, Markdown to rich text (and its HTML output), and
//! the filter of HTML written inside Markdown.
//!
//! A refused image becomes its alternative text. `data:` is allowed only for
//! raster image types (PNG, JPEG, GIF, WebP), never for SVG or HTML.
use iron_text::{markdown_to_html, ContentPolicy, RichText};

/// Destinations an image must never keep, in Markdown.
const BLOCKED_IMAGES: [&str; 3] = [
    "javascript:alert(1)",
    "data:text/html,<script>alert(1)</script>",
    "data:image/svg+xml,<svg onload=alert(1)>",
];

fn rich_html(markdown: &str) -> String {
    RichText::from_markdown(markdown).to_html()
}

#[test]
fn refused_image_sources_do_not_come_out_in_markdown_to_html() {
    let mut problems = Vec::new();
    for dest in BLOCKED_IMAGES {
        let out = markdown_to_html(&format!("![a]({dest})"));
        if out.contains("src=") || out.contains("javascript:") || out.contains("<svg") {
            problems.push(format!("markdown_to_html kept {dest:?}: {out}"));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn refused_image_sources_do_not_come_out_in_rich_text() {
    let mut problems = Vec::new();
    for dest in BLOCKED_IMAGES {
        let out = rich_html(&format!("![a]({dest})"));
        if out.contains("src=") || out.contains("javascript:") || out.contains("<svg") {
            problems.push(format!("rich text kept {dest:?}: {out}"));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn refused_image_becomes_its_alt_text() {
    let out = markdown_to_html("![logo](javascript:alert(1))");
    assert!(out.contains("logo") && !out.contains("<img"), "{out}");
    let rich = rich_html("![logo](javascript:alert(1))");
    assert!(rich.contains("logo") && !rich.contains("<img"), "{rich}");
}

#[test]
fn raster_data_image_passes_in_both_paths() {
    let dest = "data:image/png;base64,iVBORw0KGgo=";
    let out = markdown_to_html(&format!("![a]({dest})"));
    assert!(out.contains(&format!("src=\"{dest}\"")), "{out}");
    let rich = rich_html(&format!("![a]({dest})"));
    assert!(rich.contains(&format!("src=\"{dest}\"")), "{rich}");
}

#[test]
fn raster_data_types_pass_and_svg_does_not() {
    for mime in ["image/jpeg", "image/gif", "image/webp"] {
        let dest = format!("data:{mime};base64,AAAA");
        let out = markdown_to_html(&format!("![a]({dest})"));
        assert!(out.contains(&format!("src=\"{dest}\"")), "{mime}: {out}");
    }
    let svg = markdown_to_html("![a](data:image/svg+xml;base64,PHN2Zz4=)");
    assert!(!svg.contains("src="), "{svg}");
}

#[test]
fn embedded_html_image_follows_the_same_rule() {
    let ok = markdown_to_html("<img src=\"data:image/png;base64,AAAA\" alt=\"a\">");
    assert!(ok.contains("src=\"data:image/png;base64,AAAA\""), "{ok}");
    let bad = markdown_to_html("<img src=\"javascript:alert(1)\" alt=\"a\">");
    assert!(!bad.contains("javascript:"), "{bad}");
    let svg = markdown_to_html("<img src=\"data:image/svg+xml;base64,PHN2Zz4=\" alt=\"a\">");
    assert!(!svg.contains("src="), "{svg}");
}

#[test]
fn default_policy_has_no_data_scheme_for_links() {
    // The link rule is unchanged: data: links stay refused.
    let out = markdown_to_html("[a](data:image/png;base64,AAAA)");
    assert!(!out.contains("href="), "{out}");
    assert!(!ContentPolicy::default().allows_link("data:image/png;base64,AAAA"));
}

/// The HTML reader and the HTML writer follow the same image rule as the
/// Markdown paths: one image, one rule.
#[test]
fn html_import_and_export_follow_the_image_rule() {
    let imported = iron_text::RichText::from_html(r#"<img src="javascript:alert(1)" alt="pic">"#);
    let html = imported.to_html();
    assert!(!html.contains("javascript:"), "{html}");
    assert!(html.contains("pic"), "{html}");
    let kept = iron_text::RichText::from_html(r#"<img src="https://example.com/a.png" alt="pic">"#);
    assert!(kept
        .to_html()
        .contains(r#"src="https://example.com/a.png""#));
}
