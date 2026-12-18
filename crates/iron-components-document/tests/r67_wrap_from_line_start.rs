//! With a real font, wrapping a paragraph from one of its line starts
//! gives the same lines as wrapping the whole paragraph. The incremental
//! layout of the document editor relies on it (it wraps only a window).
//! Before the fix, the grapheme widths came from differences of absolute
//! positions, and 13 of 42 line starts of a 30 KB paragraph wrapped
//! differently. Own process: the Roboto is registered only here.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_core::text::layout::wrap_line_ranges_weighted;
use std::sync::Arc;

fn realistic(n: usize) -> String {
    let words = [
        "texto ",
        "de ",
        "exemplo ",
        "com ",
        "palavras ",
        "normais ",
        "e ",
        "frases ",
    ];
    let mut text = String::new();
    let mut i = 0usize;
    while text.len() < n {
        text.push_str(words.get(i % words.len()).copied().unwrap_or(" "));
        i = i.wrapping_mul(31).wrapping_add(7) % 1_009;
    }
    text
}

#[test]
fn wrap_from_a_line_start_matches_the_whole_paragraph() -> Result<(), String> {
    let bytes = md3_fonts::roboto().ok_or("md3-fonts has no Roboto")?;
    iron_engine_core::text::font_system::register_embedded_font(Arc::from(bytes), 0)
        .map_err(|e| e.to_string())?;
    let text = realistic(30_000);
    let whole = wrap_line_ranges_weighted(&text, 16, 400, 768.0).to_vec();
    if whole.len() < 200 {
        return Err(format!("the paragraph did not wrap: {} lines", whole.len()));
    }
    let mut bad = Vec::new();
    for (k, line) in whole.iter().enumerate().step_by(7) {
        let s = line.start;
        let tail = text.get(s..).ok_or("start outside the text")?;
        let part = wrap_line_ranges_weighted(tail, 16, 400, 768.0).to_vec();
        let expected: Vec<_> = whole
            .iter()
            .skip(k)
            .map(|r| r.start - s..r.end - s)
            .collect();
        if part != expected {
            bad.push(k);
        }
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("different wrap from lines {bad:?}"))
    }
}
