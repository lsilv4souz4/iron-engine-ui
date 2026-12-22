//! # Theme override for a part of the screen
//!
//! A [`ThemeOverride`] lists what a subtree changes in the theme it inherits:
//! the dark or light scheme, the seed color (the scheme is regenerated), the
//! variant, the contrast level, the density, the text scale, the state-layer
//! opacities, colors pinned to single roles, application tokens, the motion
//! tokens. Everything left `None` is
//! inherited, like a CSS custom property that an element does not redefine.
//! A subtree can also give up what it inherits: release a pinned role back
//! to the generated scheme, remove an application token.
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
use crate::app_tokens::{AppTokens, TokenValue};
use crate::color::{Argb, ContrastLevel, Variant};
use crate::color_role::{ColorOverrides, ColorRole};
use crate::motion::{
    CubicBezier, DurationToken, EasingToken, MotionScheme, MotionSpec, SpringPreset,
};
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
    /// A visual profile for the subtree: every facet of it replaces the
    /// inherited one, and the other fields of this override apply on top.
    pub profile: Option<Box<crate::profile::VisualProfile>>,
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
    /// Colors pinned to single roles in the subtree, over the inherited pins.
    /// Ignored under high contrast and forced colors.
    pub colors: Option<ColorOverrides>,
    /// Roles the subtree gives back to the generated scheme: an inherited
    /// pin of one of them is dropped. [`Self::colors`] is applied after, so
    /// a role in both ends pinned.
    pub unpinned_colors: Vec<ColorRole>,
    /// Application tokens of the subtree, over the inherited ones: a name in
    /// both takes the value given here.
    pub tokens: Option<AppTokens>,
    /// Inherited application tokens the subtree removes. [`Self::tokens`] is
    /// applied after, so a name in both ends registered.
    pub removed_tokens: Vec<&'static str>,
    /// Spring scheme of the subtree.
    pub motion_scheme: Option<MotionScheme>,
    /// Duration and easing tokens, duration scale and tuned springs of the
    /// subtree: the entries set here go over the inherited ones.
    pub motion: Option<Box<MotionSpec>>,
    /// Turns the state layer (the hover, focus, press and drag tint) on or
    /// off in the subtree.
    pub state_layer: Option<bool>,
    /// What the subtree changes in the press ripple (off, color, opacity,
    /// durations), over the inherited one.
    pub ripple: Option<crate::tokens::RipplePatch>,
    /// How much glass the subtree shows, 0 (opaque) to 1 (the preset).
    pub glass_intensity: Option<f32>,
    /// Depth of the band at the edges of the scrolling areas of the subtree,
    /// in dp; 0 draws none.
    pub scroll_edges: Option<f32>,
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
    /// A visual profile for the subtree; the other changes apply on top.
    pub fn with_profile(mut self, profile: &crate::profile::VisualProfile) -> Self {
        self.profile = Some(Box::new(profile.clone()));
        self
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
    /// How much glass the subtree shows, 0 (opaque) to 1 (the preset).
    pub fn with_glass_intensity(mut self, intensity: f32) -> Self {
        self.glass_intensity = Some(crate::glass::sanitize_intensity(intensity));
        self
    }
    /// The band at the edges of the scrolling areas of the subtree, in dp.
    pub fn with_scroll_edges(mut self, depth: f32) -> Self {
        self.scroll_edges = Some(crate::config::sanitize_scroll_edges(depth));
        self
    }
    /// Turns the state layer on or off.
    pub fn with_state_layer(mut self, state_layer: bool) -> Self {
        self.state_layer = Some(state_layer);
        self
    }
    /// Changes of the press ripple; several calls accumulate.
    pub fn with_ripple(mut self, ripple: crate::tokens::RipplePatch) -> Self {
        self.ripple = Some(ripple.merged_over(self.ripple.unwrap_or_default()));
        self
    }
    /// No press ripple.
    pub fn without_ripple(self) -> Self {
        self.with_ripple(crate::tokens::RipplePatch::OFF)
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
    /// What every slot changes in the state `kind`, merged over earlier
    /// patches.
    pub fn with_state(
        self,
        kind: crate::app_style::StateKind,
        patch: crate::app_style::StatePatch,
    ) -> Self {
        self.edit_style(|s| s.with_all_groups_state(kind, patch))
    }
    /// What the slots of `group` change in the state `kind`.
    pub fn with_state_in(
        self,
        group: SurfaceGroup,
        kind: crate::app_style::StateKind,
        patch: crate::app_style::StatePatch,
    ) -> Self {
        self.edit_style(|s| s.with_group_state(group, kind, patch))
    }
    /// What `slot` changes in the state `kind`.
    pub fn with_slot_state(
        self,
        slot: StyleSlot,
        kind: crate::app_style::StateKind,
        patch: crate::app_style::StatePatch,
    ) -> Self {
        self.edit_style(|s| s.with_slot_state(slot, kind, patch))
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
    /// Pins `role` to an exact color in the subtree (see
    /// [`ColorOverrides`]).
    pub fn with_color(mut self, role: ColorRole, color: Argb) -> Self {
        self.unpinned_colors.retain(|r| *r != role);
        self.colors = Some(self.colors.unwrap_or_default().with(role, color));
        self
    }
    /// Replaces every color this override pins; they go over the inherited
    /// pins like the ones of [`Self::with_color`].
    pub fn with_colors(mut self, colors: ColorOverrides) -> Self {
        self.unpinned_colors
            .retain(|role| colors.get(*role).is_none());
        self.colors = (!colors.is_empty()).then_some(colors);
        self
    }
    /// Gives `role` back to the generated scheme in the subtree: a pin it
    /// would inherit is dropped, and so is one set earlier on this override.
    pub fn without_color(mut self, role: ColorRole) -> Self {
        if let Some(colors) = &mut self.colors {
            colors.set(role, None);
            if colors.is_empty() {
                self.colors = None;
            }
        }
        if !self.unpinned_colors.contains(&role) {
            self.unpinned_colors.push(role);
        }
        self
    }
    /// Sets the application token `name` in the subtree.
    pub fn with_token(mut self, name: &'static str, value: impl Into<TokenValue>) -> Self {
        self.removed_tokens.retain(|n| *n != name);
        self.tokens = Some(self.tokens.take().unwrap_or_default().with(name, value));
        self
    }
    /// Replaces every application token this override sets; they go over the
    /// inherited ones like the ones of [`Self::with_token`].
    pub fn with_tokens(mut self, tokens: AppTokens) -> Self {
        self.removed_tokens
            .retain(|name| tokens.get(name).is_none());
        self.tokens = (!tokens.is_empty()).then_some(tokens);
        self
    }
    /// Removes the application token `name` in the subtree: the one it would
    /// inherit, and one set earlier on this override.
    pub fn without_token(mut self, name: &'static str) -> Self {
        if let Some(tokens) = &mut self.tokens {
            tokens.set(name, None);
            if tokens.is_empty() {
                self.tokens = None;
            }
        }
        if !self.removed_tokens.contains(&name) {
            self.removed_tokens.push(name);
        }
        self
    }
    /// Spring scheme (standard or expressive).
    pub fn with_motion_scheme(mut self, scheme: MotionScheme) -> Self {
        self.motion_scheme = Some(scheme);
        self
    }
    fn edit_motion(mut self, edit: impl FnOnce(MotionSpec) -> MotionSpec) -> Self {
        let spec = self.motion.take().map_or_else(MotionSpec::default, |b| *b);
        self.motion = Some(Box::new(edit(spec)));
        self
    }
    /// Motion entries laid over the inherited ones: only what `spec` set.
    pub fn with_motion_spec(self, spec: MotionSpec) -> Self {
        self.edit_motion(|s| s.merged(&spec))
    }
    /// Seconds the duration `token` lasts (before the duration scale).
    pub fn with_duration(self, token: DurationToken, seconds: f32) -> Self {
        self.edit_motion(|s| s.with_duration(token, seconds))
    }
    /// The curve of the easing `token`.
    pub fn with_easing(self, token: EasingToken, curve: CubicBezier) -> Self {
        self.edit_motion(|s| s.with_easing(token, curve))
    }
    /// Stiffness and damping ratio of the spring of `preset`.
    pub fn with_spring(self, preset: SpringPreset, stiffness: f32, damping_ratio: f32) -> Self {
        self.edit_motion(|s| s.with_spring(preset, stiffness, damping_ratio))
    }
    /// Factor over every token duration; it replaces the inherited factor.
    pub fn with_duration_scale(self, scale: f32) -> Self {
        self.edit_motion(|s| s.with_duration_scale(scale))
    }
    /// Seconds the short fade of reduced motion lasts.
    pub fn with_reduced_fade(self, seconds: f32) -> Self {
        self.edit_motion(|s| s.with_reduced_fade(seconds))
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
        if let Some(profile) = &changes.profile {
            config = profile.apply(config);
        }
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
        if let Some(intensity) = changes.glass_intensity {
            config.glass_intensity = crate::glass::sanitize_intensity(intensity);
        }
        if let Some(depth) = changes.scroll_edges {
            config.scroll_edges = crate::config::sanitize_scroll_edges(depth);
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
        for role in &changes.unpinned_colors {
            config.colors.set(*role, None);
        }
        if let Some(colors) = &changes.colors {
            config.colors = config.colors.merged(colors);
        }
        for name in &changes.removed_tokens {
            config.tokens.set(name, None);
        }
        if let Some(tokens) = &changes.tokens {
            config.tokens = config.tokens.merged(tokens);
        }
        if let Some(scheme) = changes.motion_scheme {
            config.motion = scheme;
        }
        if let Some(spec) = &changes.motion {
            config.motion_spec = config.motion_spec.merged(spec);
        }
        if let Some(state_layer) = changes.state_layer {
            config.interaction.state_layer = state_layer;
        }
        if let Some(ripple) = &changes.ripple {
            config.interaction.ripple = ripple.over(config.interaction.ripple);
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
