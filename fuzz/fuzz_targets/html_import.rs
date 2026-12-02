//! E8: rich text from HTML (pasted or loaded content): any text must
//! convert and convert back, never panic.
#![no_main]

use iron_text::RichText;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let html = String::from_utf8_lossy(data);
    let rich = RichText::from_html(&html);
    let _ = rich.to_html();
    let _ = rich.to_markdown();
});
