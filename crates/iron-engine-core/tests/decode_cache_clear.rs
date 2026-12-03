//! Emptying the decode cache. In a file (a process) of its own: the
//! cache is process-wide and clearing it would disturb the other cache tests.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::image::{clear_decode_cache, decode_cache_stats, decode_cached, encode_bmp};

#[test]
fn clearing_the_decode_cache_decodes_again_and_keeps_handed_out_pixels() {
    let rgba: Vec<u8> = (0..11 * 7 * 4).map(|i| (i * 7 % 251) as u8).collect();
    let bmp = encode_bmp(11, 7, &rgba, true);
    let first = decode_cached(&bmp).unwrap();
    let again = decode_cached(&bmp).unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&first.pixels, &again.pixels),
        "cached"
    );
    let before = decode_cache_stats();
    assert!(before.entries >= 1);

    clear_decode_cache();
    assert_eq!(decode_cache_stats().entries, 0);
    let fresh = decode_cached(&bmp).unwrap();
    let after = decode_cache_stats();
    assert_eq!(after.decodes - before.decodes, 1, "decoded again");
    assert!(!std::sync::Arc::ptr_eq(&first.pixels, &fresh.pixels));
    assert_eq!(
        first.pixels, fresh.pixels,
        "the pixels handed out before stay valid"
    );
}
