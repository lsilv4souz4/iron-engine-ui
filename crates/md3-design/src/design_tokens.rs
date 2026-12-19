//! [`DesignTokens`]: a [`DesignConfig`] resolved into typed values that the
//! components read, plus their CSS custom property form.

use crate::color::{Argb, ContrastLevel, DynamicScheme, Variant};
use crate::motion::{
    CubicBezier, DurationToken, Ease, EasingToken, MotionScheme, MotionSpec, ReducedMotion,
    SpringPreset, SpringSolver,
};
use crate::tokens::{InteractionEffects, StateLayerOpacity, TypographyScale};

use crate::app_style::ResolvedStyle;
use crate::app_tokens::AppTokens;
use crate::components::ComponentMetrics;
use crate::config::DesignConfig;
use crate::metrics::{UiDensity, UiMetrics};
use crate::shape::ShapeTokens;
use crate::tokens::ElevationConfig;

/// Motion: the spring scheme, the duration and easing tokens, and whether
/// motion must be reduced.
///
/// ```
/// use md3_design::motion::{DurationToken, EasingToken, SpringPreset};
/// use md3_design::{DesignConfig, ThemeManager};
///
/// let theme = ThemeManager::from_config(
///     DesignConfig::default().with_spring(SpringPreset::FastSpatial, 1000.0, 0.8),
/// )?;
/// let motion = theme.motion();
/// assert_eq!(motion.duration(DurationToken::Medium2), 0.3);
/// assert_eq!(motion.easing(EasingToken::Emphasized).x1, 0.2);
/// assert_eq!(motion.spring(SpringPreset::FastSpatial), (1000.0, 0.8));
/// # Ok::<(), md3_design::UiMetricsError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MotionTokens {
    /// Spring scheme in use.
    pub scheme: MotionScheme,
    /// Effective reduced motion (application or system request, filtered by
    /// the application's [`MotionPolicy`](crate::MotionPolicy)).
    pub reduced: bool,
    /// What an animation does while `reduced` is true: a short fade
    /// (default) or a jump to its end.
    pub reduced_policy: ReducedMotion,
    /// Durations, easing curves and tuned springs of the theme.
    pub spec: MotionSpec,
}

impl MotionTokens {
    /// Stiffness and damping ratio of `preset`: the ones the theme tuned, or
    /// the ones of the scheme.
    pub fn spring(&self, preset: SpringPreset) -> (f32, f32) {
        self.spec
            .spring(preset)
            .unwrap_or_else(|| preset.params_for(self.scheme))
    }
    /// Seconds `token` lasts, with the duration scale of the theme applied.
    pub fn duration(&self, token: DurationToken) -> f32 {
        self.spec.duration(token)
    }
    /// The curve of `token`.
    pub fn easing(&self, token: EasingToken) -> CubicBezier {
        self.spec.easing(token)
    }
    /// The curve of `token` as an [`Ease`], ready for a tween.
    pub fn ease(&self, token: EasingToken) -> Ease {
        Ease::from(self.spec.easing(token))
    }
    /// Factor the theme applies to every token duration.
    pub fn duration_scale(&self) -> f32 {
        self.spec.duration_scale()
    }
    /// Seconds the short fade of reduced motion lasts.
    pub fn reduced_fade(&self) -> f32 {
        self.spec.reduced_fade()
    }
    /// A spring at rest at `initial` with the parameters of `preset` in this
    /// theme.
    pub fn solver(&self, initial: f32, preset: SpringPreset) -> SpringSolver {
        let (stiffness, damping_ratio) = self.spring(preset);
        SpringSolver::with_params(initial, stiffness, damping_ratio)
    }
    /// The motion of the spring of `preset` in this theme going from 0 to 1,
    /// as an easing curve.
    pub fn spring_ease(&self, preset: SpringPreset) -> Ease {
        let (stiffness, damping_ratio) = self.spring(preset);
        Ease::spring_with(stiffness, damping_ratio)
    }
}

/// Spacing scale (4 dp grid) and the density that adjusts library rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpacingTokens {
    /// Grid unit.
    pub unit: f32,
    /// Extra small spacing step.
    pub extra_small: f32,
    /// Small spacing step.
    pub small: f32,
    /// Medium spacing step.
    pub medium: f32,
    /// Large spacing step.
    pub large: f32,
    /// Extra large spacing step.
    pub extra_large: f32,
    /// Density the steps were resolved for.
    pub density: UiDensity,
}

