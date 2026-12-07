//! # Theme override for a part of the screen
//!
//! A [`ThemeOverride`] lists what a subtree changes in the theme it inherits:
//! the dark or light scheme, the seed color (the scheme is regenerated), the
//! variant, the contrast level, the density, the text scale, the state-layer
//! opacities. Everything left `None` is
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

use crate::app_style::{
    MaterialKind, SlotPatch, StyleSheet, StyleSlot, SurfaceGroup, SurfacePatch,
};
use crate::color::{Argb, ContrastLevel, Variant};
use crate::shape::{CornerGeometry, ShapeScalePatch};
use crate::tokens::StateLayerOpacity;
use crate::tokens::{CornerRole, ElevationConfig};

use crate::metrics::UiDensity;
use crate::theme::ThemeManager;

/// What a subtree changes in the theme it inherits. `None` inherits.
///
/// Build it with the `with_*` methods or a struct literal ending in
/// `..Default::default()`. The default value changes nothing.
#[derive(Debug, Clone, PartialEq, Default)]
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
    /// Corner family of the subtree.
    pub shape_family: Option<CornerGeometry>,
    /// Factor over the inherited corner scale, clamped to `0..=4`; a factor
    /// that is not finite is ignored.
    pub corner_scale: Option<f32>,
    /// Radii (dp) of single roles over the inherited scale.
    pub corners: Option<ShapeScalePatch>,
    /// Patches per group and per slot (fill, border, material, elevation,
    /// corners). Several calls to the `with_surface*` and `with_slot_style`
    /// builders accumulate: fields set later win, the rest stays.
    pub style: Option<Box<StyleSheet>>,
    /// Replaces the elevation config of the subtree.
    pub elevation: Option<ElevationConfig>,
    /// Factor over the inherited shadow strength (result clamped to `0..=2`).
    pub shadow_strength_factor: Option<f32>,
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
    /// Corner family.
    pub fn with_shape_family(mut self, family: CornerGeometry) -> Self {
        self.shape_family = Some(family);
        self
    }
    /// Factor over the inherited corner scale (`0.0` makes every role square).
    pub fn with_corner_scale(mut self, factor: f32) -> Self {
        self.corner_scale = Some(factor);
        self
    }
    /// One role of the scale, in dp.
    pub fn with_corner(mut self, role: CornerRole, dp: f32) -> Self {
        self.corners = Some(self.corners.unwrap_or_default().with_corner(role, dp));
        self
    }
    fn edit_style(mut self, edit: impl FnOnce(StyleSheet) -> StyleSheet) -> Self {
        let sheet = self.style.take().map_or_else(StyleSheet::default, |b| *b);
        self.style = Some(Box::new(edit(sheet)));
        self
    }
    /// A surface patch over every group, merged over earlier patches.
    pub fn with_surface(self, patch: SurfacePatch) -> Self {
        self.edit_style(|s| s.with_all_groups(patch))
    }
    /// A surface patch over one group, merged over earlier patches.
    pub fn with_surface_in(self, group: SurfaceGroup, patch: SurfacePatch) -> Self {
        self.edit_style(|s| s.with_group(group, patch))
    }
    /// A patch over one slot, merged over earlier patches.
    pub fn with_slot_style(self, slot: StyleSlot, patch: SlotPatch) -> Self {
        self.edit_style(|s| s.with_slot(slot, patch))
    }
    /// Material of every group (solid, glass, outline).
    pub fn with_material(self, material: MaterialKind) -> Self {
        self.with_surface(SurfacePatch::default().with_material(material))
    }
    /// Replaces the elevation config.
    pub fn with_elevation(mut self, config: ElevationConfig) -> Self {
        self.elevation = Some(config);
        self
    }
    /// Factor over the inherited shadow strength.
    pub fn with_shadow_strength_factor(mut self, factor: f32) -> Self {
        self.shadow_strength_factor = Some(factor);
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
        if let Some(family) = changes.shape_family {
            config = config.with_shape_family(family);
        }
        if let Some(factor) = changes.corner_scale.filter(|f| f.is_finite()) {
            config.shape_scale = config.shape_scale.scaled(factor.clamp(0.0, 4.0));
        }
        if let Some(patch) = &changes.corners {
            config.shape_scale = config.shape_scale.patched(patch);
        }
        if let Some(sheet) = &changes.style {
            config.style = config.style.clone().merged(sheet);
        }
        if let Some(elevation) = changes.elevation {
            config.elevation = elevation.sanitized();
        }
        if let Some(f) = changes
            .shadow_strength_factor
            .filter(|f| f.is_finite() && *f >= 0.0)
        {
            config.elevation = config
                .elevation
                .with_shadow_strength(config.elevation.shadow_strength * f);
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
                .with_material(MaterialKind::Glass(crate::GlassKind::Regular)),
        );
        assert_eq!(scoped.contrast(), ContrastLevel::High);
        assert!(
            scoped.glass_slots().is_empty(),
            "high contrast keeps glass off"
        );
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
