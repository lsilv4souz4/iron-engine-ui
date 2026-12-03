//! Cost of Markdown streaming, of the diff of two large texts
//! (H1) and of the chat list with many messages (H2). They print numbers: run
//! them in release with `--nocapture`. Each figure is the median of 5 runs
//! after 1 warm-up run. With `IRON_TIME_BUDGETS` set (the battery's serial
//! step), the figure of the largest size of each test is held to a budget.

use crate::support;
use support::*;

use std::hint::black_box;
use std::time::Instant;

use iron_engine_core::text::diff::diff;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::CalendarDate;

/// Median of 5 timed runs (ms) after 1 warm-up run, and the worst run.
fn timed(mut run: impl FnMut() -> f64) -> (f64, f64) {
    run();
    let mut runs: Vec<f64> = (0..5).map(|_| run()).collect();
    runs.sort_by(f64::total_cmp);
    (
        runs.get(2).copied().unwrap_or(0.0),
        runs.last().copied().unwrap_or(0.0),
    )
}

fn ms_since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// The worst chunk of `full` streamed, the best of three runs: a single run
/// can catch the scheduler, three in a row show the work.
fn steady_worst_chunk(full: &str) -> f64 {
    (0..3).map(|_| stream_run(full).1).fold(f64::MAX, f64::min)
}

