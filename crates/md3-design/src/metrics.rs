//! Logical UI metrics, independent of the monitor's physical DPI scale.
//! Density changes spacing/row allocation; it never shrinks the chosen text.
//!
//! Density adjusts library row heights by -8/0/+8 dp: `padding()` applies half of it
//! (-4/0/+4 dp, never below 2 dp) on each side. It is not a transform:
//! explicit consumer dimensions, icons, strokes and effect radii stay in logical dp.
//! Text zoom accepts finite 0.5..=3.0; standard typography is preserved when toggling.
//! Custom widgets resolve their base type sizes through `CssContext::ui_metrics` during
//! layout, and reuse those resolved values for painting, input and accessible text.
//!
//! `UiMetrics` also carries the resolved [`ComponentMetrics`] of the
//! theme, so every widget that already stores its metrics reads component
//! sizes (menu item height, title bar, touch target…) from the same source.
//!
//! The component sizes are several hundred numbers and every widget keeps a
//! copy of its `UiMetrics`, so `UiMetrics` holds them by reference: each
//! distinct set is kept once for the life of the program and shared. A copy
//! of `UiMetrics` stays small whatever the number of component groups.
//!
//! ```
//! use md3_design::{UiDensity, UiMetrics};
//!
//! let metrics = UiMetrics::new(2.0, UiDensity::Comfortable)?;
//! assert_eq!(metrics.font_size(14), 28);
//! assert_eq!(metrics.components().menu.item_height, 48.0);
//! # Ok::<(), md3_design::UiMetricsError>(())
//! ```

use crate::components::ComponentMetrics;
use crate::tokens::{TextStyle, TypographyScale};
use std::sync::Mutex;

/// The factory sets, shared without a lookup.
static FACTORY_SETS: [ComponentMetrics; 4] = [
    ComponentMetrics::MATERIAL3,
    ComponentMetrics::GLASS,
    ComponentMetrics::CRISP,
    ComponentMetrics::MINIMAL,
];

/// Every other set an app has used, each kept once.
static SHARED_SETS: Mutex<Vec<&'static ComponentMetrics>> = Mutex::new(Vec::new());

/// The one shared copy of `components`.
///
/// A set that was never seen is kept for the life of the program: a theme
/// has one, and an app that tunes a size live adds one per distinct value.
fn shared(components: ComponentMetrics) -> &'static ComponentMetrics {
    if let Some(found) = FACTORY_SETS.iter().find(|set| **set == components) {
        return found;
    }
    let mut sets = SHARED_SETS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(found) = sets.iter().copied().find(|set| **set == components) {
        return found;
    }
    let kept: &'static ComponentMetrics = Box::leak(Box::new(components));
    sets.push(kept);
    kept
}

/// How many component size sets beyond the factory ones the program keeps
/// (each lives until the program ends).
pub fn shared_component_sets() -> usize {
    SHARED_SETS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len()
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
/// How tight rows and paddings are.
pub enum UiDensity {
    /// Tighter rows and paddings.
    Compact,
    #[default]
    /// Material 3 baseline.
    Standard,
    /// Looser rows and paddings.
    Comfortable,
}
impl UiDensity {
    /// Height added to (or taken from) a standard row, in dp.
    pub fn vertical_adjustment(self) -> f32 {
        match self {
            Self::Compact => -8.0,
            Self::Standard => 0.0,
            Self::Comfortable => 8.0,
        }
    }
    /// Padding adjusted for the density, never below 2 dp.
    pub fn padding(self, standard: f32) -> f32 {
        (standard + self.vertical_adjustment() * 0.5).max(2.0)
    }
}

/// A text scale that is not finite or not within `0.5..=3.0`; returned by
/// [`UiMetrics::new`], [`UiMetrics::with_text_scale`] and every theme and
/// configuration call that validates the text scale.
///
/// ```
/// use md3_design::{UiDensity, UiMetrics, UiMetricsError};
///
/// assert_eq!(
///     UiMetrics::new(4.0, UiDensity::Standard),
///     Err(UiMetricsError::TextScaleOutOfRange { text_scale: 4.0 })
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum UiMetricsError {
    /// The text scale is not finite or not within `0.5..=3.0`.
    TextScaleOutOfRange {
        /// The rejected text scale.
        text_scale: f32,
    },
}

impl std::fmt::Display for UiMetricsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TextScaleOutOfRange { .. } => {
                f.write_str("Text scale must be finite and within 0.5..=3.0")
            }
        }
    }
}

impl std::error::Error for UiMetricsError {}

