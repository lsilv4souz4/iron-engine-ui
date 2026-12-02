//! OKLCH using the published Oklab matrices, D65 and linear sRGB.
//! Out-of-gamut chroma is reduced at fixed lightness/hue. Alpha is separate.
use crate::color::Argb;

#[derive(Debug, Clone, Copy, PartialEq)]
/// OKLCH color: perceptual lightness, chroma and hue.
pub struct Oklch {
    /// Perceptual lightness, normally 0..1.
    pub lightness: f64,
    /// Chroma, the distance from the gray axis.
    pub chroma: f64,
    /// Degrees, normalized on conversion.
    pub hue: f64,
}
impl Oklch {
    /// Converts an ARGB color to OKLCH.
    pub fn from_argb(color: Argb) -> Self {
        let [r, g, b] = [color.r(), color.g(), color.b()].map(Argb::linearized);
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        let lightness = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
        let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
        let b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
        Self {
            lightness,
            chroma: a.hypot(b),
            hue: b.atan2(a).to_degrees().rem_euclid(360.0),
        }
    }
    fn linear(self, chroma: f64) -> [f64; 3] {
        let angle = self.hue.to_radians();
        let a = chroma * angle.cos();
        let b = chroma * angle.sin();
        let light = self.lightness;
        let l = (light + 0.3963377774 * a + 0.2158037573 * b).powi(3);
        let m = (light - 0.1055613458 * a - 0.0638541728 * b).powi(3);
        let s = (light - 0.0894841775 * a - 1.2914855480 * b).powi(3);
        [
            4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
        ]
    }
    /// None for nonfinite input. Binary-search chroma instead of clipping channels.
    pub fn to_argb(self, alpha: u8) -> Option<Argb> {
        if ![self.lightness, self.chroma, self.hue]
            .iter()
            .all(|v| v.is_finite())
        {
            return None;
        }
        let color = Self {
            lightness: self.lightness.clamp(0.0, 1.0),
            chroma: self.chroma.clamp(0.0, 4.0),
            hue: self.hue.rem_euclid(360.0),
        };
        let in_gamut = |rgb: [f64; 3]| rgb.iter().all(|v| *v >= -1e-7 && *v <= 1.0 + 1e-7);
        let mut c = color.chroma;
        if !in_gamut(color.linear(c)) {
            let (mut low, mut high) = (0.0, c);
            for _ in 0..28 {
                let mid = (low + high) * 0.5;
                if in_gamut(color.linear(mid)) {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            c = low;
        }
        let [r, g, b] = color
            .linear(c)
            .map(|v| Argb::delinearized(v.clamp(0.0, 1.0)).round() as u8);
        Some(Argb::from_argb(alpha, r, g, b))
    }
    /// Shortest hue path; neutral endpoints inherit the chromatic endpoint hue.
    pub fn interpolate(self, other: Self, progress: f64) -> Self {
        let t = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let start = if self.chroma < 1e-6 {
            other.hue
        } else {
            self.hue
        };
        let end = if other.chroma < 1e-6 {
            start
        } else {
            other.hue
        };
        let delta = (end - start + 180.0).rem_euclid(360.0) - 180.0;
        Self {
            lightness: self.lightness + (other.lightness - self.lightness) * t,
            chroma: self.chroma + (other.chroma - self.chroma) * t,
            hue: (start + delta * t).rem_euclid(360.0),
        }
    }
}

/// WCAG relative-luminance ratio for an opaque, already-composited pair.
/// Returns None for translucent input: the background must be resolved first.
pub fn contrast_ratio(first: Argb, second: Argb) -> Option<f64> {
    if first.a() != 255 || second.a() != 255 {
        return None;
    }
    let luminance = |color: Argb| {
        0.2126 * Argb::linearized(color.r())
            + 0.7152 * Argb::linearized(color.g())
            + 0.0722 * Argb::linearized(color.b())
    };
    let (a, b) = (luminance(first), luminance(second));
    Some((a.max(b) + 0.05) / (a.min(b) + 0.05))
}

/// Choose a readable opaque foreground. Preserves preferred when sufficient;
/// falls back to black/white. None if the requested ratio cannot be satisfied.
/// A ratio within 1e-9 of the minimum is sufficient (rounding of the ratio).
pub fn readable_foreground(background: Argb, preferred: Argb, minimum: f64) -> Option<Argb> {
    if !minimum.is_finite() || !(1.0..=21.0).contains(&minimum) {
        return None;
    }
    if contrast_ratio(background, preferred).is_some_and(|r| meets_contrast(r, minimum)) {
        return Some(preferred);
    }
    let black = contrast_ratio(background, Argb::BLACK)?;
    let white = contrast_ratio(background, Argb::WHITE)?;
    let (color, ratio) = if black >= white {
        (Argb::BLACK, black)
    } else {
        (Argb::WHITE, white)
    };
    meets_contrast(ratio, minimum).then_some(color)
}

/// The one rule for "this ratio is at least the minimum": a ratio short of
/// it by rounding alone (1e-9) is sufficient. `readable_foreground` and
/// `DynamicScheme::ensure_text_contrast` both decide by it, so a pair one of
/// them accepts is never rejected by the other.
#[inline]
pub(crate) fn meets_contrast(ratio: f64, minimum: f64) -> bool {
    ratio + 1e-9 >= minimum
}
