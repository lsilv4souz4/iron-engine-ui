//! MD3 State Layer Opacities and the interaction effects (state layer and
//! press ripple) a theme turns on, off or restyles.

use crate::app_style::StateColor;

#[derive(Debug, Clone, Copy, PartialEq)]
/// State layer opacities per interaction.
pub struct StateLayerOpacity {
    /// Opacity on hover.
    pub hover: f32,
    /// Opacity on focus.
    pub focus: f32,
    /// Opacity on press.
    pub press: f32,
    /// Opacity on drag.
    pub drag: f32,
    /// Disabled container opacity.
    pub disabled_container: f32,
    /// Disabled content opacity.
    pub disabled_content: f32,
}

impl Default for StateLayerOpacity {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl StateLayerOpacity {
    /// Each opacity in 0..=1; a value that is not finite takes the Material 3
    /// baseline. Every entry point of the theme applies it, so a NaN can
    /// never make two equal settings compare different (and redraw forever).
    pub fn sanitized(self) -> Self {
        let fix = |v: f32, baseline: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                baseline
            }
        };
        let d = Self::DEFAULT;
        Self {
            hover: fix(self.hover, d.hover),
            focus: fix(self.focus, d.focus),
            press: fix(self.press, d.press),
            drag: fix(self.drag, d.drag),
            disabled_container: fix(self.disabled_container, d.disabled_container),
            disabled_content: fix(self.disabled_content, d.disabled_content),
        }
    }

    /// These opacities with no interaction layer: hover, focus, press and
    /// drag at zero, the disabled opacities as they are. What a theme with
    /// [`InteractionEffects::state_layer`] off hands to its widgets.
    #[must_use]
    pub fn without_interaction(self) -> Self {
        Self {
            hover: 0.0,
            focus: 0.0,
            press: 0.0,
            drag: 0.0,
            ..self
        }
    }

    /// Material 3 baseline opacities (the same values as the constants below).
    pub const DEFAULT: Self = Self {
        hover: Self::HOVER,
        focus: Self::FOCUS,
        press: Self::PRESS,
        drag: Self::DRAG,
        disabled_container: Self::DISABLED_CONTAINER,
        disabled_content: Self::DISABLED_CONTENT,
    };

    /// Opacity of the interaction layer: press over focus over hover, none
    /// when idle or disabled (disabled controls show no state layer).
    pub fn interaction(&self, disabled: bool, pressed: bool, focused: bool, hovered: bool) -> f32 {
        self.interaction_dragged(disabled, false, pressed, focused, hovered)
    }

    /// [`Self::interaction`] for a component that can be dragged: drag over
    /// press over focus over hover.
    pub fn interaction_dragged(
        &self,
        disabled: bool,
        dragged: bool,
        pressed: bool,
        focused: bool,
        hovered: bool,
    ) -> f32 {
        if disabled {
            0.0
        } else if dragged {
            self.drag
        } else if pressed {
            self.press
        } else if focused {
            self.focus
        } else if hovered {
            self.hover
        } else {
            0.0
        }
    }

    /// State layer opacity on hover.
    pub const HOVER: f32 = 0.08;
    /// State layer opacity on focus.
    pub const FOCUS: f32 = 0.10;
    /// State layer opacity on press.
    pub const PRESS: f32 = 0.10;
    /// State layer opacity on drag.
    pub const DRAG: f32 = 0.16;
    /// Disabled container opacity.
    pub const DISABLED_CONTAINER: f32 = 0.12;
    /// Disabled content opacity.
    pub const DISABLED_CONTENT: f32 = 0.38;
}

