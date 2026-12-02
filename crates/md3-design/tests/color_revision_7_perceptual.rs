//! Regression tests for perceptual color: contrast, OKLCH and hex input.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;
use md3_design::color::{contrast_ratio, readable_foreground, Argb, Oklch};
#[test]
fn unicode_hex_input_is_rejected_without_slicing_inside_codepoints() {
    for input in ["éx", "👩‍💻", "#éa", "日本"] {
        assert_eq!(Argb::from_hex(input), None);
    }
}
#[test]
fn semantic_text_pairs_meet_declared_contrast_after_runtime_policy() {
    use md3_design::color::{ContrastLevel, DynamicScheme};
    for seed in [
        Argb::BLACK,
        Argb::WHITE,
        Argb::from_rgb(103, 80, 164),
        Argb::from_rgb(255, 0, 0),
        Argb::from_rgb(0, 255, 0),
        Argb::from_rgb(0, 0, 255),
    ] {
        for dark in [false, true] {
            for level in [ContrastLevel::Standard, ContrastLevel::High] {
                let mut scheme = DynamicScheme::from_seed_color(seed, dark, level);
                let minimum = if level == ContrastLevel::High {
                    7.0
                } else {
                    4.5
                };
                assert!(scheme.ensure_text_contrast(minimum));
                for (name, background, foreground) in scheme.text_contrast_pairs() {
                    assert!(
                        contrast_ratio(background, foreground).is_some_and(|r| r + 1e-9 >= minimum),
                        "{name} {dark} {level:?}"
                    );
                }
            }
        }
    }
}
#[test]
fn primary_reference_and_round_trip() -> Result<(), String> {
    let red = Oklch::from_argb(Argb::from_rgb(255, 0, 0));
    assert!((red.lightness - 0.62795536).abs() < 1e-7);
    assert!((red.chroma - 0.25768331).abs() < 1e-7);
    assert!((red.hue - 29.233885).abs() < 1e-5);
    for r in (0..=255).step_by(17) {
        for g in (0..=255).step_by(17) {
            for b in (0..=255).step_by(17) {
                let color = Argb::from_rgb(r, g, b);
                let result = Oklch::from_argb(color)
                    .to_argb(255)
                    .ok_or("finite conversion")?;
                assert_eq!(result, color);
            }
        }
    }
    Ok(())
}
#[test]
fn contrast_requires_resolved_background_and_reports_impossible_target() -> Result<(), String> {
    assert_eq!(contrast_ratio(Argb::BLACK, Argb::WHITE), Some(21.0));
    assert_eq!(contrast_ratio(Argb::TRANSPARENT, Argb::WHITE), None);
    for color in [
        Argb::BLACK,
        Argb::WHITE,
        Argb::from_rgb(120, 120, 120),
        Argb::from_rgb(180, 30, 200),
    ] {
        let foreground = readable_foreground(color, color, 4.5).ok_or("readable foreground")?;
        assert!(contrast_ratio(color, foreground).is_some_and(|r| r >= 4.5));
    }
    assert!(readable_foreground(Argb::from_rgb(120, 120, 120), Argb::WHITE, 21.0).is_none());
    Ok(())
}
#[test]
fn gamut_mapping_and_hue_interpolation_are_finite() -> Result<(), String> {
    assert!(Oklch {
        lightness: f64::NAN,
        chroma: 0.0,
        hue: 0.0
    }
    .to_argb(255)
    .is_none());
    let a = Oklch {
        lightness: 0.6,
        chroma: 0.8,
        hue: 350.0,
    };
    let b = Oklch { hue: 10.0, ..a };
    assert!(a.interpolate(b, 0.5).hue.abs() < 1e-6);
    let color = a.to_argb(128).ok_or("mapped color")?;
    assert_eq!(color.a(), 128);
    assert!((Oklch::from_argb(color).lightness - a.lightness).abs() < 0.005);
    Ok(())
}
