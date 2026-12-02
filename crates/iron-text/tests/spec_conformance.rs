//! Conformance tests: the CommonMark 0.31.2 examples and the GFM extension
//! examples, run through the crate's own converters.
//!
//! The data is `tests/spec/examples.tsv`, made by `tests/spec/convert.py` from
//! the two downloaded files in that folder (see `tests/spec/LICENSE-NOTE.md`).
//!
//! Every example must pass, except those listed in
//! `tests/spec/known_failures.txt`. The list must match the real results
//! exactly: a new failure fails the test, and a listed example that passes (or
//! does not exist) also fails it. The list can only shrink: the ceilings below
//! are checked too, and they are lowered, never raised, when entries are fixed.
//!
//! Comparison: both HTML strings go through `normalize_html`, which removes
//! whitespace between tags and at both ends. Nothing else is changed.
#![cfg(not(target_arch = "wasm32"))]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use iron_text::{
    commonmark_to_html_with_policy, markdown_to_html_with_policy, ContentPolicy, HtmlMode,
};

/// Number of CommonMark 0.31.2 examples in `spec.json`.
const CM_EXAMPLES: usize = 652;
/// Number of GFM extension examples kept by `convert.py`.
const GFM_EXAMPLES: usize = 22;
/// Most `cm` entries `known_failures.txt` may have. Lower it, never raise it.
const KNOWN_CEILING_CM: usize = 0;
/// Most `gfm` entries `known_failures.txt` may have. Lower it, never raise it.
const KNOWN_CEILING_GFM: usize = 1;
/// The only groups allowed in `known_failures.txt`.
const GROUPS: [&str; 3] = ["html-block", "gfm-autolink", "to-triage"];

struct Example {
    suite: String,
    number: u32,
    section: String,
    markdown: String,
    html: String,
}

struct Known {
    suite: String,
    number: u32,
    group: String,
    line: usize,
}

struct Failure {
    section: String,
    markdown: String,
    expected: String,
    actual: String,
}

fn spec_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("spec")
}

fn read_spec_file(name: &str) -> String {
    let path = spec_dir().join(name);
    let text = fs::read_to_string(&path);
    assert!(
        text.is_ok(),
        "cannot read {}: {:?}",
        path.display(),
        text.as_ref().err()
    );
    text.unwrap_or_default()
}

/// Reverses the escaping of `convert.py`: `\\`, `\n`, `\t` and `\r`.
fn unescape(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn parse_example(line: &str) -> Option<Example> {
    let mut fields = line.split('\t');
    let (Some(suite), Some(number), Some(section), Some(markdown), Some(html), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return None;
    };
    Some(Example {
        suite: suite.to_string(),
        number: number.parse().ok()?,
        section: unescape(section),
        markdown: unescape(markdown),
        html: unescape(html),
    })
}

fn load_examples() -> Vec<Example> {
    let text = read_spec_file("examples.tsv");
    let rows: Vec<&str> = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let examples: Vec<Example> = rows.iter().copied().filter_map(parse_example).collect();
    assert_eq!(
        rows.len(),
        examples.len(),
        "examples.tsv has a row that is not five tab-separated fields"
    );
    examples
}

/// Reads `known_failures.txt`: one `suite:number | group | reason` per line.
/// Blank lines and lines starting with `#` are skipped.
fn load_known() -> Vec<Known> {
    let text = read_spec_file("known_failures.txt");
    let mut known = Vec::new();
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line_no = index + 1;
        let mut fields = line.split('|').map(str::trim);
        let (Some(id), Some(group), Some(reason), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            problems.push(format!(
                "line {line_no}: want 'suite:number | group | reason', got {line:?}"
            ));
            continue;
        };
        let Some((suite, number)) = id.split_once(':') else {
            problems.push(format!("line {line_no}: {id:?} is not 'suite:number'"));
            continue;
        };
        let Ok(number) = number.parse::<u32>() else {
            problems.push(format!(
                "line {line_no}: {number:?} is not an example number"
            ));
            continue;
        };
        if suite != "cm" && suite != "gfm" {
            problems.push(format!("line {line_no}: suite {suite:?} is not cm or gfm"));
        }
        if !GROUPS.contains(&group) {
            problems.push(format!("line {line_no}: group {group:?} is not allowed"));
        }
        if reason.is_empty() {
            problems.push(format!("line {line_no}: the reason is empty"));
        }
        if !seen.insert((suite.to_string(), number)) {
            problems.push(format!("line {line_no}: {id} is listed twice"));
        }
        known.push(Known {
            suite: suite.to_string(),
            number,
            group: group.to_string(),
            line: line_no,
        });
    }
    assert!(
        problems.is_empty(),
        "known_failures.txt has bad lines:\n{}",
        problems.join("\n")
    );
    known
}

/// Removes the whitespace between tags and at both ends of the output. A run
/// of whitespace is removed only when it sits right after `>` and right before
/// `<`, or at the start or the end. The text inside tags is never changed, and
/// escaped text never holds a raw `>`, so this cannot touch the text content.
fn normalize_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut run = String::new();
    for c in html.chars() {
        if c.is_whitespace() {
            run.push(c);
            continue;
        }
        let at_start = out.is_empty();
        let between_tags = c == '<' && out.ends_with('>');
        if !at_start && !between_tags {
            out.push_str(&run);
        }
        run.clear();
        out.push(c);
    }
    out
}

