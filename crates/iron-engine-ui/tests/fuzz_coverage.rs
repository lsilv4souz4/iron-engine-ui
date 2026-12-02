//! E8 (global evaluation, S3): every parser of outside input has a
//! cargo-fuzz target (`fuzz/Cargo.toml`) and seeds kept in the repository
//! (`fuzz/seeds/<target>/`, copied to the ignored `fuzz/corpus/` before a
//! run). The fuzz package needs nightly, so the seeds also go through the
//! same entry points here, in every `cargo test`: the E1 archives that
//! declare gigabytes are among them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::fs;
use std::path::{Path, PathBuf};

/// (target, a name its file must call): one row per parser of outside input.
const TARGETS: &[(&str, &str)] = &[
    ("jpeg_decode", "decode_jpeg"),
    ("webp_decode", "decode_webp"),
    ("svg_parse", "parse_svg_bytes"),
    ("layout_tree", "LayoutTree"),
    ("png_decode", "decode_png"),
    ("zlib_inflate", "zlib_decompress"),
    ("zip_entries", "stored_entries_with"),
    ("font_load", "with_font_config"),
    ("html_import", "from_html"),
    ("markdown", "from_markdown"),
    ("json_parse", "Json::parse"),
    ("toml_parse", "toml::parse"),
];

/// Targets whose seeds live elsewhere (the layout fuzzer builds its trees
/// from raw bytes; JPEG, WebP and SVG use the decoders' own fixtures).
const SEEDS_ELSEWHERE: &[&str] = &["layout_tree", "jpeg_decode", "webp_decode", "svg_parse"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn seeds(target: &str) -> Vec<Vec<u8>> {
    let dir = root().join("fuzz").join("seeds").join(target);
    let mut files: Vec<_> = fs::read_dir(&dir)
        .map(|d| d.filter_map(Result::ok).map(|e| e.path()).collect())
        .unwrap_or_default();
    files.sort();
    files.iter().filter_map(|f| fs::read(f).ok()).collect()
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads files; wasm32 has no file system"
)]
fn every_parser_has_a_fuzz_target_and_seeds() {
    let manifest = fs::read_to_string(root().join("fuzz").join("Cargo.toml")).unwrap();
    let mut missing = Vec::new();
    for (target, entry) in TARGETS {
        if !manifest.contains(&format!("name = \"{target}\"")) {
            missing.push(format!("{target}: no [[bin]] in fuzz/Cargo.toml"));
        }
        let file = root()
            .join("fuzz")
            .join("fuzz_targets")
            .join(format!("{target}.rs"));
        match fs::read_to_string(&file) {
            Ok(code) if code.contains(entry) => {}
            Ok(_) => missing.push(format!("{target}: does not call {entry}")),
            Err(_) => missing.push(format!("{target}: no fuzz_targets/{target}.rs")),
        }
        if !SEEDS_ELSEWHERE.contains(target) && seeds(target).is_empty() {
            missing.push(format!("{target}: no seeds in fuzz/seeds/{target}"));
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads files; wasm32 has no file system"
)]
fn the_seeds_go_through_the_parsers() {
    use iron_engine_ui::archive::{stored_entries_with, zlib_decompress, ZipLimits};
    #[cfg(feature = "image-png")]
    use iron_engine_ui::image::{decode_png, DecodeLimits};
    use iron_engine_ui::widgets::{markdown_to_html, RichText};
    #[cfg(feature = "image-png")]
    for data in seeds("png_decode") {
        let _ = decode_png(&data, &DecodeLimits::default());
    }
    for data in seeds("zlib_inflate") {
        let _ = zlib_decompress(&data, 1 << 20);
    }
    let limits = ZipLimits {
        max_entries: 64,
        max_total: 1 << 20,
    };
    let zips: Vec<_> = seeds("zip_entries")
        .iter()
        .map(|d| stored_entries_with(d, limits).map(|e| e.len()))
        .collect();
    // The E1 archive is refused; the valid one has its two entries.
    assert!(zips.contains(&None) && zips.contains(&Some(2)), "{zips:?}");
    for data in seeds("html_import") {
        let rich = RichText::from_html(&String::from_utf8_lossy(&data));
        let _ = rich.to_html();
    }
    for data in seeds("markdown") {
        let text = String::from_utf8_lossy(&data);
        let _ = RichText::from_markdown(&text).to_html();
        let _ = markdown_to_html(&text);
    }
    #[cfg(feature = "declarative")]
    {
        use iron_engine_ui::declarative::{json::Json, toml};
        for data in seeds("json_parse") {
            if let Ok(value) = Json::parse(&String::from_utf8_lossy(&data)) {
                assert_eq!(Json::parse(&value.to_text()).ok(), Some(value));
            }
        }
        for data in seeds("toml_parse") {
            let _ = toml::parse(&String::from_utf8_lossy(&data));
        }
    }
}
