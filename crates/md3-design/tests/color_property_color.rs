//! Property tests: HCT round trip, tonal palette monotonicity and contrast ratio.
//! Case count is kept modest so the suite stays fast.
// Property tests: proptest does not build for wasm32.
#![cfg(not(target_arch = "wasm32"))]

use md3_design::color::contrast_ratio;
use md3_design::color::hct::Hct;
use md3_design::color::palette::TonalPalette;
use md3_design::color::srgb::Argb;
use proptest::prelude::*;

fn channels(c: Argb) -> [i32; 3] {
    let v = c.0;
    [
        ((v >> 16) & 0xFF) as i32,
        ((v >> 8) & 0xFF) as i32,
        (v & 0xFF) as i32,
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// ARGB -> HCT -> ARGB stays within 1 per channel for opaque colors.
    #[test]
    fn hct_round_trip_stays_within_one_per_channel(r in any::<u8>(), g in any::<u8>(), b in any::<u8>()) {
        let original = Argb::from_rgb(r, g, b);
        let hct = Hct::from_argb(original);
        let back = Hct::from_hct(hct.hue(), hct.chroma(), hct.tone()).argb();
        let (a, c) = (channels(original), channels(back));
        for i in 0..3 {
            prop_assert!(
                (a[i] - c[i]).abs() <= 1,
                "channel {i}: {original:?} -> {back:?}"
            );
        }
    }

    /// Within a tonal palette, a higher tone never gives a darker color.
    #[test]
    fn tonal_palette_tone_is_monotonic(
        hue in 0.0f64..360.0,
        chroma in 0.0f64..120.0,
        t1 in 0u32..=100,
        t2 in 0u32..=100,
    ) {
        let palette = TonalPalette::from_hue_and_chroma(hue, chroma);
        let (lo, hi) = (t1.min(t2), t1.max(t2));
        let lo_tone = palette.tone(f64::from(lo)).tone();
        let hi_tone = palette.tone(f64::from(hi)).tone();
        prop_assert!(
            lo_tone <= hi_tone + 0.5,
            "hue {hue} chroma {chroma}: tone {lo} -> {lo_tone}, tone {hi} -> {hi_tone}"
        );
    }

    /// Contrast ratio is symmetric and never below 1.
    #[test]
    fn contrast_ratio_is_symmetric_and_at_least_one(
        a in any::<(u8, u8, u8)>(),
        b in any::<(u8, u8, u8)>(),
    ) {
        let first = Argb::from_rgb(a.0, a.1, a.2);
        let second = Argb::from_rgb(b.0, b.1, b.2);
        let ab = contrast_ratio(first, second);
        let ba = contrast_ratio(second, first);
        prop_assert!(ab.is_some() && ba.is_some(), "opaque colors have a ratio");
        if let (Some(ab), Some(ba)) = (ab, ba) {
            prop_assert!((ab - ba).abs() <= 1e-12, "asymmetric: {ab} vs {ba}");
            prop_assert!(ab >= 1.0 - 1e-12, "ratio below 1: {ab}");
        }
    }
}