/// Validated per-tree metrics. Font sizes and line heights are logical dp;
/// raster/device scale is applied later by the renderer, exactly once.
#[derive(Debug, Clone, Copy)]
pub struct UiMetrics {
    text_scale: f32,
    density: UiDensity,
    /// Shared: see the module documentation.
    components: &'static ComponentMetrics,
    typography: TypographyScale,
    anatomy: crate::profile::ComponentAnatomy,
}
impl PartialEq for UiMetrics {
    fn eq(&self, other: &Self) -> bool {
        // Equal sets share one copy, so the pointers settle the common case
        // without comparing every number.
        self.text_scale == other.text_scale
            && self.density == other.density
            && (std::ptr::eq(self.components, other.components)
                || self.components == other.components)
            && self.typography == other.typography
            && self.anatomy == other.anatomy
    }
}
impl Default for UiMetrics {
    fn default() -> Self {
        Self {
            text_scale: 1.0,
            density: UiDensity::Standard,
            components: &FACTORY_SETS[0],
            typography: TypographyScale::default(),
            anatomy: crate::profile::ComponentAnatomy::default(),
        }
    }
}
impl UiMetrics {
    /// Creates metrics; `text_scale` must be finite and within `0.5..=3.0`.
    pub fn new(text_scale: f32, density: UiDensity) -> Result<Self, UiMetricsError> {
        if !text_scale.is_finite() || !(0.5..=3.0).contains(&text_scale) {
            return Err(UiMetricsError::TextScaleOutOfRange { text_scale });
        }
        Ok(Self {
            text_scale,
            density,
            components: &FACTORY_SETS[0],
            typography: TypographyScale::default(),
            anatomy: crate::profile::ComponentAnatomy::default(),
        })
    }
    /// Text scale factor.
    pub fn text_scale(self) -> f32 {
        self.text_scale
    }
    /// Density.
    pub fn density(self) -> UiDensity {
        self.density
    }
    /// Standard-density component sizes resolved by the theme.
    pub fn components(&self) -> &ComponentMetrics {
        self.components
    }
    /// Same metrics with another density.
    pub fn with_density(self, density: UiDensity) -> Self {
        Self { density, ..self }
    }
    /// Same metrics with another text scale, validated like [`Self::new`].
    pub fn with_text_scale(self, scale: f32) -> Result<Self, UiMetricsError> {
        Ok(Self {
            components: self.components,
            typography: self.typography,
            anatomy: self.anatomy,
            ..Self::new(scale, self.density)?
        })
    }
    /// Same metrics with other component sizes (normally set by the theme).
    pub fn with_components(self, components: ComponentMetrics) -> Self {
        Self {
            components: shared(components),
            ..self
        }
    }
    /// Same metrics with another internal arrangement of the components
    /// (normally set by the theme).
    pub fn with_anatomy(self, anatomy: crate::profile::ComponentAnatomy) -> Self {
        Self { anatomy, ..self }
    }
    /// Internal arrangement of the components resolved by the theme.
    pub fn anatomy(&self) -> &crate::profile::ComponentAnatomy {
        &self.anatomy
    }
    /// Same metrics with another type scale (normally set by the theme).
    pub fn with_typography(self, typography: TypographyScale) -> Self {
        Self { typography, ..self }
    }
    /// Type scale resolved by the theme.
    pub fn typography(&self) -> &TypographyScale {
        &self.typography
    }
    /// Resolves a Material 3 role: size and line height follow the
    /// text scale, the weight comes from the theme's type scale.
    ///
    /// ```
    /// use md3_design::{TypeRole, UiDensity, UiMetrics};
    ///
    /// let label = UiMetrics::default().type_style(TypeRole::LabelLarge);
    /// assert_eq!((label.size, label.weight, label.line_height), (14, 500, 20.0));
    /// let big = UiMetrics::new(2.0, UiDensity::Standard)?.type_style(TypeRole::LabelLarge);
    /// assert_eq!((big.size, big.line_height), (28, 40.0));
    /// # Ok::<(), md3_design::UiMetricsError>(())
    /// ```
    pub fn type_style(&self, role: TypeRole) -> TypeStyle {
        let token = role.token(&self.typography);
        let size = self.font_size(token.font_size.round().max(1.0) as u32);
        let line_height = self.text_height(token.line_height).max(size as f32);
        TypeStyle {
            role,
            size,
            weight: token.font_weight.clamp(100, 900),
            line_height,
            tracking_em: if token.font_size > 0.0 {
                token.letter_spacing / token.font_size
            } else {
                0.0
            },
        }
    }
    /// Font size scaled by the text scale, in whole dp.
    #[inline]
    pub fn font_size(&self, standard: u32) -> u32 {
        (standard.max(1) as f64 * self.text_scale as f64)
            .round()
            .clamp(1.0, u32::MAX as f64) as u32
    }
    /// Line height scaled by the text scale.
    #[inline]
    pub fn text_height(&self, standard: f32) -> f32 {
        standard * self.text_scale
    }
    /// Rows remain large enough for scaled text even at compact density.
    #[inline]
    pub fn row_height(&self, standard: f32, line_height: f32, padding: f32) -> f32 {
        (standard + self.density.vertical_adjustment())
            .max(self.text_height(line_height) + 2.0 * self.density.padding(padding))
            .max(24.0)
    }
    /// Padding adjusted for the density.
    #[inline]
    pub fn padding(&self, standard: f32) -> f32 {
        self.density.padding(standard)
    }
}

