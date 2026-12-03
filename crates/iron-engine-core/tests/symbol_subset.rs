//! Icons-1: a Material Symbols subset made by `md3_icons::subset` renders
//! through the atlas exactly like the full font, and a symbol missing from
//! the registered subset falls back to the full font with a diagnostic.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::text::{CachedGlyph, GlyphAtlas};
use md3_icons::{find_symbol, MaterialSymbolStyle};

const NAMES: &[&str] = &[
    "home",
    "add",
    "close",
    "settings",
    "play_arrow",
    "movie_edit",
];

fn bitmap(atlas: &GlyphAtlas, g: &CachedGlyph) -> (i32, i32, Vec<u8>) {
    let x0 = (g.uv_bounds[0] * atlas.width as f32).round() as usize;
    let y0 = (g.uv_bounds[1] * atlas.height as f32).round() as usize;
    let (w, h) = (g.width as usize, g.height as usize);
    let mut out = Vec::with_capacity(w * h);
    for row in 0..h {
        let start = (y0 + row) * atlas.width as usize + x0;
        out.extend_from_slice(&atlas.pixels[start..start + w]);
    }
    (g.left as i32, g.top as i32, out)
}

#[test]
fn subset_renders_like_full_font_and_missing_symbols_fall_back() {
    let style = MaterialSymbolStyle::Outlined;
    let full = style.builtin_font_data();
    assert!(
        full.len() > 1_000_000,
        "dev-dependency enables symbols-outlined"
    );
    let mut reference = GlyphAtlas::new(1024);
    let mut expected = Vec::new();
    for name in NAMES {
        let cp = find_symbol(name).unwrap().codepoint;
        for px in [18_u32, 24, 40] {
            let g = reference.get_or_rasterize_symbol(cp, style, px).unwrap();
            expected.push(((name, px), bitmap(&reference, &g)));
        }
    }

    // The fallback expectation is rendered now and the reference atlas is
    // dropped: a live atlas holding the full font makes `register_font`
    // answer `AlreadyInUse` (E57.6).
    let search = find_symbol("search").unwrap().codepoint;
    let from_full = reference
        .get_or_rasterize_symbol(search, style, 24)
        .unwrap();
    let from_full_bitmap = bitmap(&reference, &from_full);
    drop(reference);

    let cps: Vec<char> = NAMES
        .iter()
        .map(|n| find_symbol(n).unwrap().codepoint)
        .collect();
    let subset = md3_icons::subset::subset_font(full, &cps).unwrap();
    assert!(subset.font.len() < 100_000);
    let leaked: &'static [u8] = Box::leak(subset.font.into_boxed_slice());
    style.register_font(leaked).unwrap();
    assert_eq!(style.font_data().len(), leaked.len());

    let mut atlas = GlyphAtlas::new(1024);
    let mut i = 0;
    for name in NAMES {
        let cp = find_symbol(name).unwrap().codepoint;
        for px in [18_u32, 24, 40] {
            let g = atlas.get_or_rasterize_symbol(cp, style, px).unwrap();
            assert_eq!(bitmap(&atlas, &g), expected[i].1, "{name} {px}px");
            i += 1;
        }
    }
    assert!(atlas.missing_symbols().is_empty());

    // Not in the subset: drawn from the embedded full font, reported once.
    let fallback = atlas.get_or_rasterize_symbol(search, style, 24).unwrap();
    assert_eq!(bitmap(&atlas, &fallback), from_full_bitmap);
    assert_eq!(atlas.missing_symbols(), vec![(style, search)]);
}
