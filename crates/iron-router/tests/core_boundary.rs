#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Guard: the router core depends only on `iron-platform`. Any other
//! dependency must be optional and belong to the `ui` feature, so a build
//! without features has no UI and no third-party code. The sources have no
//! platform `cfg` and no `unsafe`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::fs;
use std::path::Path;

fn manifest() -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap()
}

/// `(name, spec)` of every line in `[dependencies]`.
fn dependencies(manifest: &str) -> Vec<(String, String)> {
    let mut inside = false;
    let mut out = Vec::new();
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[dependencies]";
            continue;
        }
        if inside && !line.is_empty() && !line.starts_with('#') {
            if let Some((name, spec)) = line.split_once('=') {
                out.push((name.trim().to_owned(), spec.trim().to_owned()));
            }
        }
    }
    out
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn core_depends_only_on_iron_platform() {
    let manifest = manifest();
    let deps = dependencies(&manifest);
    assert!(
        deps.iter().any(|(name, _)| name == "iron-platform"),
        "{deps:?}"
    );
    let required: Vec<&String> = deps
        .iter()
        .filter(|(_, spec)| !spec.contains("optional = true"))
        .map(|(name, _)| name)
        .filter(|name| *name != "iron-platform")
        .collect();
    assert!(
        required.is_empty(),
        "the core may only require iron-platform: {required:?}"
    );
    assert!(
        !manifest
            .lines()
            .any(|line| line.starts_with("[target.") && line.ends_with(".dependencies]")),
        "no platform-specific dependencies"
    );
    let ui_feature = manifest
        .lines()
        .find(|line| line.trim_start().starts_with("ui ="))
        .unwrap_or_default();
    assert!(!ui_feature.is_empty(), "the `ui` feature is declared");
    let default = manifest
        .lines()
        .find(|line| line.trim_start().starts_with("default ="))
        .unwrap_or_default();
    assert!(!default.contains("ui"), "`ui` is off by default: {default}");
}

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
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
fn sources_have_no_platform_cfg_and_no_unsafe() {
    let mut files = Vec::new();
    walk(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(!files.is_empty());
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(
                !compact.contains("target_os") && !compact.contains("target_family"),
                "{}:{}: platform cfg",
                file.display(),
                number + 1
            );
            assert!(
                !compact.contains("unsafe{") && !compact.contains("unsafefn"),
                "{}:{}: unsafe",
                file.display(),
                number + 1
            );
        }
    }
    let lib = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs")).unwrap();
    assert!(lib.contains("#![forbid(unsafe_code)]"));
}
