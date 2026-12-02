//! Guard: library components update through signals and never rebuild
//! a piece of the tree on their own. `DynamicView` (which rebuilds its
//! children when its key changes) is for apps; inside the library only the
//! declarative session's page navigation uses it (another page is another
//! structure). Test modules are exempt.

// Reads the repository's own files: nothing to run on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::path::{Path, PathBuf};

/// Sources allowed to build a `DynamicView`, and why.
const ALLOWED: [&str; 2] = [
    // The type itself (its docs and tests).
    "crates/iron-components/src/widgets/dynamic_view.rs",
    // Declarative screens: navigation and hot reload replace the page.
    "crates/iron-engine-ui/src/declarative/session.rs",
];

fn workspace_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or(manifest)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn library_components_do_not_rebuild_pieces_of_the_tree() {
    let root = workspace_root();
    let mut files = Vec::new();
    let crates = fs::read_dir(root.join("crates"));
    assert!(crates.is_ok(), "no crates folder under {}", root.display());
    for krate in crates.into_iter().flatten().flatten() {
        walk(&krate.path().join("src"), &mut files);
    }
    assert!(!files.is_empty(), "no sources found");
    let offenders: Vec<String> = files
        .iter()
        .filter_map(|path| {
            let relative = path
                .strip_prefix(&root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            let test_module = relative.ends_with("_tests.rs") || relative.contains("/tests/");
            if test_module || ALLOWED.contains(&relative.as_str()) {
                return None;
            }
            let text = fs::read_to_string(path).ok()?;
            text.contains("DynamicView::new(").then_some(relative)
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "library code rebuilds a piece of the tree with DynamicView; bind the \
         values to signals instead (or add the file to ALLOWED with a reason): {offenders:?}"
    );
}
