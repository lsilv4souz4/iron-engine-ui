//! Boundary guard: the wgpu renderer sits below the window host and the
//! widgets. It may depend on `iron-engine-core`, `md3-design`, the platform
//! contracts and `wgpu`, never on `winit`, accessibility adapters, the widget
//! crate, the host or the facade.

// Reads the repository's own files: nothing to run on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::path::{Path, PathBuf};

const FORBIDDEN_CRATES: &[&str] = &[
    "winit",
    "accesskit",
    "accesskit_winit",
    "raw-window-handle",
    "iron-components",
    "iron-host-winit",
    "iron-host-web",
    "iron-engine-ui",
    "iron-docking",
    "iron-platform-windows",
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
fn manifest_declares_no_window_widget_or_host_dependency() {
    let manifest = fs::read_to_string(crate_dir().join("Cargo.toml")).unwrap_or_default();
    assert!(!manifest.is_empty(), "Cargo.toml must be readable");
    for line in manifest.lines() {
        let key = line.split('=').next().unwrap_or("").trim();
        for forbidden in FORBIDDEN_CRATES {
            assert_ne!(
                key, *forbidden,
                "iron-gpu-wgpu must not depend on `{forbidden}` (line: {line})"
            );
        }
    }
}

#[test]
fn sources_do_not_name_window_or_widget_crates_and_have_no_platform_cfg() {
    let mut files = Vec::new();
    rust_files(&crate_dir().join("src"), &mut files);
    assert!(!files.is_empty(), "sources must be found");
    for file in files {
        let text = fs::read_to_string(&file).unwrap_or_default();
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for needle in [
                "winit::",
                "accesskit",
                "iron_components",
                "iron_host_winit",
                "iron_engine_ui",
                "cfg(target_os",
                "iron_platform_windows",
            ] {
                assert!(
                    !code.contains(needle),
                    "{}:{} names `{needle}`: {line}",
                    file.display(),
                    number + 1
                );
            }
        }
    }
}
