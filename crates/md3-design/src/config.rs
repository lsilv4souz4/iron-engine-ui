//! [`DesignConfig`]: the single place that defines how the library looks.
//!
//! Configuration is plain Rust, checked by the compiler: there
//! is no theme file to parse. The only runtime check is the text scale range,
//! reported by [`DesignConfig::validate`].

use crate::color::{Argb, ContrastLevel, Variant};
use crate::motion::{MotionScheme, ReducedMotion};
use crate::tokens::{StateLayerOpacity, TypographyScale};

use crate::components::ComponentMetrics;
use crate::fonts::{FontFamily, FontSettings, OpticalSizing};
use crate::metrics::UiDensity;
use crate::shape::CornerGeometry;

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
    /// Row and padding density.
    pub density: UiDensity,
    /// Text zoom, finite within `0.5..=3.0`.
    pub text_scale: f32,
    /// Corner family of every surface that does not override it.
    pub shape_family: CornerGeometry,
    /// Type scale.
    pub typography: TypographyScale,
    /// Motion scheme: Standard or Expressive springs.
    pub motion: MotionScheme,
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
    /// Application request to avoid translucent materials.
    pub reduced_transparency: bool,
    /// Glass on the navigation layer: bars, menus, sheets and floating
    /// buttons paint the regular glass material.
    /// Off by default.
    pub glass_chrome: bool,
    /// Component sizes at standard density.
    pub components: ComponentMetrics,
    /// Text family, base weight and optical sizing.
    pub font: FontSettings,
    /// Central state-layer opacities (hover, focus, press, drag,
    /// disabled). Every widget reads them from the theme unless it declares a
    /// local override, like a CSS custom property set on `:root`.
    pub state_layers: StateLayerOpacity,
    /// The look of the floating surfaces; `None` (the default) keeps
    /// the Material colour of each component.
    pub popup_surface: Option<PopupSurface>,
}

impl Default for DesignConfig {
    fn default() -> Self {
        Self {
            seed: MATERIAL3_SEED,
            variant: Variant::TonalSpot,
            contrast: ContrastLevel::Standard,
            dark: false,
            density: UiDensity::Standard,
            text_scale: 1.0,
            shape_family: CornerGeometry::Circular,
            typography: TypographyScale::default(),
            motion: MotionScheme::Standard,
            reduced_motion: false,
            motion_policy: MotionPolicy::FollowSystem,
            reduced_motion_policy: ReducedMotion::ShortFade,
            reduced_transparency: false,
            glass_chrome: false,
            components: ComponentMetrics::MATERIAL3,
            font: FontSettings::default(),
            state_layers: StateLayerOpacity::default(),
            popup_surface: None,
        }
    }
}

impl DesignConfig {
    /// Material 3 baseline (same as `Default`).
    pub fn material3() -> Self {
        Self::default()
    }
    /// Text scale must be finite and within `0.5..=3.0`.
    pub fn validate(&self) -> Result<(), &'static str> {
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
    /// What an animation does while motion is reduced (a short fade
    /// by default; `JumpToEnd` lands at once).
    pub fn with_reduced_motion_policy(mut self, policy: ReducedMotion) -> Self {
        self.reduced_motion_policy = policy;
        self
    }
    /// Turns glass on the navigation layer on or off ([`Self::glass_chrome`]).
    pub fn with_glass_chrome(mut self, glass: bool) -> Self {
        self.glass_chrome = glass;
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
    /// One look for every floating surface (see [`PopupSurface`]).
    pub fn with_popup_surface(mut self, surface: PopupSurface) -> Self {
        self.popup_surface = Some(surface);
        self
    }
    /// Replaces every font setting at once.
    pub fn with_font_settings(mut self, font: FontSettings) -> Self {
        self.font = font.sanitized();
        self
    }
}

/// The look of every floating surface (menus, popovers, dialogs, the
/// open list of a select, tooltips), set once by the application instead of
/// the Material colour of each component.
///
/// The text on those surfaces keeps the colours of the scheme, so choose a
/// background that suits it (a dark one in a dark theme). High contrast and
/// forced colours ignore the option.
///
/// ```
/// use md3_design::color::Argb;
/// use md3_design::{DesignConfig, PopupSurface};
/// let graphite = PopupSurface::new(Argb::from_rgb(30, 31, 34))
///     .with_border(Argb::from_rgb(90, 92, 98), 1.0);
/// let config = DesignConfig::material3().with_dark(true).with_popup_surface(graphite);
/// assert_eq!(config.popup_surface, Some(graphite));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupSurface {
    /// Fill of the surface.
    pub background: Argb,
    /// Colour of the border; `None` keeps the border each surface has.
    pub border: Option<Argb>,
    /// Width of the border in dp.
    pub border_width: f32,
}

impl PopupSurface {
    /// A surface with this fill and the border each component has.
    pub fn new(background: Argb) -> Self {
        Self {
            background,
            border: None,
            border_width: 1.0,
        }
    }

    /// A border of this colour and width (in dp; a width that is not a
    /// positive number counts as 1).
    pub fn with_border(mut self, color: Argb, width: f32) -> Self {
        self.border = Some(color);
        self.border_width = if width.is_finite() && width > 0.0 {
            width
        } else {
            1.0
        };
        self
    }
}
