//! Per-thread state of the library goes through `iron-thread-store`.
//!
//! On Android each `thread_local!` static holds its own `pthread` key, and a
//! process has 128, shared with the system and every other library; past that
//! it aborts with "out of TLS keys" the first time an unused part of the UI is
//! touched. `iron_thread_store::thread_store!` keeps every value behind one
//! key, so a library crate never declares a `thread_local!` of its own.

#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};

/// Files allowed a `thread_local!`, with the reason.
const ALLOWED: &[(&str, &str)] = &[
    // The one key of the whole store.
    ("iron-thread-store/src/lib.rs", "the store itself"),
    // The contract crate has no dependencies at all (tests/portable_boundary.rs).
    (
        "iron-platform/src/speech.rs",
        "dependency-free contract crate",
    ),
];

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Lines that invoke `thread_local!`, comments left out.
fn invocations(text: &str) -> usize {
    text.lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with("//"))
        .filter(|line| {
            line.match_indices("thread_local!").any(|(at, _)| {
                // `thread_local!` itself, not a longer name ending in it.
                let before = line.get(..at).and_then(|head| head.chars().last());
                !before.is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
            })
        })
        .count()
}

#[test]
fn library_crates_keep_per_thread_state_in_the_shared_store() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&crates).into_iter().flatten().flatten() {
        collect(&entry.path().join("src"), &mut files);
    }
    assert!(files.len() > 100, "found only {} sources", files.len());

    let mut offenders = Vec::new();
    let mut allowed_seen = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        if invocations(&text) == 0 {
            continue;
        }
        let rel = path
            .strip_prefix(&crates)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if ALLOWED.iter().any(|(file, _)| *file == rel) {
            allowed_seen.push(rel);
        } else {
            offenders.push(rel);
        }
    }
    assert!(
        offenders.is_empty(),
        "use iron_thread_store::thread_store! instead of thread_local! (one OS key for the \
         whole library; Android allows 128 per process): {offenders:?}"
    );
    for (file, _) in ALLOWED {
        assert!(
            allowed_seen.iter().any(|seen| seen == file),
            "{file} no longer declares a thread_local!: remove it from ALLOWED"
        );
    }
}
