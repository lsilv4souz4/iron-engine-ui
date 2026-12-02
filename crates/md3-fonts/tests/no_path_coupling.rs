//! Product code must not reach into this crate's files by relative path
//! (`include_bytes!("../../md3-fonts/...")`): that ignores the Cargo features
//! and ties the code to the folder layout. Test-only uses are allowed.
//!
//! The scan is a line heuristic: a use counts as test-only when the file is a
//! test file (`tests.rs`, a `tests` folder) or the line sits inside an item
//! introduced by a column-0 `#[cfg(test)]` and closed by a column-0 `}`.

#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn is_test_file(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "tests.rs")
        || path.components().any(|c| c.as_os_str() == "tests")
}

/// Lines (1-based) with a font-path `include_bytes!` outside test code.
fn product_uses(source: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut in_test_item = false;
    for (index, line) in source.lines().enumerate() {
        if line.starts_with("#[cfg(test)]") {
            in_test_item = true;
        } else if in_test_item && (line == "}" || (line.ends_with(';') && !line.starts_with(' '))) {
            in_test_item = false;
        } else if !in_test_item
            && line.contains("include_bytes!")
            && line.contains("md3-fonts")
            && !line.trim_start().starts_with("//")
        {
            found.push(index + 1);
        }
    }
    found
}

#[test]
fn heuristic_tells_test_blocks_from_product_code() {
    let test_only =
        "#[cfg(test)]\nmod tests {\n    let a = include_bytes!(\"../md3-fonts/a.ttf\");\n}\n";
    assert!(product_uses(test_only).is_empty());
    let product = "fn f() {\n    let a = include_bytes!(\"../md3-fonts/a.ttf\");\n}\n";
    assert_eq!(product_uses(product), vec![2]);
}

#[test]
fn product_code_has_no_relative_include_of_font_files() -> Result<(), String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("sem diretório crates")?;
    let mut offenders = Vec::new();
    for krate in std::fs::read_dir(crates).map_err(|e| e.to_string())? {
        let src = krate.map_err(|e| e.to_string())?.path().join("src");
        if !src.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        rust_files(&src, &mut files).map_err(|e| e.to_string())?;
        for file in files.into_iter().filter(|f| !is_test_file(f)) {
            let source = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
            for line in product_uses(&source) {
                offenders.push(format!("{}:{line}", file.display()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "font include_bytes! in product code: {offenders:?}"
    );
    Ok(())
}
