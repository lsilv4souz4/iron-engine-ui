//! Robustness of the HTML and Markdown readers against long runs of ignored
//! constructs and against text with several bytes per character.
//!
//! Each test builds its own input and runs in its own thread with the default
//! stack size of `std::thread::spawn`. A stack overflow aborts the whole test
//! process, so the deep-recursion runs must be read in the output of
//! `cargo test -p iron-text --release --test robustness_recursion`.
#![cfg(not(target_arch = "wasm32"))]

use iron_text::{markdown_to_html, RichText};

/// Ignored constructs in a row for the deep-recursion runs (200 thousand).
const IGNORED_RUN: usize = 200_000;

/// Reads `html` with `RichText::from_html` on a thread with the default stack
/// and returns the plain text. `None` means the reader thread panicked.
fn html_text_on_default_stack(html: String) -> Option<String> {
    std::thread::spawn(move || RichText::from_html(&html).plain_text())
        .join()
        .ok()
}

/// Builds `unit` repeated `count` times, followed by the marker `tail`, so the
/// test can check that the reader went on past the whole run.
fn run_then_marker(unit: &str, count: usize, tail: &str) -> String {
    let mut input = unit.repeat(count);
    input.push_str(tail);
    input
}

// The 200 thousand runs of ignored constructs: with the loop in `next_token`
// they run in every profile, debug included.
#[test]
fn html_reader_skips_200k_empty_comments_in_a_row() {
    let input = run_then_marker("<!---->", IGNORED_RUN, "fim");
    let text = html_text_on_default_stack(input);
    assert_eq!(text.as_deref(), Some("fim"));
}

#[test]
fn html_reader_skips_200k_processing_instructions_in_a_row() {
    let input = run_then_marker("<?x>", IGNORED_RUN, "fim");
    let text = html_text_on_default_stack(input);
    assert_eq!(text.as_deref(), Some("fim"));
}

#[test]
fn html_reader_skips_200k_script_elements_in_a_row() {
    let input = run_then_marker("<script></script>", IGNORED_RUN, "fim");
    let text = html_text_on_default_stack(input);
    assert_eq!(text.as_deref(), Some("fim"));
}

/// Text with 2, 3 and 4 bytes per character, with inline constructs around
/// them. Every prefix cut at a character boundary goes through both readers
/// and the Markdown converter; none may panic.
#[test]
fn readers_accept_every_char_boundary_cut_of_multibyte_text() {
    let source = "é 😀 中文 <b>ção</b> &amp; 漢字 <!-- x --> ünïcode [ligação](https://exemplo.com/ç) *ênfase* `código` 🇧🇷 &eacute; <?p> <script>x</script> fim";
    let cuts: Vec<usize> = source
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(source.len()))
        .collect();
    for cut in cuts {
        assert!(
            source.is_char_boundary(cut),
            "cut {cut} is not a character boundary"
        );
        let owned = source.get(..cut).unwrap_or_default().to_owned();
        let outcome = std::thread::spawn(move || {
            let from_html = RichText::from_html(&owned).plain_text();
            let from_markdown = RichText::from_markdown(&owned).plain_text();
            let html = markdown_to_html(&owned);
            (from_html.len(), from_markdown.len(), html.len())
        })
        .join();
        assert!(outcome.is_ok(), "a reader panicked at byte cut {cut}");
    }
}