impl SpacingTokens {
    /// Material 3 spacing with `density`.
    pub fn material3(density: UiDensity) -> Self {
        Self {
            unit: 4.0,
            extra_small: 4.0,
            small: 8.0,
            medium: 12.0,
            large: 16.0,
            extra_large: 24.0,
            density,
        }
    }
    /// Padding `standard` dp adjusted by density.
    pub fn padding(&self, standard: f32) -> f32 {
        self.density.padding(standard)
    }
}

impl Default for SpacingTokens {
    fn default() -> Self {
        Self::material3(UiDensity::Standard)
    }
}

/// A [`DesignConfig`] resolved into typed tokens.
///
/// ```
/// use md3_design::{DesignConfig, DesignTokens};
///
/// let tokens = DesignTokens::resolve(&DesignConfig::default())?;
/// assert_eq!(tokens.components.menu.item_height, 48.0);
/// let vars = tokens.to_css_vars();
/// assert!(vars.iter().any(|(name, _)| name == "--md-sys-color-primary"));
/// # Ok::<(), md3_design::UiMetricsError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct DesignTokens {
    /// Color roles.
    pub color: DynamicScheme,
    /// Type scale.
    pub typography: TypographyScale,
    /// Corner radius tokens.
    pub shape: ShapeTokens,
    /// Elevation: the height of each level and the shadow strength.
    pub elevation: ElevationConfig,
    /// The slot table resolved for this theme state.
    pub style: ResolvedStyle,
    /// Motion tokens.
    pub motion: MotionTokens,
    /// Tokens the application registered under its own names.
    pub app: AppTokens,
    /// State layer opacities (hover, focus, press, drag, disabled). With the
    /// state layer off in [`Self::effects`], the first four are zero.
    pub state: StateLayerOpacity,
    /// The state layer switch and the press ripple, as painted: under high
    /// contrast (forced colors included) the ripple has no color of its own
    /// and takes the content color.
    pub effects: InteractionEffects,
    /// Spacing tokens.
    pub spacing: SpacingTokens,
    /// Component sizes at standard density.
    pub components: ComponentMetrics,
    /// Text scale, density and component sizes, as widgets receive them.
    pub metrics: UiMetrics,
    /// Effective reduced transparency.
    pub reduced_transparency: bool,
    /// Focus ring (outline) of focusable controls.
    pub focus: FocusIndicator,
}

/// Focus ring tokens. Under [`ContrastLevel::High`] (also forced by
/// the system) the outline is 3 dp and always fully opaque.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusIndicator {
    /// Outline thickness in dp.
    pub width: f32,
    /// Opacity applied to the outline color (1.0 = opaque).
    pub opacity: f32,
}

impl FocusIndicator {
    /// Material 3 baseline: 2 dp, opaque.
    pub const STANDARD: Self = Self {
        width: 2.0,
        opacity: 1.0,
    };
    /// High contrast: 3 dp, opaque.
    pub const HIGH_CONTRAST: Self = Self {
        width: 3.0,
        opacity: 1.0,
    };

    /// Tokens for a contrast level.
    pub fn for_contrast(contrast: ContrastLevel) -> Self {
        if contrast == ContrastLevel::High {
            Self::HIGH_CONTRAST
        } else {
            Self::STANDARD
        }
    }

    /// `color` with the outline opacity; fully opaque under high contrast.
    pub fn color(&self, color: Argb) -> Argb {
        let alpha = (f32::from(color.a()) * self.opacity.clamp(0.0, 1.0)).round() as u8;
        color.with_alpha(alpha)
    }
}

impl Default for DesignTokens {
    fn default() -> Self {
        let config = DesignConfig::default();
        Self::resolve_valid(&config, UiMetrics::default(), color_scheme(&config), None)
    }
}

/// What a colour scheme is a function of.
type SchemeKey = (Argb, Variant, bool, ContrastLevel);

/// Schemes kept by [`color_scheme`]: enough for a light and dark pair of a few
/// themes (the window's and the ones `ThemeScope` derives).
const SCHEME_MEMO: usize = 8;

