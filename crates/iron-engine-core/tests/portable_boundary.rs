//! Boundary guard: iron-engine-core must stay free of GPU, window and native
//! accessibility dependencies and of platform `cfg`s, so it keeps compiling for
//! `wasm32-unknown-unknown`. The CI wasm job proves the compile; this test fails
//! earlier and with a precise reason.

// Reads the repository's own files: nothing to run on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::path::{Path, PathBuf};

const FORBIDDEN_CRATES: &[&str] = &[
    "wgpu",
    "winit",
    "accesskit",
    "accesskit_winit",
    "raw-window-handle",
    "iron-platform-windows",
    "iron-engine-ui",
    "web-time",
    "web-sys",
    "js-sys",
    "wasm-bindgen",
];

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

#[test]
fn manifest_declares_no_gpu_window_or_accessibility_dependency() {
    let manifest = fs::read_to_string(crate_dir().join("Cargo.toml")).unwrap_or_default();
    assert!(!manifest.is_empty(), "Cargo.toml must be readable");
    for line in manifest.lines() {
        let key = line.split('=').next().unwrap_or("").trim();
        for forbidden in FORBIDDEN_CRATES {
            assert_ne!(
                key, *forbidden,
                "iron-engine-core must not depend on `{forbidden}` (line: {line})"
            );
        }
    }
}

#[test]
fn sources_have_no_platform_cfg_native_apis_or_std_instant() {
    let mut files = Vec::new();
    rust_files(&crate_dir().join("src"), &mut files);
    assert!(
        files.len() > 20,
        "expected the moved sources, found {}",
        files.len()
    );
    for file in files {
        let text = fs::read_to_string(&file).unwrap_or_default();
        let is_time = file.file_name().is_some_and(|n| n == "time.rs");
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let at = format!("{}:{}", file.display(), number + 1);
            for needle in [
                "target_os",
                "wgpu::",
                "winit::",
                "accesskit",
                "iron_platform_windows",
                "web_time",
            ] {
                assert!(
                    !code.contains(needle),
                    "{at}: `{needle}` is not allowed in iron-engine-core"
                );
            }
            if !is_time {
                assert!(
                    !code.contains("std::time::Instant") && !code.contains("SystemTime"),
                    "{at}: use iron_engine_core::time::Instant"
                );
            }
        }
    }
}