/// What a press draws over a pressable component. The hover and focus state
/// layers do not depend on it.
///
/// ```
/// use md3_design::tokens::{PressEffect, RippleStyle};
///
/// assert_eq!(RippleStyle::DEFAULT.effect, PressEffect::Ripple);
/// let flat = RippleStyle::DEFAULT.with_effect(PressEffect::Highlight);
/// assert!(flat.is_visible());
/// assert!(!RippleStyle::DEFAULT.with_effect(PressEffect::None).is_visible());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PressEffect {
    /// The Material 3 wave: it grows from the press point and fades after
    /// the release (the default).
    #[default]
    Ripple,
    /// A flat overlay over the whole component, with no expanding wave (as
    /// on iOS and Fluent): it fades in while pressed and fades out after the
    /// release.
    Highlight,
    /// Nothing is drawn for the press.
    None,
    /// A painter registered with
    /// `iron_controls::widget_kit::ripple::register_press_effect`. An id
    /// with no painter paints as [`Self::Ripple`].
    Custom(PressEffectId),
}

impl PressEffect {
    /// The name the CSS variable `--iron-sys-press-effect` reports:
    /// `ripple`, `highlight`, `none` or `custom-<id>`.
    pub fn name(self) -> String {
        match self {
            Self::Ripple => "ripple".into(),
            Self::Highlight => "highlight".into(),
            Self::None => "none".into(),
            Self::Custom(id) => format!("custom-{}", id.get()),
        }
    }
}

/// Names a press painter registered on the UI thread. Ids are unique in the
/// process, so an id from one registry never names a painter of another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PressEffectId(u32);

impl PressEffectId {
    /// A fresh id, never handed out before in this process. Called by the
    /// registry; an id made here and never registered paints as
    /// [`PressEffect::Ripple`].
    pub fn fresh() -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// The number of the id.
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// The press ripple of a theme: whether it shows, what it draws
/// ([`PressEffect`]), its color, its strength and how long it takes to grow
/// and to fade.
///
/// ```
/// use md3_design::color::Argb;
/// use md3_design::tokens::RippleStyle;
///
/// let ripple = RippleStyle::DEFAULT.with_color(Argb::from_rgb(0, 90, 200));
/// assert!(ripple.enabled);
/// assert_eq!((ripple.opacity, ripple.expand, ripple.fade), (0.12, 0.225, 0.150));
/// assert!(!RippleStyle::OFF.enabled);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RippleStyle {
    /// Whether a press starts a ripple.
    pub enabled: bool,
    /// Color of the wave; `None` is the content color of the component (the
    /// Material 3 rule). High contrast and forced colors use the content
    /// color.
    pub color: Option<StateColor>,
    /// Opacity of the wave at its origin, `0..=1`.
    pub opacity: f32,
    /// Seconds the wave takes to cover the component; the duration scale of
    /// the theme multiplies it.
    pub expand: f32,
    /// Seconds the wave takes to fade after the release; the duration scale
    /// of the theme multiplies it.
    pub fade: f32,
    /// What a press draws: the wave, a flat highlight, nothing or a
    /// registered painter. Color, opacity and durations apply to each.
    pub effect: PressEffect,
}

impl Default for RippleStyle {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl RippleStyle {
    /// Opacity of the wave at its origin.
    pub const OPACITY: f32 = 0.12;
    /// Seconds the wave takes to cover the component.
    pub const EXPAND: f32 = 0.225;
    /// Seconds the wave takes to fade after the release.
    pub const FADE: f32 = 0.150;
    /// Longest expansion or fade accepted, in seconds.
    const MAX_SECONDS: f32 = 60.0;

    /// The ripple of Material 3: on, in the content color.
    pub const DEFAULT: Self = Self {
        enabled: true,
        color: None,
        opacity: Self::OPACITY,
        expand: Self::EXPAND,
        fade: Self::FADE,
        effect: PressEffect::Ripple,
    };

    /// No ripple.
    pub const OFF: Self = Self {
        enabled: false,
        ..Self::DEFAULT
    };

