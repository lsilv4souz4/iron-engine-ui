//! Compiles Yoga from its source: the checkout in `./yoga`, or the folder
//! named by `YOGA_DIR`. See README.md for how to get it.

use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "cpp") {
            out.push(path);
        }
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=YOGA_DIR");
    let root = std::env::var_os("YOGA_DIR").map_or_else(|| PathBuf::from("yoga"), PathBuf::from);
    let mut files = Vec::new();
    sources(&root.join("yoga"), &mut files);
    if files.is_empty() {
        eprintln!(
            "Yoga's source was not found in `{}`. Get it with:\n  \
             git clone --depth 1 --branch v3.2.2 https://github.com/facebook/yoga yoga\n\
             (from this folder), or point YOGA_DIR at a checkout.",
            root.display()
        );
        std::process::exit(1);
    }
    println!("cargo:rerun-if-changed={}", root.join("yoga").display());
    println!("cargo:rerun-if-changed=src/alloc_shim.cpp");
    let mut build = cc::Build::new();
    if std::env::var_os("CARGO_FEATURE_MEMORY").is_some() {
        // Yoga's `new` and `delete`, counted by the memory report. Left out
        // of the timed build, where it would cost Yoga a little.
        build.file("src/alloc_shim.cpp");
    }
    build
        .cpp(true)
        .std("c++20")
        .include(&root)
        .files(&files)
        // Always optimized, whatever profile this package is built in: a
        // comparison against an unoptimized Yoga would mean nothing.
        .opt_level(3)
        .define("NDEBUG", None)
        .warnings(false)
        .compile("yogacore");
}
