//! One API contract for every widget.
//!
//! * `with_label` takes `impl Into<Prop<String>>` everywhere: a literal, a
//!   `String` or a `Signal<String>` that the widget follows;
//! * a widget that can hide its text says so with `with_label_visible(bool)`;
//! * every callback setter is `with_on_*`;
//! * error types carry their domain in the name;
//! * the animation names live in `prelude::motion`, outside the lean prelude.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_ui::prelude::motion::{Draggable, MotionProps};
use iron_engine_ui::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

mod support;

#[test]
fn select_label_accepts_a_literal_and_follows_a_signal() {
    let fixed = Md3Select::new("Color", ["Blue", "Green"]).with_label("Tone");
    assert_eq!(fixed.label(), "Tone");

    let name = Signal::new(String::from("Color"));
    let mut select = Md3Select::new("", ["Blue", "Green"]).with_label(name);
    assert_eq!(select.label(), "Color");
    name.set(String::from("Tone"));
    support::settle(&mut select);
    assert_eq!(
        select.label(),
        "Tone",
        "the select follows its label signal"
    );
}

#[test]
fn copy_button_label_is_text_and_visibility_is_its_own_option() {
    let name = Signal::new(String::from("Copy code"));
    let mut button = Md3CopyButton::new("fn main() {}")
        .with_label(name)
        .with_label_visible(true)
        .with_on_copied(|| {});
    assert_eq!(button.label(), "Copy code");
    name.set(String::from("Copy snippet"));
    support::settle(&mut button);
    assert_eq!(
        button.label(),
        "Copy snippet",
        "the button follows its signal"
    );

    let icon_only = Md3CopyButton::new("x").with_label("Copy");
    assert_eq!(icon_only.label(), "Copy");
}

#[test]
fn gesture_callbacks_use_the_with_on_prefix() {
    let pressed = Rc::new(Cell::new(0_u32));
    let seen = pressed.clone();
    let props = MotionProps::new();
    let _drag = Draggable::new(&props)
        .with_label("Handle")
        .with_on_press(move || seen.set(seen.get() + 1))
        .with_on_release(|| {});
    assert_eq!(pressed.get(), 0);
}

#[test]
fn error_types_carry_their_domain() {
    let error = ColumnStateCodecError {
        line: 1,
        message: String::from("x"),
    };
    assert_eq!(error.line, 1);
    #[cfg(feature = "security")]
    {
        let _: Option<iron_engine_ui::security::ProfileLoadError> = None;
    }
}

/// Every public fallible function in the library crates returns a named error
/// type. A bare `String` or `&'static str` error cannot be matched, so this
/// guard reads the sources and fails on a new one.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn no_public_function_returns_a_bare_string_error() {
    fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                if name != "tests" {
                    walk(&path, out);
                }
                continue;
            }
            if !name.ends_with(".rs") || name == "tests.rs" || name.ends_with("_tests.rs") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let lines: Vec<&str> = text.lines().collect();
            for (line_no, line) in lines.iter().enumerate() {
                let line = line.trim_start();
                if !(line.starts_with("pub fn ") || line.starts_with("pub async fn ")) {
                    continue;
                }
                // The whole signature, also when rustfmt splits it over
                // several lines: up to the body, `;` or `where`.
                let mut signature = String::new();
                for part in &lines[line_no..lines.len().min(line_no + 40)] {
                    let part = part.trim();
                    signature.push_str(part);
                    signature.push(' ');
                    if part.ends_with('{') || part.ends_with(';') || part.starts_with("where") {
                        break;
                    }
                }
                // Only the return type: a parameter may be a closure the app
                // supplies (`impl Fn(&str) -> Result<(), String>`), whose
                // text is the app's own.
                let mut depth = 0i32;
                let mut end = None;
                for (i, c) in signature.char_indices() {
                    match c {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(i);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let returned = end.map_or("", |i| &signature[i..]);
                let returned = returned.replace(",>", ">").replace(", >", ">");
                let bare = returned.contains(", String>") || returned.contains(", &'static str>");
                if returned.contains("Result<") && bare {
                    out.push(format!("{}:{}: {}", path.display(), line_no + 1, line));
                }
            }
        }
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&crates).into_iter().flatten().flatten() {
        walk(&entry.path().join("src"), &mut found);
    }
    assert!(
        found.is_empty(),
        "public functions with a bare String/&'static str error; give each a named error type:\n{}",
        found.join("\n")
    );
}

/// One public type per error name, and per JSON type name, across the
/// library crates; and no error re-exported under another name. Audit 84
/// found two `KeyChordError`s with different variants and behavior, a
/// second public `Json` in glTF, and the JSON reader's error named
/// `ParseError` at its origin and `JsonParseError` in three re-exports.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn no_two_public_error_or_json_types_share_a_name() {
    /// Names still defined twice, each a separate finding to fix; the list
    /// may only shrink.
    const KNOWN: &[&str] = &[];
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                if name != "tests" {
                    walk(&path, out);
                }
            } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
                out.push(path);
            }
        }
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&crates).into_iter().flatten().flatten() {
        walk(&entry.path().join("src"), &mut files);
    }
    let mut defined: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    let mut renamed = Vec::new();
    for path in &files {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        for (line_no, line) in text.lines().enumerate() {
            let line = line.trim_start();
            let at = || format!("{}:{}", path.display(), line_no + 1);
            for kind in ["pub enum ", "pub struct "] {
                let Some(rest) = line.strip_prefix(kind) else {
                    continue;
                };
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if name.ends_with("Error") || name == "Json" {
                    defined.entry(name).or_default().push(at());
                }
            }
            if let Some(rest) = line.strip_prefix("pub use ") {
                for after in rest.split(" as ").skip(1) {
                    let alias: String = after
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if alias.ends_with("Error") || alias == "Json" {
                        renamed.push(format!("{}: {line}", at()));
                    }
                }
            }
        }
    }
    let duplicated: Vec<String> = defined
        .iter()
        .filter(|(name, at)| at.len() > 1 && !KNOWN.contains(&name.as_str()))
        .map(|(name, at)| format!("{name}: {}", at.join(", ")))
        .collect();
    assert!(
        duplicated.is_empty(),
        "public types sharing a name; give each its domain or use the one type:\n{}",
        duplicated.join("\n")
    );
    assert!(
        renamed.is_empty(),
        "errors re-exported under another name; name them once, at the origin:\n{}",
        renamed.join("\n")
    );
}
