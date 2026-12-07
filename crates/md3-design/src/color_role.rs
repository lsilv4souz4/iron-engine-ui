//! A named color role of the scheme, as a comparable value.

use crate::color::{Argb, DynamicScheme, Hct};

/// Warning amber hue (HCT, roughly orange-yellow).
const WARNING_HUE: f64 = 75.0;
/// Minimum warning chroma, so the amber does not come out gray in low-chroma themes.
const WARNING_MIN_CHROMA: f64 = 36.0;

/// The 34 Material 3 color roles of a [`DynamicScheme`], plus the derived warning pair. It is data, not
/// a function: it compares, hashes and copies, and resolves against the
/// current scheme at paint time, so it follows theme changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorRole {
    /// `primary`.
    Primary,
    /// `on_primary`.
    OnPrimary,
    /// `primary_container`.
    PrimaryContainer,
    /// `on_primary_container`.
    OnPrimaryContainer,
    /// `secondary`.
    Secondary,
    /// `on_secondary`.
    OnSecondary,
    /// `secondary_container`.
    SecondaryContainer,
    /// `on_secondary_container`.
    OnSecondaryContainer,
    /// `tertiary`.
    Tertiary,
    /// `on_tertiary`.
    OnTertiary,
    /// `tertiary_container`.
    TertiaryContainer,
    /// `on_tertiary_container`.
    OnTertiaryContainer,
    /// `error`.
    Error,
    /// `on_error`.
    OnError,
    /// `error_container`.
    ErrorContainer,
    /// `on_error_container`.
    OnErrorContainer,
    /// `surface`.
    Surface,
    /// `on_surface`.
    OnSurface,
    /// `surface_variant`.
    SurfaceVariant,
    /// `on_surface_variant`.
    OnSurfaceVariant,
    /// `outline`.
    Outline,
    /// `outline_variant`.
    OutlineVariant,
    /// `shadow`.
    Shadow,
    /// `scrim`.
    Scrim,
    /// `inverse_surface`.
    InverseSurface,
    /// `inverse_on_surface`.
    InverseOnSurface,
    /// `inverse_primary`.
    InversePrimary,
    /// `surface_dim`.
    SurfaceDim,
    /// `surface_bright`.
    SurfaceBright,
    /// `surface_container_lowest`.
    SurfaceContainerLowest,
    /// `surface_container_low`.
    SurfaceContainerLow,
    /// `surface_container`.
    SurfaceContainer,
    /// `surface_container_high`.
    SurfaceContainerHigh,
    /// `surface_container_highest`.
    SurfaceContainerHighest,
    /// Derived, not a scheme field: the warning container, a fixed amber hue with
    /// the chroma of `tertiary` (at least 36), tone 90 in light and 30 in dark.
    WarningContainer,
    /// Derived: the content color over [`Self::WarningContainer`], tone 10 in
    /// light and 90 in dark.
    OnWarningContainer,
}

impl ColorRole {
    /// The color of this role in `scheme`.
    pub fn color(self, scheme: &DynamicScheme) -> Argb {
        match self {
            Self::Primary => scheme.primary,
            Self::OnPrimary => scheme.on_primary,
            Self::PrimaryContainer => scheme.primary_container,
            Self::OnPrimaryContainer => scheme.on_primary_container,
            Self::Secondary => scheme.secondary,
            Self::OnSecondary => scheme.on_secondary,
            Self::SecondaryContainer => scheme.secondary_container,
            Self::OnSecondaryContainer => scheme.on_secondary_container,
            Self::Tertiary => scheme.tertiary,
            Self::OnTertiary => scheme.on_tertiary,
            Self::TertiaryContainer => scheme.tertiary_container,
            Self::OnTertiaryContainer => scheme.on_tertiary_container,
            Self::Error => scheme.error,
            Self::OnError => scheme.on_error,
            Self::ErrorContainer => scheme.error_container,
            Self::OnErrorContainer => scheme.on_error_container,
            Self::Surface => scheme.surface,
            Self::OnSurface => scheme.on_surface,
            Self::SurfaceVariant => scheme.surface_variant,
            Self::OnSurfaceVariant => scheme.on_surface_variant,
            Self::Outline => scheme.outline,
            Self::OutlineVariant => scheme.outline_variant,
            Self::Shadow => scheme.shadow,
            Self::Scrim => scheme.scrim,
            Self::InverseSurface => scheme.inverse_surface,
            Self::InverseOnSurface => scheme.inverse_on_surface,
            Self::InversePrimary => scheme.inverse_primary,
            Self::SurfaceDim => scheme.surface_dim,
            Self::SurfaceBright => scheme.surface_bright,
            Self::SurfaceContainerLowest => scheme.surface_container_lowest,
            Self::SurfaceContainerLow => scheme.surface_container_low,
            Self::SurfaceContainer => scheme.surface_container,
            Self::SurfaceContainerHigh => scheme.surface_container_high,
            Self::SurfaceContainerHighest => scheme.surface_container_highest,
            Self::WarningContainer => warning_tones(scheme).0,
            Self::OnWarningContainer => warning_tones(scheme).1,
        }
    }
}

/// (container, on-container) of the warning, derived from `scheme`: the tones
/// give contrast above 4.5:1 with margin, and the amber is not confused with
/// success, which uses `tertiary_container` directly.
fn warning_tones(scheme: &DynamicScheme) -> (Argb, Argb) {
    let chroma = Hct::from_argb(scheme.tertiary)
        .chroma()
        .max(WARNING_MIN_CHROMA);
    let (container, on) = if scheme.is_dark {
        (30.0, 90.0)
    } else {
        (90.0, 10.0)
    };
    (
        Hct::from_hct(WARNING_HUE, chroma, container).argb(),
        Hct::from_hct(WARNING_HUE, chroma, on).argb(),
    )
}
