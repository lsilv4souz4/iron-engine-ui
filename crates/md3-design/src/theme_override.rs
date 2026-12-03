//! # Theme override for a part of the screen
//!
//! A [`ThemeOverride`] lists what a subtree changes in the theme it inherits:
//! the dark or light scheme, the seed color (the scheme is regenerated), the
//! variant, the contrast level, the density, the text scale, the state-layer
//! opacities and glass on the navigation layer. Everything left `None` is
//! inherited, like a CSS custom property that an element does not redefine.
//!
//! [`ThemeManager::derive`] resolves it against the inherited theme. The
//! system preferences stay in force inside the scope: a system that forces
//! high contrast keeps it, a system text size keeps multiplying the text.
//!
//! ```
//! use md3_design::color::{Argb, ContrastLevel};
//! use md3_design::{ThemeManager, ThemeOverride, UiDensity};
//!
//! let app = ThemeManager::default();
//! let panel = app.derive(
//!     &ThemeOverride::dark()
//!         .with_seed(Argb::from_rgb(0x00, 0x6A, 0x60))
//!         .with_density(UiDensity::Compact),
//! );
//! assert!(panel.is_dark() && !app.is_dark());
//! assert_eq!(panel.ui_metrics().density(), UiDensity::Compact);
//! assert_eq!(panel.contrast(), ContrastLevel::Standard);
//! assert_ne!(panel.scheme().primary, app.scheme().primary);
//! ```

use crate::color::{Argb, ContrastLevel, Variant};
use crate::tokens::StateLayerOpacity;

use crate::metrics::UiDensity;
use crate::theme::ThemeManager;

/// What a subtree changes in the theme it inherits. `None` inherits.
///
/// Build it with the `with_*` methods or a struct literal ending in
/// `..Default::default()`. The default value changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ThemeOverride {
    /// Dark (`true`) or light (`false`) scheme.
    pub dark: Option<bool>,
    /// Seed of the dynamic color scheme; the scheme is regenerated from it.
    pub seed: Option<Argb>,
    /// Scheme variant (tonal spot, vibrant, expressive…).
    pub variant: Option<Variant>,
    /// Contrast level. A system that forces high contrast keeps it.
    pub contrast: Option<ContrastLevel>,
    /// Row and padding density.
    pub density: Option<UiDensity>,
    /// Factor over the inherited text scale (`0.9` = 10 % smaller). The
    /// result is clamped to the valid range `0.5..=3.0`; a factor that is
    /// not finite and positive is ignored.
    pub text_scale: Option<f32>,
    /// Central state-layer opacities (hover, focus, press, drag, disabled).
    pub state_layers: Option<StateLayerOpacity>,
    /// Glass on the navigation layer. Reduced transparency and high contrast
    /// still turn it off, as at the root.
    pub glass_chrome: Option<bool>,
}

