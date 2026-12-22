//! # Theme manager
//!
//! Keeps the application's [`DesignConfig`], the system preferences reported
//! by the host, and the [`DesignTokens`] resolved from both. Components read
//! the tokens; the setters below change the configuration and re-resolve.
//!
//! ```
//! use md3_design::{color::ContrastLevel, DesignConfig, SystemUiPreferences, ThemeManager};
//!
//! let mut theme = ThemeManager::from_config(DesignConfig::default().with_dark(true))?;
//! assert!(theme.is_dark());
//! // The system asks for high contrast: color roles are recomputed.
//! theme.set_system_preferences(SystemUiPreferences {
//!     high_contrast: Some(true),
//!     ..Default::default()
//! });
//! assert_eq!(theme.contrast(), ContrastLevel::High);
//! assert!(theme.reduced_transparency());
//! # Ok::<(), md3_design::UiMetricsError>(())
//! ```

use crate::color::{Argb, ContrastLevel, DynamicScheme, Variant};
use crate::motion::{
    CubicBezier, DurationToken, EasingToken, MotionScheme, MotionSpec, ReducedMotion, SpringPreset,
};
use crate::tokens::StateLayerOpacity;

use crate::app_tokens::{AppTokens, TokenValue};
use crate::color_role::{ColorOverrides, ColorRole};
use crate::components::ComponentMetrics;
use crate::config::{DesignConfig, MotionPolicy};
use crate::design_tokens::{color_scheme, DesignTokens, MotionTokens};
use crate::metrics::{UiDensity, UiMetrics, UiMetricsError};
use crate::shape::CornerGeometry;
use crate::theme_fade::ColorFade;

/// Unknown native preference values preserve application choices.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SystemUiPreferences {
    /// High contrast requested by the system.
    pub high_contrast: Option<bool>,
    /// Animations enabled in the system.
    pub animations: Option<bool>,
    /// Transparency effects enabled in the system.
    pub transparency: Option<bool>,
    /// Text size requested in the system, as a percentage (`100` = 100%).
    /// Multiplies the application's text scale, without replacing it.
    pub text_scale_percent: Option<u16>,
}

impl SystemUiPreferences {
    /// System text factor (`1.0` when unknown).
    pub fn text_factor(&self) -> f32 {
        self.text_scale_percent
            .map_or(1.0, |p| f32::from(p.clamp(50, 300)) / 100.0)
    }
}

/// Theme of a widget tree: configuration + system preferences + tokens.
#[derive(Debug, Clone, Default)]
pub struct ThemeManager {
    config: DesignConfig,
    system: SystemUiPreferences,
    tokens: DesignTokens,
    /// A change of colors on its way: `tokens.color` is then in between.
    fade: Option<Box<ColorFade>>,
    /// The effective configuration (system preferences applied) the
    /// tokens were resolved from. A rebuild that arrives at the same one
    /// changed nothing: it resolves nothing and keeps the revision.
    resolved: DesignConfig,
    revision: Revision,
    /// Text and layout direction (LTR by default).
    direction: TextDirection,
    /// BCP 47 tag of the interface locale (en-US by default).
    locale_tag: LocaleTag,
    /// Degrees the light on glass is turned by, beyond its own angle.
    light_turn: f32,
}

/// Two themes are equal when they hold the same state. The tokens are a pure
/// function of the configuration, the system preferences and the direction,
/// so they are not walked (the slot table alone has hundreds of entries): a
/// theme that is a clone of the other, unchanged since, answers by its
/// revision alone.
impl PartialEq for ThemeManager {
    fn eq(&self, other: &Self) -> bool {
        self.revision.0 == other.revision.0
            || (self.config == other.config
                && self.system == other.system
                && self.resolved == other.resolved
                && self.tokens.metrics == other.tokens.metrics
                && self.light_turn == other.light_turn
                && self.direction == other.direction
                && self.locale_tag == other.locale_tag)
    }
}

/// Text and layout direction. `Ltr` is the default; `Rtl` mirrors arrows
/// and horizontal positions of the widgets that read [`ThemeManager::text_direction`]
/// (or `CssContext::direction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextDirection {
    /// Left to right.
    #[default]
    Ltr,
    /// Right to left.
    Rtl,
}

impl TextDirection {
    /// `true` for `Rtl`.
    pub fn is_rtl(self) -> bool {
        self == TextDirection::Rtl
    }
}

/// Interface locale tag. The `Locale` type lives in `iron-engine-core`; the theme
/// stores only the canonical tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LocaleTag(&'static str);

impl Default for LocaleTag {
    fn default() -> Self {
        LocaleTag("en-US")
    }
}

/// Identifies one resolved state of the tokens. Bookkeeping, not theme state:
/// two managers with the same configuration compare equal.
///
/// Numbers come from one process-wide counter, so a revision names a
/// single state across every manager (the window theme, the themes derived
/// by `ThemeScope`): caches keyed on it never mix two themes. A clone keeps
/// the revision, since it holds the same state.
#[derive(Debug, Clone, Copy)]
struct Revision(u64);

