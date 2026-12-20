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
    /// Derived: the main ink over glass. Text and icons drawn with a vibrant
    /// role take some of the color behind them and keep 4.5:1 against it.
    VibrantPrimary,
    /// Derived: supporting ink over glass, quieter than
    /// [`Self::VibrantPrimary`].
    VibrantSecondary,
    /// Derived: the quietest ink over glass.
    VibrantTertiary,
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
            Self::VibrantPrimary => scheme.on_surface,
            Self::VibrantSecondary => scheme.on_surface_variant,
            Self::VibrantTertiary => scheme.outline,
        }
    }

    /// Whether what is drawn with this role blends with what is behind it.
    pub const fn is_vibrant(self) -> bool {
        matches!(
            self,
            Self::VibrantPrimary | Self::VibrantSecondary | Self::VibrantTertiary
        )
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

impl ColorRole {
    /// Every role, in declaration order.
    pub const ALL: [Self; 39] = [
        Self::Primary,
        Self::OnPrimary,
        Self::PrimaryContainer,
        Self::OnPrimaryContainer,
        Self::Secondary,
        Self::OnSecondary,
        Self::SecondaryContainer,
        Self::OnSecondaryContainer,
        Self::Tertiary,
        Self::OnTertiary,
        Self::TertiaryContainer,
        Self::OnTertiaryContainer,
        Self::Error,
        Self::OnError,
        Self::ErrorContainer,
        Self::OnErrorContainer,
        Self::Surface,
        Self::OnSurface,
        Self::SurfaceVariant,
        Self::OnSurfaceVariant,
        Self::Outline,
        Self::OutlineVariant,
        Self::Shadow,
        Self::Scrim,
        Self::InverseSurface,
        Self::InverseOnSurface,
        Self::InversePrimary,
        Self::SurfaceDim,
        Self::SurfaceBright,
        Self::SurfaceContainerLowest,
        Self::SurfaceContainerLow,
        Self::SurfaceContainer,
        Self::SurfaceContainerHigh,
        Self::SurfaceContainerHighest,
        Self::WarningContainer,
        Self::OnWarningContainer,
        Self::VibrantPrimary,
        Self::VibrantSecondary,
        Self::VibrantTertiary,
    ];

    /// Whether the role is a field of the scheme. The warning pair and
    /// the vibrant inks are derived from other roles at paint time, so they
    /// are not.
    pub fn is_scheme_field(self) -> bool {
        !self.is_vibrant() && !matches!(self, Self::WarningContainer | Self::OnWarningContainer)
    }

    /// The scheme field of this role; `None` for a derived role.
    fn field(self, scheme: &mut DynamicScheme) -> Option<&mut Argb> {
        Some(match self {
            Self::Primary => &mut scheme.primary,
            Self::OnPrimary => &mut scheme.on_primary,
            Self::PrimaryContainer => &mut scheme.primary_container,
            Self::OnPrimaryContainer => &mut scheme.on_primary_container,
            Self::Secondary => &mut scheme.secondary,
            Self::OnSecondary => &mut scheme.on_secondary,
            Self::SecondaryContainer => &mut scheme.secondary_container,
            Self::OnSecondaryContainer => &mut scheme.on_secondary_container,
            Self::Tertiary => &mut scheme.tertiary,
            Self::OnTertiary => &mut scheme.on_tertiary,
            Self::TertiaryContainer => &mut scheme.tertiary_container,
            Self::OnTertiaryContainer => &mut scheme.on_tertiary_container,
            Self::Error => &mut scheme.error,
            Self::OnError => &mut scheme.on_error,
            Self::ErrorContainer => &mut scheme.error_container,
            Self::OnErrorContainer => &mut scheme.on_error_container,
            Self::Surface => &mut scheme.surface,
            Self::OnSurface => &mut scheme.on_surface,
            Self::SurfaceVariant => &mut scheme.surface_variant,
            Self::OnSurfaceVariant => &mut scheme.on_surface_variant,
            Self::Outline => &mut scheme.outline,
            Self::OutlineVariant => &mut scheme.outline_variant,
            Self::Shadow => &mut scheme.shadow,
            Self::Scrim => &mut scheme.scrim,
            Self::InverseSurface => &mut scheme.inverse_surface,
            Self::InverseOnSurface => &mut scheme.inverse_on_surface,
            Self::InversePrimary => &mut scheme.inverse_primary,
            Self::SurfaceDim => &mut scheme.surface_dim,
            Self::SurfaceBright => &mut scheme.surface_bright,
            Self::SurfaceContainerLowest => &mut scheme.surface_container_lowest,
            Self::SurfaceContainerLow => &mut scheme.surface_container_low,
            Self::SurfaceContainer => &mut scheme.surface_container,
            Self::SurfaceContainerHigh => &mut scheme.surface_container_high,
            Self::SurfaceContainerHighest => &mut scheme.surface_container_highest,
            Self::WarningContainer
            | Self::OnWarningContainer
            | Self::VibrantPrimary
            | Self::VibrantSecondary
            | Self::VibrantTertiary => return None,
        })
    }
}

/// A fill and the role of the content drawn over it.
const ON_PAIRS: [(ColorRole, ColorRole); 11] = [
    (ColorRole::Primary, ColorRole::OnPrimary),
    (ColorRole::PrimaryContainer, ColorRole::OnPrimaryContainer),
    (ColorRole::Secondary, ColorRole::OnSecondary),
    (
        ColorRole::SecondaryContainer,
        ColorRole::OnSecondaryContainer,
    ),
    (ColorRole::Tertiary, ColorRole::OnTertiary),
    (ColorRole::TertiaryContainer, ColorRole::OnTertiaryContainer),
    (ColorRole::Error, ColorRole::OnError),
    (ColorRole::ErrorContainer, ColorRole::OnErrorContainer),
    (ColorRole::Surface, ColorRole::OnSurface),
    (ColorRole::SurfaceVariant, ColorRole::OnSurfaceVariant),
    (ColorRole::InverseSurface, ColorRole::InverseOnSurface),
];

/// Contrast ratio the content of a pinned fill keeps.
const PINNED_TEXT_CONTRAST: f64 = 4.5;

/// Colors the application pins to single roles, over the scheme generated
/// from the seed. A pinned role keeps its exact color in light and dark, in
/// every variant and for every seed; the other roles stay generated.
///
/// When a fill role (`Primary`, `PrimaryContainer`, `Surface`, …) is pinned
/// and its content role (`OnPrimary`, …) is not, the content keeps the
/// generated color while it reads over the pinned fill (4.5:1) and becomes
/// black or white otherwise. A role the application pinned is never derived
/// again.
///
/// Under high contrast and forced colors the pins are ignored, like any
/// explicit color of the app style: the scheme of that level is used as
/// generated.
///
/// The derived warning pair ([`ColorRole::WarningContainer`],
/// [`ColorRole::OnWarningContainer`]) is not a scheme field and cannot be
/// pinned: a pin for it is not stored.
///
/// ```
/// use md3_design::color::Argb;
/// use md3_design::{ColorOverrides, ColorRole};
///
/// let brand = Argb::from_rgb(0x00, 0x5A, 0xC1);
/// let pins = ColorOverrides::NONE.with(ColorRole::Primary, brand);
/// assert_eq!(pins.get(ColorRole::Primary), Some(brand));
/// assert_eq!(pins.get(ColorRole::Secondary), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorOverrides {
    /// Bit `i` is set when role `i` of [`ColorRole::ALL`] is pinned.
    pinned: u64,
    /// Pinned colors; an entry that is not pinned stays transparent, so two
    /// values with the same pins compare equal.
    colors: [Argb; 39],
}

