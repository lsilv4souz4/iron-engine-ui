//! E8: the ZIP reader: any archive must be read within its limits or
//! refused (E1: a header that declares gigabytes reserves nothing).
#![no_main]

use iron_engine_core::archive::{stored_entries_with, ZipLimits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits = ZipLimits {
        max_entries: 64,
        max_total: 1 << 20,
    };
    if let Some(entries) = stored_entries_with(data, limits) {
        assert!(entries.len() <= 64);
        assert!(entries.iter().map(|e| e.data.len()).sum::<usize>() <= 1 << 20);
    }
});
