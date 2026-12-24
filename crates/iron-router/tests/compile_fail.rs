#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Route tables that must not compile, and the message each one
//! gives. Every file in `tests/compile_fail/` is compiled with `rustc`
//! against the `iron_router` library Cargo builds; it must fail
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
use std::sync::OnceLock;

/// The files Cargo made for the library of `package` and its dependencies, one
/// list per crate, the library last. Asked of Cargo (its JSON messages): where
/// it keeps them inside `target/` is its own business and changed in 1.100.
fn cargo_artifacts(package: &str) -> Vec<Vec<PathBuf>> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.args(["build", "--lib", "--message-format=json", "-p", package]);
    // A relative `CARGO_TARGET_DIR` is relative to the workspace, not to the
    // folder of the crate, where Cargo runs its tests.
    command.current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    if !cfg!(debug_assertions) {
        command.arg("--release");
    }
    let output = command.output();
    assert!(output.is_ok(), "could not run cargo: {output:?}");
    let Ok(output) = output else {
        return Vec::new();
    };
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.contains("\"reason\":\"compiler-artifact\""))
        .filter_map(|line| line.split_once("\"filenames\":[")?.1.split_once(']'))
        .map(|(files, _)| {
            files
                .split(',')
                .map(|file| PathBuf::from(file.trim_matches('"').replace("\\\\", "\\")))
                .collect()
        })
        .collect()
}

/// The `iron_router` rlib and the folders of the crates it needs.
fn library() -> &'static (PathBuf, Vec<PathBuf>) {
    static LIBRARY: OnceLock<(PathBuf, Vec<PathBuf>)> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        let crates = cargo_artifacts("iron-router");
        let rlib = crates
            .last()
            .unwrap()
            .iter()
            .find(|file| file.extension().is_some_and(|e| e == "rlib"))
            .expect("cargo builds the iron_router rlib")
            .clone();
        let mut folders: Vec<PathBuf> = crates
            .iter()
            .flatten()
            .filter_map(|file| file.parent().map(Path::to_path_buf))
            .collect();
        folders.sort();
        folders.dedup();
        (rlib, folders)
    })
}

fn compile(file: &Path, out_dir: &Path) -> (bool, String) {
    let (rlib, folders) = library();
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
        .args(
            folders
                .iter()
                .map(|folder| format!("-Ldependency={}", folder.display())),
        )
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
#[cfg_attr(miri, ignore = "runs the compiler, another program")]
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
#[cfg_attr(miri, ignore = "runs the compiler, another program")]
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