impl Default for ColorOverrides {
    fn default() -> Self {
        Self::NONE
    }
}

// Indices are `ColorRole` discriminants over a table with one entry per role.
#[allow(clippy::indexing_slicing)]
impl ColorOverrides {
    /// No role pinned.
    pub const NONE: Self = Self {
        pinned: 0,
        colors: [Argb::TRANSPARENT; 39],
    };

    /// Same pins with `role` pinned to `color`.
    #[must_use]
    pub fn with(mut self, role: ColorRole, color: Argb) -> Self {
        self.set(role, Some(color));
        self
    }

    /// Pins `role` to a color, or releases it with `None`. `true` when the
    /// pins changed.
    pub fn set(&mut self, role: ColorRole, color: Option<Argb>) -> bool {
        if !role.is_scheme_field() || self.get(role) == color {
            return false;
        }
        let index = role as usize;
        match color {
            Some(color) => {
                self.pinned |= 1 << index;
                self.colors[index] = color;
            }
            None => {
                self.pinned &= !(1 << index);
                self.colors[index] = Argb::TRANSPARENT;
            }
        }
        true
    }

    /// The color `role` is pinned to.
    pub fn get(&self, role: ColorRole) -> Option<Argb> {
        let index = role as usize;
        (self.pinned & (1 << index) != 0).then(|| self.colors[index])
    }

