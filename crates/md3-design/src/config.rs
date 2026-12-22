//! [`DesignConfig`]: the single place that defines how the library looks.
//!
//! Configuration is plain Rust, checked by the compiler: there
//! is no theme file to parse. The only runtime check is the text scale range,
//! reported by [`DesignConfig::validate`].

use crate::color::{Argb, ContrastLevel, Variant};
use crate::motion::{
    CubicBezier, DurationToken, EasingToken, MotionScheme, MotionSpec, ReducedMotion, SpringPreset,
};
use crate::tokens::{InteractionEffects, StateLayerOpacity, TypographyScale};

use crate::app_style::{
    GroupedSurfacePatch, SlotPatch, StyleSheet, StyleSlot, SurfaceGroup, SurfacePatch,
};
use crate::app_tokens::{AppTokens, TokenValue};
use crate::color_role::{ColorOverrides, ColorRole};
use crate::components::ComponentMetrics;
use crate::fonts::{FontFamily, FontSettings, OpticalSizing};
use crate::metrics::UiDensity;
use crate::shape::{CornerGeometry, ShapeScale};
use crate::tokens::{CornerRole, ElevationConfig};

/// Material 3 baseline seed color (purple `#6750A4`).
pub const MATERIAL3_SEED: Argb = Argb::from_rgb(0x67, 0x50, 0xA4);

/// Who decides whether motion is reduced.
///
/// The system setting a host reads (Windows "Animation effects", macOS
/// "Reduce motion", `prefers-reduced-motion` on the web) is a request. By
/// default the application follows it; it can also force either answer.
/// What a reduced animation does (a short fade or a jump) is a separate
/// choice: [`DesignConfig::reduced_motion_policy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MotionPolicy {
    /// Reduce when the application asked ([`DesignConfig::reduced_motion`])
    /// or the system did.
    #[default]
    FollowSystem,
    /// Always reduce, whatever the system says.
    Reduced,
    /// Never reduce: the system's request is known but not applied.
    Full,
}

