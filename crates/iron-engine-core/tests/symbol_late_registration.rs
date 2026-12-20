//! E57.6: registering a symbol font after the atlas already used the style.
//! The late registration must not be ignored in silence: it either takes
//! effect for the running atlas or `register_font` says why it cannot.
//! One test per file: the registration is once per process.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::text::GlyphAtlas;
use md3_icons::{find_symbol, MaterialSymbolStyle};

#[test]
fn late_registration_is_not_ignored_in_silence() {
    let style = MaterialSymbolStyle::Outlined;
    let full = style.builtin_font_data();
    assert!(
        full.len() > 1_000_000,
        "dev-dependency enables symbols-outlined"
    );
    let home = find_symbol("home").unwrap().codepoint;
    let add = find_symbol("add").unwrap().codepoint;

    // First use of the style: the atlas caches the embedded full font.
    let mut early = GlyphAtlas::new(1024);
    early.get_or_rasterize_symbol(home, style, 24).unwrap();

    // The fill axis changes the drawing, and each value is a raster of its own.
    let mut ink = [0.0, 1.0].map(|fill| {
        let axes = iron_engine_core::text::opentype::FontVariations::new().set(b"FILL", fill);
        let glyph = early
            .get_or_rasterize_symbol_with(home, style, axes, 48.0)
            .unwrap();
        let (w, h) = (early.width as f32, early.height as f32);
        let [u0, v0, ..] = glyph.uv_bounds;
        let (x0, y0) = ((u0 * w).round() as usize, (v0 * h).round() as usize);
        (0..glyph.height as usize)
            .flat_map(|y| (0..glyph.width as usize).map(move |x| (x, y)))
            .map(|(x, y)| u64::from(early.pixels[(y0 + y) * early.width as usize + x0 + x]))
            .sum::<u64>()
    });
    ink[0] += ink[0] / 4;
    assert!(ink[1] > ink[0], "the filled symbol has more ink: {ink:?}");

    // A subset without `home`, registered late.
    let subset = md3_icons::subset::subset_font(full, &[add]).unwrap();
    let leaked: &'static [u8] = Box::leak(subset.font.into_boxed_slice());
    let result = style.register_font(leaked);

    // A new atlas must see the outcome: with the subset in force, `home`
    // is missing from it.
    let mut fresh = GlyphAtlas::new(1024);
    fresh.get_or_rasterize_symbol(home, style, 24).unwrap();
    let fresh_uses_subset = !fresh.missing_symbols().is_empty();

    // The running atlas used `home` before and after; after the late call it
    // must either follow the subset or the call must have said no.
    let early_follows_subset = {
        // `home` at a new size forces a fresh rasterization in `early`.
        early.get_or_rasterize_symbol(home, style, 40).unwrap();
        !early.missing_symbols().is_empty()
    };

    if let Err(error) = result {
        assert_eq!(error, md3_icons::RegisterFontError::AlreadyInUse);
        return;
    }
    assert!(
        fresh_uses_subset && early_follows_subset,
        "register_font returned Ok but the running atlas kept the old font \
         (fresh atlas uses subset: {fresh_uses_subset}, running atlas follows: {early_follows_subset})"
    );
}
