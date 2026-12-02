//! Text family and optical sizing tokens.
//!
//! [`FontSettings`] chooses the family the text engine uses as its primary face
//! ([`FontFamily::Geist`] by default, embedded by the `font-geist` feature of
//! `iron-engine-ui`), the base weight sent to the variable `wght` axis and the
//! [`OpticalSizing`] curves.
//!
//! Optical sizing follows the technique Apple publishes for SF Pro: one family
//! drawn at every size, with tracking (letter spacing) that is looser at small
//! sizes and tighter at display sizes, plus a small weight compensation. Here it
//! is a set of piecewise-linear curves of the logical text size, sampled
//! continuously, so any size between two stops gets an interpolated value.
//!
//! ```
//! use md3_design::{DesignConfig, FontFamily, OpticalSizing};
//!
//! let config = DesignConfig::default()
//!     .with_font_family(FontFamily::Roboto)
//!     .with_optical_sizing(OpticalSizing::disabled());
//! assert_eq!(config.font.family, FontFamily::Roboto);
//! assert_eq!(config.font.tracking_em(11.0), 0.0);
//! let curves = OpticalSizing::default();
//! assert!(curves.tracking_em(11.0) > curves.tracking_em(34.0));
//! ```

use std::hash::{Hash, Hasher};

/// Family of the primary text face.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum FontFamily {
    /// Geist Sans (embedded, variable `wght`). Falls back to Roboto, then to
    /// the system faces, when the `font-geist` feature is off.
    #[default]
    Geist,
    /// Roboto (embedded, variable `wdth`/`wght`). Falls back to Geist, then to
    /// the system faces, when the `font-roboto` feature is off.
    Roboto,
    /// A system family by name; falls back to Geist, Roboto, then the platform
    /// default when it is not installed.
    Named(String),
}

/// Piecewise-linear curve `size_px -> value`, clamped at both ends.
#[derive(Debug, Clone, PartialEq)]
pub struct OpticalCurve {
    points: Vec<(f32, f32)>,
}

impl OpticalCurve {
    /// Stops sorted by size; non-finite stops are dropped. An empty curve is 0.
    pub fn new(points: impl IntoIterator<Item = (f32, f32)>) -> Self {
        let mut points: Vec<(f32, f32)> = points
            .into_iter()
            .filter(|(size, value)| size.is_finite() && value.is_finite())
            .collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        points.dedup_by(|a, b| a.0 == b.0);
        Self { points }
    }
    /// Constant curve.
    pub fn constant(value: f32) -> Self {
        Self::new([(1.0, value)])
    }
    /// The stops `(size_px, value)`.
    pub fn points(&self) -> &[(f32, f32)] {
        &self.points
    }
    /// Value at `size_px`, linearly interpolated between the two nearest stops.
    pub fn sample(&self, size_px: f32) -> f32 {
        let (Some(first), Some(last)) = (self.points.first(), self.points.last()) else {
            return 0.0;
        };
        if !size_px.is_finite() || size_px <= first.0 {
            return first.1;
        }
        if size_px >= last.0 {
            return last.1;
        }
        let i = self.points.partition_point(|p| p.0 <= size_px);
        let (Some(&a), Some(&b)) = (
            i.checked_sub(1).and_then(|j| self.points.get(j)),
            self.points.get(i),
        ) else {
            return last.1;
        };
        let t = (size_px - a.0) / (b.0 - a.0);
        a.1 + (b.1 - a.1) * t
    }
    fn hash_into(&self, state: &mut impl Hasher) {
        for (size, value) in &self.points {
            size.to_bits().hash(state);
            value.to_bits().hash(state);
        }
    }
}

/// Size-dependent tracking, weight and line height (optical sizing).
#[derive(Debug, Clone, PartialEq)]
pub struct OpticalSizing {
    /// When false the curves are ignored: no tracking, no weight offset,
    /// line height multiplier 1.
    pub enabled: bool,
    /// Letter spacing in em added after every grapheme cluster.
    pub tracking: OpticalCurve,
    /// Offset added to the base weight on the `wght` axis.
    pub weight_delta: OpticalCurve,
    /// Suggested line height as a multiple of the size.
    pub line_height: OpticalCurve,
}

impl Default for OpticalSizing {
    /// [`Self::standard`].
    fn default() -> Self {
        Self::standard()
    }
}

impl OpticalSizing {
    /// Default curves, after the tracking tables type foundries publish for
    /// interface faces (e.g. +0.24 pt at 6 pt, +0.06 pt at 11 pt, 0 at 12 pt,
    /// -0.43 pt at 17 pt, converted to em). Families with a separate display
    /// cut switch to it near 20 pt; a single-cut family keeps tightening
    /// slowly instead, so the curve is monotonic: looser small text, tighter
    /// display text. Small sizes gain a little weight, display sizes lose a
    /// little.
    pub fn standard() -> Self {
        Self {
            enabled: true,
            tracking: OpticalCurve::new([
                (6.0, 0.040),
                (9.0, 0.019),
                (11.0, 0.006),
                (12.0, 0.0),
                (13.0, -0.004),
                (15.0, -0.009),
                (17.0, -0.013),
                (22.0, -0.017),
                (28.0, -0.020),
                (34.0, -0.022),
                (48.0, -0.024),
                (72.0, -0.025),
            ]),
            weight_delta: OpticalCurve::new([
                (6.0, 40.0),
                (10.0, 20.0),
                (14.0, 0.0),
                (22.0, 0.0),
                (34.0, -10.0),
                (57.0, -20.0),
            ]),
            line_height: OpticalCurve::new([
                (10.0, 1.45),
                (14.0, 1.40),
                (22.0, 1.30),
                (34.0, 1.20),
                (57.0, 1.12),
            ]),
        }
    }
    /// Optical sizing off.
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            ..Self::standard()
        }
    }
    /// Tracking in em at `size_px` (0 when disabled).
    pub fn tracking_em(&self, size_px: f32) -> f32 {
        if self.enabled {
            self.tracking.sample(size_px)
        } else {
            0.0
        }
    }
    /// Weight offset at `size_px` (0 when disabled).
    pub fn weight_delta(&self, size_px: f32) -> f32 {
        if self.enabled {
            self.weight_delta.sample(size_px)
        } else {
            0.0
        }
    }
    /// Line height multiplier at `size_px` (1 when disabled).
    pub fn line_height(&self, size_px: f32) -> f32 {
        if self.enabled {
            self.line_height.sample(size_px)
        } else {
            1.0
        }
    }
}