/// Everything an application chooses about its appearance. Resolve it with
/// [`DesignTokens::resolve`](crate::DesignTokens::resolve) or hand it to
/// [`ThemeManager::from_config`](crate::ThemeManager::from_config).
///
/// ```
/// use md3_design::{color::Argb, CornerGeometry, DesignConfig, UiDensity};
///
/// let config = DesignConfig::default()
///     .with_seed(Argb::from_rgb(0x00, 0x6A, 0x60))
///     .with_dark(true)
///     .with_density(UiDensity::Compact)
///     .with_shape_family(CornerGeometry::Continuous);
/// assert!(config.validate().is_ok());
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct DesignConfig {
    /// Seed of the dynamic color scheme.
    pub seed: Argb,
    /// Scheme variant (tonal spot, vibrant, expressive…).
    pub variant: Variant,
    /// Contrast level chosen by the application (the system can raise it).
    pub contrast: ContrastLevel,
    /// Dark scheme.
    pub dark: bool,
    /// Colors pinned to single roles, over the scheme generated from the
    /// seed. Ignored under high contrast and forced colors.
    pub colors: ColorOverrides,
    /// Tokens the application registers under its own names (colors and
    /// numbers), read back through the theme.
    pub tokens: AppTokens,
    /// Row and padding density.
    pub density: UiDensity,
    /// Text zoom, finite within `0.5..=3.0`.
    pub text_scale: f32,
    /// Corner family of every surface that does not override it.
    pub shape_family: CornerGeometry,
    /// Radii of the corner scale, in dp.
    pub shape_scale: ShapeScale,
    /// Height and shadow strength of the elevation levels.
    pub elevation: ElevationConfig,
    /// Slot table with group and slot patches: fill, border, material,
    /// elevation and corner of every component part.
    pub style: StyleSheet,
    /// Type scale.
    pub typography: TypographyScale,
    /// Motion scheme: Standard or Expressive springs.
    pub motion: MotionScheme,
    /// Duration and easing tokens, the factor over every duration, and the
    /// springs tuned per preset over the ones of the scheme.
    pub motion_spec: MotionSpec,
    /// Application request to reduce motion (the system can also ask, under
    /// [`MotionPolicy::FollowSystem`]).
    pub reduced_motion: bool,
    /// Whether the system's request counts, or the application forces
    /// an answer. `FollowSystem` by default.
    pub motion_policy: MotionPolicy,
    /// What an animation does while motion is reduced: a short fade
    /// (default) or a jump to its end. Components with built-in motion read
    /// it through the theme; a tween or `MotionProps` with its own
    /// `with_reduced_motion_policy` keeps that choice.
    pub reduced_motion_policy: ReducedMotion,
    /// Whether a change of colors (light and dark, seed, palette) passes from
    /// one to the other instead of switching. On by default; reduced motion
    /// and high contrast always switch.
    pub color_transition: bool,
    /// Application request to avoid translucent materials.
    pub reduced_transparency: bool,
    /// Component sizes at standard density.
    pub components: ComponentMetrics,
    /// Text family, base weight and optical sizing.
    pub font: FontSettings,
    /// Central state-layer opacities (hover, focus, press, drag,
    /// disabled). Every widget reads them from the theme unless it declares a
    /// local override, like a CSS custom property set on `:root`.
    pub state_layers: StateLayerOpacity,
    /// The state layer switch and the press ripple (on or off, color,
    /// opacity, durations) of every pressable component.
    pub interaction: InteractionEffects,
    /// Adjustments of the glass presets, one per variant. Every glass
    /// surface of the variant follows them; a surface can still tune itself.
    pub glass: crate::glass::GlassTunings,
    /// How much glass the app shows, 0 to 1: blur, lens, light and
    /// transparency of every glass surface together. 1 is the preset; 0 is the
    /// opaque surface of reduced transparency.
    pub glass_intensity: f32,
    /// Depth, in dp, of the band in which every scrolling area blurs and
    /// fades its content at an edge with more content beyond it. 0 (the
    /// default) draws none.
    pub scroll_edges: f32,
    /// Internal arrangement of the components (label position of a field,
    /// focus edge, switch thumb…).
    pub anatomy: crate::profile::ComponentAnatomy,
    /// The visual profile each facet of this configuration started from
    /// ([`Self::with_profile`]). A builder called later changes values, not
    /// this record.
    pub profile: crate::profile::ProfileSources,
}

/// A finite depth from 0 to 200 dp; anything else is 0.
pub(crate) fn sanitize_scroll_edges(depth: f32) -> f32 {
    if depth.is_finite() {
        depth.clamp(0.0, 200.0)
    } else {
        0.0
    }
}

impl Default for DesignConfig {
    fn default() -> Self {
        Self {
            seed: MATERIAL3_SEED,
            variant: Variant::TonalSpot,
            contrast: ContrastLevel::Standard,
            dark: false,
            colors: ColorOverrides::NONE,
            tokens: AppTokens::NONE,
            density: UiDensity::Standard,
            text_scale: 1.0,
            shape_family: CornerGeometry::Circular,
            shape_scale: ShapeScale::MATERIAL3,
            elevation: ElevationConfig::MATERIAL3,
            style: StyleSheet::material3(),
            typography: TypographyScale::default(),
            motion: MotionScheme::Standard,
            motion_spec: MotionSpec::MATERIAL3,
            reduced_motion: false,
            motion_policy: MotionPolicy::FollowSystem,
            reduced_motion_policy: ReducedMotion::ShortFade,
            color_transition: true,
            reduced_transparency: false,
            components: ComponentMetrics::MATERIAL3,
            font: FontSettings::default(),
            state_layers: StateLayerOpacity::default(),
            interaction: InteractionEffects::DEFAULT,
            glass: crate::glass::GlassTunings::default(),
            glass_intensity: 1.0,
            scroll_edges: 0.0,
            anatomy: crate::profile::ComponentAnatomy::default(),
            profile: crate::profile::ProfileSources::default(),
        }
    }
}

