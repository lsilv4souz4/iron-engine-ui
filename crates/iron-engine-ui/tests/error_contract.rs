//! Shape of the library's public error types (`docs/referencia/convencoes-de-api.md`,
//! "Errors"). These guards read the sources, so a new error type that breaks
//! the rule fails here instead of reaching an app:
//!
//! - every public error enum is `#[non_exhaustive]`;
//! - every public error of a widget crate has `to_string_in(locale)`, and its
//!   `Display` is that text in the default locale, never a literal of its own.

#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};

/// Public error enums written before the `#[non_exhaustive]` rule, as
/// `(crate, type)`. The list only shrinks: an entry that gains the attribute
/// must leave it (the guard fails on a stale entry), and a new enum never
/// enters it.
const NOT_YET_NON_EXHAUSTIVE: &[(&str, &str)] = &[];

/// Crates whose errors reach the end user through a widget: each error
/// there is shown in the user's language.
const WIDGET_CRATES: &[&str] = &["iron-controls", "iron-components", "iron-components-data"];

/// Widget-crate errors written before the localizable-error guard, as
/// `(crate, type)`. Same ratchet as [`NOT_YET_NON_EXHAUSTIVE`].
const NOT_YET_LOCALIZABLE: &[(&str, &str)] = &[];

/// One source file of a crate.
struct Source {
    krate: String,
    path: PathBuf,
    lines: Vec<String>,
}

fn sources() -> Vec<Source> {
    fn walk(krate: &str, dir: &Path, out: &mut Vec<Source>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                if name != "tests" {
                    walk(krate, &path, out);
                }
                continue;
            }
            if !name.ends_with(".rs") || name == "tests.rs" || name.ends_with("_tests.rs") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            out.push(Source {
                krate: krate.to_owned(),
                path,
                lines: text.lines().map(str::to_owned).collect(),
            });
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&crates).into_iter().flatten().flatten() {
        let krate = entry.file_name().to_string_lossy().into_owned();
        walk(&krate, &entry.path().join("src"), &mut out);
    }
    assert!(
        out.iter().any(|s| s.krate == "iron-components-data"),
        "the guard must read the crate sources"
    );
    out
}

/// The name of a public error type declared on `line` (`pub enum XError`
/// or `pub struct XError`), with its kind.
fn error_decl(line: &str) -> Option<(&'static str, &str)> {
    let line = line.trim_start();
    let (kind, rest) = match line.strip_prefix("pub enum ") {
        Some(rest) => ("enum", rest),
        None => ("struct", line.strip_prefix("pub struct ")?),
    };
    let name = rest
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default();
    name.ends_with("Error").then_some((kind, name))
}

/// The attribute and doc lines right above line `at`.
fn header(lines: &[String], at: usize) -> impl Iterator<Item = &str> {
    lines
        .iter()
        .take(at)
        .rev()
        .map(|l| l.trim())
        .take_while(|l| l.starts_with("#[") || l.starts_with("///") || l.starts_with("//"))
}

#[test]
fn every_public_error_enum_is_non_exhaustive() {
    let mut missing = Vec::new();
    let mut seen_legacy = Vec::new();
    for source in sources() {
        for (i, line) in source.lines.iter().enumerate() {
            let Some(("enum", name)) = error_decl(line) else {
                continue;
            };
            let mut head = header(&source.lines, i);
            let marked = head.any(|l| l == "#[non_exhaustive]" || l.starts_with("/// Closed set:"));
            let legacy = NOT_YET_NON_EXHAUSTIVE.contains(&(source.krate.as_str(), name));
            if legacy {
                seen_legacy.push((source.krate.clone(), name.to_owned(), marked));
            }
            if !marked && !legacy {
                missing.push(format!("{}:{}: {name}", source.path.display(), i + 1));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "public error enums without #[non_exhaustive] (or a `/// Closed set:` line):\n{}",
        missing.join("\n")
    );
    let stale: Vec<_> = NOT_YET_NON_EXHAUSTIVE
        .iter()
        .filter(|(krate, name)| {
            !seen_legacy
                .iter()
                .any(|(k, n, marked)| k == krate && n == name && !marked)
        })
        .collect();
    assert!(
        stale.is_empty(),
        "remove from NOT_YET_NON_EXHAUSTIVE (now marked or gone): {stale:?}"
    );
}

/// The lines of the block that opens on line `at` (up to its closing brace).
fn block(lines: &[String], at: usize) -> Vec<&str> {
    let mut depth = 0i32;
    let mut out = Vec::new();
    for line in lines.iter().skip(at) {
        out.push(line.as_str());
        depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
        if depth <= 0 && line.contains('}') {
            break;
        }
    }
    out
}

#[test]
fn every_widget_error_is_localizable() {
    let sources: Vec<Source> = sources()
        .into_iter()
        .filter(|s| WIDGET_CRATES.contains(&s.krate.as_str()))
        .collect();
    let mut problems = Vec::new();
    let mut seen_legacy = Vec::new();
    for source in &sources {
        for (i, line) in source.lines.iter().enumerate() {
            let Some((_, name)) = error_decl(line) else {
                continue;
            };
            let at = format!("{}:{}: {name}", source.path.display(), i + 1);
            let in_crate = || sources.iter().filter(|s| s.krate == source.krate);
            let localized = in_crate().any(|s| {
                s.lines.iter().enumerate().any(|(j, l)| {
                    l.trim() == format!("impl {name} {{")
                        && block(&s.lines, j)
                            .iter()
                            .any(|l| l.contains("pub fn to_string_in(&self, locale: Locale)"))
                })
            });
            let display = in_crate().find_map(|s| {
                s.lines.iter().enumerate().find_map(|(j, l)| {
                    let l = l.trim();
                    let is_display = l.starts_with("impl ")
                        && l.contains("Display for ")
                        && l.ends_with(&format!(" for {name} {{"));
                    is_display.then(|| block(&s.lines, j).join("\n"))
                })
            });
            let error = in_crate().any(|s| {
                s.lines.iter().any(|l| {
                    let l = l.trim();
                    l.starts_with("impl ") && l.contains("Error for ") && {
                        l.ends_with(&format!(" for {name} {{"))
                            || l.ends_with(&format!(" for {name} {{}}"))
                    }
                })
            });
            let mut faults = Vec::new();
            if !localized {
                faults.push("no `pub fn to_string_in(&self, locale: Locale)`");
            }
            match &display {
                None => faults.push("no Display"),
                Some(body) => {
                    if !body.contains("to_string_in(Locale::default())") || body.contains('"') {
                        faults.push("Display is not `to_string_in(Locale::default())`");
                    }
                }
            }
            if !error {
                faults.push("no std::error::Error");
            }
            let legacy = NOT_YET_LOCALIZABLE.contains(&(source.krate.as_str(), name));
            if legacy {
                seen_legacy.push((source.krate.clone(), name.to_owned(), faults.is_empty()));
            } else if !faults.is_empty() {
                problems.push(format!("{at}: {}", faults.join("; ")));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "widget errors must translate through to_string_in (see convencoes-de-api.md, Errors):\n{}",
        problems.join("\n")
    );
    let stale: Vec<_> = NOT_YET_LOCALIZABLE
        .iter()
        .filter(|(krate, name)| {
            !seen_legacy
                .iter()
                .any(|(k, n, ok)| k == krate && n == name && !ok)
        })
        .collect();
    assert!(
        stale.is_empty(),
        "remove from NOT_YET_LOCALIZABLE (now localizable or gone): {stale:?}"
    );
}