/// Text family, base weight and optical sizing of a theme.
#[derive(Debug, Clone, PartialEq)]
pub struct FontSettings {
    /// Primary family.
    pub family: FontFamily,
    /// Base weight (100..=900) sent to the `wght` axis of variable faces.
    pub weight: u16,
    /// Base width (`wdth` axis, percent) for faces that have it (Roboto).
    pub width: f32,
    /// Size-dependent tracking and weight.
    pub optical: OpticalSizing,
}

impl Default for FontSettings {
    fn default() -> Self {
        Self {
            family: FontFamily::Geist,
            weight: 400,
            width: 100.0,
            optical: OpticalSizing::standard(),
        }
    }
}

impl FontSettings {
    /// The settings with every number in range: weight clamped to
    /// 100..=900 and a width that is not a number (or not positive) back to
    /// 100. Applied wherever settings enter a configuration or a theme, so
    /// two equal settings always compare equal (a NaN never equals itself).
    pub fn sanitized(mut self) -> Self {
        self.weight = self.weight.clamp(100, 900);
        self.width = if self.width.is_finite() && self.width > 0.0 {
            self.width.min(1000.0)
        } else {
            100.0
        };
        self
    }
    /// `wght` axis value at `size_px`: base weight plus the optical offset,
    /// clamped to 1..=1000 (the face clamps further to its own range).
    pub fn weight_at(&self, size_px: f32) -> f32 {
        (f32::from(self.weight) + self.optical.weight_delta(size_px)).clamp(1.0, 1000.0)
    }
    /// Canonical form of a style weight for caches and draw commands: `400`
    /// (regular) gives the same axis value as "no style" and maps to `0`;
    /// others are clamped to 100..=900.
    pub fn style_weight_key(style_weight: u16) -> u16 {
        match style_weight {
            0 | 400 => 0,
            w => w.clamp(100, 900),
        }
    }
    /// `wght` for text whose type style asks for `style_weight`:
    /// the style weight shifted by the theme's base offset (`weight - 400`)
    /// plus the optical offset. `0` means "no style": same as [`Self::weight_at`].
    pub fn weight_for(&self, style_weight: u16, size_px: f32) -> f32 {
        if style_weight == 0 {
            return self.weight_at(size_px);
        }
        (f32::from(style_weight) + f32::from(self.weight) - 400.0
            + self.optical.weight_delta(size_px))
        .clamp(1.0, 1000.0)
    }
    /// Tracking in em at `size_px`.
    pub fn tracking_em(&self, size_px: f32) -> f32 {
        self.optical.tracking_em(size_px)
    }
    /// Stable hash of every value; text caches key on it.
    pub fn fingerprint(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.family.hash(&mut hasher);
        self.weight.hash(&mut hasher);
        self.width.to_bits().hash(&mut hasher);
        self.optical.enabled.hash(&mut hasher);
        self.optical.tracking.hash_into(&mut hasher);
        self.optical.weight_delta.hash_into(&mut hasher);
        self.optical.line_height.hash_into(&mut hasher);
        hasher.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_interpolate_and_clamp() {
        let curve = OpticalCurve::new([(10.0, 1.0), (20.0, 3.0)]);
        assert_eq!(curve.sample(5.0), 1.0);
        assert_eq!(curve.sample(15.0), 2.0);
        assert_eq!(curve.sample(40.0), 3.0);
        assert_eq!(OpticalCurve::new([]).sample(12.0), 0.0);
    }

    #[test]
    fn standard_tracking_is_monotonic_and_crosses_zero_at_12() {
        let optical = OpticalSizing::standard();
        let mut last = f32::INFINITY;
        for size in 6..=72 {
            let value = optical.tracking_em(size as f32);
            assert!(value <= last, "tracking subiu em {size}px");
            last = value;
        }
        assert_eq!(optical.tracking_em(12.0), 0.0);
        assert!(optical.tracking_em(10.0) > 0.0);
        assert!(optical.tracking_em(34.0) < 0.0);
        assert!(optical.weight_delta(10.0) > 0.0);
        assert!(optical.weight_delta(57.0) < 0.0);
        assert_eq!(OpticalSizing::disabled().tracking_em(10.0), 0.0);
    }

    #[test]
    fn fingerprint_changes_with_every_field() {
        let base = FontSettings::default();
        let roboto = FontSettings {
            family: FontFamily::Roboto,
            ..base.clone()
        };
        let bold = FontSettings {
            weight: 700,
            ..base.clone()
        };
        let flat = FontSettings {
            optical: OpticalSizing::disabled(),
            ..base.clone()
        };
        let prints = [&base, &roboto, &bold, &flat].map(FontSettings::fingerprint);
        for (i, a) in prints.iter().enumerate() {
            for b in &prints[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(base.fingerprint(), FontSettings::default().fingerprint());
    }
}
