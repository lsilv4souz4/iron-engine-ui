//! Each embedded Material Symbols font is one `static` in the
//! executable.
//!
//! As a literal inside `builtin_font_data`, the bytes were copied into every
//! crate that inlined the function: a `--release` build without LTO carried
//! each font twice (`readme_quickstart` with `symbols-outlined`: 38,030,336
//! bytes before, 27,300,864 after; the font file has 10,729,540). A size
//! test would need two release builds, so this guards the source instead:
//! `include_bytes!` of a font appears only on a `static` item of the style's
//! own package, and never in this crate.
#![cfg(not(target_arch = "wasm32"))]

fn font_includes_outside_statics(source: &str) -> Vec<String> {
    let mut previous = "";
    let mut wrong = Vec::new();
    for line in source.lines() {
        let code = line.trim();
        let is_comment = code.starts_with("//");
        if !is_comment && code.contains("include_bytes!(") && code.contains(".ttf\")") {
            // rustfmt may break `pub static X: &[u8] =` and the macro in two lines.
            let is_static = |l: &str| l.starts_with("static ") || l.starts_with("pub static ");
            if !is_static(code) && !is_static(previous) {
                wrong.push(code.to_owned());
            }
        }
        if !code.is_empty() {
            previous = code;
        }
    }
    wrong
}

fn font_includes(source: &str) -> usize {
    source
        .lines()
        .filter(|l| {
            !l.trim().starts_with("//") && l.contains("include_bytes!(") && l.contains(".ttf\")")
        })
        .count()
}

#[test]
fn the_embedded_fonts_are_statics() {
    for (name, source) in [
        (
            "md3-icons-outlined/src/lib.rs",
            include_str!("../../md3-icons-outlined/src/lib.rs"),
        ),
        (
            "md3-icons-rounded/src/lib.rs",
            include_str!("../../md3-icons-rounded/src/lib.rs"),
        ),
        (
            "md3-icons-sharp/src/lib.rs",
            include_str!("../../md3-icons-sharp/src/lib.rs"),
        ),
    ] {
        let wrong = font_includes_outside_statics(source);
        assert!(wrong.is_empty(), "{name}: {wrong:?}");
        assert_eq!(font_includes(source), 1, "{name}: one static per style");
    }
}

#[test]
fn this_crate_takes_the_fonts_from_the_style_packages() {
    for (name, source) in [
        ("src/symbols.rs", include_str!("../src/symbols.rs")),
        (
            "tools/symbols.template.rs",
            include_str!("../tools/symbols.template.rs"),
        ),
    ] {
        assert_eq!(font_includes(source), 0, "{name}: no font literal here");
        for style in ["outlined", "rounded", "sharp"] {
            assert!(
                source.contains(&format!("use md3_icons_{style}::FONT as ")),
                "{name}: the {style} font comes from md3-icons-{style}"
            );
        }
    }
}

#[test]
fn the_guard_sees_a_literal_inside_a_function() {
    let inside = "fn f() -> &'static [u8] {\n    include_bytes!(\"../assets/Sharp.ttf\")\n}";
    assert_eq!(font_includes_outside_statics(inside).len(), 1);
    let fine = "pub static F: &[u8] =\n    include_bytes!(\"../assets/Sharp.ttf\");";
    assert!(font_includes_outside_statics(fine).is_empty());
}
