//! Workspace guard: every source and documentation file in the
//! repository is UTF-8. A file saved in a legacy code page (for example by a
//! Windows tool that writes ANSI) reads as "missing" in `read_to_string`,
//! shows broken accents in the forge and breaks rustdoc for code.
//!
//! Native only: it walks the checkout, which the wasm test runner does not
//! need to repeat.
#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::path::{Path, PathBuf};

/// Text files the project writes by hand or by tools.
const EXTENSIONS: &[&str] = &[
    "rs", "md", "toml", "js", "mjs", "ts", "sh", "ps1", "py", "json", "html", "css", "yml", "yaml",
    "txt", "wgsl", "kt", "java", "swift", "c", "h", "xml",
];

/// Folders that hold build output, caches or third-party checkouts.
const SKIPPED_DIRS: &[&str] = &[
    "target",
    ".git",
    "node_modules",
    ".iron",
    ".claude",
    "build",
];

fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if !SKIPPED_DIRS.contains(&name.as_ref()) && !name.starts_with('.') {
                walk(&path, found);
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.contains(&e))
        {
            found.push(path);
        }
    }
}

#[test]
fn every_text_file_is_utf8() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let mut files = Vec::new();
    for top in ["crates", "docs", "examples", "tools", "benchmarks"] {
        walk(&root.join(top), &mut files);
    }
    assert!(
        files.len() > 100,
        "the walk finds the sources: {}",
        files.len()
    );
    let mut bad = Vec::new();
    for file in &files {
        let Ok(bytes) = fs::read(file) else { continue };
        if let Err(error) = std::str::from_utf8(&bytes) {
            let line = bytes[..error.valid_up_to()]
                .iter()
                .filter(|&&b| b == b'\n')
                .count()
                + 1;
            let shown = file.strip_prefix(&root).unwrap_or(file);
            bad.push(format!("{}:{line}", shown.display()));
        }
    }
    assert!(
        bad.is_empty(),
        "files that are not UTF-8 (save them as UTF-8):\n{}",
        bad.join("\n")
    );
}
