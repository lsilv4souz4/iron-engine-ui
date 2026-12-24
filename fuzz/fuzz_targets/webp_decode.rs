//! WebP decoder (lossy, lossless, alpha, animation): any input must return
//! `Ok` or `Err`, never panic, hang or allocate past the limits.
#![no_main]

#[path = "../keep.rs"]
mod keep;

use iron_engine_core::image::{decode_webp, webp_dimensions, DecodeLimits};
use libfuzzer_sys::fuzz_target;

const LIMITS: DecodeLimits = DecodeLimits {
    max_width: 4096,
    max_height: 4096,
    max_pixels: 4 << 20,
};

fuzz_target!(|data: &[u8]| {
    keep::keep("webp_decode", data);
    let _ = webp_dimensions(data);
    if let Ok(img) = decode_webp(data, &LIMITS) {
        assert_eq!(
            img.pixels.len(),
            img.width as usize * img.height as usize * 4
        );
    }
});