impl Revision {
    fn fresh() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for Revision {
    fn default() -> Self {
        Self::fresh()
    }
}

impl PartialEq for Revision {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl ThemeManager {
    /// Changes whenever any resolved value (colors, metrics, shape, motion)
    /// may have changed. Retained paint caches key on it. Unique in
    /// the process: two managers share a revision only when one is a clone of
    /// the other, unchanged since.
    pub fn revision(&self) -> u64 {
        self.revision.0
    }

    /// Creates a theme from a seed color, scheme and contrast level.
    pub fn new(seed_color: Argb, is_dark: bool, contrast: ContrastLevel) -> Self {
        let config = DesignConfig::default()
            .with_seed(seed_color)
            .with_dark(is_dark)
            .with_contrast(contrast);
        Self {
            tokens: DesignTokens::resolve_valid(
                &config,
                UiMetrics::default(),
                color_scheme(&config),
                None,
            ),
            fade: None,
            resolved: config.clone(),
            config,
            system: SystemUiPreferences::default(),
            revision: Revision::default(),
            direction: TextDirection::Ltr,
            locale_tag: LocaleTag::default(),
            light_turn: 0.0,
        }
    }

    /// Theme resolved from a complete configuration.
    pub fn from_config(config: DesignConfig) -> Result<Self, UiMetricsError> {
        let mut theme = Self::default();
        theme.set_config(config)?;
        Ok(theme)
    }

    /// The application's configuration (without system overrides).
    pub fn config(&self) -> &DesignConfig {
        &self.config
    }

    /// Replaces the whole configuration; fails only on an invalid text scale.
    /// The values are stored in their ranges, as the single setters store
    /// them (a field of `config` written directly may hold anything), so a
    /// configuration always compares equal to itself and a later change
    /// that changes nothing keeps the revision.
    pub fn set_config(&mut self, config: DesignConfig) -> Result<(), UiMetricsError> {
        let metrics = UiMetrics::new(config.text_scale, config.density)?;
        self.config = config.sanitized();
        self.rebuild(metrics);
        Ok(())
    }

    /// Resolved tokens, including the system preferences.
    pub fn tokens(&self) -> &DesignTokens {
        &self.tokens
    }

    /// Component sizes at standard density.
    pub fn component_metrics(&self) -> &ComponentMetrics {
        &self.tokens.components
    }

    /// Internal arrangement of the components.
    pub fn anatomy(&self) -> &crate::profile::ComponentAnatomy {
        &self.config.anatomy
    }

    /// The profile each facet of the configuration started from.
    pub fn profile(&self) -> crate::profile::ProfileSources {
        self.config.profile
    }

    /// Applies every facet of `profile` to the live theme, keeping colors,
    /// text scale and accessibility requests.
    pub fn set_profile(&mut self, profile: &crate::profile::VisualProfile) {
        let config = profile.apply(self.config.clone());
        // Only an invalid text scale fails, and a profile does not touch it.
        let _ = self.set_config(config);
    }

    /// Changes the component sizes of every widget that reads the theme.
    pub fn set_component_metrics(&mut self, components: ComponentMetrics) {
        self.config.components = components;
        self.rebuild(self.tokens.metrics);
    }

