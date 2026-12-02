//! Background work started by a component belongs to the component: it goes
//! through a `TaskScope` (dropping the widget, or asking for something new,
//! cancels what was queued) instead of the unowned `spawn_with`. A detached
//! job stays possible where it is meant, marked with a `detached:` comment
//! that says why, in the three lines above the call.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::path::{Path, PathBuf};

/// Crates whose widgets start background work.
const COMPONENT_CRATES: [&str; 5] = [
    "iron-controls",
    "iron-components",
    "iron-components-data",
    "iron-components-document",
    "md3-charts",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn components_own_their_background_work() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut offenders = Vec::new();
    for name in COMPONENT_CRATES {
        let mut files = Vec::new();
        rust_files(&crates.join(name).join("src"), &mut files);
        assert!(!files.is_empty(), "{name}: no sources found");
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let lines: Vec<&str> = text.lines().collect();
            for (index, line) in lines.iter().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                if !code.contains("spawn_with(") {
                    continue;
                }
                let marked = lines[index.saturating_sub(3)..index]
                    .iter()
                    .any(|above| above.contains("detached:"));
                if !marked {
                    offenders.push(format!("{}:{}", file.display(), index + 1));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "unowned background work (use TaskScope::spawn, or say why with `detached:`):\n{}",
        offenders.join("\n")
    );
}
