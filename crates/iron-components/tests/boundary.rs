//! Boundary guard: the widgets and the docking UI describe geometry,
//! neutral paint, semantics and events. They never depend on the GPU, the
//! window library, the accessibility adapters, the hosts or the facade.

// Reads the repository's own files: nothing to run on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::path::{Path, PathBuf};

const FORBIDDEN_CRATES: &[&str] = &[
    "wgpu",
    "winit",
    "accesskit",
    "accesskit_winit",
    "iron-gpu-wgpu",
    "iron-host-winit",
    "iron-host-web",
    "iron-engine-ui",
    "iron-platform-windows",
    "iron-platform-web",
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
fn manifest_declares_no_gpu_window_host_or_facade_dependency() {
    let manifest = fs::read_to_string(crate_dir().join("Cargo.toml")).unwrap_or_default();
    assert!(!manifest.is_empty(), "Cargo.toml must be readable");
    for line in manifest.lines() {
        let key = line.split('=').next().unwrap_or("").trim();
        for forbidden in FORBIDDEN_CRATES {
            assert_ne!(
                key, *forbidden,
                "iron-components must not depend on `{forbidden}` (line: {line})"
            );
        }
    }
}

#[test]
fn sources_do_not_name_gpu_window_or_host_crates_and_have_no_platform_cfg() {
    let mut files = Vec::new();
    rust_files(&crate_dir().join("src"), &mut files);
    // The basic controls live in `iron-controls`; same rule.
    rust_files(
        &crate_dir().join("..").join("iron-controls").join("src"),
        &mut files,
    );
    // The pickers, the navigation, the data, the document and the chat
    // components and the docking UI follow the same rule.
    for family in [
        "iron-components-pickers",
        "iron-components-navigation",
        "iron-components-data",
        "iron-components-document",
        "iron-components-chat",
        "iron-docking-ui",
    ] {
        rust_files(&crate_dir().join("..").join(family).join("src"), &mut files);
    }
    assert!(!files.is_empty(), "sources must be found");
    for file in files {
        let text = fs::read_to_string(&file).unwrap_or_default();
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for needle in [
                "wgpu::",
                "winit::",
                "accesskit",
                "iron_gpu_wgpu",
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

#[test]
fn widgets_do_not_reach_into_docking() {
    // The docking UI is optional (feature `docking`); a widget must compile
    // without it, so no file under `widgets/` may name the docking module.
    let mut files = Vec::new();
    rust_files(&crate_dir().join("src").join("widgets"), &mut files);
    // The chat widgets live in `iron-components-chat`; same rule.
    rust_files(
        &crate_dir()
            .join("..")
            .join("iron-components-chat")
            .join("src"),
        &mut files,
    );
    assert!(!files.is_empty(), "widget sources must be found");
    for file in files {
        let text = fs::read_to_string(&file).unwrap_or_default();
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            assert!(
                !code.contains("crate::docking"),
                "{}:{} uses the optional docking module: {line}",
                file.display(),
                number + 1
            );
        }
    }
}
