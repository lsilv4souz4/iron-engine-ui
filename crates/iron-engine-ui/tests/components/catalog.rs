//! The component catalog covers every public `Md3*` widget and chart.

use std::fs;
use std::path::{Path, PathBuf};

use iron_engine_core::css::WindowSizeClass;
use iron_engine_ui::catalog::{self, Platform};

/// Public `Md3*` types that are deliberately absent from the catalog.
/// Empty: every public widget and chart is registered.
const NOT_COMPONENTS: &[&str] = &[
    // Development inspector (feature `devtools`), not an interface component.
    "Md3Inspector",
];

/// Source roots scanned for `pub struct Md3*` declarations.
fn source_roots() -> [PathBuf; 7] {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    [
        manifest.join("..").join("iron-components").join("src"),
        // Basic controls and the widget kit (`Md3Button`, `Md3Surface`, …).
        manifest.join("..").join("iron-controls").join("src"),
        // Data, virtual widgets and the docking UI (`Md3DataGrid`, `Md3Card`, …).
        manifest.join("..").join("iron-components-data").join("src"),
        // Documents, rich text and chat (`Md3CodeEditor`, `Md3ChatBubble`, …).
        manifest
            .join("..")
            .join("iron-components-document")
            .join("src"),
        manifest.join("..").join("md3-charts").join("src"),
        manifest.join("..").join("iron-webview").join("src"),
        manifest.join("..").join("iron-scene3d").join("src"),
    ]
}

/// Collects every `.rs` file below `dir`, recursively.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            rust_files(&path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

/// Extracts the type name from a line such as `pub struct Md3Button {`.
fn struct_name(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("pub struct ")?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let name = &rest[..end];
    // `ObserveHud` is the one catalogued widget that is not `Md3`-prefixed.
    (name.starts_with("Md3") || name == "ObserveHud").then_some(name)
}

/// Every public `Md3*` struct name found in the scanned source roots.
fn public_md3_structs() -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    for root in source_roots() {
        rust_files(&root, &mut files)?;
    }
    let mut names = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        names.extend(text.lines().filter_map(struct_name).map(str::to_owned));
    }
    names.sort();
    names.dedup();
    Ok(names)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn every_public_md3_struct_is_catalogued_or_excluded() -> Result<(), String> {
    let found = public_md3_structs()?;
    assert!(!found.is_empty(), "no `pub struct Md3*` found");
    let missing: Vec<&String> = found
        .iter()
        .filter(|name| catalog::find(name).is_none())
        .filter(|name| !NOT_COMPONENTS.contains(&name.as_str()))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("not in the catalog: {missing:?}"))
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn catalog_entries_exist_in_sources() -> Result<(), String> {
    let found = public_md3_structs()?;
    for info in catalog::components() {
        assert!(
            found.iter().any(|name| name == info.name),
            "{} is not a pub struct in the sources",
            info.name
        );
    }
    Ok(())
}

#[test]
fn names_are_unique_and_sorted() {
    let components = catalog::components();
    for pair in components.windows(2) {
        assert!(
            pair[0].name < pair[1].name,
            "out of order or duplicated: {} / {}",
            pair[0].name,
            pair[1].name
        );
    }
}

#[test]
fn platform_counts_sum_to_total() {
    let total = catalog::components().len();
    let sum: usize = Platform::ALL.iter().map(|&p| catalog::count(p)).sum();
    assert_eq!(sum, total);
    assert!(total > 0);
}

#[test]
fn md3_adaptive_scaffold_is_adaptive() {
    let scaffold = catalog::find("Md3AdaptiveScaffold");
    assert!(scaffold.is_some_and(|c| c.is_adaptive()));
    assert_eq!(
        scaffold.map(|c| c.adaptive),
        Some(
            &[
                WindowSizeClass::Compact,
                WindowSizeClass::Medium,
                WindowSizeClass::Expanded
            ][..]
        )
    );
}
