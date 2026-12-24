//! E8 (S4): a font file from outside (an app font, a document's font): the
//! atlas must load it or ignore it, then shape and measure, never panic.
#![no_main]

#[path = "../keep.rs"]
mod keep;

use iron_engine_core::text::atlas::GlyphAtlas;
use iron_engine_core::text::font_system::FontSourceConfig;
use libfuzzer_sys::fuzz_target;
use std::sync::Arc;

fuzz_target!(|data: &[u8]| {
    keep::keep("font_load", data);
    let config = FontSourceConfig {
        system_fonts: false,
        registered_embedded_fonts: false,
        embedded: vec![(Arc::from(data), 0)],
        builtin_fonts: false,
    };
    let mut atlas = GlyphAtlas::with_font_config(256, config);
    let _ = atlas.shape_text("Ag 1 é漢", 16);
    let _ = atlas.measure_text("fi ffl", 24);
});
