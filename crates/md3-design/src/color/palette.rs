//! Tonal Palette (TonalPalette) of Material Design 3
//!
//! A TonalPalette is defined by a central Hue and Chroma, generating colors with exact mathematical
//! consistency for all tones (0 to 100).

use crate::color::hct::Hct;
use crate::color::srgb::Argb;

#[derive(Debug, Clone, Copy, PartialEq)]
/// Tonal palette of fixed hue and chroma, with one color per tone from 0 to 100.
pub struct TonalPalette {
    hue: f64,
    chroma: f64,
}

impl TonalPalette {
    /// Hue is normalized to `[0, 360)` and chroma to a finite, non-negative
    /// value, so rotated hues (`hue + 60.0`) stay valid (COR-05).
    pub fn from_hue_and_chroma(hue: f64, chroma: f64) -> Self {
        let hue = if hue.is_finite() {
            hue.rem_euclid(360.0)
        } else {
            0.0
        };
        let chroma = if chroma.is_finite() {
            chroma.max(0.0)
        } else {
            0.0
        };
        Self { hue, chroma }
    }

    /// Creates the palette from an Hct, using its hue and chroma.
    pub fn from_hct(hct: Hct) -> Self {
        Self {
            hue: hct.hue(),
            chroma: hct.chroma(),
        }
    }

    /// Creates the palette from an ARGB color.
    pub fn from_argb(argb: Argb) -> Self {
        Self::from_hct(Hct::from_argb(argb))
    }

    #[inline]
    /// Hue of the palette, in degrees.
    pub fn hue(&self) -> f64 {
        self.hue
    }

    #[inline]
    /// Chroma of the palette.
    pub fn chroma(&self) -> f64 {
        self.chroma
    }

    /// Returns the ARGB color for the requested tone (0..=100).
    pub fn tone(&self, tone: f64) -> Argb {
        Hct::argb_of(self.hue, self.chroma, tone)
    }

    /// Returns the full Hct for the requested tone.
    pub fn get_hct(&self, tone: f64) -> Hct {
        Hct::from_hct(self.hue, self.chroma, tone)
    }
}
