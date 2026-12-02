//! HCT color space (Hue, Chroma, Tone)
//!
//! HCT combines the perceptual accuracy of the CAM16 model's Hue and Chroma
//! with the perceptual lightness Tone (L*) of CIELAB. This guarantees that colors with the same
//! Tone have strictly the same luminance contrast on any display.

use crate::color::cam16::Cam16;
use crate::color::srgb::Argb;

#[derive(Debug, Clone, Copy, PartialEq)]
/// Color in the HCT space (hue, chroma and tone), with the source ARGB.
pub struct Hct {
    hue: f64,
    chroma: f64,
    tone: f64,
    argb: Argb,
}

impl Hct {
    /// Closest displayable color to the request. The stored hue, chroma and
    /// tone are measured from that color, like `from_argb`, so two `Hct` of
    /// the same color always compare equal (COR-07). Non-finite input is
    /// read as [`Hct::argb_of`] reads it.
    pub fn from_hct(hue: f64, chroma: f64, tone: f64) -> Self {
        Self::from_argb(Self::argb_of(hue, chroma, tone))
    }

    /// Creates the HCT of an ARGB color, measuring hue and chroma in CAM16 and the L* tone.
    pub fn from_argb(argb: Argb) -> Self {
        let cam = Cam16::from_argb(argb);
        Self {
            hue: cam.hue,
            chroma: cam.chroma,
            tone: argb.tone(),
            argb,
        }
    }

    #[inline]
    /// CAM16 hue, in degrees.
    pub fn hue(&self) -> f64 {
        self.hue
    }

    #[inline]
    /// CAM16 chroma.
    pub fn chroma(&self) -> f64 {
        self.chroma
    }

    #[inline]
    /// Tone (L*), from 0 to 100.
    pub fn tone(&self) -> f64 {
        self.tone
    }

    #[inline]
    /// Corresponding ARGB color.
    pub fn argb(&self) -> Argb {
        self.argb
    }

    /// Changes the hue, solving for the nearest displayable color.
    pub fn set_hue(&mut self, hue: f64) {
        *self = Self::from_hct(hue, self.chroma, self.tone);
    }

    /// Changes the chroma, solving for the nearest displayable color.
    pub fn set_chroma(&mut self, chroma: f64) {
        *self = Self::from_hct(self.hue, chroma, self.tone);
    }

    /// Changes the tone, solving for the nearest displayable color.
    pub fn set_tone(&mut self, tone: f64) {
        *self = Self::from_hct(self.hue, self.chroma, tone);
    }

    /// The closest displayable color to (hue, chroma, tone), and nothing else:
    /// the color of [`Hct::from_hct`] without the CAM16 measurement that
    /// fills its hue, chroma and tone. For callers that only want the color,
    /// such as a palette tone or a scheme role.
    ///
    /// Solved with the analytic solver of material-color-utilities
    /// (`HctSolver`): Newton on J for the exact answer and, outside the
    /// gamut, bisection on the critical planes of the edge of the RGB cube
    /// for the largest chroma with the same hue and tone.
    ///
    /// The tone is clamped to 0..=100 and the hue wraps. A NaN counts as 0,
    /// and so does an infinite hue, which points nowhere.
    pub fn argb_of(hue: f64, chroma: f64, tone: f64) -> Argb {
        let hue = if hue.is_finite() { hue } else { 0.0 };
        let chroma = if chroma.is_nan() { 0.0 } else { chroma };
        let tone = if tone.is_nan() { 0.0 } else { tone };
        crate::color::hct_solver::solve_to_argb(hue, chroma, tone.clamp(0.0, 100.0))
    }
}
