#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Route tables that must not compile, and the message each one
//! gives. Every file in `tests/compile_fail/` is compiled with `rustc`
//! against the `iron_router` library this test was built with; it must fail
//! and print every `// expect:` line of the file. `tests/compile_pass/`
//! holds the control: the same command compiles a valid table, so a failure
//! above is about the table, not about the command.
//!
//! Own runner instead of `trybuild`: no new dev-dependency, and the check is
//! on the message text, not on a whole `.stderr` file that changes with
//! each compiler version.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The deps folder of this test binary and the newest `iron_router` rlib in it.
fn library() -> (PathBuf, PathBuf) {
    let exe = std::env::current_exe().unwrap();
    let deps = exe.parent().unwrap().to_path_buf();
    let rlib = fs::read_dir(&deps)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("libiron_router-") && n.ends_with(".rlib"))
        })
        .max_by_key(|path| fs::metadata(path).and_then(|m| m.modified()).ok())
        .expect("iron_router rlib next to the test binary");
    (deps, rlib)
}

fn compile(file: &Path, out_dir: &Path) -> (bool, String) {
    let (deps, rlib) = library();
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let output = Command::new(rustc)
        .arg("--edition=2021")
        .arg("--crate-type=lib")
        .arg("--crate-name=case")
        .arg("--emit=metadata")
        .arg("--out-dir")
        .arg(out_dir)
        .arg("--extern")
        .arg(format!("iron_router={}", rlib.display()))
        .arg("-L")
        .arg(format!("dependency={}", deps.display()))
        .arg(file)
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn cases(folder: &str) -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(folder);
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "rs"))
        .collect();
    files.sort();
    files
}

fn out_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("iron-router-compile-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn invalid_route_tables_do_not_compile() {
    let files = cases("compile_fail");
    assert!(files.len() >= 9, "{files:?}");
    let out = out_dir("fail");
    let mut problems = Vec::new();
    for file in &files {
        let source = fs::read_to_string(file).unwrap();
        let expected: Vec<&str> = source
            .lines()
            .filter_map(|line| line.strip_prefix("// expect: "))
            .collect();
        assert!(
            !expected.is_empty(),
            "{}: no `// expect:` line",
            file.display()
        );
        let (ok, stderr) = compile(file, &out);
        if ok {
            problems.push(format!("{}: compiled", file.display()));
            continue;
        }
        for text in expected {
            if !stderr.contains(text) {
                problems.push(format!(
                    "{}: message {text:?} not found in:\n{stderr}",
                    file.display()
                ));
            }
        }
    }
    let _ = fs::remove_dir_all(&out);
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn valid_route_tables_compile_with_the_same_command() {
    let out = out_dir("pass");
    for file in cases("compile_pass") {
        let (ok, stderr) = compile(&file, &out);
        assert!(ok, "{}:\n{stderr}", file.display());
    }
    let _ = fs::remove_dir_all(&out);
}
