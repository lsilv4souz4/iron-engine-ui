//! Boundary guard: the winit host sits above the renderer
//! (`iron-gpu-wgpu`) and the widgets (`iron-components`). It must never
//! depend on the facade or on the browser host (both sit above it), and the
//! operating-system `cfg`s stay in `iron-platform-detect`.

// Reads the repository's own files: nothing to run on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::path::{Path, PathBuf};

const FORBIDDEN_CRATES: &[&str] = &[
    "iron-engine-ui",
    "iron-host-web",
    "iron-platform-web",
    "iron-platform-windows",
    "wasm-bindgen",
    "web-sys",
    "js-sys",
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
fn manifest_declares_no_facade_or_browser_binding_dependency() {
    let manifest = fs::read_to_string(crate_dir().join("Cargo.toml")).unwrap_or_default();
    assert!(!manifest.is_empty(), "Cargo.toml must be readable");
    for line in manifest.lines() {
        let key = line.split('=').next().unwrap_or("").trim();
        for forbidden in FORBIDDEN_CRATES {
            assert_ne!(
                key, *forbidden,
                "iron-host-winit must not depend on `{forbidden}` (line: {line})"
            );
        }
    }
}

#[test]
fn sources_do_not_name_facade_or_browser_crates_and_have_no_os_cfg() {
    let mut files = Vec::new();
    rust_files(&crate_dir().join("src"), &mut files);
    assert!(!files.is_empty(), "sources must be found");
    for file in files {
        let text = fs::read_to_string(&file).unwrap_or_default();
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            // The only OS `cfg` allowed here. A NativeActivity cannot build the event
            // loop without the `AndroidApp` it was started with, which only winit's Android
            // backend can accept, so the hand-off lives next to `EventLoop::builder()`.
            let code = code.replace("cfg(target_os = \"android\")", "");
            for needle in [
                "iron_engine_ui",
                "iron_host_web",
                "wasm_bindgen",
                "web_sys",
                "js_sys",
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
