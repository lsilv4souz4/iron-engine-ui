//! Fence names of code blocks must pick the built-in highlighter they name.
//!
//! `CodeLang::language` maps the name written after the opening fence
//! (```` ```bash ````) to a `Language`. Each alias here names a highlighter
//! that exists in the crate, so the mapping must not fall back to plain text.
//!
//! Native only, to match the other test files of this crate.
#![cfg(not(target_arch = "wasm32"))]

use iron_text::syntax::Language;
use iron_text::CodeLang;

#[test]
fn fence_names_pick_the_built_in_highlighter() {
    let cases = [
        ("bash", Language::Bash),
        ("sh", Language::Bash),
        ("shell", Language::Bash),
        ("kotlin", Language::Kotlin),
        ("csharp", Language::CSharp),
        ("c++", Language::Cpp),
        ("golang", Language::Go),
    ];
    let mut wrong = Vec::new();
    for (name, expected) in cases {
        let got = CodeLang::new(name).language();
        if got != expected {
            wrong.push(format!("{name}: got {got:?}, expected {expected:?}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "fence names with the wrong highlighter:\n{}",
        wrong.join("\n")
    );
}
