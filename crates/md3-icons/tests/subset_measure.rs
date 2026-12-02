//! Measurement of the Material Symbols subset and of the variation tables.
//! It is not a regression test: it prints the numbers and is ignored by default.
//!
//! Command (prints every number, with the sample names):
//!   cargo test -p md3-icons --features subsetter --test subset_measure -- --ignored --nocapture
#![cfg(all(feature = "subsetter", not(target_arch = "wasm32")))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use std::collections::BTreeSet;

use common::{codepoints, full, sample, STYLES};
use md3_icons::subset::{subset_font, SfntFont};
use md3_icons::MATERIAL_SYMBOLS;

const VARIATION_TABLES: [&[u8; 4]; 7] = [
    b"fvar", b"gvar", b"avar", b"HVAR", b"MVAR", b"STAT", b"cvar",
];

fn be16(d: &[u8], o: usize) -> usize {
    usize::from(u16::from_be_bytes([d[o], d[o + 1]]))
}

fn tag_name(tag: &[u8; 4]) -> String {
    String::from_utf8_lossy(tag).into_owned()
}

/// Offsets of the component glyph ids inside a composite glyph (same walk as
/// `subset.rs`, which keeps its own copy private).
fn component_offsets(glyph: &[u8]) -> Vec<usize> {
    if glyph.is_empty() || i16::from_be_bytes([glyph[0], glyph[1]]) >= 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut p = 10;
    loop {
        let flags = be16(glyph, p);
        out.push(p + 2);
        p += 4;
        p += if flags & 0x0001 != 0 { 4 } else { 2 };
        if flags & 0x0008 != 0 {
            p += 2;
        } else if flags & 0x0040 != 0 {
            p += 4;
        } else if flags & 0x0080 != 0 {
            p += 8;
        }
        if flags & 0x0020 == 0 {
            return out;
        }
    }
}

/// Glyph ids the subset keeps for `cps` (notdef, the mapped glyphs and their
/// composite components).
fn kept_gids(font: &SfntFont, cps: &[char]) -> Vec<u16> {
    let mut keep = BTreeSet::new();
    let mut stack = vec![0_u16];
    for &cp in cps {
        let gid = font.glyph_id(cp).unwrap();
        if gid != 0 {
            stack.push(gid);
        }
    }
    while let Some(gid) = stack.pop() {
        if !keep.insert(gid) {
            continue;
        }
        let glyph = font.glyph_bytes(gid).unwrap();
        for at in component_offsets(glyph) {
            stack.push(be16(glyph, at) as u16);
        }
    }
    keep.into_iter().collect()
}

/// Bytes of the `gvar` glyph variation data of the given glyphs (the per-glyph
/// records only, without the header and the offset array).
fn gvar_glyph_bytes(gvar: &[u8], gids: &[u16]) -> usize {
    let long = be16(gvar, 14) & 1 == 1;
    let offset = |i: usize| -> usize {
        if long {
            u32::from_be_bytes([
                gvar[20 + 4 * i],
                gvar[21 + 4 * i],
                gvar[22 + 4 * i],
                gvar[23 + 4 * i],
            ]) as usize
        } else {
            be16(gvar, 20 + 2 * i) * 2
        }
    };
    gids.iter()
        .map(|&g| {
            let g = usize::from(g);
            offset(g + 1).saturating_sub(offset(g))
        })
        .sum()
}

#[test]
#[ignore = "measurement: cargo test -p md3-icons --features subsetter --test subset_measure -- --ignored --nocapture"]
fn measure_subset_and_variation_bytes() {
    let all_cps: Vec<char> = MATERIAL_SYMBOLS.iter().map(|s| s.codepoint).collect();
    for style in STYLES {
        let data = full(style);
        let font = SfntFont::parse(&data).unwrap();
        println!("\n## {style}: whole font {} bytes", data.len());
        for tag in font.table_tags() {
            println!(
                "  full {} {}",
                tag_name(&tag),
                font.table(&tag).unwrap().len()
            );
        }
        let all = subset_font(&data, &all_cps).unwrap();
        println!(
            "  static whole catalog ({} symbols): {} bytes, {} glyphs",
            all_cps.len(),
            all.font.len(),
            all.glyphs
        );
        for n in [10, 50, 200] {
            let set = sample(n);
            let cps = codepoints(&set);
            let sub = subset_font(&data, &cps).unwrap();
            let sf = SfntFont::parse(&sub.font).unwrap();
            println!(
                "  subset {n}: {} bytes, {} glyphs, {} missing",
                sub.font.len(),
                sub.glyphs,
                sub.missing.len()
            );
            for tag in sf.table_tags() {
                println!(
                    "    sub {} {}",
                    tag_name(&tag),
                    sf.table(&tag).unwrap().len()
                );
            }
            let gids = kept_gids(&font, &cps);
            let gvar = font
                .table(b"gvar")
                .map_or(0, |g| gvar_glyph_bytes(g, &gids));
            println!(
                "    gvar of the {} kept glyphs (ceiling of the pinning, if the variation were kept): {gvar} bytes",
                gids.len()
            );
            let names: Vec<&str> = set.iter().map(|s| s.name).collect();
            println!("    names {n}: {}", names.join(" "));
        }
        let mut var_total = 0;
        for tag in VARIATION_TABLES {
            if let Some(t) = font.table(tag) {
                println!(
                    "  variation {} {} bytes (whole font)",
                    tag_name(tag),
                    t.len()
                );
                var_total += t.len();
            }
        }
        println!("  variation total {var_total} bytes (whole font)");
    }
}
