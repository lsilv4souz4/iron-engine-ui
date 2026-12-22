//! Glass tuning: the knobs an app (theme level) or one surface (local level)
//! turns over a glass preset. Plain data; the preset itself lives in
//! `iron-engine-core` (`MaterialStyle::glass`).

/// Glass variants. Do not mix them on one screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlassVariant {
    /// Legible default: more blur, luminance adapted so the theme text keeps
    /// the glass text contrast. For bars, menus and sheets with text.
    Regular,
    /// Highly translucent, no adaptation: only over rich media (photos,
    /// video), with a dimming layer when the media is bright.
    Clear,
}

/// Adjustments over a glass preset. `None` keeps the preset's value; a value
/// out of range is limited to it, and a non-finite one is ignored.
///
/// Accessibility always wins: reduced transparency and high contrast still
/// turn the glass opaque, whatever is tuned here.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GlassTuning {
    /// Blur radius in dp, `0..=128`.
    pub blur: Option<f32>,
    /// Opacity of the tint layer, `0..=1`.
    pub tint_opacity: Option<f32>,
    /// Backdrop saturation multiplier, `0..=2`.
    pub saturation: Option<f32>,
    /// Luminance adaptation, `0..=1`.
    pub adaptive: Option<f32>,
    /// Lens depth near the edges in dp, `0..=48`.
    pub lens: Option<f32>,
    /// Edge light intensity, `0..=1`.
    pub specular: Option<f32>,
    /// Colors that part at the curved edge, `0..=1`.
    pub dispersion: Option<f32>,
    /// Part of the edge light that shows all around, `0..=1`.
    pub rim: Option<f32>,
    /// Strength of the shadow the glass casts, `0..=1`.
    pub shadow: Option<f32>,
    /// Direction the light comes from, degrees; wrapped into `0..360`.
    pub light_angle: Option<f32>,
    /// Fine noise over the glass, `0..=1`, which hides the color bands of a
    /// wide blur. The presets have none.
    pub grain: Option<f32>,
}

fn limit(value: Option<f32>, min: f32, max: f32) -> Option<f32> {
    value.filter(|v| v.is_finite()).map(|v| v.clamp(min, max))
}

impl GlassTuning {
    /// Nothing tuned: the preset is kept as it is.
    pub const NONE: Self = Self {
        blur: None,
        tint_opacity: None,
        saturation: None,
        adaptive: None,
        lens: None,
        specular: None,
        dispersion: None,
        rim: None,
        shadow: None,
        light_angle: None,
        grain: None,
    };

    /// Sets the blur radius in dp.
    pub fn with_blur(mut self, dp: f32) -> Self {
        self.blur = Some(dp);
        self
    }
    /// Sets the tint opacity.
    pub fn with_tint_opacity(mut self, opacity: f32) -> Self {
        self.tint_opacity = Some(opacity);
        self
    }
    /// Sets the backdrop saturation.
    pub fn with_saturation(mut self, saturation: f32) -> Self {
        self.saturation = Some(saturation);
        self
    }
    /// Sets the luminance adaptation.
    pub fn with_adaptive(mut self, adaptive: f32) -> Self {
        self.adaptive = Some(adaptive);
        self
    }
    /// Sets the lens depth in dp.
    pub fn with_lens(mut self, dp: f32) -> Self {
        self.lens = Some(dp);
        self
    }
    /// Sets the edge light intensity.
    pub fn with_specular(mut self, specular: f32) -> Self {
        self.specular = Some(specular);
        self
    }
    /// Sets how much the colors part at the curved edge.
    pub fn with_dispersion(mut self, dispersion: f32) -> Self {
        self.dispersion = Some(dispersion);
        self
    }
    /// Sets the part of the edge light that shows all around.
    pub fn with_rim(mut self, rim: f32) -> Self {
        self.rim = Some(rim);
        self
    }
    /// Sets the strength of the shadow the glass casts.
    pub fn with_shadow(mut self, shadow: f32) -> Self {
        self.shadow = Some(shadow);
        self
    }
    /// Sets the light direction in degrees.
    pub fn with_light_angle(mut self, degrees: f32) -> Self {
        self.light_angle = Some(degrees);
        self
    }
    /// Sets the fine noise over the glass; 0.02 to 0.06 is enough to hide
    /// color bands.
    pub fn with_grain(mut self, grain: f32) -> Self {
        self.grain = Some(grain);
        self
    }

