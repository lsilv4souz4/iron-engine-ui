//! Boundary guard: iron-platform is the portable contract layer. It must
//! have no dependencies at all (the wasm test harness, test-only, aside), no `cfg(target_os)` and no GPU/window/OS API
//! names in its sources, so it compiles for `wasm32-unknown-unknown`.

// Reads the repository's own files: nothing to run on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::path::{Path, PathBuf};

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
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

/// Dev-dependencies of the wasm test run (`tools/test-wasm.sh`).
const WASM_TEST_TABLE: &str = "[target.'cfg(target_arch = \"wasm32\")'.dev-dependencies]";

#[test]
fn manifest_declares_no_dependency() {
    let manifest = fs::read_to_string(crate_dir().join("Cargo.toml")).unwrap_or_default();
    assert!(!manifest.is_empty(), "Cargo.toml must be readable");
    let mut in_dependencies = false;
    let mut offenders: Vec<String> = Vec::new();
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            // The wasm test harness is the one exception: test-only, it never
            // reaches a build of the crate itself.
            if line == WASM_TEST_TABLE {
                in_dependencies = false;
                continue;
            }
            in_dependencies = line.contains("dependencies");
            assert!(
                !line.contains("target."),
                "iron-platform must not have target-specific tables: {line}"
            );
            continue;
        }
        if in_dependencies && !line.is_empty() && !line.starts_with('#') {
            offenders.push(line.to_owned());
        }
    }
    assert!(
        offenders.is_empty(),
        "iron-platform must stay dependency free, found: {offenders:?}"
    );
}

#[test]
fn sources_have_no_platform_cfg_or_native_api() {
    let mut files = Vec::new();
    rust_files(&crate_dir().join("src"), &mut files);
    assert!(files.len() >= 10, "expected the contract sources");
    for file in files {
        let text = fs::read_to_string(&file).unwrap_or_default();
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for needle in [
                "target_os",
                "target_family",
                "cfg(windows)",
                "cfg(unix)",
                "wgpu",
                "winit",
                "accesskit",
                "windows_sys",
                "web_sys",
                "wasm_bindgen",
                "unsafe ",
            ] {
                assert!(
                    !code.contains(needle),
                    "{}:{}: `{needle}` is not allowed in iron-platform",
                    file.display(),
                    number + 1
                );
            }
        }
    }
}
