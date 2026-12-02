//! Documentation of the crate must agree with the code.
//!
//! 1. The number of registered languages appears in the crate README, in
//!    `src/lib.rs` and in the engine comparison document, and each of
//!    them states that same number.
//! 2. The comments of the crate do not name the old crates (`md3-color`,
//!    `iron-syntax`) that were renamed into this one.
//!
//! Native only: the tests read files.
#![cfg(not(target_arch = "wasm32"))]

use iron_text::syntax::Language;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Built-in languages with their own highlighter. Plain text is excluded:
/// it has no tokenizer of its own.
fn registered() -> Vec<Language> {
    vec![
        Language::Rust,
        Language::Json,
        Language::Toml,
        Language::Markdown,
        Language::JavaScript,
        Language::TypeScript,
        Language::Python,
        Language::Sql,
        Language::Html,
        Language::Css,
        Language::C,
        Language::Cpp,
        Language::CSharp,
        Language::Java,
        Language::Go,
        Language::Kotlin,
        Language::Swift,
        Language::Php,
        Language::Bash,
        Language::Yaml,
    ]
}

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Numbers written right before a "languages" word, within the next three
/// words: `20 built-in languages`, `9 linguagens`.
fn stated_counts(text: &str) -> Vec<usize> {
    let mut found = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        for (index, word) in words.iter().enumerate() {
            // An approximate count (`~24 linguagens`) is the estimate of
            // another engine in the comparison table, not this crate's number.
            if word.trim_start_matches('(').starts_with('~') {
                continue;
            }
            let number = word
                .trim_start_matches('(')
                .trim_end_matches([',', ')', '.', ';']);
            let Ok(count) = number.parse::<usize>() else {
                continue;
            };
            let window_end = (index + 4).min(words.len());
            let window = words.get(index + 1..window_end).unwrap_or(&[]);
            let names_languages = window.iter().any(|next| {
                let next = next.to_lowercase();
                next.starts_with("languag") || next.starts_with("linguagen")
            });
            if names_languages {
                found.push(count);
            }
        }
    }
    found
}

#[test]
fn registered_language_count_is_stated_the_same_everywhere() {
    let languages = registered();
    let names: BTreeSet<&str> = languages
        .iter()
        .map(|language| language.highlighter().name())
        .collect();
    assert_eq!(
        names.len(),
        languages.len(),
        "two registered languages share a highlighter name"
    );
    let count = languages.len();

    let sources = [
        ("README.md", crate_dir().join("README.md")),
        ("src/lib.rs", crate_dir().join("src").join("lib.rs")),
        (
            "docs/referencia/comparacao-engines.md",
            crate_dir()
                .join("..")
                .join("..")
                .join("docs")
                .join("referencia")
                .join("comparacao-engines.md"),
        ),
    ];
    let mut report = Vec::new();
    for (label, path) in &sources {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let counts = stated_counts(&text);
        let agrees = !counts.is_empty() && counts.iter().all(|&found| found == count);
        if !agrees {
            report.push(format!("{label}: states {counts:?}, expected {count}"));
        }
    }
    assert!(
        report.is_empty(),
        "the language count is not stated the same everywhere:\n{}",
        report.join("\n")
    );
}

/// Every `.rs` file under `dir`, recursively, in sorted order.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
    out.sort();
}

#[test]
fn comments_do_not_name_the_old_crates() {
    let old_names = ["md3-color", "iron-syntax"];
    let mut files = Vec::new();
    rust_files(&crate_dir().join("src"), &mut files);

    let mut hits = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        for (index, line) in text.lines().enumerate() {
            if !line.trim_start().starts_with("//") {
                continue;
            }
            for old in old_names {
                if line.contains(old) {
                    let relative = path.strip_prefix(crate_dir()).unwrap_or(path);
                    hits.push(format!("{}:{}: {}", relative.display(), index + 1, old));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "comments still name old crates:\n{}",
        hits.join("\n")
    );
}