/// Material 3 type scale role. Widgets pick text by role, never by
/// a raw size: [`UiMetrics::type_style`] resolves size, weight, line height
/// and tracking from the theme's [`TypographyScale`] and text scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeRole {
    /// 57/64, 400.
    DisplayLarge,
    /// 45/52, 400.
    DisplayMedium,
    /// 36/44, 400.
    DisplaySmall,
    /// 32/40, 400.
    HeadlineLarge,
    /// 28/36, 400.
    HeadlineMedium,
    /// 24/32, 400.
    HeadlineSmall,
    /// 22/28, 400.
    TitleLarge,
    /// 16/24, 500.
    TitleMedium,
    /// 14/20, 500.
    TitleSmall,
    /// 16/24, 400.
    BodyLarge,
    /// 14/20, 400.
    BodyMedium,
    /// 12/16, 400.
    BodySmall,
    /// 14/20, 500.
    LabelLarge,
    /// 12/16, 500.
    LabelMedium,
    /// 11/16, 500.
    LabelSmall,
}

impl TypeRole {
    /// Every role, largest first.
    pub const ALL: [TypeRole; 15] = [
        Self::DisplayLarge,
        Self::DisplayMedium,
        Self::DisplaySmall,
        Self::HeadlineLarge,
        Self::HeadlineMedium,
        Self::HeadlineSmall,
        Self::TitleLarge,
        Self::TitleMedium,
        Self::TitleSmall,
        Self::BodyLarge,
        Self::BodyMedium,
        Self::BodySmall,
        Self::LabelLarge,
        Self::LabelMedium,
        Self::LabelSmall,
    ];
    /// Token of this role in `scale`.
    pub fn token(self, scale: &TypographyScale) -> TextStyle {
        match self {
            Self::DisplayLarge => scale.display_large,
            Self::DisplayMedium => scale.display_medium,
            Self::DisplaySmall => scale.display_small,
            Self::HeadlineLarge => scale.headline_large,
            Self::HeadlineMedium => scale.headline_medium,
            Self::HeadlineSmall => scale.headline_small,
            Self::TitleLarge => scale.title_large,
            Self::TitleMedium => scale.title_medium,
            Self::TitleSmall => scale.title_small,
            Self::BodyLarge => scale.body_large,
            Self::BodyMedium => scale.body_medium,
            Self::BodySmall => scale.body_small,
            Self::LabelLarge => scale.label_large,
            Self::LabelMedium => scale.label_medium,
            Self::LabelSmall => scale.label_small,
        }
    }
}

/// A resolved type style: what a widget needs to measure and paint
/// text of one [`TypeRole`]. Sizes are logical dp, already text-scaled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypeStyle {
    /// Role it was resolved from.
    pub role: TypeRole,
    /// Font size in whole dp (text scale applied).
    pub size: u32,
    /// Style weight (100..=900) from the type scale. The renderer shifts it
    /// by the theme base weight offset and adds the optical delta.
    pub weight: u16,
    /// Line height in dp (text scale applied), never below `size`.
    pub line_height: f32,
    /// Material letter spacing in em (informational: the pipeline applies the
    /// optical tracking of the theme, see `OpticalSizing`).
    pub tracking_em: f32,
}

impl TypeStyle {
    /// Baseline of a single line vertically centered in a box starting at
    /// `top` with height `height` (same rule the widgets used: center + 0.35 em).
    pub fn centered_baseline(&self, top: f32, height: f32) -> f32 {
        top + height * 0.5 + self.size as f32 * 0.35
    }
}

#[cfg(test)]
mod shared_sets {
    use super::*;

    /// Every widget keeps a `UiMetrics` and the layout passes it down level
    /// by level. With the component sizes inside it (1416 bytes when the
    /// profiles added their groups) a deep tree overflowed a 2 MB stack.
    #[test]
    fn a_copy_stays_small_whatever_the_number_of_component_groups() {
        assert!(std::mem::size_of::<ComponentMetrics>() > 1000);
        assert!(
            std::mem::size_of::<UiMetrics>() <= 320,
            "UiMetrics is {} bytes",
            std::mem::size_of::<UiMetrics>()
        );
    }

    #[test]
    fn equal_sets_share_one_copy() {
        let base = UiMetrics::default();
        let glass = base.with_components(ComponentMetrics::GLASS);
        assert!(std::ptr::eq(
            glass.components(),
            base.with_components(ComponentMetrics::GLASS).components()
        ));
        assert_ne!(base, glass);
        assert_eq!(base, glass.with_components(ComponentMetrics::MATERIAL3));

        let mut own = ComponentMetrics::MATERIAL3;
        own.menu.item_height = 41.5;
        let before = shared_component_sets();
        let first = base.with_components(own);
        let second = base.with_components(own);
        assert!(std::ptr::eq(first.components(), second.components()));
        assert_eq!(first, second);
        assert_eq!(first.components().menu.item_height, 41.5);
        // Kept once, however many times it is asked for.
        assert!(shared_component_sets() <= before + 1);
    }
}
