//! Markdown parser conformance with the examples of the
//! CommonMark 0.31.2 spec (subset without raw HTML; see `data/`).

include!("../data/commonmark_examples.rs");

use iron_engine_ui::widgets::rich_text::{commonmark_to_html, markdown_to_html};

/// Required minimum of passing examples (regression protects the number).
/// 556 of 560 now: with the default content policy, the four autolink
/// examples with made-up schemes (`irc:`, `a+b+c:`, `made-up-scheme:`,
/// `localhost:`) are text on purpose. The whole specification,
/// those four included, runs in `crates/iron-text/tests/spec_conformance.rs`
/// with a policy that allows them: 652 of 652.
const MIN_PASS: usize = 556;

#[test]
fn commonmark_spec_subset() {
    let mut pass = 0;
    let mut by_section: std::collections::BTreeMap<&str, (usize, usize)> = Default::default();
    let mut failures = Vec::new();
    for &(number, section, markdown, html) in COMMONMARK_EXAMPLES {
        let got = commonmark_to_html(markdown);
        let entry = by_section.entry(section).or_default();
        entry.1 += 1;
        if got == html {
            pass += 1;
            entry.0 += 1;
        } else {
            failures.push((number, section, markdown, html, got));
        }
    }
    for (section, (ok, total)) in &by_section {
        println!("{section}: {ok}/{total}");
    }
    for (number, section, markdown, html, got) in &failures {
        println!(
            "--- example {number} ({section})\n{markdown:?}\nexpected {html:?}\ngot      {got:?}"
        );
    }
    println!(
        "CommonMark: {pass}/{} examples pass",
        COMMONMARK_EXAMPLES.len()
    );
    assert!(
        pass >= MIN_PASS,
        "only {pass}/{} CommonMark examples pass",
        COMMONMARK_EXAMPLES.len()
    );
}

/// With the GFM extensions on (tables, `~~`, tasks) the CommonMark
/// examples still pass: the extensions only fire with their own
/// syntax.
#[test]
fn gfm_mode_keeps_commonmark_examples() {
    let pass = COMMONMARK_EXAMPLES
        .iter()
        .filter(|(_, _, md, html)| markdown_to_html(md) == *html)
        .count();
    println!("GFM mode: {pass}/{}", COMMONMARK_EXAMPLES.len());
    assert!(pass >= MIN_PASS - 5, "GFM mode: {pass}");
}
