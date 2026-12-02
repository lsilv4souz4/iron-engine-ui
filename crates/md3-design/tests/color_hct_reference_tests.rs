//! HCT/CAM16 regression tests with reference values from
//! `material-color-utilities` (Google). Before this fix, the chroma of
//! `#6750A4` was computed as ~1685 and every palette came out gray.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use md3_design::color::{Argb, ContrastLevel, DynamicScheme, Hct, TonalPalette};

fn approx(actual: f64, expected: f64, tol: f64) -> bool {
    (actual - expected).abs() <= tol
}

// The tolerances below are what the code achieves, not round numbers
// with slack. Measured colors (`from_argb`) are held to 0.001; a color that
// went through the solver is held to the error of rounding to 8-bit sRGB.

#[test]
fn hct_matches_reference_for_md3_baseline_purple() {
    let h = Hct::from_argb(Argb::from_rgb(0x67, 0x50, 0xA4));
    assert!(approx(h.hue(), 298.981, 0.001), "hue = {}", h.hue());
    assert!(approx(h.chroma(), 47.857, 0.001), "chroma = {}", h.chroma());
    assert!(approx(h.tone(), 40.083, 0.001), "tone = {}", h.tone());
}

#[test]
fn hct_matches_reference_for_primaries() {
    for (rgb, hue, chroma, tone) in [
        ((255, 0, 0), 27.408, 113.358, 53.233),
        ((0, 255, 0), 142.140, 108.410, 87.737),
        ((0, 0, 255), 282.788, 87.231, 32.303),
    ] {
        let h = Hct::from_argb(Argb::from_rgb(rgb.0, rgb.1, rgb.2));
        assert!(approx(h.hue(), hue, 0.001), "{rgb:?} hue = {}", h.hue());
        assert!(
            approx(h.chroma(), chroma, 0.001),
            "{rgb:?} chroma = {}",
            h.chroma()
        );
        assert!(approx(h.tone(), tone, 0.001), "{rgb:?} tone = {}", h.tone());
    }
    let white = Hct::from_argb(Argb::WHITE);
    assert!(
        approx(white.hue(), 209.492, 0.001),
        "white hue = {}",
        white.hue()
    );
    assert!(
        approx(white.chroma(), 2.869, 0.001),
        "white chroma = {}",
        white.chroma()
    );
    assert_eq!(white.tone(), 100.0);
    let black = Hct::from_argb(Argb::BLACK);
    assert_eq!((black.hue(), black.chroma(), black.tone()), (0.0, 0.0, 0.0));
}

#[test]
fn hct_roundtrip_preserves_hue_chroma_tone() {
    for &(h, c, t, hex) in &[
        (282.8, 48.0, 40.0, "#5056A9"),
        (27.0, 60.0, 50.0, "#C85041"),
        (140.0, 30.0, 80.0, "#AED09C"),
        (210.0, 20.0, 20.0, "#12353A"),
    ] {
        let built = Hct::from_hct(h, c, t);
        assert_eq!(built.argb().to_hex(), hex, "{h} {c} {t}");
        let back = Hct::from_argb(built.argb());
        assert_eq!(back, built);
        assert!(approx(back.tone(), t, 0.1), "tone {t} -> {}", back.tone());
        // A dark, low-chroma color has few sRGB steps around it: 0.81 degrees.
        assert!(approx(back.hue(), h, 0.85), "hue {h} -> {}", back.hue());
        assert!(
            approx(back.chroma(), c, 0.25),
            "chroma {c} -> {}",
            back.chroma()
        );
    }
}

#[test]
fn out_of_gamut_chroma_is_clamped_not_grayed() {
    // Chroma 200 does not exist in sRGB; the solver reduces it to the most
    // the display has at that hue and tone - never to gray.
    let c = Hct::from_hct(282.8, 200.0, 50.0);
    assert_eq!(c.argb().to_hex(), "#5A64FF");
    let back = Hct::from_argb(c.argb());
    assert!(
        approx(back.chroma(), 73.236, 0.001),
        "chroma = {}",
        back.chroma()
    );
    assert!(approx(back.hue(), 282.8, 0.02), "hue = {}", back.hue());
    assert!(approx(back.tone(), 50.0, 0.11), "tone = {}", back.tone());
}

#[test]
fn tonal_palette_is_chromatic() {
    let pal = TonalPalette::from_hue_and_chroma(282.8, 48.0);
    let t40 = Hct::from_argb(pal.tone(40.0));
    assert!(
        approx(t40.chroma(), 48.0, 0.05),
        "T40 chroma = {}",
        t40.chroma()
    );
    assert!(approx(t40.hue(), 282.8, 0.02), "T40 hue = {}", t40.hue());
    assert!(approx(t40.tone(), 40.0, 0.05), "T40 tone = {}", t40.tone());
}

#[test]
fn dynamic_scheme_primary_is_not_gray() {
    let s = DynamicScheme::from_seed_color(
        Argb::from_rgb(0x67, 0x50, 0xA4),
        false,
        ContrastLevel::Standard,
    );
    // Tonal Spot: the seed's hue, chroma 36, tone 40.
    assert_eq!(s.primary.to_hex(), "#65558F");
    let p = Hct::from_argb(s.primary);
    assert!(
        approx(p.chroma(), 36.0, 0.2),
        "primary chroma = {}",
        p.chroma()
    );
    assert!(approx(p.hue(), 298.981, 0.3), "primary hue = {}", p.hue());
    assert!(approx(p.tone(), 40.0, 0.01), "primary tone = {}", p.tone());
}
