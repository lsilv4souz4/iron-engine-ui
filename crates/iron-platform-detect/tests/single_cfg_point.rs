//! Guard: `cfg(target_os)` may only appear in the per-platform crates
//! (`iron-platform-<os>`, `iron-webview-<os>`, the Android-only crates) and in
//! this crate, plus the Android lines of the winit host and of
//! `iron-thread-store` (`is_allowed_line`). Sources (`src/`), manifests and examples of every other
//! crate must stay free of it; integration tests (`tests/`) are exempt because
//! they gate machine-specific assertions, not product behavior.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::fs;
use std::path::{Path, PathBuf};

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
        let name = entry.file_name();
        if path.is_dir() {
            if name != "target" && name != "tests" && name != ".git" {
                walk(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs" || e == "toml") {
            out.push(path);
        }
    }
}

fn is_allowed(path: &Path) -> bool {
    let text = path.to_string_lossy().replace('\\', "/");
    // Per-platform crates gate their own OS dependencies.
    text.contains("/crates/iron-platform-windows/")
        || text.contains("/crates/iron-platform-linux/")
        || text.contains("/crates/iron-platform-unix/")
        || text.contains("/crates/iron-platform-macos/")
        || text.contains("/crates/iron-platform-android/")
        || text.contains("/crates/iron-platform-ios/")
        // Zero-copy video (Vulkan; the AHardwareBuffer import is Android only).
        || text.contains("/crates/iron-video/")
        || text.contains("/crates/iron-platform-detect/")
        // Direct3D 11: the crate only exists on Windows.
        || text.contains("/crates/iron-gpu-d3d11/")
        // The graphics APIs wgpu is built with on each system: its manifest
        // only, the choice at run time asks `iron-platform-detect`.
        || text.ends_with("/crates/iron-gpu-wgpu/Cargo.toml")
        // The WebView facade and its per-platform backend crates.
        // By name; `iron-webview-core` is the platform-neutral contract.
        || text.contains("/crates/iron-webview/")
        || text.contains("/crates/iron-webview-windows/")
        || text.contains("/crates/iron-webview-linux/")
        || text.contains("/crates/iron-webview-macos/")
        || text.contains("/crates/iron-webview-web/")
}

/// The operating-system cfgs this guard looks for. `target_os` plus the
/// shorthands that name a system family (`windows`, `unix`), which hid a
/// Windows-only branch in `iron-docking`. `target_arch = "wasm32"` is not a
/// system and stays allowed.
fn names_a_system(code: &str) -> bool {
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    compact.contains("target_os")
        || compact.contains("target_family")
        || ["(windows", "(unix", ",windows", ",unix"]
            .iter()
            .any(|p| compact.contains(p))
            && compact.contains("cfg")
}

/// Two crates may name Android, and only Android. `iron-thread-store`: the
/// kind of per-thread storage is fixed when it compiles, and it sits below
/// `iron-platform-detect`, so it cannot ask it. The winit host: a
/// NativeActivity cannot build the event loop without the `AndroidApp` it was
/// started with, which only winit's Android backend accepts, and the GPU
/// backend choice (Vulkan, else GL) belongs next to the instance creation.
fn is_allowed_line(path: &Path, code: &str) -> bool {
    let text = path.to_string_lossy().replace('\\', "/");
    (text.contains("/crates/iron-host-winit/")
        || text.ends_with("/crates/iron-thread-store/src/lib.rs"))
        && code.contains("target_os = \"android\"")
        && code.matches("target_os").count() == 1
}

/// The code part of a line: everything before a `//` comment. A `//` inside
/// a string literal (`"https://x"`) or a char literal (`'"'` does not open a
/// string) is code, not a comment.
fn code_part(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = line.char_indices();
    while let Some((at, c)) = chars.next() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
        } else if c == '\'' && line.get(at..).is_some_and(|rest| rest.starts_with("'\"'")) {
            // Skip the two characters after the quote: `"` and the closing `'`.
            chars.next();
            chars.next();
        } else if c == '/' && line.get(at..).is_some_and(|rest| rest.starts_with("//")) {
            return line.get(..at).unwrap_or(line);
        }
    }
    line
}

#[test]
fn a_url_before_a_cfg_on_the_same_line_is_still_seen() {
    // A `//` inside a string literal is not a comment, so the cfg after the
    // URL must be seen; a real comment still ends the code part.
    let line = r#"let u = "https://x"; #[cfg(windows)]"#;
    assert!(names_a_system(code_part(line)), "the cut hid the cfg");
    assert_eq!(code_part("#[cfg(windows)] // note"), "#[cfg(windows)] ");
    assert_eq!(code_part(r#"let q = '"'; // "x"#), "let q = '\"'; ");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn target_os_is_confined_to_the_platform_crates_and_detect() {
    assert!(names_a_system("#[cfg(windows)]") && names_a_system("cfg!(unix)"));
    assert!(names_a_system("#[cfg(any(target_os = \"ios\", windows))]"));
    assert!(!names_a_system("#[cfg(target_arch = \"wasm32\")]"));
    assert!(!names_a_system("let windows = 3; // not a cfg"));
    let root = workspace_root();
    let mut files = Vec::new();
    walk(&root.join("crates"), &mut files);
    walk(&root.join("examples"), &mut files);
    assert!(files.len() > 50, "walk found only {} files", files.len());
    let mut offenders = Vec::new();
    for file in files {
        if is_allowed(&file) {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap_or_default();
        for (number, line) in text.lines().enumerate() {
            // Mentions in comments and docs are not code.
            let code = code_part(line);
            if names_a_system(code) && !is_allowed_line(&file, code) {
                offenders.push(format!("{}:{}", file.display(), number + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "cfg(target_os/windows/unix) outside the per-platform crates and iron-platform-detect: {offenders:#?}"
    );
}