impl ThemeOverride {
    /// Nothing changed (same as `Default`).
    pub fn new() -> Self {
        Self::default()
    }
    /// The dark scheme, everything else inherited.
    pub fn dark() -> Self {
        Self::default().with_dark(true)
    }
    /// The light scheme, everything else inherited.
    pub fn light() -> Self {
        Self::default().with_dark(false)
    }
    /// Dark (`true`) or light (`false`) scheme.
    pub fn with_dark(mut self, dark: bool) -> Self {
        self.dark = Some(dark);
        self
    }
    /// Seed of the scheme (the scheme is regenerated).
    pub fn with_seed(mut self, seed: Argb) -> Self {
        self.seed = Some(seed);
        self
    }
    /// Scheme variant.
    pub fn with_variant(mut self, variant: Variant) -> Self {
        self.variant = Some(variant);
        self
    }
    /// Contrast level.
    pub fn with_contrast(mut self, contrast: ContrastLevel) -> Self {
        self.contrast = Some(contrast);
        self
    }
    /// Density.
    pub fn with_density(mut self, density: UiDensity) -> Self {
        self.density = Some(density);
        self
    }
    /// Factor over the inherited text scale.
    pub fn with_text_scale(mut self, factor: f32) -> Self {
        self.text_scale = Some(factor);
        self
    }
    /// Central state-layer opacities.
    pub fn with_state_layers(mut self, state_layers: StateLayerOpacity) -> Self {
        self.state_layers = Some(state_layers);
        self
    }
    /// Glass on the navigation layer.
    pub fn with_glass_chrome(mut self, glass: bool) -> Self {
        self.glass_chrome = Some(glass);
        self
    }
    /// `true` when nothing is overridden: the subtree inherits the theme as is.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl ThemeManager {
    /// The theme of a subtree that applies `changes` over this one.
    ///
    /// The system preferences, text direction and locale are inherited; the
    /// color scheme is regenerated once. An empty override returns a clone.
    /// `ThemeScope` (in `iron-engine-core`) keeps the result and only derives again
    /// when this theme's [`revision`](Self::revision) or the override changes.
    pub fn derive(&self, changes: &ThemeOverride) -> ThemeManager {
        if changes.is_empty() {
            return self.clone();
        }
        let mut config = self.config().clone();
        if let Some(dark) = changes.dark {
            config.dark = dark;
        }
        if let Some(seed) = changes.seed {
            config.seed = seed;
        }
        if let Some(variant) = changes.variant {
            config.variant = variant;
        }
        if let Some(contrast) = changes.contrast {
            config.contrast = contrast;
        }
        if let Some(density) = changes.density {
            config.density = density;
        }
        if let Some(factor) = changes.text_scale.filter(|f| f.is_finite() && *f > 0.0) {
            config.text_scale = (config.text_scale * factor).clamp(0.5, 3.0);
        }
        if let Some(state_layers) = changes.state_layers {
            config.state_layers = state_layers.sanitized();
        }
        if let Some(glass) = changes.glass_chrome {
            config.glass_chrome = glass;
        }
        let mut theme = self.clone();
        // The only failure is an invalid text scale, excluded by the clamp
        // above; the inherited theme is the safe answer anyway.
        if theme.set_config(config).is_err() {
            return self.clone();
        }
        theme
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::SystemUiPreferences;

    #[test]
    fn empty_override_keeps_the_theme_and_its_revision() {
        let theme = ThemeManager::default();
        let same = theme.derive(&ThemeOverride::new());
        assert_eq!(same, theme);
        assert_eq!(same.revision(), theme.revision());
    }

    #[test]
    fn derived_theme_has_a_revision_of_its_own() {
        let theme = ThemeManager::default();
        let dark = theme.derive(&ThemeOverride::dark());
        assert!(dark.is_dark());
        assert_ne!(dark.revision(), theme.revision());
        // Two managers built apart never share a revision.
        assert_ne!(
            ThemeManager::default().revision(),
            ThemeManager::default().revision()
        );
    }

    #[test]
    fn system_preferences_stay_in_force_inside_the_scope() {
        let mut theme = ThemeManager::default();
        theme.set_system_preferences(SystemUiPreferences {
            high_contrast: Some(true),
            text_scale_percent: Some(200),
            ..Default::default()
        });
        let scoped = theme.derive(
            &ThemeOverride::default()
                .with_contrast(ContrastLevel::Standard)
                .with_text_scale(0.5)
                .with_glass_chrome(true),
        );
        assert_eq!(scoped.contrast(), ContrastLevel::High);
        assert!(!scoped.glass_chrome(), "high contrast keeps glass off");
        // App scale 1.0 x 0.5, times the system's 200 %.
        assert!((scoped.ui_metrics().text_scale() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn text_scale_factor_is_clamped_and_ignores_invalid_values() {
        let theme = ThemeManager::default();
        let tiny = theme.derive(&ThemeOverride::default().with_text_scale(0.01));
        assert!((tiny.ui_metrics().text_scale() - 0.5).abs() < 1e-4);
        let nan = theme.derive(&ThemeOverride::default().with_text_scale(f32::NAN));
        assert!((nan.ui_metrics().text_scale() - 1.0).abs() < 1e-4);
    }
}
