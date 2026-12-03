//! Round trip of the TrueType subsetter against the full Material Symbols fonts.
#![cfg(feature = "subsetter")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use md3_icons::find_symbol;
use md3_icons::subset::{subset_font, SfntFont};

const NAMES: &[&str] = &[
    "home",
    "add",
    "close",
    "settings",
    "search",
    "play_arrow",
    "pause",
    "movie_edit",
    "video_library",
    "music_note",
    "delete",
    "content_cut",
    "undo",
    "redo",
    "zoom_in",
];

fn full(style: &str) -> Vec<u8> {
    let path = format!(
        "{}/../md3-icons-{}/assets/{style}.ttf",
        env!("CARGO_MANIFEST_DIR"),
        style.to_lowercase()
    );
    std::fs::read(path).unwrap()
}

#[test]
fn subset_keeps_identical_outlines_and_metrics() {
    for style in ["Outlined", "Rounded", "Sharp"] {
        let data = full(style);
        let cps: Vec<char> = NAMES
            .iter()
            .map(|n| find_symbol(n).unwrap().codepoint)
            .collect();
        let sub = subset_font(&data, &cps).unwrap();
        assert!(sub.missing.is_empty());
        assert!(
            sub.font.len() < 200_000,
            "{style}: {} bytes",
            sub.font.len()
        );
        let a = SfntFont::parse(&data).unwrap();
        let b = SfntFont::parse(&sub.font).unwrap();
        assert_eq!(usize::from(b.num_glyphs()), sub.glyphs);
        for cp in &cps {
            let (ga, gb) = (a.glyph_id(*cp).unwrap(), b.glyph_id(*cp).unwrap());
            assert_ne!(gb, 0);
            let (oa, ob) = (a.glyph_bytes(ga).unwrap(), b.glyph_bytes(gb).unwrap());
            assert_eq!(oa, &ob[..oa.len()]);
            assert!(ob[oa.len()..].iter().all(|z| *z == 0) && ob.len() - oa.len() < 4);
            assert_eq!(a.h_metrics(ga).unwrap(), b.h_metrics(gb).unwrap());
        }
        // Not requested → not mapped.
        let other = find_symbol("zoom_out").unwrap().codepoint;
        assert_eq!(b.glyph_id(other).unwrap(), 0);
        // License notices in `name` are kept; variations and GSUB are gone.
        assert_eq!(a.table(b"name"), b.table(b"name"));
        for tag in [b"gvar", b"fvar", b"GSUB"] {
            assert!(b.table(tag).is_none());
        }
        // Whole-file checksum must be 0xB1B0AFBA.
        let sum = sub.font.chunks(4).fold(0_u32, |s, c| {
            let mut w = [0; 4];
            w[..c.len()].copy_from_slice(c);
            s.wrapping_add(u32::from_be_bytes(w))
        });
        assert_eq!(sum, 0xB1B0_AFBA);
    }
}

#[test]
fn unknown_codepoints_are_reported() {
    let data = full("Outlined");
    let emoji = '\u{1F600}';
    let sub = subset_font(&data, &[emoji, find_symbol("home").unwrap().codepoint]).unwrap();
    assert_eq!(sub.missing, vec![emoji]);
    assert_eq!(sub.glyphs, 2);
}

#[test]
fn whole_catalog_subset_maps_every_symbol() {
    // The whole catalog at once: exercises the large cmap (format 4 has a
    // 16-bit length limit) and the full renumbering.
    let data = full("Outlined");
    let cps: Vec<char> = md3_icons::MATERIAL_SYMBOLS
        .iter()
        .map(|s| s.codepoint)
        .collect();
    let sub = subset_font(&data, &cps).unwrap();
    assert!(sub.missing.is_empty());
    let a = SfntFont::parse(&data).unwrap();
    let b = SfntFont::parse(&sub.font).unwrap();
    for cp in &cps {
        let (ga, gb) = (a.glyph_id(*cp).unwrap(), b.glyph_id(*cp).unwrap());
        assert_ne!(gb, 0, "{cp:?}");
        let (oa, ob) = (a.glyph_bytes(ga).unwrap(), b.glyph_bytes(gb).unwrap());
        assert_eq!(oa.len().div_ceil(4), ob.len().div_ceil(4), "{cp:?}");
        assert_eq!(a.h_metrics(ga).unwrap(), b.h_metrics(gb).unwrap());
    }
}

#[test]
fn rejects_non_truetype() {
    assert!(subset_font(b"OTTO\0\0\0\0", &[]).is_err());
    assert!(subset_font(b"xx", &[]).is_err());
}

#[test]
fn every_catalog_codepoint_is_in_the_cmap_of_all_three_fonts() {
    for style in ["Outlined", "Rounded", "Sharp"] {
        let data = full(style);
        let font = SfntFont::parse(&data).unwrap();
        let missing: Vec<&str> = md3_icons::MATERIAL_SYMBOLS
            .iter()
            .filter(|s| font.glyph_id(s.codepoint).map_or(true, |gid| gid == 0))
            .map(|s| s.name)
            .collect();
        assert!(missing.is_empty(), "{style}: not in cmap: {missing:?}");
    }
}
