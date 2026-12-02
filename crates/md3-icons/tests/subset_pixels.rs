//! Pixel test: the TrueType subset rasterizes the same coverage map as
//! the full font, byte by byte, at the sizes the engine uses and with the
//! default axis values (no variation coordinates, as `GlyphAtlas` does).
//!
//! Command:
//!   cargo test -p md3-icons --features subsetter --test subset_pixels
#![cfg(all(feature = "subsetter", not(target_arch = "wasm32")))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use common::{codepoints, full, sample, STYLES};
use md3_icons::subset::subset_font;
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Format;
use swash::FontRef;

/// Pixel sizes: the usual icon sizes, a 2x DPI case and fractional sizes
/// (the engine rasterizes `size * raster_scale`, see `text_pipeline.rs`).
const SIZES: [f32; 8] = [16.0, 17.5, 18.0, 20.0, 24.0, 30.0, 40.0, 48.0];

/// Placement and coverage bytes of one glyph, as `GlyphAtlas` rasterizes it:
/// hinting on, outline source, alpha format, default instance.
fn coverage(
    ctx: &mut ScaleContext,
    font: FontRef<'_>,
    gid: u16,
    px: f32,
) -> Option<(Vec<i64>, Vec<u8>)> {
    let mut scaler = ctx.builder(font).size(px).hint(true).build();
    let image = Render::new(&[Source::Outline])
        .format(Format::Alpha)
        .render(&mut scaler, gid)?;
    let p = image.placement;
    let placement = vec![
        i64::from(p.left),
        i64::from(p.top),
        i64::from(p.width),
        i64::from(p.height),
    ];
    Some((placement, image.data))
}

#[test]
fn subset_coverage_matches_full_font_byte_for_byte() {
    let mut ctx = ScaleContext::new();
    let mut compared = 0_usize;
    let mut drawn = 0_usize;
    let mut mismatches = Vec::new();
    for style in STYLES {
        let data = full(style);
        let full_font = FontRef::from_index(&data, 0).unwrap();
        for n in [10, 50, 200] {
            let set = sample(n);
            let cps = codepoints(&set);
            let sub = subset_font(&data, &cps).unwrap();
            assert!(sub.missing.is_empty(), "{style} {n}: no map");
            let sub_font = FontRef::from_index(&sub.font, 0).unwrap();
            for symbol in &set {
                let gid_full = full_font.charmap().map(symbol.codepoint);
                let gid_sub = sub_font.charmap().map(symbol.codepoint);
                assert_ne!(
                    gid_sub, 0,
                    "{style} {}: no glyph in the subset",
                    symbol.name
                );
                for px in SIZES {
                    let a = coverage(&mut ctx, full_font, gid_full, px);
                    let b = coverage(&mut ctx, sub_font, gid_sub, px);
                    compared += 1;
                    if a.as_ref().is_some_and(|(_, px)| px.iter().any(|v| *v != 0)) {
                        drawn += 1;
                    }
                    if a.is_none() || a != b {
                        mismatches.push(format!("{style} n={n} {} {px}px", symbol.name));
                    }
                }
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of {compared} comparisons differ; first ones: {:?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(10)]
    );
    assert_eq!(compared, STYLES.len() * (10 + 50 + 200) * SIZES.len());
    // Every compared glyph actually drew coverage (the comparison is not
    // empty-equals-empty).
    assert_eq!(drawn, compared, "glyphs with no pixel drawn");
}

#[test]
fn comparison_detects_a_different_glyph() {
    // Control: the comparison must fail for two different symbols, or the
    // equality above proves nothing.
    let style = STYLES[0];
    let data = full(style);
    let full_font = FontRef::from_index(&data, 0).unwrap();
    let home = md3_icons::find_symbol("home").unwrap().codepoint;
    let add = md3_icons::find_symbol("add").unwrap().codepoint;
    let cps = [home, add];
    let sub = subset_font(&data, &cps).unwrap();
    let sub_font = FontRef::from_index(&sub.font, 0).unwrap();
    let mut ctx = ScaleContext::new();
    let a = coverage(&mut ctx, full_font, full_font.charmap().map(home), 24.0);
    let b = coverage(&mut ctx, sub_font, sub_font.charmap().map(add), 24.0);
    assert_ne!(a, b);
    let same = coverage(&mut ctx, sub_font, sub_font.charmap().map(home), 24.0);
    assert_eq!(a, same);
}