impl DesignConfig {
    /// Material 3 baseline (same as `Default`).
    pub fn material3() -> Self {
        Self::default()
    }
    /// This configuration with every value in its range, as the `with_*`
    /// builders store them: opacities, ripple, elevation and font settings
    /// sanitized (a value that is not finite takes its baseline), the motion
    /// spec normalized, the corner family never `Inherit`. A theme stores
    /// this form, so a configuration always compares equal to itself.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.state_layers = self.state_layers.sanitized();
        self.interaction = self.interaction.sanitized();
        self.elevation = self.elevation.sanitized();
        self.font = self.font.sanitized();
        self.motion_spec = self.motion_spec.normalized();
        let family = self.shape_family;
        self.with_shape_family(family)
    }
    /// Text scale must be finite and within `0.5..=3.0`.
    pub fn validate(&self) -> Result<(), crate::metrics::UiMetricsError> {
        crate::metrics::UiMetrics::new(self.text_scale, self.density).map(|_| ())
    }
    /// Sets the seed color of the generated scheme.
    pub fn with_seed(mut self, seed: Argb) -> Self {
        self.seed = seed;
        self
    }
    /// Sets the dynamic color variant.
    pub fn with_variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }
    /// Sets the contrast level.
    pub fn with_contrast(mut self, contrast: ContrastLevel) -> Self {
        self.contrast = contrast;
        self
    }
    /// Selects the dark (true) or light (false) scheme.
    pub fn with_dark(mut self, dark: bool) -> Self {
        self.dark = dark;
        self
    }
    /// Pins `role` to an exact color, whatever the seed, the variant and the
    /// scheme (light or dark). The content role of a pinned fill
    /// (`OnPrimary` for `Primary`) stays readable unless it is pinned too;
    /// see [`ColorOverrides`]. Ignored under high contrast and forced colors.
    pub fn with_color(mut self, role: ColorRole, color: Argb) -> Self {
        self.colors.set(role, Some(color));
        self
    }
    /// Replaces every pinned color at once.
    pub fn with_colors(mut self, colors: ColorOverrides) -> Self {
        self.colors = colors;
        self
    }
    /// Registers an application token: an [`Argb`], a [`ColorRole`] (the
    /// color then follows the theme) or an `f32`. Read it back with
    /// [`ThemeManager::token_color`](crate::ThemeManager::token_color) and
    /// [`ThemeManager::token_number`](crate::ThemeManager::token_number).
    pub fn with_token(mut self, name: &'static str, value: impl Into<TokenValue>) -> Self {
        self.tokens.set(name, Some(value.into()));
        self
    }
    /// Replaces every application token at once.
    pub fn with_tokens(mut self, tokens: AppTokens) -> Self {
        self.tokens = tokens;
        self
    }
    /// Sets the UI density.
    pub fn with_density(mut self, density: UiDensity) -> Self {
        self.density = density;
        self
    }
    /// Not validated here; see [`Self::validate`].
    pub fn with_text_scale(mut self, text_scale: f32) -> Self {
        self.text_scale = text_scale;
        self
    }
    /// `Inherit` is stored as `Circular`, the root cannot inherit.
    pub fn with_shape_family(mut self, family: CornerGeometry) -> Self {
        self.shape_family = if family == CornerGeometry::Inherit {
            CornerGeometry::Circular
        } else {
            family
        };
        self
    }
    /// Replaces the corner scale.
    pub fn with_shape_scale(mut self, scale: ShapeScale) -> Self {
        self.shape_scale = scale;
        self
    }
    /// Sets one radius of the scale, in dp (`Full` has no value; invalid is ignored).
    pub fn with_corner(mut self, role: CornerRole, dp: f32) -> Self {
        self.shape_scale = self.shape_scale.with_corner(role, dp);
        self
    }
    /// Replaces the elevation config.
    pub fn with_elevation_config(mut self, elevation: ElevationConfig) -> Self {
        self.elevation = elevation.sanitized();
        self
    }
    /// Patches the surface rule of a group of slots.
    pub fn with_surface_group(mut self, group: SurfaceGroup, patch: SurfacePatch) -> Self {
        self.style = self.style.with_group(group, patch);
        self
    }
    /// Patches one slot.
    pub fn with_slot_style(mut self, slot: StyleSlot, patch: SlotPatch) -> Self {
        self.style = self.style.with_slot(slot, patch);
        self
    }
    /// What the slots of `group` change in the state `kind`.
    pub fn with_group_state(
        mut self,
        group: SurfaceGroup,
        kind: crate::app_style::StateKind,
        patch: crate::app_style::StatePatch,
    ) -> Self {
        self.style = self.style.with_group_state(group, kind, patch);
        self
    }
    /// What `slot` changes in the state `kind`.
    pub fn with_slot_state(
        mut self,
        slot: StyleSlot,
        kind: crate::app_style::StateKind,
        patch: crate::app_style::StatePatch,
    ) -> Self {
        self.style = self.style.with_slot_state(slot, kind, patch);
        self
    }
    /// Applies a patch aimed at a group, or at every group.
    pub fn with_grouped_surface(mut self, grouped: GroupedSurfacePatch) -> Self {
        self.style = self.style.with_grouped(grouped);
        self
    }
    /// Sets the type scale.
    pub fn with_typography(mut self, typography: TypographyScale) -> Self {
        self.typography = typography;
        self
    }
    /// Sets the spring scheme (standard or expressive).
    pub fn with_motion(mut self, motion: MotionScheme) -> Self {
        self.motion = motion;
        self
    }
    /// Replaces the duration and easing tokens, the duration scale and the
    /// tuned springs at once.
    pub fn with_motion_spec(mut self, spec: MotionSpec) -> Self {
        self.motion_spec = spec;
        self
    }
    /// Seconds the duration `token` lasts (before the duration scale).
    pub fn with_duration(mut self, token: DurationToken, seconds: f32) -> Self {
        self.motion_spec = self.motion_spec.with_duration(token, seconds);
        self
    }
    /// The curve of the easing `token`.
    pub fn with_easing(mut self, token: EasingToken, curve: CubicBezier) -> Self {
        self.motion_spec = self.motion_spec.with_easing(token, curve);
        self
    }
    /// Stiffness and damping ratio of the spring of `preset`, over the ones
    /// of the motion scheme.
    pub fn with_spring(mut self, preset: SpringPreset, stiffness: f32, damping_ratio: f32) -> Self {
        self.motion_spec = self
            .motion_spec
            .with_spring(preset, stiffness, damping_ratio);
        self
    }
    /// Factor over every token duration (`0.5` runs twice as fast).
    pub fn with_duration_scale(mut self, scale: f32) -> Self {
        self.motion_spec = self.motion_spec.with_duration_scale(scale);
        self
    }
    /// Seconds the short fade of reduced motion lasts, limited to `0..=60`
    /// (`0` lands at once).
    pub fn with_reduced_fade(mut self, seconds: f32) -> Self {
        self.motion_spec = self.motion_spec.with_reduced_fade(seconds);
        self
    }
    /// Requests reduced motion (under [`MotionPolicy::FollowSystem`]; the
    /// system can also ask). To force an answer either way, use
    /// [`Self::with_motion_policy`].
    pub fn with_reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced_motion = reduced;
        self
    }
    /// Whether motion ends up reduced, given whether the system asked
    /// for it: `Reduced` and `Full` answer on their own; `FollowSystem` reduces
    /// when the application ([`Self::reduced_motion`]) or the system asked.
    pub fn resolves_reduced_motion(&self, system_requests: bool) -> bool {
        match self.motion_policy {
            MotionPolicy::FollowSystem => self.reduced_motion || system_requests,
            MotionPolicy::Reduced => true,
            MotionPolicy::Full => false,
        }
    }
    /// Follows the system's request, or forces motion reduced or full.
    pub fn with_motion_policy(mut self, policy: MotionPolicy) -> Self {
        self.motion_policy = policy;
        self
    }
    /// Whether a change of colors passes from one to the other (on by default).
    #[must_use]
    pub fn with_color_transition(mut self, enabled: bool) -> Self {
        self.color_transition = enabled;
        self
    }
    /// What an animation does while motion is reduced (a short fade
    /// by default; `JumpToEnd` lands at once).
    pub fn with_reduced_motion_policy(mut self, policy: ReducedMotion) -> Self {
        self.reduced_motion_policy = policy;
        self
    }
    /// Requests reduced transparency.
    pub fn with_reduced_transparency(mut self, reduced: bool) -> Self {
        self.reduced_transparency = reduced;
        self
    }
    /// Replaces the component size tokens.
    pub fn with_components(mut self, components: ComponentMetrics) -> Self {
        self.components = components;
        self
    }
    /// Primary text family (default [`FontFamily::Geist`]).
    pub fn with_font_family(mut self, family: FontFamily) -> Self {
        self.font.family = family;
        self
    }
    /// Optical sizing curves, or [`OpticalSizing::disabled`].
    pub fn with_optical_sizing(mut self, optical: OpticalSizing) -> Self {
        self.font.optical = optical;
        self
    }
    /// Base weight on the `wght` axis, clamped to 100..=900 (default 400).
    pub fn with_font_weight(mut self, weight: u16) -> Self {
        self.font.weight = weight.clamp(100, 900);
        self
    }
    /// Sets the central state-layer opacities read by every widget
    /// that does not override them locally.
    pub fn with_state_layers(mut self, state_layers: StateLayerOpacity) -> Self {
        self.state_layers = state_layers.sanitized();
        self
    }
    /// Sets the state layer switch and the press ripple of every pressable
    /// component. With the state layer off, hover, focus, press and drag
    /// tint nothing; disabled controls keep their look.
    pub fn with_interaction_effects(mut self, effects: InteractionEffects) -> Self {
        self.interaction = effects.sanitized();
        self
    }
    /// Sets the press ripple (on or off, color, opacity, durations).
    pub fn with_ripple(mut self, ripple: crate::tokens::RippleStyle) -> Self {
        self.interaction = self.interaction.with_ripple(ripple);
        self
    }
    /// Turns the state layer (the hover, focus, press and drag tint) on or
    /// off.
    pub fn with_state_layer(mut self, state_layer: bool) -> Self {
        self.interaction.state_layer = state_layer;
        self
    }
    /// Adjusts the glass preset of `variant` for the whole app (values are
    /// limited to their range). Surfaces of the variant follow it; reduced
    /// transparency and high contrast still win.
    pub fn with_glass_tuning(
        mut self,
        variant: crate::glass::GlassVariant,
        tuning: crate::glass::GlassTuning,
    ) -> Self {
        self.glass.set(variant, tuning);
        self
    }
    /// How much glass the app shows (0 to 1, see [`Self::glass_intensity`]).
    #[must_use]
    pub fn with_glass_intensity(mut self, intensity: f32) -> Self {
        self.glass_intensity = crate::glass::sanitize_intensity(intensity);
        self
    }
    /// The band at the edges of every scrolling area, in dp (see
    /// [`Self::scroll_edges`]). An area with an edge effect of its own keeps it.
    #[must_use]
    pub fn with_scroll_edges(mut self, depth: f32) -> Self {
        self.scroll_edges = sanitize_scroll_edges(depth);
        self
    }
    /// Every facet of `profile`: shape, surface, measures, anatomy, motion,
    /// material and typography. Colors, text scale, accessibility requests
    /// and application tokens stay. Call it first: the builders called after
    /// it apply on top.
    #[must_use]
    pub fn with_profile(self, profile: &crate::profile::VisualProfile) -> Self {
        profile.apply(self)
    }
    /// Sets the internal arrangement of the components.
    #[must_use]
    pub fn with_anatomy(mut self, anatomy: crate::profile::ComponentAnatomy) -> Self {
        self.anatomy = anatomy;
        self
    }
    /// Replaces every font setting at once.
    pub fn with_font_settings(mut self, font: FontSettings) -> Self {
        self.font = font.sanitized();
        self
    }
}
