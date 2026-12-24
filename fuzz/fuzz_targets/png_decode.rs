//! E8: the PNG decoder: any input must return `Ok` or `Err`, never panic,
//! and never reserve memory for a size the file only declares (E1).
#![no_main]

#[path = "../keep.rs"]
mod keep;

use iron_engine_core::image::{decode_png, DecodeLimits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    keep::keep("png_decode", data);
    let _ = decode_png(data, &DecodeLimits::default());
});
