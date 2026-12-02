//! Scale tests for the searches that must stay linear (entities, comments,
//! autolinks, tags, link definitions and `*` runs).
//!
//! Rule: the work must not grow faster than 6 times when the input grows 4
//! times. The crate has no public step counter, so the work is measured as
//! wall-clock time: the median of 5 runs for the input of size `n` and for the
//! input of size `4 * n`. Inputs are built before the clock starts, and each
//! test builds its own inputs (no shared state, no order between tests).
//!
//! The sizes were chosen so that the smaller run takes at least about 20 ms in
//! the profile of `cargo test` (debug). A linear search gives a ratio near 4;
//! a quadratic one gives a ratio near 16.
#![cfg(not(target_arch = "wasm32"))]

use std::hint::black_box;
use std::sync::Mutex;
use std::time::Instant;

use iron_text::RichText;

/// Runs per size. The median is compared, not the mean.
const RUNS: usize = 5;
/// Largest allowed ratio of the time for `4 * n` over the time for `n`.
const MAX_RATIO: f64 = 6.0;
/// Whole measurements tried before the rule is declared broken.
const ATTEMPTS: usize = 3;

/// Serializes the timed sections of the tests in this file.
static TIMING_LOCK: Mutex<()> = Mutex::new(());

/// Median time in seconds of `RUNS` calls to `run` on `input`.
fn median_seconds(input: &str, run: &impl Fn(&str) -> usize) -> f64 {
    let mut times: Vec<f64> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            black_box(run(black_box(input)));
            start.elapsed().as_secs_f64()
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times.get(RUNS / 2).copied().unwrap_or_default()
}

/// Checks the scale rule for one finding. `build(k)` makes the input with
/// size `k`; the run with `4 * n` must take at most `MAX_RATIO` times the run
/// with `n`. The sizes and times are printed (run with `--nocapture`).
fn assert_scales(
    finding: &str,
    n: usize,
    build: impl Fn(usize) -> String,
    run: impl Fn(&str) -> usize,
) {
    // The timing tests do not share data, but they must not compete for the
    // CPU while another one measures: the lock only serializes the timings.
    let _timing = TIMING_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let small = build(n);
    let large = build(4 * n);
    // Machine noise (cache, another process) only ever makes one side slower.
    // A linear search measures near 4 and a quadratic one near 16, so the
    // best of a few whole measurements separates them without flaking: a
    // quadratic search fails every attempt.
    let mut ratio = f64::INFINITY;
    for attempt in 1..=ATTEMPTS {
        let t_small = median_seconds(&small, &run);
        let t_large = median_seconds(&large, &run);
        let measured = if t_small > 0.0 {
            t_large / t_small
        } else {
            f64::INFINITY
        };
        eprintln!(
            "{finding} (attempt {attempt}): n = {n} ({} bytes) {:.1} ms; 4n = {} ({} bytes) {:.1} ms; ratio {measured:.2} (max {MAX_RATIO})",
            small.len(),
            t_small * 1000.0,
            4 * n,
            large.len(),
            t_large * 1000.0,
        );
        ratio = ratio.min(measured);
        if ratio <= MAX_RATIO {
            break;
        }
    }
    assert!(
        ratio <= MAX_RATIO,
        "{finding}: work grew {ratio:.2} times for 4 times the input (max {MAX_RATIO}); n = {n}, 4n = {}",
        4 * n
    );
}

fn markdown_blocks(text: &str) -> usize {
    RichText::from_markdown(text).blocks.len()
}

fn html_blocks(text: &str) -> usize {
    RichText::from_html(text).blocks.len()
}

fn markdown_html_len(text: &str) -> usize {
    iron_text::markdown_to_html(text).len()
}

/// Unclosed HTML blocks and unclosed inline tags must not make the
/// embedded HTML reader quadratic (default policy: sanitized).
#[test]
fn d7_unclosed_embedded_html_scales_linearly() {
    let blocks = |k: usize| "<div><b>\n\n".repeat(k);
    assert_scales(
        "embedded HTML (<div><b> blocks, rich)",
        5_000,
        blocks,
        markdown_blocks,
    );
    assert_scales(
        "embedded HTML (<div><b> blocks, html)",
        5_000,
        blocks,
        markdown_html_len,
    );
    let inline = |k: usize| "a <script> b <i> c <a href=\"x\"> ".repeat(k);
    assert_scales(
        "embedded HTML (inline tags, rich)",
        5_000,
        inline,
        markdown_blocks,
    );
    assert_scales(
        "embedded HTML (inline tags, html)",
        5_000,
        inline,
        markdown_html_len,
    );
    let scripts = |k: usize| "<script>\nx\n\n".repeat(k) + "<style>";
    assert_scales(
        "embedded HTML (script blocks)",
        5_000,
        scripts,
        markdown_html_len,
    );
    let comments = |k: usize| "<!-- a\n\n".repeat(k);
    assert_scales(
        "embedded HTML (comment blocks)",
        5_000,
        comments,
        markdown_blocks,
    );
}

/// `&` without `;` makes the entity search read to the end of the input.
#[test]
fn s2_ampersands_without_semicolon_scale_linearly() {
    assert_scales(
        "entity search (&, markdown)",
        30_000,
        |k| "&".repeat(k),
        markdown_blocks,
    );
}

/// `<!--` without `-->` makes the comment search read to the end.
#[test]
fn s3_unclosed_comment_openings_scale_linearly() {
    assert_scales(
        "comment search (a <!--, markdown)",
        20_000,
        |k| "a <!--".repeat(k),
        markdown_blocks,
    );
}

/// `<` without `>` makes the autolink search read to the end.
#[test]
fn s4_lone_less_than_signs_scale_linearly() {
    assert_scales(
        "autolink search (<, markdown)",
        30_000,
        |k| "<".repeat(k),
        markdown_blocks,
    );
}

/// Every closing tag copies the rest of the HTML text.
#[test]
fn s5_many_closing_tags_scale_linearly() {
    assert_scales(
        "unclosed tags (</b>, html)",
        5_000,
        |k| "</b>".repeat(k),
        html_blocks,
    );
}

/// Every link definition copies the rest of the paragraph text.
#[test]
fn s6_many_link_definitions_scale_linearly() {
    assert_scales(
        "link definitions (markdown)",
        8_000,
        |k| (0..k).map(|i| format!("[a{i}]: /u\n")).collect(),
        markdown_blocks,
    );
}

/// Every closing tag without a matching open searches the whole stack.
#[test]
fn s7_unmatched_closing_tags_against_deep_stack_scale_linearly() {
    assert_scales(
        "mismatched tags (<b> then </i>, html)",
        2_000,
        |k| format!("{}{}", "<b>".repeat(k), "</i>".repeat(k)),
        html_blocks,
    );
}

/// A run of `*` with no closing delimiter.
#[test]
fn s10_run_of_asterisks_scales_linearly() {
    assert_scales(
        "asterisk run (*, markdown)",
        500_000,
        |k| "*".repeat(k),
        markdown_blocks,
    );
}
