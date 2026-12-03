//! Every thread of the engine is created by the conductor.
//!
//! Product code (`crates/` and `examples/`) must not call
//! `std::thread::spawn`, `std::thread::Builder` or `std::thread::scope`: it
//! asks the conductor (`spawn_with`, `spawn_blocking`, `spawn_dedicated`,
//! `run_on_stack`...), which names the thread and counts it, so the telemetry
//! (`executors`) shows all the background work there is. This test reads the
//! sources and fails on a direct call. The conductor itself
//! (`crates/iron-engine-runtime`) is where the threads are made; test code may use
//! threads freely; `tools/` are command-line programs without a host.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};

const FORBIDDEN: [&str; 3] = ["thread::spawn(", "thread::Builder", "thread::scope("];

/// The lines of `source` that create a thread directly, outside comments and
/// outside `#[cfg(test)]` items.
fn direct_threads(source: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    // Depth of braces inside a `#[cfg(test)]` item; `None` outside one.
    let mut test_depth: Option<i32> = None;
    let mut pending_test = false;
    for (index, line) in source.lines().enumerate() {
        let code = line.split("//").next().unwrap_or("");
        let trimmed = code.trim();
        if trimmed.starts_with("#[cfg(test)]") || trimmed.starts_with("#[cfg(all(test") {
            pending_test = true;
            continue;
        }
        let opens = code.matches('{').count() as i32;
        let closes = code.matches('}').count() as i32;
        if pending_test {
            // The item the attribute applies to: skipped up to its closing brace.
            if opens > 0 {
                pending_test = false;
                let depth = opens - closes;
                test_depth = (depth > 0).then_some(depth);
            } else if trimmed.ends_with(';') {
                pending_test = false;
            }
            continue;
        }
        if let Some(depth) = test_depth {
            let depth = depth + opens - closes;
            test_depth = (depth > 0).then_some(depth);
            continue;
        }
        if FORBIDDEN.iter().any(|pattern| code.contains(pattern)) {
            found.push((index + 1, line.trim().to_owned()));
        }
    }
    found
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            // Test and bench trees, build output and vendored trees are not product code.
            if !matches!(
                name.as_str(),
                "tests" | "benches" | "target" | ".git" | "node_modules"
            ) {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") && !name.ends_with("tests.rs") && !name.starts_with("test_")
        {
            out.push(path);
        }
    }
}

#[test]
fn the_scanner_sees_product_code_and_skips_comments_and_tests() {
    let source = "\
fn a() {
    std::thread::spawn(|| {});
}
// std::thread::spawn in a comment
/// let t = std::thread::Builder::new();
#[cfg(test)]
mod tests {
    fn t() {
        std::thread::spawn(|| {});
        std::thread::scope(|s| {});
    }
}
fn b() {
    let x = std::thread::Builder::new();
}
";
    let found = direct_threads(source);
    assert_eq!(
        found.iter().map(|(line, _)| *line).collect::<Vec<_>>(),
        [2, 14],
        "{found:?}"
    );
}

#[test]
fn no_product_code_creates_a_thread_outside_the_conductor() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    rust_files(&root.join("examples"), &mut files);
    assert!(
        files.len() > 500,
        "the workspace sources were found: {}",
        files.len()
    );
    let conductor = Path::new("crates").join("iron-engine-runtime");
    let mut offenders = Vec::new();
    for file in files {
        let shown = file
            .strip_prefix(&root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        if shown.starts_with(&conductor.to_string_lossy().replace('\\', "/")) {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&file) else {
            continue;
        };
        for (line, text) in direct_threads(&source) {
            offenders.push(format!("{shown}:{line}: {text}"));
        }
    }
    assert!(
        offenders.is_empty(),
        "threads created outside the conductor (use iron_engine_runtime::conductor::spawn_dedicated, \
         spawn_blocking, spawn_with or run_on_stack):\n{}",
        offenders.join("\n")
    );
}
