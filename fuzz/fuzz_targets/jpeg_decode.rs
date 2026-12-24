//! JPEG decoder: any input must return `Ok` or `Err`, never panic or hang,
//! and never decode more pixels than the limits allow.
#![no_main]

#[path = "../keep.rs"]
mod keep;

use iron_engine_core::image::{decode_jpeg, DecodeLimits};
use libfuzzer_sys::fuzz_target;

const LIMITS: DecodeLimits = DecodeLimits {
    max_width: 4096,
    max_height: 4096,
    max_pixels: 4 << 20,
};

fuzz_target!(|data: &[u8]| {
    keep::keep("jpeg_decode", data);
    if let Ok(img) = decode_jpeg(data, &LIMITS) {
        assert_eq!(
            img.pixels.len(),
            img.width as usize * img.height as usize * 4
        );
    }
});