    /// Same ripple turned on or off.
    #[must_use]
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Same ripple in `color` (a role of the scheme or an explicit color).
    #[must_use]
    pub fn with_color(mut self, color: impl Into<StateColor>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Same ripple drawing `effect` on a press.
    #[must_use]
    pub fn with_effect(mut self, effect: PressEffect) -> Self {
        self.effect = effect;
        self
    }

    /// Same ripple in the content color of each component.
    #[must_use]
    pub fn with_content_color(mut self) -> Self {
        self.color = None;
        self
    }

    /// Same ripple with `opacity` at its origin.
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self.sanitized()
    }

    /// Same ripple growing for `expand` seconds and fading for `fade`.
    #[must_use]
    pub fn with_durations(mut self, expand: f32, fade: f32) -> Self {
        self.expand = expand;
        self.fade = fade;
        self.sanitized()
    }

    /// The opacity in `0..=1` and the durations in `0..=60`; a value that is
    /// not finite takes the Material 3 one, so two equal settings always
    /// compare equal.
    #[must_use]
    pub fn sanitized(self) -> Self {
        let fix = |v: f32, max: f32, baseline: f32| {
            if v.is_finite() {
                v.clamp(0.0, max)
            } else {
                baseline
            }
        };
        Self {
            opacity: fix(self.opacity, 1.0, Self::OPACITY),
            expand: fix(self.expand, Self::MAX_SECONDS, Self::EXPAND),
            fade: fix(self.fade, Self::MAX_SECONDS, Self::FADE),
            ..self
        }
    }

    /// Whether a press shows anything: on, with an opacity above zero and an
    /// effect other than [`PressEffect::None`].
    pub fn is_visible(&self) -> bool {
        self.enabled && self.opacity > 0.0 && self.effect != PressEffect::None
    }

    /// This ripple with its durations multiplied by `scale` (the duration
    /// scale of the theme).
    #[must_use]
    pub fn scaled(mut self, scale: f32) -> Self {
        if scale.is_finite() && scale >= 0.0 {
            self.expand *= scale;
            self.fade *= scale;
        }
        self
    }
}

/// What a subtree or one component changes in the ripple it inherits; every
/// field `None` inherits.
///
/// ```
/// use md3_design::color::Argb;
/// use md3_design::tokens::{RipplePatch, RippleStyle};
///
/// let red = RipplePatch::NONE.color(Argb::from_rgb(200, 0, 0));
/// assert!(red.over(RippleStyle::DEFAULT).enabled);
/// assert!(!RipplePatch::OFF.over(RippleStyle::DEFAULT).enabled);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RipplePatch {
    /// Whether a press starts a ripple.
    pub enabled: Option<bool>,
    /// Color of the wave.
    pub color: Option<StateColor>,
    /// Opacity of the wave at its origin, `0..=1`.
    pub opacity: Option<f32>,
    /// Seconds the wave takes to cover the component.
    pub expand: Option<f32>,
    /// Seconds the wave takes to fade after the release.
    pub fade: Option<f32>,
    /// What a press draws.
    pub effect: Option<PressEffect>,
}

impl RipplePatch {
    /// Nothing changed.
    pub const NONE: Self = Self {
        enabled: None,
        color: None,
        opacity: None,
        expand: None,
        fade: None,
        effect: None,
    };

    /// The ripple turned off.
    pub const OFF: Self = Self {
        enabled: Some(false),
        ..Self::NONE
    };

