//! Embedded HTML in Markdown one test per rule of the
//! `ContentPolicy`, each showing that the default blocks it and that a changed
//! policy lets it through; obfuscation cases; and the `Text` mode.
#![cfg(not(target_arch = "wasm32"))]

use iron_text::{markdown_to_html_with_policy, BlockKind, ContentPolicy, HtmlMode, RichText};

fn default_html(md: &str) -> String {
    markdown_to_html_with_policy(md, &ContentPolicy::default())
}

fn html_with(md: &str, policy: &ContentPolicy) -> String {
    markdown_to_html_with_policy(md, policy)
}

// ------------------------------------------------------------ one test per rule

#[test]
fn script_is_blocked_by_default_and_allowed_when_changed() {
    let md = "<script>alert(1)</script>\n\nafter";
    let safe = default_html(md);
    assert!(
        !safe.contains("script") && !safe.contains("alert"),
        "{safe}"
    );
    assert!(safe.contains("after"));
    let open = html_with(md, &ContentPolicy::default().allow_html_element("script"));
    assert!(open.contains("<script>alert(1)</script>"), "{open}");
    // Inline: the content of a dropped script goes with it.
    let inline = default_html("a <script>evil()</script> b");
    assert!(
        !inline.contains("evil") && !inline.contains("<script"),
        "{inline}"
    );
}

#[test]
fn style_element_is_blocked_by_default_and_allowed_when_changed() {
    let md = "<style>p{color:red}</style>\n\nafter";
    let safe = default_html(md);
    assert!(!safe.contains("style") && !safe.contains("color"), "{safe}");
    let open = html_with(md, &ContentPolicy::default().allow_html_element("style"));
    assert!(open.contains("<style>p{color:red}</style>"), "{open}");
}

#[test]
fn event_handlers_are_blocked_by_default_and_allowed_when_changed() {
    let md = "<p onclick=\"x()\" onmouseover=\"y()\">hi</p>";
    let safe = default_html(md);
    assert!(
        !safe.contains("onclick") && !safe.contains("onmouseover"),
        "{safe}"
    );
    assert!(safe.contains("<p>hi</p>"), "{safe}");
    let open = html_with(
        md,
        &ContentPolicy::default().allow_html_attribute("p", "onclick"),
    );
    assert!(
        open.contains("onclick=\"x()\"") && !open.contains("onmouseover"),
        "{open}"
    );
}

#[test]
fn javascript_href_is_blocked_by_default_and_allowed_when_changed() {
    let md = "<div><a href=\"javascript:alert(1)\">x</a></div>";
    let safe = default_html(md);
    assert!(
        !safe.contains("javascript") && safe.contains("<a>x</a>"),
        "{safe}"
    );
    let open = html_with(
        md,
        &ContentPolicy::default().allow_link_scheme("javascript"),
    );
    assert!(open.contains("href=\"javascript:alert(1)\""), "{open}");
    let inline = default_html("a <a href=\"javascript:x\">b</a>");
    assert!(!inline.contains("javascript"), "{inline}");
}

#[test]
fn iframe_is_blocked_by_default_and_allowed_when_changed() {
    let md = "<iframe src=\"https://e.com/f\">fallback</iframe>";
    let safe = default_html(md);
    assert!(
        !safe.contains("iframe") && safe.contains("fallback"),
        "{safe}"
    );
    let policy = ContentPolicy::default()
        .allow_html_element("iframe")
        .allow_html_attribute("iframe", "src");
    let open = html_with(md, &policy);
    assert!(open.contains("<iframe src=\"https://e.com/f\">"), "{open}");
}

#[test]
fn src_outside_the_image_rule_is_blocked_by_default_and_allowed_when_changed() {
    // An img src follows the image rule, not the link rule: `data:` is
    // allowed for images by media type only.
    let md = "<img src=\"data:text/html,x\" alt=\"a\">";
    let safe = default_html(md);
    assert!(safe.contains("<img") && !safe.contains("data:"), "{safe}");
    let open = html_with(
        md,
        &ContentPolicy::default().allow_image_data_type("text/html"),
    );
    assert!(open.contains("src=\"data:text/html,x\""), "{open}");
    let ok = default_html("<img src=\"https://e.com/a.png\" alt=\"a\">");
    assert!(ok.contains("src=\"https://e.com/a.png\""), "{ok}");
}

