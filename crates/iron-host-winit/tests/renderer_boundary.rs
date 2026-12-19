//! Boundary guard: only `src/app/renderer` talks to the graphics API. The
//! rest of the host passes paint commands to it, so another renderer is
//! written there and nowhere else.

// Reads the repository's own files: nothing to run on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::path::{Path, PathBuf};

/// Types of the GPU crate that draw or hold a device's resources.
const DRAWING: &[&str] = &[
    "OrderedRenderer",
    "OrderedFrame",
    "PrimitiveRenderer",
    "TextRenderer",
    "FlatFrame",
    "FlatDamage::",
    "GpuProfiler",
    "MaterialComposer",
    "encode_flat_frame",
    "pipeline_cache(",
];

/// What the public API of the host names of the graphics API, by file: the
/// app's choice of memory blocks and the reasons a frame was not copied.
const PUBLIC_API: &[(&str, &[&str])] = &[
    ("gpu.rs", &["wgpu::MemoryHints"]),
    ("mod.rs", &["wgpu::MemoryHints"]),
    (
        "frame_capture.rs",
        &[
            "wgpu::TextureFormat",
            "wgpu::TextureUsages",
            "wgpu::BufferAsyncError",
        ],
    ),
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            // The boundary itself, and tests that build their own device.
            if !path.ends_with("renderer") && !path.ends_with("tests") {
                rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The names of the graphics API in a line of code, without the ones of our
/// own `iron_gpu_wgpu`.
fn raw_api(code: &str, allowed: &[&str]) -> bool {
    let mut code = code.replace("iron_gpu_wgpu::", "");
    for name in allowed {
        code = code.replace(name, "");
    }
    code.contains("wgpu::")
}

#[test]
fn only_the_renderer_names_the_graphics_api() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    assert!(files.len() > 30, "the scan must see the host sources");
    let mut offenders = Vec::new();
    for file in files {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let allowed = PUBLIC_API
            .iter()
            .find(|(f, _)| *f == name)
            .map_or(&[][..], |(_, names)| names);
        let text = fs::read_to_string(&file).unwrap_or_default();
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let draws = code.contains("iron_gpu_d3d11")
                || code.contains("iron_gpu_wgpu") && DRAWING.iter().any(|d| code.contains(d));
            if draws || raw_api(code, allowed) {
                offenders.push(format!(
                    "{}:{}: {}",
                    file.display(),
                    number + 1,
                    line.trim()
                ));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "graphics API outside `src/app/renderer`:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_guard_sees_raw_names_and_lets_the_public_ones_pass() {
    assert!(raw_api("surface: Option<wgpu::Surface<'static>>,", &[]));
    assert!(!raw_api("memory: iron_gpu_wgpu::GpuMemoryTracker,", &[]));
    assert!(!raw_api(
        "hints: wgpu::MemoryHints,",
        &["wgpu::MemoryHints"]
    ));
    assert!(raw_api("device: wgpu::Device,", &["wgpu::MemoryHints"]));
}
