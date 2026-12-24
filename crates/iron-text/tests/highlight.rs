//! Highlight safety net: every built-in highlighter tokenizes its sample file
//! exactly as recorded in `tests/highlight/expected/`.
//!
//! The recorded output is today's behavior, defects included. A change to a
//! highlighter must update the recording on purpose:
//! `IRON_TEXT_BLESS=1 cargo test -p iron-text --test highlight` rewrites it.
//! The comparison is byte for byte.
//!
//! Native only: the tests read files.
#![cfg(not(target_arch = "wasm32"))]

use iron_text::syntax::{tokenize_all, Language};
use std::fmt::Write as _;
use std::path::PathBuf;

/// Directory `tests/highlight/<sub>` of this crate.
fn dir(sub: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("highlight")
        .join(sub)
}

/// One token per line: `line start..end Kind "text"`. Lines start at 1,
/// offsets are bytes within the line, and the text is the token's slice.
fn render(text: &str, language: &Language) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = String::new();
    for (index, tokens) in tokenize_all(language.highlighter(), text)
        .iter()
        .enumerate()
    {
        let line = lines.get(index).copied().unwrap_or("");
        for token in tokens {
            let piece = line
                .get(token.start..token.end)
                .unwrap_or("<not on a character boundary>");
            let _ = writeln!(
                out,
                "{} {}..{} {:?} {:?}",
                index + 1,
                token.start,
                token.end,
                token.kind,
                piece
            );
        }
    }
    out
}

/// Empty when the bytes are equal; otherwise where they first differ.
fn first_difference(actual: &[u8], recorded: &[u8]) -> String {
    if actual == recorded {
        return String::new();
    }
    let offset = actual
        .iter()
        .zip(recorded.iter())
        .position(|(a, b)| a != b)
        .unwrap_or(actual.len().min(recorded.len()));
    let line = 1 + actual
        .iter()
        .take(offset)
        .filter(|&&byte| byte == b'\n')
        .count();
    format!(
        "first difference at byte {offset} (line {line}): actual {:?}, recorded {:?}",
        actual.get(offset),
        recorded.get(offset)
    )
}

fn check(language: Language, sample: &str) {
    let sample_path = dir("samples").join(sample);
    let expected_path = dir("expected").join(format!("{sample}.txt"));

    let text = std::fs::read_to_string(&sample_path).unwrap_or_default();
    assert!(
        !text.is_empty(),
        "missing or empty sample {}",
        sample_path.display()
    );
    let lines = text.lines().count();
    assert!(
        (30..=60).contains(&lines),
        "{sample} has {lines} lines; samples must have 30 to 60"
    );

    let actual = render(&text, &language);
    if std::env::var("IRON_TEXT_BLESS").is_ok_and(|value| value == "1") {
        let written = std::fs::write(&expected_path, actual.as_bytes()).is_ok();
        assert!(written, "could not write {}", expected_path.display());
    }

    let recorded = std::fs::read(&expected_path).unwrap_or_default();
    assert!(
        !recorded.is_empty(),
        "no recording at {}; run with IRON_TEXT_BLESS=1 to create it",
        expected_path.display()
    );
    let detail = first_difference(actual.as_bytes(), &recorded);
    assert!(
        detail.is_empty(),
        "{sample}: highlight output differs from {}: {detail}",
        expected_path.display()
    );
}

macro_rules! sample_test {
    ($name:ident, $language:expr, $sample:literal) => {
        #[test]
        fn $name() {
            check($language, $sample);
        }
    };
}

sample_test!(
    rust_sample_highlights_as_recorded,
    Language::Rust,
    "rust.rs"
);
sample_test!(
    json_sample_highlights_as_recorded,
    Language::Json,
    "json.json"
);
sample_test!(
    toml_sample_highlights_as_recorded,
    Language::Toml,
    "toml.toml"
);
sample_test!(
    markdown_sample_highlights_as_recorded,
    Language::Markdown,
    "markdown.md"
);
sample_test!(
    javascript_sample_highlights_as_recorded,
    Language::JavaScript,
    "javascript.js"
);
sample_test!(
    typescript_sample_highlights_as_recorded,
    Language::TypeScript,
    "typescript.ts"
);
sample_test!(
    python_sample_highlights_as_recorded,
    Language::Python,
    "python.py"
);
sample_test!(sql_sample_highlights_as_recorded, Language::Sql, "sql.sql");
sample_test!(
    html_sample_highlights_as_recorded,
    Language::Html,
    "html.html"
);
sample_test!(css_sample_highlights_as_recorded, Language::Css, "css.css");
sample_test!(c_sample_highlights_as_recorded, Language::C, "c.c");
sample_test!(cpp_sample_highlights_as_recorded, Language::Cpp, "cpp.cpp");
sample_test!(
    csharp_sample_highlights_as_recorded,
    Language::CSharp,
    "csharp.cs"
);
sample_test!(
    java_sample_highlights_as_recorded,
    Language::Java,
    "java.java"
);
sample_test!(go_sample_highlights_as_recorded, Language::Go, "go.go");
sample_test!(
    kotlin_sample_highlights_as_recorded,
    Language::Kotlin,
    "kotlin.kt"
);
sample_test!(
    swift_sample_highlights_as_recorded,
    Language::Swift,
    "swift.swift"
);
sample_test!(php_sample_highlights_as_recorded, Language::Php, "php.php");
sample_test!(
    bash_sample_highlights_as_recorded,
    Language::Bash,
    "bash.sh"
);
sample_test!(
    yaml_sample_highlights_as_recorded,
    Language::Yaml,
    "yaml.yaml"
);