#[test]
fn unknown_element_is_blocked_by_default_and_allowed_when_changed() {
    let md = "a <blink>hello</blink> b";
    let safe = default_html(md);
    assert!(!safe.contains("blink") && safe.contains("hello"), "{safe}");
    let open = html_with(md, &ContentPolicy::default().allow_html_element("blink"));
    assert!(open.contains("<blink>hello</blink>"), "{open}");
    for no in ["embed", "object", "form", "input", "link", "meta", "base"] {
        let out = default_html(&format!("x <{no} src=\"https://e.com\"> y"));
        assert!(!out.contains(&format!("<{no}")), "{no}: {out}");
    }
}

#[test]
fn unknown_attribute_is_blocked_by_default_and_allowed_when_changed() {
    let md = "<p data-x=\"1\" id=\"i\" class=\"c\">t</p>";
    let safe = default_html(md);
    assert!(
        !safe.contains("data-x") && !safe.contains("id=") && !safe.contains("class"),
        "{safe}"
    );
    let open = html_with(
        md,
        &ContentPolicy::default().allow_html_attribute("p", "data-x"),
    );
    assert!(open.contains("data-x=\"1\""), "{open}");
}

#[test]
fn style_and_srcdoc_attributes_are_blocked_by_default() {
    let md = "<span style=\"color:red\" srcdoc=\"<b>\">x</span>";
    let safe = default_html(md);
    assert!(
        !safe.contains("style") && !safe.contains("srcdoc"),
        "{safe}"
    );
    let open = html_with(
        md,
        &ContentPolicy::default().allow_html_attribute("span", "style"),
    );
    assert!(open.contains("style=\"color:"), "{open}");
    // An allowed style is reduced to a valid color.
    let bad = html_with(
        "<span style=\"background:url(javascript:x)\">x</span>",
        &ContentPolicy::default().allow_html_attribute("span", "style"),
    );
    assert!(
        !bad.contains("style") && !bad.contains("javascript"),
        "{bad}"
    );
}

#[test]
fn text_mode_escapes_and_raw_mode_passes_through() {
    let md = "<div onclick=\"x()\">a</div>";
    let text = html_with(md, &ContentPolicy::default().with_html_mode(HtmlMode::Text));
    assert!(text.contains("&lt;div") && !text.contains("<div"), "{text}");
    let raw = html_with(md, &ContentPolicy::default().with_html_mode(HtmlMode::Raw));
    assert!(raw.contains("<div onclick=\"x()\">a</div>"), "{raw}");
}

// ------------------------------------------------------------ obfuscation

#[test]
fn obfuscated_script_and_handlers_do_not_pass() {
    let cases = [
        "<SCRIPT>alert(1)</SCRIPT>",
        "<ScRiPt\n>alert(1)</sCrIpT >",
        "<script\t>alert(1)</script>",
        "<img src=x onerror=alert(1)>",
        "<p ONCLICK = \"alert(1)\" >x</p>",
        "<p\nonclick\n=\n'alert(1)'>x</p>",
        "<p onclick=alert(1)>x</p>",
        "<a href=\"x\" HREF=\"javascript:alert(1)\" onfocus=\"a()\">x</a>",
        "<a\nhref\n=\n\"javascript:alert(1)\"\n>x</a>",
        "<a href=\"jav&#x61;script:alert(1)\">x</a>",
        "<a href=\"&#106;avascript:alert(1)\">x</a>",
        "<a href=\" JaVa&Tab;Script:alert(1)\">x</a>",
        "<a href=\"javascript&colon;alert(1)\">x</a>",
        "<a href=\"vbscript:x\">x</a>",
        "<div><script>alert(1)",
        "<scr<script>ipt>alert(1)</scr</script>ipt>",
        "text <img src=\"x\" onerror=\"alert(1)\"",
    ];
    for md in cases {
        for text in [default_html(md), default_html(&format!("a {md}"))] {
            // Only inside a real tag (from `<` to `>`) is a word dangerous;
            // escaped text such as `&lt;p onclick` is just text.
            let lower = text.to_ascii_lowercase();
            assert!(!lower.contains("<script"), "{md:?} -> {text}");
            for tag in lower.split('<').skip(1) {
                let tag = tag.split('>').next().unwrap_or("");
                for bad in ["onerror", "onclick", "onfocus", "javascript", "vbscript"] {
                    assert!(!tag.contains(bad), "{md:?} -> {text}");
                }
            }
        }
    }
}