iron_thread_store::thread_store! {
    /// How many colour schemes this thread solved (see [`color_scheme_solves`]).
    static SCHEME_SOLVES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The last schemes solved on this thread, most recent first.
    static SCHEMES: std::cell::RefCell<Vec<(SchemeKey, DynamicScheme)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// How many colour schemes this thread has solved from a seed so far.
/// A work counter for tests and tools, like the ones of the layout and paint
/// caches: a theme change that solves none did not recompute its colours.
pub fn color_scheme_solves() -> u64 {
    SCHEME_SOLVES.with(std::cell::Cell::get)
}

/// Dynamic scheme of `config`: the scheme generated from its seed, with the
/// colors the application pinned to single roles written over it.
///
/// The pins are applied after the generated scheme comes out of the memo, so
/// pinning a role solves nothing. Under high contrast they are ignored: the
/// scheme of that level is used as generated.
pub(crate) fn color_scheme(config: &DesignConfig) -> DynamicScheme {
    let mut scheme = generated_scheme(config);
    if config.contrast != ContrastLevel::High {
        config.colors.apply(&mut scheme);
    }
    scheme
}

/// Scheme generated from the seed of `config`, with the text contrast floor
/// of its level.
///
/// A scheme is a pure function of seed, variant, dark and contrast,
/// and solving one costs about fifty HCT solves. The last few are kept per
/// thread, so going back to a scheme seen before (dark and light, a preset
/// applied again, a second scope with the same colours) solves nothing.
fn generated_scheme(config: &DesignConfig) -> DynamicScheme {
    let key: SchemeKey = (config.seed, config.variant, config.dark, config.contrast);
    SCHEMES.with(|schemes| {
        let mut schemes = schemes.borrow_mut();
        if let Some(at) = schemes.iter().position(|(k, _)| *k == key) {
            let hit = schemes.remove(at);
            schemes.insert(0, hit);
            return hit.1;
        }
        SCHEME_SOLVES.with(|solves| solves.set(solves.get() + 1));
        let mut scheme = DynamicScheme::from_seed_variant(
            config.seed,
            config.variant,
            config.dark,
            config.contrast,
        );
        scheme.ensure_text_contrast(if config.contrast == ContrastLevel::High {
            7.0
        } else {
            4.5
        });
        schemes.truncate(SCHEME_MEMO - 1);
        schemes.insert(0, (key, scheme));
        scheme
    })
}

/// The interaction effects of `config` as they are painted: in their ranges,
/// and under high contrast (which forced colors imply) without the ripple
/// color of the application, since the wave then takes the content color.
fn effects_in_force(config: &DesignConfig) -> InteractionEffects {
    let mut effects = config.interaction.sanitized();
    if config.contrast == ContrastLevel::High {
        effects.ripple.color = None;
    }
    effects
}

impl DesignTokens {
    /// Resolves `config`; fails only when the text scale is out of range.
    pub fn resolve(config: &DesignConfig) -> Result<Self, crate::metrics::UiMetricsError> {
        let metrics = UiMetrics::new(config.text_scale, config.density)?;
        Ok(Self::resolve_valid(
            config,
            metrics,
            color_scheme(config),
            None,
        ))
    }

    /// `metrics` already validated; `color` already computed for `config`.
    pub(crate) fn resolve_valid(
        config: &DesignConfig,
        metrics: UiMetrics,
        color: DynamicScheme,
        style: Option<ResolvedStyle>,
    ) -> Self {
        Self {
            color,
            typography: config.typography,
            shape: ShapeTokens::from_scale(config.shape_family, config.shape_scale),
            elevation: config.elevation.sanitized(),
            style: style.unwrap_or_else(|| ResolvedStyle::new(&config.style)),
            motion: MotionTokens {
                scheme: config.motion,
                reduced: config.resolves_reduced_motion(false),
                reduced_policy: config.reduced_motion_policy,
                spec: config.motion_spec.normalized(),
            },
            app: config.tokens.clone(),
            state: config.interaction.levels(config.state_layers),
            effects: effects_in_force(config),
            spacing: SpacingTokens::material3(config.density),
            components: config.components,
            metrics: metrics
                .with_components(config.components)
                .with_typography(config.typography),
            reduced_transparency: config.reduced_transparency,
            focus: FocusIndicator::for_contrast(config.contrast),
        }
    }

    /// CSS custom properties (`--md-sys-*` for Material 3 system tokens,
    /// `--iron-*` for library tokens, `--app-*` for the tokens the
    /// application registered), in a stable order. This is the source
    /// of the CSS module's variable registry: the registry is generated from
    /// the tokens, never the other way around.
    pub fn to_css_vars(&self) -> Vec<(String, String)> {
        let mut vars = Vec::with_capacity(192 + self.app.len());
        let mut push = |name: String, value: String| vars.push((name, value));
        for (name, color) in scheme_color_roles(&self.color) {
            push(format!("--md-sys-color-{name}"), color.to_hex());
        }
        for (level, dp) in self.elevation.level_dp.iter().enumerate() {
            push(
                format!("--md-sys-elevation-level{level}"),
                format!("{dp}dp"),
            );
        }
        let s = &self.shape;
        for (name, dp) in [
            ("none", s.none),
            ("minimal", s.minimal),
            ("extra-small", s.extra_small),
            ("small", s.small),
            ("medium", s.medium),
            ("large", s.large),
            ("large-increased", s.large_increased),
            ("extra-large", s.extra_large),
            ("extra-large-increased", s.extra_large_increased),
            ("extra-extra-large", s.extra_extra_large),
        ] {
            push(format!("--md-sys-shape-corner-{name}"), format!("{dp}dp"));
        }
        push("--md-sys-shape-corner-full".into(), "9999px".into());
        for (name, slot) in [
            ("container", crate::app_style::StyleSlot::Card),
            ("floating", crate::app_style::StyleSlot::Popover),
            ("field", crate::app_style::StyleSlot::TextField),
            ("control", crate::app_style::StyleSlot::Button),
            ("navigation", crate::app_style::StyleSlot::AppBar),
        ] {
            let style = self
                .style
                .style(slot, crate::app_style::StyleFilter::default());
            push(
                format!("--iron-sys-border-width-{name}"),
                format!("{}dp", style.surface.border_width),
            );
        }
        push(
            "--iron-sys-shape-family".into(),
            match s.family {
                crate::shape::CornerGeometry::Continuous => "continuous",
                _ => "circular",
            }
            .into(),
        );
        let t = &self.typography;
        for (name, style) in [
            ("display-large", t.display_large),
            ("display-medium", t.display_medium),
            ("display-small", t.display_small),
            ("headline-large", t.headline_large),
            ("headline-medium", t.headline_medium),
            ("headline-small", t.headline_small),
            ("title-large", t.title_large),
            ("title-medium", t.title_medium),
            ("title-small", t.title_small),
            ("body-large", t.body_large),
            ("body-medium", t.body_medium),
            ("body-small", t.body_small),
            ("label-large", t.label_large),
            ("label-medium", t.label_medium),
            ("label-small", t.label_small),
        ] {
            let scale = self.metrics.text_scale();
            push(
                format!("--md-sys-typescale-{name}-size"),
                format!("{}dp", style.font_size * scale),
            );
            push(
                format!("--md-sys-typescale-{name}-line-height"),
                format!("{}dp", style.line_height * scale),
            );
            push(
                format!("--md-sys-typescale-{name}-weight"),
                style.font_weight.to_string(),
            );
            push(
                format!("--md-sys-typescale-{name}-tracking"),
                format!("{}dp", style.letter_spacing),
            );
        }
        let st = &self.state;
        for (name, opacity) in [
            ("hover", st.hover),
            ("focus", st.focus),
            ("pressed", st.press),
            ("dragged", st.drag),
            ("disabled-container", st.disabled_container),
            ("disabled-content", st.disabled_content),
        ] {
            push(
                format!("--md-sys-state-{name}-state-layer-opacity"),
                opacity.to_string(),
            );
        }
        let ripple = &self.effects.ripple;
        push(
            "--iron-sys-state-layer".into(),
            u8::from(self.effects.state_layer).to_string(),
        );
        push(
            "--iron-sys-ripple".into(),
            u8::from(ripple.enabled).to_string(),
        );
        push(
            "--iron-sys-ripple-color".into(),
            match ripple.color {
                Some(color) => color.color(&self.color).to_hex(),
                None => "currentColor".into(),
            },
        );
        push("--iron-sys-press-effect".into(), ripple.effect.name());
        push(
            "--iron-sys-ripple-opacity".into(),
            ripple.opacity.to_string(),
        );
        for (name, seconds) in [("expand", ripple.expand), ("fade", ripple.fade)] {
            push(
                format!("--iron-sys-ripple-{name}-duration"),
                format!(
                    "{}ms",
                    (seconds * self.motion.duration_scale() * 1000.0).round()
                ),
            );
        }
        push(
            "--iron-sys-motion-scheme".into(),
            match self.motion.scheme {
                MotionScheme::Standard => "standard",
                MotionScheme::Expressive => "expressive",
            }
            .into(),
        );
        push(
            "--iron-sys-motion-reduced".into(),
            u8::from(self.motion.reduced).to_string(),
        );
        for (name, preset) in [
            ("fast-spatial", SpringPreset::FastSpatial),
            ("default-spatial", SpringPreset::DefaultSpatial),
            ("slow-spatial", SpringPreset::SlowSpatial),
            ("fast-effects", SpringPreset::FastEffects),
            ("default-effects", SpringPreset::DefaultEffects),
            ("slow-effects", SpringPreset::SlowEffects),
        ] {
            let (stiffness, damping) = self.motion.spring(preset);
            push(
                format!("--md-sys-motion-spring-{name}-stiffness"),
                stiffness.to_string(),
            );
            push(
                format!("--md-sys-motion-spring-{name}-damping"),
                damping.to_string(),
            );
        }
        for token in DurationToken::ALL {
            push(
                format!("--md-sys-motion-duration-{}", token.name()),
                format!("{}ms", (self.motion.duration(token) * 1000.0).round()),
            );
        }
        for token in EasingToken::ALL {
            let c = self.motion.easing(token);
            push(
                format!("--md-sys-motion-easing-{}", token.name()),
                format!("cubic-bezier({}, {}, {}, {})", c.x1, c.y1, c.x2, c.y2),
            );
        }
        push(
            "--iron-sys-motion-duration-scale".into(),
            self.motion.duration_scale().to_string(),
        );
        push(
            "--iron-sys-reduced-transparency".into(),
            u8::from(self.reduced_transparency).to_string(),
        );
        push(
            "--iron-sys-density".into(),
            match self.spacing.density {
                UiDensity::Compact => "compact",
                UiDensity::Standard => "standard",
                UiDensity::Comfortable => "comfortable",
            }
            .into(),
        );
        push(
            "--iron-sys-text-scale".into(),
            self.metrics.text_scale().to_string(),
        );
        for (name, dp) in [
            ("extra-small", self.spacing.extra_small),
            ("small", self.spacing.small),
            ("medium", self.spacing.medium),
            ("large", self.spacing.large),
            ("extra-large", self.spacing.extra_large),
        ] {
            push(format!("--iron-sys-spacing-{name}"), format!("{dp}dp"));
        }
        for (name, dp) in self
            .components
            .entries()
            .into_iter()
            .chain(self.components.r9_entries())
            .chain(self.components.menu_item_entries())
            .chain(self.components.slider_entries())
        {
            push(format!("--iron-comp-{name}"), format!("{dp}dp"));
        }
        push(
            "--iron-sys-focus-indicator-width".into(),
            format!("{}dp", self.focus.width),
        );
        for (name, value) in self.app.iter() {
            let text = match value.color(&self.color) {
                Some(color) => color.to_hex(),
                None => value.number().unwrap_or_default().to_string(),
            };
            push(format!("--app-{name}"), text);
        }
        vars
    }
}

/// The 34 Material 3 color roles exported as `--md-sys-color-<name>`.
pub fn scheme_color_roles(s: &DynamicScheme) -> [(&'static str, Argb); 34] {
    [
        ("primary", s.primary),
        ("on-primary", s.on_primary),
        ("primary-container", s.primary_container),
        ("on-primary-container", s.on_primary_container),
        ("secondary", s.secondary),
        ("on-secondary", s.on_secondary),
        ("secondary-container", s.secondary_container),
        ("on-secondary-container", s.on_secondary_container),
        ("tertiary", s.tertiary),
        ("on-tertiary", s.on_tertiary),
        ("tertiary-container", s.tertiary_container),
        ("on-tertiary-container", s.on_tertiary_container),
        ("error", s.error),
        ("on-error", s.on_error),
        ("error-container", s.error_container),
        ("on-error-container", s.on_error_container),
        ("surface", s.surface),
        ("on-surface", s.on_surface),
        ("surface-variant", s.surface_variant),
        ("on-surface-variant", s.on_surface_variant),
        ("outline", s.outline),
        ("outline-variant", s.outline_variant),
        ("shadow", s.shadow),
        ("scrim", s.scrim),
        ("inverse-surface", s.inverse_surface),
        ("inverse-on-surface", s.inverse_on_surface),
        ("inverse-primary", s.inverse_primary),
        ("surface-dim", s.surface_dim),
        ("surface-bright", s.surface_bright),
        ("surface-container-lowest", s.surface_container_lowest),
        ("surface-container-low", s.surface_container_low),
        ("surface-container", s.surface_container),
        ("surface-container-high", s.surface_container_high),
        ("surface-container-highest", s.surface_container_highest),
    ]
}
