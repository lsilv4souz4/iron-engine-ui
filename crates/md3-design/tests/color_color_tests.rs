//! Color unit tests for HCT, palettes and schemes.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;
#[cfg(test)]
mod tests {
    use md3_design::color::hct::Hct;
    use md3_design::color::palette::TonalPalette;
    use md3_design::color::quantizer::extract_seed_color;
    use md3_design::color::scheme::{ContrastLevel, DynamicScheme};
    use md3_design::color::srgb::Argb;

    #[test]
    fn test_argb_hex_conversion() {
        let color = Argb::from_rgb(103, 80, 164);
        assert_eq!(color.to_hex(), "#6750A4");
        let parsed = Argb::from_hex("#6750A4");
        assert_eq!(parsed, Some(color));
    }

    #[test]
    fn test_hct_tone_consistency() {
        let hct = Hct::from_hct(120.0, 40.0, 50.0);
        assert!((hct.tone() - 50.0).abs() <= 1.0);
    }

    #[test]
    fn test_dynamic_scheme_generation() {
        let seed = Argb::from_rgb(103, 80, 164);
        let scheme_light = DynamicScheme::from_seed_color(seed, false, ContrastLevel::Standard);
        assert!(!scheme_light.is_dark);
        assert_eq!(scheme_light.contrast_level, ContrastLevel::Standard);

        let scheme_dark = DynamicScheme::from_seed_color(seed, true, ContrastLevel::Standard);
        assert!(scheme_dark.is_dark);

        let scheme_high = DynamicScheme::from_seed_color(seed, false, ContrastLevel::High);
        assert_eq!(scheme_high.contrast_level, ContrastLevel::High);
    }

    #[test]
    fn test_tonal_palette() {
        let palette = TonalPalette::from_hue_and_chroma(240.0, 40.0);
        let color_90 = palette.tone(90.0);
        let color_10 = palette.tone(10.0);
        assert!(color_90.tone() > color_10.tone());
    }

    #[test]
    fn test_quantizer_seed_extraction() {
        let green = 0xFF00_AA00u32;
        let white = 0xFFFF_FFFFu32;
        let black = 0xFF00_0000u32;

        let mut pixels = vec![white; 200];
        pixels.extend(vec![black; 200]);
        pixels.extend(vec![green; 600]);

        let seed = extract_seed_color(&pixels);
        let hct = Hct::from_argb(seed);
        assert!(hct.chroma() > 15.0);
        // Hue should be near green (~120..150)
        assert!(hct.hue() > 90.0 && hct.hue() < 180.0);
    }
}
