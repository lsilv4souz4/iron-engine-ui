//! E8: Markdown (chat replies, documents): any text must parse and render
//! to HTML, never panic.
#![no_main]

#[path = "../keep.rs"]
mod keep;

use iron_text::{commonmark_to_html, markdown_to_html, RichText};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    keep::keep("markdown", data);
    let text = String::from_utf8_lossy(data);
    let _ = RichText::from_markdown(&text).to_html();
    let _ = markdown_to_html(&text);
    let _ = commonmark_to_html(&text);
});