    /// Merges the preferences over the stored ones; true when something changed.
    pub fn set_system_preferences(&mut self, preferences: SystemUiPreferences) -> bool {
        let preferences = SystemUiPreferences {
            high_contrast: preferences.high_contrast.or(self.system.high_contrast),
            animations: preferences.animations.or(self.system.animations),
            transparency: preferences.transparency.or(self.system.transparency),
            text_scale_percent: preferences
                .text_scale_percent
                .or(self.system.text_scale_percent),
        };
        if self.system == preferences {
            return false;
        }
        self.system = preferences;
        self.rebuild(self.tokens.metrics);
        true
    }
    /// Metrics (text scale, density, component sizes) resolved by the theme.
    pub fn ui_metrics(&self) -> UiMetrics {
        self.tokens.metrics
    }
    /// Adopts the text scale and density of `metrics`. Component sizes stay
    /// the ones of the configuration (see [`Self::set_component_metrics`]).
    ///
    /// The text scale of `metrics` is the *effective* one (what `ui_metrics()`
    /// returns, system factor included). It is adopted only when it differs
    /// from the current effective scale, and then the system factor is divided
    /// out to get the application's own scale: handing `ui_metrics()` back
    /// (with another density, say) never compounds the system factor.
    pub fn set_ui_metrics(&mut self, metrics: UiMetrics) {
        if (metrics.text_scale() - self.tokens.metrics.text_scale()).abs() > f32::EPSILON {
            let factor = self.system.text_factor();
            // The application's own scale stays in its valid range
            // (the system factor can be 0.5: 3.0 / 0.5 would store 6.0, which
            // no configuration accepts).
            self.config.text_scale = (metrics.text_scale() / factor).clamp(0.5, 3.0);
        }
        self.config.density = metrics.density();
        self.rebuild(metrics);
    }
    /// Text zoom changes logical typography, not monitor DPI or icon size.
    pub fn set_text_scale(&mut self, scale: f32) -> Result<(), UiMetricsError> {
        let metrics = self.tokens.metrics.with_text_scale(scale)?;
        self.config.text_scale = scale;
        self.rebuild(metrics);
        Ok(())
    }
    /// Sets the UI density.
    pub fn set_density(&mut self, density: UiDensity) {
        self.config.density = density;
        self.rebuild(self.tokens.metrics.with_density(density));
    }
    /// Forgets every system preference.
    pub fn clear_system_preferences(&mut self) {
        self.system = Default::default();
        self.rebuild(self.tokens.metrics);
    }
    /// Stored system preferences.
    pub fn system_preferences(&self) -> SystemUiPreferences {
        self.system
    }
    /// Requests reduced motion (the system can also request it).
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.config.reduced_motion = reduced;
        self.rebuild(self.tokens.metrics);
    }
    /// Text and layout direction of the interface.
    pub fn text_direction(&self) -> TextDirection {
        self.direction
    }
    /// Changes the direction. Widgets mirror arrows and positions on the next
    /// layout; the revision changes to invalidate the retained paint.
    pub fn set_text_direction(&mut self, direction: TextDirection) {
        if self.direction != direction {
            self.direction = direction;
            self.revision = Revision::fresh();
        }
    }
    /// BCP 47 tag of the interface locale ("en-US" by default).
    /// `iron_engine_core::locale::Locale::of_theme` resolves it.
    pub fn locale_tag(&self) -> &'static str {
        self.locale_tag.0
    }
    /// Changes the interface locale (fixed texts of the widgets).
    pub fn set_locale_tag(&mut self, tag: &'static str) {
        if self.locale_tag.0 != tag {
            self.locale_tag = LocaleTag(tag);
            self.revision = Revision::fresh();
        }
    }
    /// Effective reduced motion: the application's request or the system's,
    /// filtered by [`Self::motion_policy`].
    pub fn reduced_motion(&self) -> bool {
        self.tokens.motion.reduced
    }
    /// Whether the system asked for less motion (Windows "Animation
    /// effects" off, macOS "Reduce motion", `prefers-reduced-motion`), whatever
    /// the application's policy makes of it.
    pub fn system_requests_reduced_motion(&self) -> bool {
        self.system.animations == Some(false)
    }
    /// Who decides whether motion is reduced (`FollowSystem` by default).
    pub fn motion_policy(&self) -> MotionPolicy {
        self.config.motion_policy
    }
    /// Follows the system's request, or forces motion reduced or full.
    /// `Full` lets an application animate even when the system asks for less,
    /// which is the right call only when the setting is not an accessibility
    /// preference of the user (see the guide, "Animation").
    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        if self.config.motion_policy == policy {
            return;
        }
        self.config.motion_policy = policy;
        self.rebuild(self.tokens.metrics);
    }
    /// What an animation does while motion is reduced.
    pub fn reduced_motion_policy(&self) -> ReducedMotion {
        self.tokens.motion.reduced_policy
    }
    /// A short fade (default) or a jump to the end while motion is
    /// reduced. Components with built-in motion follow it; a tween or
    /// `MotionProps` with its own `with_reduced_motion_policy` keeps that.
    pub fn set_reduced_motion_policy(&mut self, policy: ReducedMotion) {
        if self.config.reduced_motion_policy == policy {
            return;
        }
        self.config.reduced_motion_policy = policy;
        self.rebuild(self.tokens.metrics);
    }
    /// Spring scheme in use.
    pub fn motion_scheme(&self) -> MotionScheme {
        self.config.motion
    }
    /// Sets the spring scheme.
    pub fn set_motion_scheme(&mut self, scheme: MotionScheme) {
        self.config.motion = scheme;
        self.rebuild(self.tokens.metrics);
    }
    /// Resolved motion: the scheme, the duration and easing tokens, the
    /// springs, and whether motion is reduced.
    pub fn motion(&self) -> MotionTokens {
        self.tokens.motion
    }
    /// The duration and easing tokens, the duration scale and the tuned
    /// springs of the application.
    pub fn motion_spec(&self) -> MotionSpec {
        self.config.motion_spec
    }
    /// Replaces the duration and easing tokens, the duration scale and the
    /// tuned springs at once (`MotionSpec::default()` goes back to the
    /// Material 3 table). The spec is stored
    /// [`normalized`](MotionSpec::normalized): an entry set to its Material 3
    /// value is the same as an entry not set. The revision changes only if
    /// the value does.
    pub fn set_motion_spec(&mut self, spec: MotionSpec) {
        let spec = spec.normalized();
        if self.config.motion_spec != spec {
            self.config.motion_spec = spec;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// Seconds the duration `token` lasts, the duration scale applied.
    pub fn duration(&self, token: DurationToken) -> f32 {
        self.tokens.motion.duration(token)
    }
    /// Sets the seconds the duration `token` lasts (before the scale).
    pub fn set_duration(&mut self, token: DurationToken, seconds: f32) {
        self.set_motion_spec(self.config.motion_spec.with_duration(token, seconds));
    }
    /// The curve of the easing `token`.
    pub fn easing(&self, token: EasingToken) -> CubicBezier {
        self.tokens.motion.easing(token)
    }
    /// Sets the curve of the easing `token`.
    pub fn set_easing(&mut self, token: EasingToken, curve: CubicBezier) {
        self.set_motion_spec(self.config.motion_spec.with_easing(token, curve));
    }
    /// Stiffness and damping ratio of the spring of `preset`: the tuned ones,
    /// or the ones of the motion scheme.
    pub fn spring(&self, preset: SpringPreset) -> (f32, f32) {
        self.tokens.motion.spring(preset)
    }
    /// Tunes the spring of `preset` with `Some((stiffness, damping_ratio))`,
    /// or gives it back to the motion scheme with `None`.
    pub fn set_spring(&mut self, preset: SpringPreset, params: Option<(f32, f32)>) {
        let spec = self.config.motion_spec;
        self.set_motion_spec(match params {
            Some((stiffness, damping_ratio)) => spec.with_spring(preset, stiffness, damping_ratio),
            None => spec.without_spring(preset),
        });
    }
    /// Factor over every token duration.
    pub fn duration_scale(&self) -> f32 {
        self.tokens.motion.duration_scale()
    }
    /// Sets the factor over every token duration (`0.5` runs twice as fast).
    pub fn set_duration_scale(&mut self, scale: f32) {
        self.set_motion_spec(self.config.motion_spec.with_duration_scale(scale));
    }
    /// Seconds the short fade of reduced motion lasts.
    pub fn reduced_fade(&self) -> f32 {
        self.tokens.motion.reduced_fade()
    }
    /// Sets the seconds the short fade of reduced motion lasts, limited to
    /// `0..=60` (`0` lands at once).
    pub fn set_reduced_fade(&mut self, seconds: f32) {
        self.set_motion_spec(self.config.motion_spec.with_reduced_fade(seconds));
    }
    /// Central state-layer opacities, the single source widgets read
    /// unless they declare a local override. With the state layer turned
    /// off ([`Self::set_state_layer`]) hover, focus, press and drag are zero
    /// here; the configured values stay in `config().state_layers`.
    pub fn state_layers(&self) -> StateLayerOpacity {
        self.tokens.state
    }
    /// The state layer switch and the press ripple in force.
    pub fn interaction_effects(&self) -> crate::tokens::InteractionEffects {
        self.tokens.effects
    }
    /// Changes the state layer switch and the press ripple together; the
    /// revision changes only if the value does.
    pub fn set_interaction_effects(&mut self, effects: crate::tokens::InteractionEffects) {
        let effects = effects.sanitized();
        if self.config.interaction != effects {
            self.config.interaction = effects;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// The press ripple in force.
    pub fn ripple(&self) -> crate::tokens::RippleStyle {
        self.tokens.effects.ripple
    }
    /// Changes the press ripple (on or off, color, opacity, durations).
    pub fn set_ripple(&mut self, ripple: crate::tokens::RippleStyle) {
        self.set_interaction_effects(self.config.interaction.with_ripple(ripple));
    }
    /// Whether hover, focus, press and drag tint the components.
    pub fn state_layer(&self) -> bool {
        self.tokens.effects.state_layer
    }
    /// Turns the state layer on or off. Off, [`Self::state_layers`] gives
    /// zero for hover, focus, press and drag; disabled controls keep their
    /// look.
    pub fn set_state_layer(&mut self, state_layer: bool) {
        self.set_interaction_effects(self.config.interaction.with_state_layer(state_layer));
    }
    /// The color a ripple with `style` paints over content of color
    /// `content`: the style's color, or `content` when it has none and under
    /// high contrast and forced colors.
    pub fn ripple_color(&self, style: &crate::tokens::RippleStyle, content: Argb) -> Argb {
        match style.color {
            Some(color) if !self.style_filter().plain => color.color(&self.tokens.color),
            _ => content,
        }
    }
    /// Changes the central state-layer opacities. Bumps the revision
    /// (retained paint is redrawn) only when the value changed.
    pub fn set_state_layers(&mut self, state_layers: StateLayerOpacity) {
        let state_layers = state_layers.sanitized();
        if self.config.state_layers != state_layers {
            self.config.state_layers = state_layers;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// The app-level tuning of the glass preset of `variant`.
    pub fn glass_tuning(&self, variant: crate::glass::GlassVariant) -> crate::glass::GlassTuning {
        self.config.glass.get(variant)
    }
    /// Degrees the light on every glass surface is turned by, beyond the
    /// angle of the surface: the host sets it as the device tilts.
    pub fn light_turn(&self) -> f32 {
        self.light_turn
    }
    /// Turns the light on every glass surface; the revision changes to
    /// invalidate the retained paint. Layout stays.
    pub fn set_light_turn(&mut self, degrees: f32) {
        let degrees = if degrees.is_finite() { degrees } else { 0.0 };
        if self.light_turn != degrees {
            self.light_turn = degrees;
            self.revision = Revision::fresh();
        }
    }
    /// How much glass the app shows, 0 (opaque) to 1 (the preset).
    pub fn glass_intensity(&self) -> f32 {
        crate::glass::sanitize_intensity(self.config.glass_intensity)
    }
    /// Scales every glass surface at once: blur, lens, light and transparency.
    /// At 0 the theme answers as under reduced transparency.
    pub fn set_glass_intensity(&mut self, intensity: f32) {
        let intensity = crate::glass::sanitize_intensity(intensity);
        if self.config.glass_intensity != intensity {
            self.config.glass_intensity = intensity;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// Depth of the band at the edges of every scrolling area, in dp; 0 draws none.
    pub fn scroll_edges(&self) -> f32 {
        crate::config::sanitize_scroll_edges(self.config.scroll_edges)
    }
    /// Blurs and fades the content of every scrolling area at an edge with
    /// more beyond it, in a band of `depth` dp.
    pub fn set_scroll_edges(&mut self, depth: f32) {
        let depth = crate::config::sanitize_scroll_edges(depth);
        if self.config.scroll_edges != depth {
            self.config.scroll_edges = depth;
            self.revision = Revision::fresh();
        }
    }
    /// Adjusts the glass preset of `variant` for every surface that uses it
    /// (the revision changes only if the value does).
    pub fn set_glass_tuning(
        &mut self,
        variant: crate::glass::GlassVariant,
        tuning: crate::glass::GlassTuning,
    ) {
        let mut glass = self.config.glass;
        glass.set(variant, tuning);
        if self.config.glass != glass {
            self.config.glass = glass;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// The resolved color scheme.
    pub fn scheme(&self) -> &DynamicScheme {
        &self.tokens.color
    }
    /// Requests reduced transparency.
    pub fn set_reduced_transparency(&mut self, reduced: bool) {
        self.config.reduced_transparency = reduced;
        self.rebuild(self.tokens.metrics);
    }
    /// Effective reduced transparency.
    pub fn reduced_transparency(&self) -> bool {
        self.tokens.reduced_transparency
    }
    /// The slots that paint glass now: the material of their rule is glass, and
    /// neither reduced transparency nor high contrast is on.
    pub fn glass_slots(&self) -> crate::app_style::SlotSet {
        self.tokens.style.glass_slots(self.style_filter())
    }
    /// What a component paints for `slot`, `height` dp tall: radii, fill,
    /// border, material, elevation, from the theme (built-in, group patch,
    /// slot patch). High contrast and forced colors ignore fill, border and
    /// material patches; reduced transparency and high contrast turn glass
    /// solid. Corners and elevation keep the app's values.
    pub fn slot(
        &self,
        slot: crate::app_style::StyleSlot,
        height: f32,
    ) -> crate::app_style::ResolvedSlot {
        self.slot_with(slot, height, &crate::app_style::StyleOverride::NONE)
    }
    /// [`Self::slot`] with the explicit changes of one component instance. The
    /// patch is resolved here, over the slot's sides and the text direction,
    /// and the accessibility filter runs last: in high contrast and forced
    /// colors a local fill, border or material is ignored, and reduced
    /// transparency or high contrast turn a local glass solid.
    pub fn slot_with(
        &self,
        slot: crate::app_style::StyleSlot,
        height: f32,
        local: &crate::app_style::StyleOverride,
    ) -> crate::app_style::ResolvedSlot {
        self.tokens.style.slot(
            slot,
            height,
            local,
            &crate::app_style::SlotEnv {
                shape: &self.tokens.shape,
                scheme: &self.tokens.color,
                rtl: self.direction.is_rtl(),
                filter: self.style_filter(),
            },
        )
    }
    /// The slots with at least one state patch in this theme.
    pub fn styled_state_slots(&self) -> crate::app_style::SlotSet {
        self.tokens.style.styled_state_slots()
    }
    /// What `state` changes for `slot` on this instance: the state patches of
    /// the theme under the instance's own (`local.states`), with the
    /// accessibility filter applied. [`ResolvedState::NONE`](crate::app_style::ResolvedState::NONE)
    /// at rest and when no patch applies, so a component that paints its own
    /// state colors keeps them.
    pub fn state_style(
        &self,
        slot: crate::app_style::StyleSlot,
        height: f32,
        local: &crate::app_style::StyleOverride,
        state: crate::app_style::InteractionState,
    ) -> crate::app_style::ResolvedState {
        self.tokens.style.state(
            slot,
            height,
            local,
            state,
            &crate::app_style::SlotEnv {
                shape: &self.tokens.shape,
                scheme: &self.tokens.color,
                rtl: self.direction.is_rtl(),
                filter: self.style_filter(),
            },
        )
    }
    /// [`Self::slot_with`] in the interaction `state`: the resting slot with
    /// the state's fill, border, elevation and radii written in. The second
    /// value carries the content and state-layer fields the state sets.
    pub fn slot_state(
        &self,
        slot: crate::app_style::StyleSlot,
        height: f32,
        local: &crate::app_style::StyleOverride,
        state: crate::app_style::InteractionState,
    ) -> (
        crate::app_style::ResolvedSlot,
        crate::app_style::ResolvedState,
    ) {
        let mut resolved = self.slot_with(slot, height, local);
        let changes = self.state_style(slot, height, local, state);
        changes.apply(&mut resolved);
        (resolved, changes)
    }
    /// The accessibility filter that [`Self::slot_with`] applies last.
    pub fn style_filter(&self) -> crate::app_style::StyleFilter {
        let high = self.contrast() == ContrastLevel::High;
        crate::app_style::StyleFilter {
            plain: self.forced_colors() || high,
            solid: self.reduced_transparency() || high,
        }
    }
    /// Whether a change of colors (light and dark, seed, palette) passes from
    /// one to the other instead of switching. On by default.
    pub fn set_color_transition(&mut self, enabled: bool) {
        self.config.color_transition = enabled;
        self.rebuild(self.tokens.metrics);
    }
    /// Replaces the corner scale; the revision changes only if the value does.
    pub fn set_shape_scale(&mut self, scale: crate::shape::ShapeScale) {
        if self.config.shape_scale != scale {
            self.config.shape_scale = scale;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// Sets one radius of the corner scale, in dp.
    pub fn set_corner(&mut self, role: crate::tokens::CornerRole, dp: f32) {
        let scale = self.config.shape_scale.with_corner(role, dp);
        self.set_shape_scale(scale);
    }
    /// Replaces the elevation config.
    pub fn set_elevation_config(&mut self, elevation: crate::tokens::ElevationConfig) {
        let elevation = elevation.sanitized();
        if self.config.elevation != elevation {
            self.config.elevation = elevation;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// Patches the surface rule of a group of slots.
    pub fn set_surface_group(
        &mut self,
        group: crate::app_style::SurfaceGroup,
        patch: crate::app_style::SurfacePatch,
    ) {
        let style = self.config.style.clone().with_group(group, patch);
        if self.config.style != style {
            self.config.style = style;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// Patches one slot.
    pub fn set_slot_style(
        &mut self,
        slot: crate::app_style::StyleSlot,
        patch: crate::app_style::SlotPatch,
    ) {
        let style = self.config.style.clone().with_slot(slot, patch);
        if self.config.style != style {
            self.config.style = style;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// What the slots of `group` change in the state `kind`.
    pub fn set_group_state(
        &mut self,
        group: crate::app_style::SurfaceGroup,
        kind: crate::app_style::StateKind,
        patch: crate::app_style::StatePatch,
    ) {
        let style = self
            .config
            .style
            .clone()
            .with_group_state(group, kind, patch);
        if self.config.style != style {
            self.config.style = style;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// What `slot` changes in the state `kind`.
    pub fn set_slot_state(
        &mut self,
        slot: crate::app_style::StyleSlot,
        kind: crate::app_style::StateKind,
        patch: crate::app_style::StatePatch,
    ) {
        let style = self.config.style.clone().with_slot_state(slot, kind, patch);
        if self.config.style != style {
            self.config.style = style;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// Text family, base weight and optical sizing.
    pub fn font_settings(&self) -> &crate::fonts::FontSettings {
        &self.config.font
    }
    /// Replaces family, weight and optical sizing; `true` (and a new revision)
    /// when something changed.
    pub fn set_font_settings(&mut self, settings: crate::fonts::FontSettings) -> bool {
        let settings = settings.sanitized();
        if self.config.font == settings {
            return false;
        }
        self.config.font = settings;
        self.rebuild(self.tokens.metrics);
        true
    }
    /// Changes the primary text family; bumps the revision when it changed.
    pub fn set_font_family(&mut self, family: crate::fonts::FontFamily) {
        if self.config.font.family != family {
            self.config.font.family = family;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// Changes the optical sizing curves; bumps the revision when they changed.
    pub fn set_optical_sizing(&mut self, optical: crate::fonts::OpticalSizing) {
        if self.config.font.optical != optical {
            self.config.font.optical = optical;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// Changes the base weight (clamped to 100..=900).
    pub fn set_font_weight(&mut self, weight: u16) {
        let weight = weight.clamp(100, 900);
        if self.config.font.weight != weight {
            self.config.font.weight = weight;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// Global shape policy, while individual surfaces may explicitly override it.
    pub fn set_corner_geometry(&mut self, geometry: CornerGeometry) {
        self.config = self.config.clone().with_shape_family(geometry);
        self.rebuild(self.tokens.metrics);
    }
    /// Global corner family.
    pub fn corner_geometry(&self) -> CornerGeometry {
        self.config.shape_family
    }

    /// True for the dark scheme.
    pub fn is_dark(&self) -> bool {
        self.config.dark
    }

    /// The system forces its own high-contrast colors (Windows
    /// "contrast themes", `forced-colors: active` on the web). Widgets then
    /// draw opaque outlines instead of relying on tints or shadows.
    pub fn forced_colors(&self) -> bool {
        self.system.high_contrast == Some(true)
    }

    /// Focus ring tokens for the effective contrast level.
    pub fn focus_indicator(&self) -> crate::design_tokens::FocusIndicator {
        self.tokens.focus
    }

    /// Color of the keyboard focus ring: the one the engine paints, so a
    /// widget that draws its own ring uses it too.
    pub fn focus_ring_color(&self) -> Argb {
        self.tokens.color.primary
    }

    /// Effective contrast level (the system can force high contrast).
    pub fn contrast(&self) -> ContrastLevel {
        if self.system.high_contrast == Some(true) {
            ContrastLevel::High
        } else {
            self.config.contrast
        }
    }

    /// Seed color of the scheme.
    pub fn seed_color(&self) -> Argb {
        self.config.seed
    }

    /// Sets the seed color and regenerates the scheme.
    pub fn set_seed_color(&mut self, seed: Argb) {
        self.config.seed = seed;
        self.rebuild(self.tokens.metrics);
    }

    /// The color the application pinned `role` to. `None` when the role is
    /// generated from the seed. The pin is reported even while high contrast
    /// or forced colors ignore it; [`Self::scheme`] has the color in use.
    pub fn pinned_color(&self, role: ColorRole) -> Option<Argb> {
        self.config.colors.get(role)
    }
    /// Every color the application pinned.
    pub fn colors(&self) -> ColorOverrides {
        self.config.colors
    }
    /// Pins `role` to an exact color with `Some`, or gives it back to the
    /// generated scheme with `None`. The seed and the other roles stay; the
    /// content role of a pinned fill stays readable unless it is pinned too
    /// (see [`ColorOverrides`]). Under high contrast and forced colors the
    /// pins are kept but not applied, so nothing resolved changes and the
    /// revision stays; otherwise the revision changes only if the pin does.
    pub fn set_color(&mut self, role: ColorRole, color: Option<Argb>) {
        if self.config.colors.set(role, color) {
            self.rebuild(self.tokens.metrics);
        }
    }
    /// Replaces every pinned color at once.
    pub fn set_colors(&mut self, colors: ColorOverrides) {
        if self.config.colors != colors {
            self.config.colors = colors;
            self.rebuild(self.tokens.metrics);
        }
    }
    /// The application tokens of this theme.
    pub fn app_tokens(&self) -> &AppTokens {
        &self.tokens.app
    }
    /// The application token `name`, as registered.
    pub fn token(&self, name: &str) -> Option<TokenValue> {
        self.tokens.app.get(name)
    }
    /// The color of the application token `name` in the current scheme: a
    /// token that references a role follows dark mode, the seed and the
    /// pinned colors. `None` when there is no such token or it is a number.
    pub fn token_color(&self, name: &str) -> Option<Argb> {
        self.tokens.app.color(name, &self.tokens.color)
    }
    /// The number of the application token `name`. `None` when there is no
    /// such token or it is a color.
    pub fn token_number(&self, name: &str) -> Option<f32> {
        self.tokens.app.number(name)
    }
    /// The application token `name` as a fill of the app style, resolved in
    /// the current scheme.
    pub fn token_fill(&self, name: &str) -> Option<crate::app_style::FillRole> {
        self.token(name)
            .and_then(|value| value.fill(&self.tokens.color))
    }
    /// Registers the application token `name` with `Some` (an [`Argb`], a
    /// [`ColorRole`] or an `f32`, through `.into()`), or removes it with
    /// `None`. The revision changes only if the value does.
    pub fn set_token(&mut self, name: &'static str, value: Option<TokenValue>) {
        if self.config.tokens.set(name, value) {
            self.rebuild(self.tokens.metrics);
        }
    }
    /// Replaces every application token at once.
    pub fn set_tokens(&mut self, tokens: AppTokens) {
        if self.config.tokens != tokens {
            self.config.tokens = tokens;
            self.rebuild(self.tokens.metrics);
        }
    }

    /// Dynamic color variant.
    pub fn variant(&self) -> Variant {
        self.config.variant
    }

    /// Sets the variant and regenerates the scheme.
    pub fn set_variant(&mut self, variant: Variant) {
        self.config.variant = variant;
        self.rebuild(self.tokens.metrics);
    }

    /// Selects the dark or light scheme.
    pub fn set_dark_mode(&mut self, is_dark: bool) {
        self.config.dark = is_dark;
        self.rebuild(self.tokens.metrics);
    }

    /// Flips between dark and light; returns the new state.
    pub fn toggle_dark_mode(&mut self) -> bool {
        self.config.dark = !self.config.dark;
        self.rebuild(self.tokens.metrics);
        self.config.dark
    }

    /// Sets the contrast level and regenerates the scheme.
    pub fn set_contrast(&mut self, contrast: ContrastLevel) {
        self.config.contrast = contrast;
        self.rebuild(self.tokens.metrics);
    }

    /// Configuration with the system preferences applied: what the tokens
    /// are resolved from. A setting that is not applied is left out (the
    /// pinned colors under high contrast and forced colors), so changing it
    /// arrives at the same effective configuration and resolves nothing.
    fn effective_config(&self) -> DesignConfig {
        let contrast = self.contrast();
        DesignConfig {
            contrast,
            colors: if contrast == ContrastLevel::High {
                ColorOverrides::NONE
            } else {
                self.config.colors
            },
            reduced_motion: self
                .config
                .resolves_reduced_motion(self.system_requests_reduced_motion()),
            reduced_transparency: self.config.reduced_transparency
                || self.glass_intensity() <= 0.0
                || self.system.high_contrast == Some(true)
                || self.system.transparency == Some(false),
            ..self.config.clone()
        }
    }

    /// `metrics` is already validated.
    ///
    /// The one place that decides what a change costs. The tokens
    /// are a function of the effective configuration and the metrics, so:
    /// - the same ones as before resolve nothing and keep the revision (a
    ///   setter given the value it already had does not redraw the window);
    /// - the colours are resolved only when a colour input changed (seed,
    ///   variant, dark, effective contrast, pinned colours), and a scheme
    ///   this thread solved before comes from the memo of [`color_scheme`].
    pub(crate) fn fade(&self) -> Option<&ColorFade> {
        self.fade.as_deref()
    }
    pub(crate) fn take_fade(&mut self) -> Option<Box<ColorFade>> {
        self.fade.take()
    }
    /// Hands out `color`, which is on its way to the colors of the
    /// configuration while there is a `fade`.
    pub(crate) fn show_colors(&mut self, color: DynamicScheme, fade: Option<Box<ColorFade>>) {
        self.fade = fade;
        if self.tokens.color != color {
            self.tokens.color = color;
            self.revision = Revision::fresh();
        }
    }
    fn rebuild(&mut self, metrics: UiMetrics) {
        // The resolved text scale is always the application's scale times the
        // system factor, recomputed from the configuration (never compounded).
        let scale = (self.config.text_scale * self.system.text_factor()).clamp(0.5, 3.0);
        let metrics = metrics.with_text_scale(scale).unwrap_or(metrics);
        let effective = self.effective_config();
        let metrics = metrics
            .with_components(effective.components)
            .with_anatomy(effective.anatomy)
            .with_typography(effective.typography);
        if effective == self.resolved && metrics == self.tokens.metrics {
            return;
        }
        let same_colors = effective.seed == self.resolved.seed
            && effective.variant == self.resolved.variant
            && effective.dark == self.resolved.dark
            && effective.contrast == self.resolved.contrast
            && effective.colors == self.resolved.colors;
        let color = if same_colors {
            self.tokens.color
        } else {
            self.fade = None;
            color_scheme(&effective)
        };
        // The style tables hold every slot under every filter: shared, not
        // merged again, while the sheet they came from is the same.
        let style = (effective.style == self.resolved.style).then(|| self.tokens.style.clone());
        self.tokens = DesignTokens::resolve_valid(&effective, metrics, color, style);
        self.resolved = effective;
        self.revision = Revision::fresh();
    }
}

#[cfg(test)]
mod compare_tests {
    use super::*;

    #[test]
    fn a_change_that_is_not_of_style_keeps_the_style_tables() {
        let mut theme = ThemeManager::default();
        let tables = theme.tokens.style.tables.clone();
        theme.toggle_dark_mode();
        assert!(std::sync::Arc::ptr_eq(&tables, &theme.tokens.style.tables));
    }

    #[test]
    fn comparing_themes_does_not_walk_the_slot_table() {
        let a = ThemeManager::default();
        let mut b = a.clone();
        assert!(
            std::sync::Arc::ptr_eq(&a.tokens.style.tables, &b.tokens.style.tables),
            "a clone shares the precomputed table"
        );
        // A table that differs is invisible to the comparison of two states
        // that hold the same revision: the table is not read.
        let mut other = ThemeManager::default();
        other.set_slot_style(
            crate::app_style::StyleSlot::Card,
            crate::app_style::SlotPatch::default().with_corner(crate::CornerRole::None),
        );
        b.tokens.style = other.tokens.style.clone();
        assert_ne!(a.tokens.style, b.tokens.style);
        assert_eq!(a, b);
        // A real change still shows.
        let mut c = a.clone();
        c.set_density(UiDensity::Compact);
        assert_ne!(a, c);
        // Separately built, equal state compares equal.
        assert_eq!(ThemeManager::default(), ThemeManager::default());
        assert_ne!(
            ThemeManager::default(),
            ThemeManager::new(Argb(0xFF123456), true, ContrastLevel::Standard)
        );
    }
}
