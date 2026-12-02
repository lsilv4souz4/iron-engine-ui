//! GFM extended autolink: off by default, on by the policy.
//! The links it makes go through the link rule of the policy.

use iron_text::{markdown_to_html_with_policy, ContentPolicy, RichText};

fn on() -> ContentPolicy {
    ContentPolicy::default().with_extended_autolink(true)
}

fn html(md: &str, policy: &ContentPolicy) -> String {
    markdown_to_html_with_policy(md, policy)
}

#[test]
fn off_by_default_and_nothing_changes() {
    assert!(!ContentPolicy::default().extended_autolink());
    for md in [
        "www.commonmark.org",
        "https://example.com/a",
        "foo@bar.baz",
        "(www.a.com) and *www.b.com*",
    ] {
        let out = html(md, &ContentPolicy::default());
        assert!(!out.contains("<a "), "{md} -> {out}");
        assert!(RichText::from_markdown(md).links().is_empty(), "{md}");
    }
}

#[test]
fn on_makes_the_links_of_the_gfm_rules() {
    let p = on();
    assert_eq!(
        html("www.commonmark.org", &p),
        "<p><a href=\"http://www.commonmark.org\">www.commonmark.org</a></p>\n"
    );
    assert_eq!(
        html("Visit https://example.com/a.b.", &p),
        "<p>Visit <a href=\"https://example.com/a.b\">https://example.com/a.b</a>.</p>\n"
    );
    assert_eq!(
        html("write to foo@bar.baz.", &p),
        "<p>write to <a href=\"mailto:foo@bar.baz\">foo@bar.baz</a>.</p>\n"
    );
    // Not inside a link, a code span or a code block.
    let out = html(
        "[www.a.com](https://b.com) `www.c.com`\n\n    www.d.com\n",
        &p,
    );
    assert_eq!(out.matches("<a ").count(), 1, "{out}");
}

#[test]
fn rich_text_gets_the_link_too() {
    let doc = RichText::from_markdown_with_policy("go to www.example.com now", &on());
    assert_eq!(doc.links().len(), 1);
    assert_eq!(
        doc.links().first().map(|l| l.2.as_str()),
        Some("http://www.example.com")
    );
}

#[test]
fn the_link_rule_still_applies() {
    // `ftp` is not allowed by default: the text stays, without a link.
    let out = html("ftp://files.example.com/x", &on());
    assert!(!out.contains("<a "), "{out}");
    assert!(out.contains("ftp://files.example.com/x"), "{out}");
    let allowed = on().allow_link_scheme("ftp");
    assert!(html("ftp://files.example.com/x", &allowed).contains("<a href=\"ftp://"));
    // No `mailto`: the address is text.
    let no_mail = on().with_link_schemes(["https"]);
    assert!(!html("foo@bar.baz", &no_mail).contains("<a "));
}

#[test]
fn not_a_link() {
    let p = on();
    for md in [
        "wwwx.example.com",
        "awww.example.com",
        "http://localhost",
        "www.",
        "www.a_b.c_d",
        "a.b-c_d@a.b-",
        "@bar.baz",
        "hello@mail+xyz.example",
    ] {
        let out = html(md, &p);
        assert!(!out.contains("<a "), "{md} -> {out}");
    }
}

#[test]
fn long_inputs_are_not_a_problem() {
    let p = on();
    let url = format!("www.a.com/{}", ")".repeat(50_000));
    let out = html(&url, &p);
    assert!(
        out.contains("<a href=\"http://www.a.com/\">"),
        "{}",
        &out[..60]
    );
    let many = "a@".repeat(50_000);
    assert!(!html(&many, &p).contains("<a "));
}