    /// `true` when nothing is tuned.
    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }

    /// The same tuning with every value limited to its range; non-finite
    /// values become `None`.
    pub fn sanitized(self) -> Self {
        Self {
            blur: limit(self.blur, 0.0, 128.0),
            tint_opacity: limit(self.tint_opacity, 0.0, 1.0),
            saturation: limit(self.saturation, 0.0, 2.0),
            adaptive: limit(self.adaptive, 0.0, 1.0),
            lens: limit(self.lens, 0.0, 48.0),
            specular: limit(self.specular, 0.0, 1.0),
            dispersion: limit(self.dispersion, 0.0, 1.0),
            rim: limit(self.rim, 0.0, 1.0),
            shadow: limit(self.shadow, 0.0, 1.0),
            light_angle: self
                .light_angle
                .filter(|v| v.is_finite())
                .map(|v| v.rem_euclid(360.0)),
            grain: limit(self.grain, 0.0, 1.0),
        }
    }

    /// `self` over `base`: each value `self` sets wins, the rest comes from
    /// `base`.
    pub fn over(self, base: Self) -> Self {
        Self {
            blur: self.blur.or(base.blur),
            tint_opacity: self.tint_opacity.or(base.tint_opacity),
            saturation: self.saturation.or(base.saturation),
            adaptive: self.adaptive.or(base.adaptive),
            lens: self.lens.or(base.lens),
            specular: self.specular.or(base.specular),
            dispersion: self.dispersion.or(base.dispersion),
            rim: self.rim.or(base.rim),
            shadow: self.shadow.or(base.shadow),
            light_angle: self.light_angle.or(base.light_angle),
            grain: self.grain.or(base.grain),
        }
    }
}

/// A glass intensity inside 0..=1; a value that is not a number is 1.
pub(crate) fn sanitize_intensity(intensity: f32) -> f32 {
    if intensity.is_nan() {
        1.0
    } else {
        intensity.clamp(0.0, 1.0)
    }
}

/// The tuning the theme holds for each glass variant.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GlassTunings {
    /// Tuning of [`GlassVariant::Regular`].
    pub regular: GlassTuning,
    /// Tuning of [`GlassVariant::Clear`].
    pub clear: GlassTuning,
}

impl GlassTunings {
    /// Tuning of `variant`.
    pub fn get(&self, variant: GlassVariant) -> GlassTuning {
        match variant {
            GlassVariant::Regular => self.regular,
            GlassVariant::Clear => self.clear,
        }
    }

    /// Replaces the tuning of `variant` (sanitized).
    pub fn set(&mut self, variant: GlassVariant, tuning: GlassTuning) {
        let tuning = tuning.sanitized();
        match variant {
            GlassVariant::Regular => self.regular = tuning,
            GlassVariant::Clear => self.clear = tuning,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_limited_and_non_finite_are_dropped() {
        let t = GlassTuning::NONE
            .with_blur(999.0)
            .with_tint_opacity(-1.0)
            .with_lens(f32::NAN)
            .with_light_angle(-90.0)
            .sanitized();
        assert_eq!(t.blur, Some(128.0));
        assert_eq!(t.tint_opacity, Some(0.0));
        assert_eq!(t.lens, None);
        assert_eq!(t.light_angle, Some(270.0));
    }

    #[test]
    fn over_prefers_the_upper_layer() {
        let base = GlassTuning::NONE.with_blur(3.0).with_lens(16.0);
        let top = GlassTuning::NONE.with_blur(5.0);
        let merged = top.over(base);
        assert_eq!(merged.blur, Some(5.0));
        assert_eq!(merged.lens, Some(16.0));
    }
}