/// A reply that grows by about 40 bytes per chunk, each chunk handed to
/// `set_markdown` as the whole text so far. Returns (total ms, worst chunk ms).
fn stream_run(full: &str) -> (f64, f64) {
    let mut view = Md3Markdown::new("");
    let mut worst = 0.0f64;
    let total = Instant::now();
    let mut end = 0;
    while end < full.len() {
        end = (end + 40).min(full.len());
        let step = Instant::now();
        view.set_markdown(&full[..end]);
        worst = worst.max(ms_since(step));
    }
    (ms_since(total), worst)
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn markdown_streaming_prints_cost_per_chunk() {
    // The worst single chunk, the stall a user would see.
    let mut worst_any = 0.0f64;
    // Up to 500 chunks: 1000 and 2000 chunks take 2 s and 10 s per run in release
    // (measured), which is over the 10 s budget of this test.
    let mut last_total = 0.0;
    for chunks in [125usize, 250, 500] {
        let full: String = (0..chunks)
            .map(|i| format!("Frase {i} com **negrito**, `codigo` e um pouco de texto.\n"))
            .collect();
        let (total, worst_total) = timed(|| stream_run(&full).0);
        let worst_chunk = steady_worst_chunk(&full);
        worst_any = worst_any.max(worst_chunk);
        println!(
            "markdown: {chunks} chunks of 40 bytes ({} KB at the end): total median {total:.1} ms (worst {worst_total:.1} ms); worst chunk {worst_chunk:.2} ms",
            full.len() / 1024
        );
        last_total = total;
    }
    if support::time_budgets() {
        // About 4.3 ms for 500 chunks (release, Windows); the limit leaves
        // room for a slower run.
        assert!(last_total < 11.0, "500 chunks: {last_total:.1} ms");
    }
    if support::time_budgets() {
        // The worst chunk was up to 1.3 ms here (78 KB at the end, release,
        // Windows): a chunk must stay far below a frame.
        assert!(worst_any < 4.0, "worst chunk {worst_any:.2} ms");
    }
}

/// A reply of about `chunks` x 40 bytes made of the blocks `block(i)`
/// gives, i = 0, 1, 2, ...
fn reply(chunks: usize, block: impl Fn(usize) -> String) -> String {
    let mut full = String::new();
    let mut i = 0;
    while full.len() < chunks * 40 {
        full.push_str(&block(i));
        i += 1;
    }
    full
}

/// The streaming with a blank line between sentences (one paragraph
/// each, as a chat reply comes) and with a mixed reply (headings, lists, fenced
/// code, tables). Linear cost: doubling the chunks doubles the total.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn markdown_streaming_blocks_prints_cost_per_chunk() {
    // The worst single chunk, the stall a user would see.
    let mut worst_any = 0.0f64;
    let paragraph = |i: usize| {
        format!(
            "Frase {i} com **negrito**, `codigo` e texto.

"
        )
    };
    let mixed = |i: usize| match i % 4 {
        0 => format!(
            "## Secao {i}

Paragrafo {i} com **negrito** e `codigo`.

"
        ),
        1 => format!(
            "- item {i}a com *enfase*
- item {i}b

"
        ),
        2 => format!(
            "```rust
let x{i} = {i};
```

"
        ),
        _ => format!(
            "| a | b |
|---|---|
| {i} | x |

"
        ),
    };
    let mut over = Vec::new();
    for (name, block) in [
        ("paragrafos", &paragraph as &dyn Fn(usize) -> String),
        ("misto", &mixed),
    ] {
        for chunks in [500usize, 1000, 2000] {
            let full = reply(chunks, block);
            let (total, worst_total) = timed(|| stream_run(&full).0);
            let worst_chunk = steady_worst_chunk(&full);
            worst_any = worst_any.max(worst_chunk);
            println!(
                "markdown {name}: {chunks} chunks of 40 bytes ({} KB at the end): total median {total:.1} ms (worst {worst_total:.1} ms); worst chunk {worst_chunk:.2} ms",
                full.len() / 1024
            );
            // About 17 ms (paragraphs) and 68 ms (mixed) for 2,000 chunks here
            // (release, Windows); the limits leave room for a slower run.
            let limit = if name == "paragrafos" { 43.0 } else { 170.0 };
            if chunks == 2000 && total >= limit {
                over.push(format!(
                    "{name}, 2000 chunks: {total:.1} ms (limit {limit})"
                ));
            }
        }
    }
    if support::time_budgets() {
        assert!(over.is_empty(), "over budget: {over:#?}");
    }
    if support::time_budgets() {
        // The worst chunk was up to 1.3 ms here (78 KB at the end, release,
        // Windows): a chunk must stay far below a frame.
        assert!(worst_any < 4.0, "worst chunk {worst_any:.2} ms");
    }
}

/// The streaming at larger sizes: one paragraph with no blank
/// line (a soft break between sentences), in 500, 1,000 and 2,000 chunks.
/// Linear cost: doubling the chunks doubles the total.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn markdown_streaming_one_paragraph_prints_cost_per_chunk() {
    // The worst single chunk, the stall a user would see.
    let mut worst_any = 0.0f64;
    let sentence = |i: usize| format!("Frase {i} com **negrito**, `codigo` e texto.\n");
    let mut last_total = 0.0;
    for chunks in [500usize, 1000, 2000] {
        let full = reply(chunks, sentence);
        let (total, worst_total) = timed(|| stream_run(&full).0);
        let worst_chunk = steady_worst_chunk(&full);
        worst_any = worst_any.max(worst_chunk);
        println!(
            "markdown single paragraph: {chunks} chunks of 40 bytes ({} KB at the end): total median {total:.1} ms (worst {worst_total:.1} ms); worst chunk {worst_chunk:.2} ms",
            full.len() / 1024
        );
        last_total = total;
    }
    if support::time_budgets() {
        // About 16.6 ms for 2,000 chunks (release, Windows); the limit
        // leaves room for a slower run.
        assert!(last_total < 42.0, "2000 chunks: {last_total:.1} ms");
    }
    if support::time_budgets() {
        // The worst chunk was up to 1.3 ms here (78 KB at the end, release,
        // Windows): a chunk must stay far below a frame.
        assert!(worst_any < 4.0, "worst chunk {worst_any:.2} ms");
    }
}

fn numbered(n: usize, tag: &str) -> Vec<String> {
    (0..n).map(|i| format!("{tag} row {i}")).collect()
}

/// H1: two texts of `n` lines, every line different.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn diff_full_rewrite_prints_cost_by_size() {
    let mut last_median = 0.0;
    for n in [2000usize, 4000, 8000] {
        let old = numbered(n, "antiga");
        let new = numbered(n, "nova");
        let (median, worst) = timed(|| {
            let start = Instant::now();
            black_box(diff(black_box(&old), black_box(&new)).len());
            ms_since(start)
        });
        println!("diff: {n} lines, all different: median {median:.1} ms (worst {worst:.1} ms)");
        last_median = median;
    }
    if support::time_budgets() {
        // About 2.9 ms for 8,000 lines (release, Windows); the limit
        // leaves room for a slower run.
        assert!(last_median < 8.0, "8000 lines: {last_median:.1} ms");
    }
}

fn chat_message(i: usize) -> ChatMessage {
    let author = if i.is_multiple_of(2) {
        ChatAuthor::me("me", "Eu")
    } else {
        ChatAuthor::new("ana", "Ana")
    };
    ChatMessage::text(
        format!("m{i}"),
        author,
        ChatTimestamp::new(CalendarDate::new(2026, 11, 4), 9, i as u8 % 60),
        format!("Message {i}"),
    )
}

/// H2: a list of `n` messages: cost of building and laying it out, and of a
/// scroll step (scroll, then layout again).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn chat_list_prints_layout_and_scroll_cost_by_size() {
    let (mut last_build, mut last_scroll) = (0.0, 0.0);
    for n in [2000usize, 4000, 8000, 16000] {
        let (build, _) = timed(|| {
            let start = Instant::now();
            let mut list = Md3MessageList::new((0..n).map(chat_message).collect::<Vec<_>>())
                .with_height(400.0);
            black_box(std_layout(&mut list, 800.0).is_ok());
            ms_since(start)
        });
        let mut list =
            Md3MessageList::new((0..n).map(chat_message).collect::<Vec<_>>()).with_height(400.0);
        let _ = std_layout(&mut list, 800.0);
        let (scroll, _) = timed(|| {
            let start = Instant::now();
            for k in 0..10 {
                list.scroll_to(k as f32 * 1000.0);
                black_box(std_layout(&mut list, 800.0).is_ok());
            }
            ms_since(start) / 10.0
        });
        println!(
            "chat: {n} messages: build+layout median {build:.1} ms; scroll step (scroll+layout) {scroll:.2} ms"
        );
        (last_build, last_scroll) = (build, scroll);
    }
    if support::time_budgets() {
        // About 3.7 ms to build and lay out 16,000 messages, and under 0.01 ms
        // for a scroll step, (release, Windows); the limits leave room for a
        // slower run.
        assert!(last_build < 10.0, "16000 messages: {last_build:.1} ms");
        assert!(last_scroll < 1.0, "scroll step: {last_scroll:.2} ms");
    }
}