    /// Turns the ripple on or off.
    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = Some(enabled);
        self
    }

    /// Color of the wave (a role of the scheme or an explicit color).
    #[must_use]
    pub fn color(mut self, color: impl Into<StateColor>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Opacity of the wave at its origin; a value that is not finite is
    /// ignored.
    #[must_use]
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.is_finite().then(|| opacity.clamp(0.0, 1.0));
        self
    }

    /// Seconds the wave grows and fades; values that are not finite are
    /// ignored.
    #[must_use]
    pub fn durations(mut self, expand: f32, fade: f32) -> Self {
        self.expand = expand.is_finite().then_some(expand);
        self.fade = fade.is_finite().then_some(fade);
        self
    }

    /// What a press draws (see [`PressEffect`]).
    #[must_use]
    pub fn effect(mut self, effect: PressEffect) -> Self {
        self.effect = Some(effect);
        self
    }

    /// Whether nothing is set.
    pub const fn is_empty(&self) -> bool {
        self.enabled.is_none()
            && self.color.is_none()
            && self.opacity.is_none()
            && self.expand.is_none()
            && self.fade.is_none()
            && self.effect.is_none()
    }

    /// `base` with the fields set here on top.
    #[must_use]
    pub fn over(&self, base: RippleStyle) -> RippleStyle {
        if self.is_empty() {
            return base;
        }
        RippleStyle {
            enabled: self.enabled.unwrap_or(base.enabled),
            color: self.color.or(base.color),
            opacity: self.opacity.unwrap_or(base.opacity),
            expand: self.expand.unwrap_or(base.expand),
            fade: self.fade.unwrap_or(base.fade),
            effect: self.effect.unwrap_or(base.effect),
        }
        .sanitized()
    }

    /// This patch over `base`: fields set here win.
    #[must_use]
    pub fn merged_over(self, base: Self) -> Self {
        Self {
            enabled: self.enabled.or(base.enabled),
            color: self.color.or(base.color),
            opacity: self.opacity.or(base.opacity),
            expand: self.expand.or(base.expand),
            fade: self.fade.or(base.fade),
            effect: self.effect.or(base.effect),
        }
    }
}

/// The feedback every pressable component gives: the state layer (the hover,
/// focus, press and drag tint) and the press ripple.
///
/// ```
/// use md3_design::tokens::{InteractionEffects, RippleStyle};
/// use md3_design::{DesignConfig, ThemeManager};
///
/// let theme = ThemeManager::from_config(
///     DesignConfig::default()
///         .with_interaction_effects(InteractionEffects::DEFAULT.with_state_layer(false)),
/// )?;
/// // No hover, focus or press tint; disabled controls look the same.
/// assert_eq!(theme.state_layers().hover, 0.0);
/// assert_eq!(theme.state_layers().disabled_content, 0.38);
/// assert_eq!(theme.interaction_effects().ripple, RippleStyle::DEFAULT);
/// # Ok::<(), md3_design::UiMetricsError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InteractionEffects {
    /// Whether hover, focus, press and drag tint the component. Off, the
    /// opacities a widget reads from the theme are zero for those states;
    /// the disabled opacities are not touched.
    pub state_layer: bool,
    /// The press ripple.
    pub ripple: RippleStyle,
}

impl Default for InteractionEffects {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl InteractionEffects {
    /// Material 3: state layer and ripple on.
    pub const DEFAULT: Self = Self {
        state_layer: true,
        ripple: RippleStyle::DEFAULT,
    };

    /// Same effects with the state layer on or off.
    #[must_use]
    pub fn with_state_layer(mut self, state_layer: bool) -> Self {
        self.state_layer = state_layer;
        self
    }

    /// Same effects with `ripple`.
    #[must_use]
    pub fn with_ripple(mut self, ripple: RippleStyle) -> Self {
        self.ripple = ripple.sanitized();
        self
    }

    /// Same effects with no ripple.
    #[must_use]
    pub fn without_ripple(mut self) -> Self {
        self.ripple.enabled = false;
        self
    }

    /// The values in their ranges; see [`RippleStyle::sanitized`].
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.ripple = self.ripple.sanitized();
        self
    }

    /// The opacities a widget uses under these effects: `levels`, or
    /// `levels` with no interaction layer when the state layer is off. The
    /// one place the switch is applied.
    #[must_use]
    pub fn levels(&self, levels: StateLayerOpacity) -> StateLayerOpacity {
        if self.state_layer {
            levels
        } else {
            levels.without_interaction()
        }
    }
}
