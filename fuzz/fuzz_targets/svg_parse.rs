//! SVG parser and renderer: any input must return `Ok` or `Err` and render
//! within the limits, never panic or hang.
#![no_main]

#[path = "../keep.rs"]
mod keep;

use iron_engine_core::svg::{parse_svg_bytes, SvgLimits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    keep::keep("svg_parse", data);
    if let Ok(doc) = parse_svg_bytes(data, &SvgLimits::default()) {
        let _ = doc.to_scene(64.0, 64.0);
    }
});
