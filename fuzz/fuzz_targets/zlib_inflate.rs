//! E8: zlib and DEFLATE: any stream must inflate within its limit or fail.
#![no_main]

#[path = "../keep.rs"]
mod keep;

use iron_engine_core::archive::zlib_decompress;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    keep::keep("zlib_inflate", data);
    if let Ok(out) = zlib_decompress(data, 1 << 20) {
        assert!(out.len() <= 1 << 20);
    }
});
