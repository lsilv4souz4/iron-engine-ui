//! # CSS Color Engine (Level 4 and 5)
//!
//! Pure Rust functions for color manipulation and mixing compatible
//! with the CSS Color 4/5 specification and the MD3 perceptual HCT color space.

use md3_design::color::{Argb, Hct, TonalPalette};

/// Native engine equivalent to the CSS Color Module Level 4/5 color functions.
#[derive(Debug, Clone, Copy, Default)]
pub struct CssColorEngine;

impl CssColorEngine {
    /// Equivalent to CSS `color-mix(in srgb, c1, c2 weight%)`.
    pub fn color_mix_srgb(c1: Argb, c2: Argb, weight_c2: f32) -> Argb {
        let t = weight_c2.clamp(0.0, 1.0);
        let inv = 1.0 - t;
        let a = (f32::from(c1.a()) * inv + f32::from(c2.a()) * t).round() as u8;
        let r = (f32::from(c1.r()) * inv + f32::from(c2.r()) * t).round() as u8;
        let g = (f32::from(c1.g()) * inv + f32::from(c2.g()) * t).round() as u8;
        let b = (f32::from(c1.b()) * inv + f32::from(c2.b()) * t).round() as u8;
        Argb::from_argb(a, r, g, b)
    }

    /// Equivalent to `color-mix` in the Material Design 3 perceptual HCT space!
    pub fn color_mix_hct(c1: Argb, c2: Argb, weight_c2: f64) -> Argb {
        let t = weight_c2.clamp(0.0, 1.0);
        let h1 = Hct::from_argb(c1);
        let h2 = Hct::from_argb(c2);

        // Interpolates along the shorter arc of hue
        let mut diff_hue = h2.hue() - h1.hue();
        if diff_hue > 180.0 {
            diff_hue -= 360.0;
        } else if diff_hue < -180.0 {
            diff_hue += 360.0;
        }
        let hue = (h1.hue() + diff_hue * t).rem_euclid(360.0);
        let chroma = h1.chroma() + (h2.chroma() - h1.chroma()) * t;
        let tone = h1.tone() + (h2.tone() - h1.tone()) * t;

        Hct::from_hct(hue, chroma, tone).argb()
    }

    /// Composes the surface color with the MD3 state layer (`hover: 0.08`, `press: 0.10`, etc.).
    pub fn apply_state_layer(surface: Argb, state_color: Argb, state_opacity: f32) -> Argb {
        Self::color_mix_srgb(surface, state_color, state_opacity)
    }

    /// Equivalent to CSS Color 5 `light-dark(light_color, dark_color)`.
    #[inline]
    pub fn light_dark(is_dark: bool, light_color: Argb, dark_color: Argb) -> Argb {
        if is_dark {
            dark_color
        } else {
            light_color
        }
    }

    /// Computes the WCAG 2.1 contrast ratio between two colors (`1.0` to `21.0`).
    pub fn contrast_ratio_wcag(fg: Argb, bg: Argb) -> f64 {
        let lum1 = fg.to_xyz()[1] / 100.0;
        let lum2 = bg.to_xyz()[1] / 100.0;
        let brightest = lum1.max(lum2);
        let darkest = lum1.min(lum2);
        (brightest + 0.05) / (darkest + 0.05)
    }

    /// Generates the 9 tonal swatches (`T10` to `T90`) for the HCT color picker.
    pub fn generate_tonal_swatches(hue: f64, chroma: f64) -> [(String, Argb, &'static str); 9] {
        let palette = TonalPalette::from_hue_and_chroma(hue, chroma);
        let tones: [(f64, &'static str); 9] = [
            (10.0, "T10"),
            (20.0, "T20"),
            (30.0, "T30"),
            (40.0, "T40"),
            (50.0, "T50"),
            (60.0, "T60"),
            (70.0, "T70"),
            (80.0, "T80"),
            (90.0, "T90"),
        ];
        tones.map(|(t, label)| {
            let argb = palette.tone(t);
            (argb.to_hex(), argb, label)
        })
    }
}
