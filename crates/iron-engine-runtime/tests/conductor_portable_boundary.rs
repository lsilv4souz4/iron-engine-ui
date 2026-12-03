//! Boundary guard: `std::time::Instant::now()` panics on
//! `wasm32-unknown-unknown`, so only `src/clock.rs` (the native default of
//! the portable clock) may read it. Timed waits, timers and deadlines go
//! through `Clock`. Test modules are exempt. `clippy.toml` enforces the same
//! rule at lint time; this test fails earlier and names the line.

// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::path::PathBuf;

#[test]
fn only_the_clock_module_reads_std_time() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("conductor");
    let entries = fs::read_dir(&src).map(|d| d.flatten().collect::<Vec<_>>());
    let entries = entries.unwrap_or_default();
    assert!(entries.len() > 8, "expected the crate sources in {src:?}");
    for entry in entries {
        let path = entry.path();
        if path.file_name().is_some_and(|n| n == "clock.rs") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap_or_default();
        // Product code ends where the unit tests begin.
        let product = text
            .find("#[cfg(test)]")
            .into_iter()
            .chain(text.find("#[cfg(all(test"))
            .min()
            .map_or(text.as_str(), |end| &text[..end]);
        for (number, line) in product.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for needle in ["Instant::now", "SystemTime"] {
                assert!(
                    !code.contains(needle),
                    "{}:{}: `{needle}` outside clock.rs panics on wasm32",
                    path.display(),
                    number + 1
                );
            }
        }
    }
}
