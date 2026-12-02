//! Scheme variants, contrast levels and color math fixes.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;
// Test code: an out-of-range index fails the test, it is not a user-facing crash.
use md3_design::color::hct::Hct;
use md3_design::color::scheme::{ContrastLevel, DynamicScheme, Variant};
use md3_design::color::srgb::Argb;
use md3_design::color::viewing_conditions::ViewingConditions;

const SEED: Argb = Argb(0xFF6750A4);

fn ratio(a: Argb, b: Argb) -> f64 {
    md3_design::color::contrast_ratio(a, b).unwrap_or(0.0)
}

/// light on-container roles use tone 30 at standard contrast.
#[test]
fn light_on_container_roles_use_tone_30() {
    let s = DynamicScheme::from_seed_color(SEED, false, ContrastLevel::Standard);
    let tone = Hct::from_argb(s.on_primary_container).tone();
    assert!((tone - 30.0).abs() < 1.5, "tone {tone}");
    let tone = Hct::from_argb(s.on_error_container).tone();
    assert!((tone - 30.0).abs() < 1.5, "tone {tone}");
}

/// raising the contrast level raises the contrast of every text pair.
#[test]
fn contrast_level_applies_to_all_text_pairs() {
    for dark in [false, true] {
        let pairs = |s: &DynamicScheme| {
            [
                ratio(s.primary_container, s.on_primary_container),
                ratio(s.secondary_container, s.on_secondary_container),
                ratio(s.tertiary_container, s.on_tertiary_container),
                ratio(s.error_container, s.on_error_container),
                ratio(s.error, s.on_error),
                ratio(s.surface, s.on_surface_variant),
                ratio(s.surface, s.outline),
            ]
        };
        let low = pairs(&DynamicScheme::from_seed_color(
            SEED,
            dark,
            ContrastLevel::Reduced,
        ));
        let std = pairs(&DynamicScheme::from_seed_color(
            SEED,
            dark,
            ContrastLevel::Standard,
        ));
        let high = pairs(&DynamicScheme::from_seed_color(
            SEED,
            dark,
            ContrastLevel::High,
        ));
        for i in 0..std.len() {
            assert!(
                low[i] <= std[i] + 1e-6,
                "dark={dark} pair {i}: {} > {}",
                low[i],
                std[i]
            );
            assert!(
                high[i] + 1e-6 >= std[i],
                "dark={dark} pair {i}: {} < {}",
                high[i],
                std[i]
            );
        }
        // High contrast meets WCAG AA for body text on the container pairs.
        for value in &high[..5] {
            assert!(*value >= 4.5, "dark={dark}: {value}");
        }
    }
}

/// variants change the palettes, not only a label.
#[test]
fn variants_produce_distinct_palettes() {
    let mono =
        DynamicScheme::from_seed_variant(SEED, Variant::Monochrome, false, ContrastLevel::Standard);
    // Exact sRGB grays. CAM16 with incomplete adaptation reports a small
    // chroma (about 1.5 to 3) even for R = G = B, so test the channels.
    for color in [mono.primary, mono.secondary, mono.tertiary, mono.surface] {
        assert!(
            color.r() == color.g() && color.g() == color.b(),
            "{:08X}",
            color.0
        );
    }
    let tonal = DynamicScheme::from_seed_color(SEED, false, ContrastLevel::Standard);
    let vibrant =
        DynamicScheme::from_seed_variant(SEED, Variant::Vibrant, false, ContrastLevel::Standard);
    let expressive =
        DynamicScheme::from_seed_variant(SEED, Variant::Expressive, false, ContrastLevel::Standard);
    assert_eq!(tonal.variant, Variant::TonalSpot);
    assert!(Hct::from_argb(vibrant.primary).chroma() > Hct::from_argb(tonal.primary).chroma());
    assert_ne!(expressive.primary, tonal.primary);
    // Rotated hues are normalized.
    assert!((0.0..360.0).contains(&tonal.tertiary_palette.hue()));
    assert_eq!(tonal.surface_tint, tonal.primary);
    assert_eq!(tonal.background, tonal.surface);
    assert_eq!(tonal.on_background, tonal.on_surface);
}

/// the L* to Y conversion is continuous at L* = 8.
#[test]
fn viewing_conditions_are_continuous_across_the_dark_branch() {
    let white = [95.047, 100.0, 108.883];
    let below = ViewingConditions::create(&white, 11.72, 7.999, 2.0, false);
    let above = ViewingConditions::create(&white, 11.72, 8.001, 2.0, false);
    assert!(
        (below.n - above.n).abs() / above.n < 1e-3,
        "{} vs {}",
        below.n,
        above.n
    );
}

/// two Hct of the same color compare equal.
#[test]
fn hct_from_hct_reports_measured_values() {
    let requested = Hct::from_hct(281.0, 120.0, 40.0);
    assert_eq!(requested, Hct::from_argb(requested.argb()));
}

/// only hexadecimal digits are accepted.
#[test]
fn from_hex_rejects_signs_and_non_hex() {
    assert_eq!(Argb::from_hex("#6750A4"), Some(SEED));
    assert_eq!(Argb::from_hex("+750A4"), None);
    assert_eq!(Argb::from_hex("-750A4"), None);
    assert_eq!(Argb::from_hex("67 0A4"), None);
}

/// the seed is the real average of the winning bucket.
#[test]
fn seed_extraction_returns_bucket_average() {
    let a = Argb::from_rgb(0x65, 0x41, 0xC3).0;
    let b = Argb::from_rgb(0x67, 0x43, 0xC5).0;
    let pixels = [a, b].repeat(500);
    let seed = md3_design::color::quantizer::extract_seed_color(&pixels);
    assert_eq!(seed, Argb::from_rgb(0x66, 0x42, 0xC4));
}