/// The suite checks the translation, not the safety rule: the examples use
/// made-up schemes (`irc:`, `a+b+c:`, `made-up-scheme:`, `localhost:`) that
/// the default `ContentPolicy` turns into text on purpose. So
/// the suite runs with a policy that allows exactly those schemes; the
/// default policy is tested in `link_schemes.rs` and `link_policy.rs`. It
/// runs in the `Raw` HTML mode, which is what the specification asks for, and with
/// the extended autolink on (the GFM examples 621-631 test it; it is off by
/// default, see `extended_autolink.rs`) and `ftp` allowed (example 628). The
/// default HTML mode (`Sanitized`) is tested in `embedded_html.rs`.
fn spec_policy() -> ContentPolicy {
    ["irc", "a+b+c", "made-up-scheme", "localhost"]
        .into_iter()
        .fold(
            ContentPolicy::default()
                .with_html_mode(HtmlMode::Raw)
                .with_extended_autolink(true)
                .allow_link_scheme("ftp"),
            |p, s| p.allow_link_scheme(s),
        )
}

fn convert(suite: &str, markdown: &str) -> String {
    if suite == "cm" {
        commonmark_to_html_with_policy(markdown, &spec_policy())
    } else {
        markdown_to_html_with_policy(markdown, &spec_policy())
    }
}

/// Runs every example of `suite` and returns the count and the failures by number.
fn run_suite(examples: &[Example], suite: &str) -> (usize, BTreeMap<u32, Failure>) {
    let mut total = 0;
    let mut failures = BTreeMap::new();
    for example in examples.iter().filter(|e| e.suite == suite) {
        total += 1;
        let expected = normalize_html(&example.html);
        let actual = normalize_html(&convert(suite, &example.markdown));
        if actual != expected {
            failures.insert(
                example.number,
                Failure {
                    section: example.section.clone(),
                    markdown: example.markdown.clone(),
                    expected,
                    actual,
                },
            );
        }
    }
    (total, failures)
}

/// Checks the failures against the list, both ways, and prints a summary.
fn check_suite(suite: &str, expected_total: usize, known: &[Known]) {
    let examples = load_examples();
    let (total, failures) = run_suite(&examples, suite);
    assert_eq!(
        total, expected_total,
        "suite {suite} has {total} examples, expected {expected_total}"
    );

    let listed: BTreeMap<u32, &Known> = known
        .iter()
        .filter(|k| k.suite == suite)
        .map(|k| (k.number, k))
        .collect();

    let mut report = String::new();
    for (number, failure) in &failures {
        if !listed.contains_key(number) {
            report.push_str(&format!(
                "{suite}:{number} ({}) fails and is not in known_failures.txt\n  markdown: {:?}\n  expected: {:?}\n  actual:   {:?}\n",
                failure.section, failure.markdown, failure.expected, failure.actual
            ));
        }
    }
    for (number, known) in &listed {
        if !failures.contains_key(number) {
            report.push_str(&format!(
                "{suite}:{number} is listed at known_failures.txt line {} but passes (or does not exist): remove the line\n",
                known.line
            ));
        }
    }
    println!(
        "suite {suite}: {total} examples, {} pass, {} fail, {} listed as known failures",
        total - failures.len(),
        failures.len(),
        listed.len()
    );
    assert!(report.is_empty(), "suite {suite}:\n{report}");
}

#[test]
fn commonmark_examples_pass_except_the_known_failures() {
    let known = load_known();
    check_suite("cm", CM_EXAMPLES, &known);
}

#[test]
fn gfm_extension_examples_pass_except_the_known_failures() {
    let known = load_known();
    check_suite("gfm", GFM_EXAMPLES, &known);
}

#[test]
fn known_failures_list_has_reasons_groups_and_ceilings() {
    let known = load_known();
    let cm = known.iter().filter(|k| k.suite == "cm").count();
    let gfm = known.iter().filter(|k| k.suite == "gfm").count();
    println!("known failures: cm {cm} (ceiling {KNOWN_CEILING_CM}), gfm {gfm} (ceiling {KNOWN_CEILING_GFM})");
    for group in GROUPS {
        let count = known.iter().filter(|k| k.group == group).count();
        println!("  group {group}: {count}");
    }
    assert!(
        cm == KNOWN_CEILING_CM,
        "known_failures.txt has {cm} cm entries, the ceiling is {KNOWN_CEILING_CM}"
    );
    assert!(
        gfm <= KNOWN_CEILING_GFM,
        "known_failures.txt has {gfm} gfm entries, the ceiling is {KNOWN_CEILING_GFM}"
    );
}

#[test]
fn normalization_removes_only_whitespace_between_tags_and_at_the_ends() {
    assert_eq!(normalize_html("\n<p>a</p>\n<p>b</p>\n"), "<p>a</p><p>b</p>");
    assert_eq!(normalize_html("<p>a b</p>"), "<p>a b</p>");
    assert_eq!(
        normalize_html("<pre><code>x\n</code></pre>\n"),
        "<pre><code>x\n</code></pre>"
    );
    assert_eq!(normalize_html("<p> a </p>"), "<p> a </p>");
}

#[test]
fn unescape_reverses_the_convert_script_escaping() {
    assert_eq!(unescape(r"a\nb\tc\rd\\e"), "a\nb\tc\rd\\e");
    assert_eq!(unescape(r"\x"), r"\x");
}
