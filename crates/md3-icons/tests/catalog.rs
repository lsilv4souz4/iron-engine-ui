// Test code: an out-of-range index fails the test, it is not a user-facing crash.
//! Tests for the Material Symbols catalog.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;
use md3_icons::{find_symbol, MaterialSymbolStyle, MATERIAL_SYMBOLS};
#[test]
fn official_catalog_is_sorted_complete_and_uses_embedded_fonts() {
    assert_eq!(MATERIAL_SYMBOLS.len(), 4301);
    assert!(MATERIAL_SYMBOLS.windows(2).all(|w| w[0].name < w[1].name));
    assert!(find_symbol("home").is_some());
    assert!(find_symbol("missing-icon-xyz").is_none());
    for style in [
        MaterialSymbolStyle::Outlined,
        MaterialSymbolStyle::Rounded,
        MaterialSymbolStyle::Sharp,
    ] {
        if !style.is_available() {
            assert!(style.try_font_data().is_none());
            continue;
        }
        assert!(style.font_data().len() > 1_000_000);
        assert_eq!(&style.font_data()[0..4], &[0, 1, 0, 0]);
    }
}

/// Number of entries in a `.codepoints` map, read at test time so a catalog
/// update does not need a number edited in the tests.
#[cfg(not(target_arch = "wasm32"))]
fn codepoint_map(style: &str) -> Vec<(String, char)> {
    let path = format!(
        "{}/assets/material-symbols/{style}.codepoints",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let (name, hex) = line.split_once(' ')?;
            let cp = char::from_u32(u32::from_str_radix(hex.trim(), 16).ok()?)?;
            Some((name.to_string(), cp))
        })
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn catalog_size_and_entries_come_from_the_codepoints_maps() {
    let outlined = codepoint_map("Outlined");
    assert!(
        !outlined.is_empty(),
        "Outlined.codepoints unreadable or empty"
    );
    assert_eq!(MATERIAL_SYMBOLS.len(), outlined.len());
    for style in ["Rounded", "Sharp"] {
        assert_eq!(codepoint_map(style).len(), outlined.len(), "{style}");
    }
    for (name, cp) in &outlined {
        assert_eq!(find_symbol(name).map(|s| s.codepoint), Some(*cp), "{name}");
    }
}

#[test]
fn every_engine_symbol_exists_in_the_catalog() {
    let missing: Vec<&str> = md3_icons::ENGINE_SYMBOLS
        .iter()
        .copied()
        .filter(|name| find_symbol(name).is_none())
        .collect();
    assert!(
        missing.is_empty(),
        "ENGINE_SYMBOLS not in catalog: {missing:?}"
    );
}