#[test]
fn entities_in_attribute_values_cannot_break_out() {
    // Not a tag for CommonMark: it stays escaped text, never markup.
    let slash = default_html("<img/src=x/onerror=alert(1)>");
    assert!(!slash.contains("<img"), "{slash}");
    let out = default_html(
        "<a href=\"https://e.com/?a=&quot;&gt;&lt;script&gt;x\" title='\"><script>y'>t</a>",
    );
    assert!(!out.contains("<script"), "{out}");
    assert!(out.contains("&quot;"), "{out}");
}

#[test]
fn unclosed_tags_are_closed() {
    let out = default_html("<div><b><i>text");
    assert!(out.contains("</i></b></div>"), "{out}");
    let inline = default_html("a <b>bold *and <i>x*");
    assert_eq!(
        inline.matches("<b>").count(),
        inline.matches("</b>").count(),
        "{inline}"
    );
    assert_eq!(
        inline.matches("<i>").count(),
        inline.matches("</i>").count(),
        "{inline}"
    );
    let stray = default_html("a </b> b </div>");
    assert!(
        !stray.contains("</b>") && !stray.contains("</div>"),
        "{stray}"
    );
}

#[test]
fn deep_nesting_is_limited_to_128_open_elements() {
    let md = format!("{}x{}", "<div>".repeat(500), "</div>".repeat(500));
    let out = default_html(&md);
    assert!(out.contains('x'));
    assert_eq!(out.matches("<div>").count(), 128, "open elements kept");
    assert_eq!(out.matches("</div>").count(), 128, "all of them closed");
    let spans = format!("p {}x{}", "<b>".repeat(1000), "</b>".repeat(1000));
    let out = default_html(&spans);
    assert_eq!(out.matches("<b>").count(), out.matches("</b>").count());
    assert!(out.matches("<b>").count() <= 128);
}

// ------------------------------------------------------------ rich text

#[test]
fn rich_text_reads_allowed_html_and_drops_the_rest() {
    let md = "<div>\n<b>bold</b> and <a href=\"https://e.com\">link</a>\n<script>evil()</script>\n</div>\n\nplain <i>it</i> <u>un</u>\n";
    let doc = RichText::from_markdown(md);
    let text = doc.plain_text();
    assert!(
        text.contains("bold and link") && text.contains("plain it un"),
        "{text}"
    );
    assert!(!text.contains("evil") && !text.contains('<'), "{text}");
    assert!(doc
        .blocks
        .iter()
        .flat_map(|b| &b.spans)
        .any(|s| s.style.weight == 700));
    assert!(doc
        .blocks
        .iter()
        .flat_map(|b| &b.spans)
        .any(|s| s.style.italic));
    assert_eq!(doc.links().len(), 1);
}

#[test]
fn rich_text_link_rule_holds_in_every_mode() {
    let md = "<p><a href=\"javascript:alert(1)\">x</a></p>\n\nz <a href=\"javascript:q\">w</a>";
    for mode in [HtmlMode::Sanitized, HtmlMode::Raw] {
        let policy = ContentPolicy::default().with_html_mode(mode);
        let doc = RichText::from_markdown_with_policy(md, &policy);
        assert!(doc.links().is_empty(), "{mode:?}");
        let dump = format!("{doc:?}");
        assert!(!dump.contains("javascript"), "{mode:?}: {dump}");
    }
}

#[test]
fn rich_text_text_mode_keeps_html_as_raw_source() {
    let md = "<div>\n**x**\n</div>\n\na <sub>2</sub>\n";
    let policy = ContentPolicy::default().with_html_mode(HtmlMode::Text);
    let doc = RichText::from_markdown_with_policy(md, &policy);
    assert!(doc.blocks.iter().any(|b| b.kind == BlockKind::Raw));
    assert!(doc
        .blocks
        .iter()
        .flat_map(|b| &b.spans)
        .any(|s| s.style.raw && s.text == "<sub>"));
}

#[test]
fn rich_text_keeps_comments_as_raw_blocks() {
    let doc = RichText::from_markdown("a\n\n<!-- note -->\n\nb");
    assert!(doc
        .blocks
        .iter()
        .any(|b| b.kind == BlockKind::Raw && b.text() == "<!-- note -->"));
}
