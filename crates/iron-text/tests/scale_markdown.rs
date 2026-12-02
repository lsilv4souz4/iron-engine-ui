//! Scale test for a large Markdown document.
//!
//! Rule: a document 10 times larger (1 MB against 100 KB) must cost at most 15
//! times the work. Before the fix the ratio was about 30: every link
//! definition split the document into a new Markdown segment, and each
//! segment copied the whole table of known definitions.
//!
//! The crate has no public step counter, so the work is measured as wall-clock
//! time with the same pattern as `scale_searches.rs`: the median of 5 runs per
//! size, and the best of up to 3 whole measurements (machine noise only ever
//! makes one side slower; a quadratic cost fails every attempt). Inputs are
//! built before the clock starts.
#![cfg(not(target_arch = "wasm32"))]

use std::hint::black_box;
use std::time::Instant;

use iron_text::RichText;

/// Runs per size. The median is compared, not the mean.
const RUNS: usize = 5;
/// Largest allowed ratio of the time for 1 MB over the time for 100 KB.
const MAX_RATIO: f64 = 15.0;
/// Whole measurements tried before the rule is declared broken.
const ATTEMPTS: usize = 3;

/// A document with the same mix of blocks as the baseline bench: headings,
/// inline styles, lists, a quote, a fenced block, a table, a link definition
/// per section and a rule.
fn document(target: usize) -> String {
    let mut s = String::new();
    let mut i = 0;
    while s.len() < target {
        i += 1;
        s.push_str(&format!("# Section {i}\n\nParagraph with **bold**, *italic*, `code` and a [link](https://example.com/{i}) plus <https://auto.example/{i}>. Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor.\n\n"));
        s.push_str(&format!("## Sub {i}\n\n- item one {i}\n- item **two**\n  - nested [ref][r{i}]\n- item three\n\n1. first\n2. second\n3. third\n\n> quote line {i}\n> continues here\n\n"));
        s.push_str("```rust\nfn main() {\n    let x = 42;\n    println!(\"{x}\");\n}\n```\n\n");
        s.push_str("| Name | Value | Note |\n|------|:-----:|-----:|\n| a | 1 | first |\n| b | 2 | second |\n\n");
        s.push_str(&format!("[r{i}]: https://example.com/ref/{i}\n\n---\n\n"));
    }
    s
}

/// Median time in seconds of `RUNS` calls to `from_markdown` on `input`.
fn median_seconds(input: &str) -> f64 {
    let mut times: Vec<f64> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            black_box(RichText::from_markdown(black_box(input)));
            start.elapsed().as_secs_f64()
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times.get(RUNS / 2).copied().unwrap_or_default()
}

#[test]
fn one_megabyte_costs_at_most_fifteen_times_a_hundred_kilobytes() {
    let small = document(100_000);
    let large = document(1_000_000);
    let mut ratio = f64::INFINITY;
    for attempt in 1..=ATTEMPTS {
        let t_small = median_seconds(&small);
        let t_large = median_seconds(&large);
        let measured = if t_small > 0.0 {
            t_large / t_small
        } else {
            f64::INFINITY
        };
        eprintln!(
            "from_markdown (attempt {attempt}): {} bytes {:.1} ms; {} bytes {:.1} ms; ratio {measured:.2} (max {MAX_RATIO})",
            small.len(),
            t_small * 1000.0,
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
        "from_markdown: 10 times the input cost {ratio:.2} times the work (max {MAX_RATIO})"
    );
}