    /// `true` when no role is pinned.
    pub fn is_empty(&self) -> bool {
        self.pinned == 0
    }

    /// The pinned roles and their colors, in the order of [`ColorRole::ALL`].
    pub fn iter(&self) -> impl Iterator<Item = (ColorRole, Argb)> + '_ {
        ColorRole::ALL
            .into_iter()
            .filter_map(|role| self.get(role).map(|color| (role, color)))
    }

    /// These pins with the ones of `over` on top.
    #[must_use]
    pub fn merged(mut self, over: &Self) -> Self {
        for (role, color) in over.iter() {
            self.set(role, Some(color));
        }
        self
    }

    /// Writes the pinned colors into `scheme` and settles the content role of
    /// every pinned fill (see the type docs). The alias roles (`background`,
    /// `on_background`, `surface_tint`) keep following the roles they alias.
    pub fn apply(&self, scheme: &mut DynamicScheme) {
        if self.is_empty() {
            return;
        }
        let background_is_alias = scheme.background == scheme.surface;
        let on_background_is_alias = scheme.on_background == scheme.on_surface;
        let surface_tint_is_alias = scheme.surface_tint == scheme.primary;
        for (role, color) in self.iter() {
            if let Some(field) = role.field(scheme) {
                *field = color;
            }
        }
        for (fill, on) in ON_PAIRS {
            let Some(pinned) = self.get(fill) else {
                continue;
            };
            if self.get(on).is_some() {
                continue;
            }
            let seen = over_surface(pinned, scheme.surface);
            let generated = on.color(scheme);
            let readable = crate::color::readable_foreground(seen, generated, PINNED_TEXT_CONTRAST)
                .unwrap_or(generated);
            if let Some(field) = on.field(scheme) {
                *field = readable;
            }
        }
        if background_is_alias {
            scheme.background = scheme.surface;
        }
        if on_background_is_alias {
            scheme.on_background = scheme.on_surface;
        }
        if surface_tint_is_alias {
            scheme.surface_tint = scheme.primary;
        }
    }
}

/// `color` as seen over an opaque `surface` (a translucent pin is judged the
/// way it will be painted).
fn over_surface(color: Argb, surface: Argb) -> Argb {
    let a = u32::from(color.a());
    let mix = |f: u8, b: u8| ((u32::from(f) * a + u32::from(b) * (255 - a) + 127) / 255) as u8;
    Argb::from_rgb(
        mix(color.r(), surface.r()),
        mix(color.g(), surface.g()),
        mix(color.b(), surface.b()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pin table is indexed by discriminant: `ALL` lists every role in
    /// declaration order.
    #[test]
    fn roles_index_the_pin_table_in_declaration_order() {
        for (index, role) in ColorRole::ALL.into_iter().enumerate() {
            assert_eq!(role as usize, index);
        }
        assert!(ColorRole::ALL.len() <= u64::BITS as usize);
    }
}
