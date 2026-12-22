//! Dynamic Schemes (DynamicScheme) of Material Design 3
//!
//! Semantic color roles of Material Design 3 for light and dark modes,
//! with scheme variants (TonalSpot, Neutral, Vibrant, Expressive, Fidelity,
//! Content, Rainbow, FruitSalad, Monochrome) and four contrast levels
//! (Reduced, Standard, Medium, High) applied to all text roles.
//!
//! The chroma constants follow the variants of the Material Color Utilities
//! (2021 values). The hue rotation does too, except in Expressive and Vibrant,
//! which rotate by a fixed angle instead of one per band of hue, and in the
//! tertiary of Fidelity and Content, 60 degrees from the source. The tones per contrast level are an in-house linear
//! interpolation, not an exact copy of the MCU curves.

use crate::color::hct::Hct;
use crate::color::palette::TonalPalette;
use crate::color::srgb::Argb;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Contrast level applied to text roles.
pub enum ContrastLevel {
    /// Reduced contrast (-0.5).
    Reduced,
    #[default]
    /// Default contrast (0.0).
    Standard,
    /// Medium contrast (0.5).
    Medium,
    /// High contrast (1.0).
    High,
}

impl ContrastLevel {
    /// Numeric value of the contrast level, from -0.5 to 1.0.
    pub fn value(self) -> f64 {
        match self {
            Self::Reduced => -0.5,
            Self::Standard => 0.0,
            Self::Medium => 0.5,
            Self::High => 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Scheme variant that defines the tonal palettes of each role.
pub enum Variant {
    #[default]
    /// Moderate chroma; default variant.
    TonalSpot,
    /// Low chroma, almost neutral.
    Neutral,
    /// High chroma, with vivid colors.
    Vibrant,
    /// Shifted hue, with expressive colors.
    Expressive,
    /// Close to the source color.
    Fidelity,
    /// Close to the original content.
    Content,
    /// Varied hues across the palettes.
    Rainbow,
    /// Varied hues, high chroma.
    FruitSalad,
    /// Grayscale: every palette has zero chroma.
    Monochrome,
}

/// Semantic color roles of Material Design 3 (49 colors, including fixed,
/// surface containers, surface_tint and the background/on_background aliases).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DynamicScheme {
    /// Whether the scheme is dark.
    pub is_dark: bool,
    /// Contrast level applied to text roles.
    pub contrast_level: ContrastLevel,
    /// Scheme variant that defines the tonal palettes.
    pub variant: Variant,

    // The 5 key tonal palettes + error
    /// Primary tonal palette.
    pub primary_palette: TonalPalette,
    /// Secondary tonal palette.
    pub secondary_palette: TonalPalette,
    /// Tertiary tonal palette.
    pub tertiary_palette: TonalPalette,
    /// Neutral tonal palette.
    pub neutral_palette: TonalPalette,
    /// Neutral-variant tonal palette.
    pub neutral_variant_palette: TonalPalette,
    /// Error tonal palette.
    pub error_palette: TonalPalette,

    // Semantic roles
    // Primary
    /// Main accent color, for actions and active states.
    pub primary: Argb,
    /// Content color on `primary`.
    pub on_primary: Argb,
    /// Container with the primary color.
    pub primary_container: Argb,
    /// Content color on `primary_container`.
    pub on_primary_container: Argb,
    /// Primary color for use on `inverse_surface`.
    pub inverse_primary: Argb,
    /// Fixed primary color, the same in light and dark modes.
    pub primary_fixed: Argb,
    /// Darker variant of `primary_fixed`.
    pub primary_fixed_dim: Argb,
    /// Content color on `primary_fixed`.
    pub on_primary_fixed: Argb,
    /// Content variant on `primary_fixed`.
    pub on_primary_fixed_variant: Argb,

    // Secondary
    /// Secondary color, for lower-emphasis elements.
    pub secondary: Argb,
    /// Content color on `secondary`.
    pub on_secondary: Argb,
    /// Container with the secondary color.
    pub secondary_container: Argb,
    /// Content color on `secondary_container`.
    pub on_secondary_container: Argb,
    /// Fixed secondary color, the same in light and dark modes.
    pub secondary_fixed: Argb,
    /// Darker variant of `secondary_fixed`.
    pub secondary_fixed_dim: Argb,
    /// Content color on `secondary_fixed`.
    pub on_secondary_fixed: Argb,
    /// Content variant on `secondary_fixed`.
    pub on_secondary_fixed_variant: Argb,

    // Tertiary
    /// Tertiary color, for accent contrast.
    pub tertiary: Argb,
    /// Content color on `tertiary`.
    pub on_tertiary: Argb,
    /// Container with the tertiary color.
    pub tertiary_container: Argb,
    /// Content color on `tertiary_container`.
    pub on_tertiary_container: Argb,
    /// Fixed tertiary color, the same in light and dark modes.
    pub tertiary_fixed: Argb,
    /// Darker variant of `tertiary_fixed`.
    pub tertiary_fixed_dim: Argb,
    /// Content color on `tertiary_fixed`.
    pub on_tertiary_fixed: Argb,
    /// Content variant on `tertiary_fixed`.
    pub on_tertiary_fixed_variant: Argb,

    // Error
    /// Error color.
    pub error: Argb,
    /// Content color on `error`.
    pub on_error: Argb,
    /// Container with the error color.
    pub error_container: Argb,
    /// Content color on `error_container`.
    pub on_error_container: Argb,

    // Surface & Background
    /// Base background color of the surfaces.
    pub surface: Argb,
    /// Content color on `surface`.
    pub on_surface: Argb,
    /// Alternative surface, with more contrast.
    pub surface_variant: Argb,
    /// Content color on `surface_variant`.
    pub on_surface_variant: Argb,
    /// Surface darker than `surface`.
    pub surface_dim: Argb,
    /// Surface lighter than `surface`.
    pub surface_bright: Argb,
    /// Surface container with the lowest tonal elevation.
    pub surface_container_lowest: Argb,
    /// Surface container with low tonal elevation.
    pub surface_container_low: Argb,
    /// Default surface container.
    pub surface_container: Argb,
    /// Surface container with high tonal elevation.
    pub surface_container_high: Argb,
    /// Surface container with the highest tonal elevation.
    pub surface_container_highest: Argb,
    /// Inverted surface, as in snackbars.
    pub inverse_surface: Argb,
    /// Content color on `inverse_surface`.
    pub inverse_on_surface: Argb,

    // Outline
    /// Higher-contrast outline, for borders and fields.
    pub outline: Argb,
    /// Decorative outline, lower contrast.
    pub outline_variant: Argb,

    // Shadow & Scrim
    /// Shadow color.
    pub shadow: Argb,
    /// Color of the scrim over the content behind modals.
    pub scrim: Argb,

    /// Tint for tonal elevation; equals `primary`.
    pub surface_tint: Argb,
    /// Legacy alias of `surface`.
    pub background: Argb,
    /// Legacy alias of `on_surface`.
    pub on_background: Argb,
}

impl DynamicScheme {
    /// Text/background pairs used by the public controls. Ratios require opaque
    /// colors; composited translucent materials must be checked separately.
    pub fn text_contrast_pairs(&self) -> Vec<(&'static str, Argb, Argb)> {
        self.contrast_pairs().to_vec()
    }

    /// The pairs of [`Self::text_contrast_pairs`], without the allocation:
    /// the scheme checks them on every build of a theme.
    fn contrast_pairs(&self) -> [(&'static str, Argb, Argb); 16] {
        [
            ("primary", self.primary, self.on_primary),
            (
                "primary_container",
                self.primary_container,
                self.on_primary_container,
            ),
            ("secondary", self.secondary, self.on_secondary),
            (
                "secondary_container",
                self.secondary_container,
                self.on_secondary_container,
            ),
            ("tertiary", self.tertiary, self.on_tertiary),
            (
                "tertiary_container",
                self.tertiary_container,
                self.on_tertiary_container,
            ),
            ("error", self.error, self.on_error),
            (
                "error_container",
                self.error_container,
                self.on_error_container,
            ),
            ("surface", self.surface, self.on_surface),
            (
                "surface_variant",
                self.surface_variant,
                self.on_surface_variant,
            ),
            (
                "surface_lowest",
                self.surface_container_lowest,
                self.on_surface,
            ),
            ("surface_low", self.surface_container_low, self.on_surface),
            ("surface_container", self.surface_container, self.on_surface),
            ("surface_high", self.surface_container_high, self.on_surface),
            (
                "surface_highest",
                self.surface_container_highest,
                self.on_surface,
            ),
            (
                "inverse_surface",
                self.inverse_surface,
                self.inverse_on_surface,
            ),
        ]
    }

    /// Accessibility policy layered on top of generated HCT roles. Preserve the
    /// preferred foreground when sufficient; otherwise use black/white and, only
    /// when necessary, the nearest feasible HCT tone for the background.
    /// Invalid targets do not mutate the scheme.
    ///
    /// A ratio counts as sufficient by the one rule of
    /// [`readable_foreground`](crate::color::readable_foreground). The alias
    /// roles (`background`, `on_background`, `surface_tint`) follow the roles
    /// they alias; one that was given a color of its own is left alone.
    pub fn ensure_text_contrast(&mut self, minimum: f64) -> bool {
        if !minimum.is_finite() || !(1.0..=21.0).contains(&minimum) {
            return false;
        }
        fn meets(background: Argb, foreground: Argb, minimum: f64) -> bool {
            crate::color::contrast_ratio(background, foreground)
                .is_some_and(|ratio| crate::color::oklch::meets_contrast(ratio, minimum))
        }
        /// The color of the integer tone nearest to the background's own
        /// that meets the ratio (the lower one on a tie), with the
        /// background's hue and chroma. Tones are tried outward from the
        /// current one, so the first that meets it is the answer.
        fn background_for(background: Argb, foreground: Argb, minimum: f64) -> Argb {
            if meets(background, foreground, minimum) {
                return background;
            }
            let hct = Hct::from_argb(background);
            let base = hct.tone();
            let mut below = (base.floor() as i32).clamp(0, 100);
            let mut above = below + 1;
            loop {
                let take_below = match (below >= 0, above <= 100) {
                    (false, false) => return background,
                    (true, false) => true,
                    (false, true) => false,
                    (true, true) => {
                        (f64::from(below) - base).abs() <= (f64::from(above) - base).abs()
                    }
                };
                let tone = if take_below { below } else { above };
                let color = Hct::argb_of(hct.hue(), hct.chroma(), f64::from(tone));
                if meets(color, foreground, minimum) {
                    return color;
                }
                if take_below {
                    below -= 1;
                } else {
                    above += 1;
                }
            }
        }
        fn pair(background: &mut Argb, foreground: &mut Argb, minimum: f64) {
            if let Some(color) =
                crate::color::readable_foreground(*background, *foreground, minimum)
            {
                *foreground = color;
            } else {
                let black = crate::color::contrast_ratio(*background, Argb::BLACK).unwrap_or(0.0);
                let white = crate::color::contrast_ratio(*background, Argb::WHITE).unwrap_or(0.0);
                *foreground = if black >= white {
                    Argb::BLACK
                } else {
                    Argb::WHITE
                };
                *background = background_for(*background, *foreground, minimum);
            }
        }
        let background_is_alias = self.background == self.surface;
        let on_background_is_alias = self.on_background == self.on_surface;
        let surface_tint_is_alias = self.surface_tint == self.primary;
        pair(&mut self.primary, &mut self.on_primary, minimum);
        pair(
            &mut self.primary_container,
            &mut self.on_primary_container,
            minimum,
        );
        pair(&mut self.secondary, &mut self.on_secondary, minimum);
        pair(
            &mut self.secondary_container,
            &mut self.on_secondary_container,
            minimum,
        );
        pair(&mut self.tertiary, &mut self.on_tertiary, minimum);
        pair(
            &mut self.tertiary_container,
            &mut self.on_tertiary_container,
            minimum,
        );
        pair(&mut self.error, &mut self.on_error, minimum);
        pair(
            &mut self.error_container,
            &mut self.on_error_container,
            minimum,
        );
        pair(&mut self.surface, &mut self.on_surface, minimum);
        pair(
            &mut self.surface_variant,
            &mut self.on_surface_variant,
            minimum,
        );
        pair(
            &mut self.inverse_surface,
            &mut self.inverse_on_surface,
            minimum,
        );
        for background in [
            &mut self.surface_container_lowest,
            &mut self.surface_container_low,
            &mut self.surface_container,
            &mut self.surface_container_high,
            &mut self.surface_container_highest,
        ] {
            *background = background_for(*background, self.on_surface, minimum);
        }
        if background_is_alias {
            self.background = self.surface;
        }
        if on_background_is_alias {
            self.on_background = self.on_surface;
        }
        if surface_tint_is_alias {
            self.surface_tint = self.primary;
        }
        self.contrast_pairs()
            .iter()
            .all(|(_, background, foreground)| meets(*background, *foreground, minimum))
    }
    /// Tonal Spot scheme, the Material 3 default.
    pub fn from_seed_color(seed: Argb, is_dark: bool, contrast: ContrastLevel) -> Self {
        Self::from_seed_variant(seed, Variant::TonalSpot, is_dark, contrast)
    }

    /// Scheme of any variant from a seed color.
    pub fn from_seed_variant(
        seed: Argb,
        variant: Variant,
        is_dark: bool,
        contrast: ContrastLevel,
    ) -> Self {
        let [p, s, t, n, nv] = Self::variant_palettes(Hct::from_argb(seed), variant);
        Self::build(
            is_dark,
            contrast,
            variant,
            p,
            s,
            t,
            n,
            nv,
            standard_error_palette(),
        )
    }

    /// Primary, secondary, tertiary, neutral and neutral-variant palettes.
    fn variant_palettes(seed: Hct, variant: Variant) -> [TonalPalette; 5] {
        let hue = seed.hue();
        let chroma = seed.chroma();
        let p = |h: f64, c: f64| TonalPalette::from_hue_and_chroma(h, c);
        match variant {
            Variant::TonalSpot => [
                p(hue, 36.0),
                p(hue, 16.0),
                p(hue + 60.0, 24.0),
                p(hue, 6.0),
                p(hue, 8.0),
            ],
            Variant::Neutral => [
                p(hue, 12.0),
                p(hue, 8.0),
                p(hue, 16.0),
                p(hue, 2.0),
                p(hue, 2.0),
            ],
            Variant::Vibrant => [
                p(hue, 200.0),
                p(hue + 15.0, 24.0),
                p(hue + 45.0, 32.0),
                p(hue, 10.0),
                p(hue, 12.0),
            ],
            Variant::Expressive => [
                p(hue + 240.0, 40.0),
                p(hue + 30.0, 24.0),
                p(hue + 90.0, 32.0),
                p(hue + 15.0, 8.0),
                p(hue + 15.0, 12.0),
            ],
            Variant::Fidelity | Variant::Content => [
                p(hue, chroma),
                p(hue, (chroma - 32.0).max(chroma * 0.5)),
                p(hue + 60.0, (chroma * 0.75).max(24.0)),
                p(hue, chroma / 8.0),
                p(hue, chroma / 8.0 + 4.0),
            ],
            Variant::Rainbow => [
                p(hue, 48.0),
                p(hue, 16.0),
                p(hue + 60.0, 24.0),
                p(hue, 0.0),
                p(hue, 0.0),
            ],
            Variant::FruitSalad => [
                p(hue - 50.0, 48.0),
                p(hue - 50.0, 36.0),
                p(hue, 36.0),
                p(hue, 10.0),
                p(hue, 16.0),
            ],
            Variant::Monochrome => [
                p(hue, 0.0),
                p(hue, 0.0),
                p(hue, 0.0),
                p(hue, 0.0),
                p(hue, 0.0),
            ],
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// Builds the scheme from the palettes and the given options.
    pub fn build(
        is_dark: bool,
        contrast_level: ContrastLevel,
        variant: Variant,
        primary_palette: TonalPalette,
        secondary_palette: TonalPalette,
        tertiary_palette: TonalPalette,
        neutral_palette: TonalPalette,
        neutral_variant_palette: TonalPalette,
        error_palette: TonalPalette,
    ) -> Self {
        // c in [-0.5, 1]: every text role moves away from its background as
        // contrast rises. Standard (c = 0) keeps the Material 3 baseline tones,
        // including tone 30 for on-container roles in the light theme.
        let c = contrast_level.value();
        let t = |tone: f64| tone.clamp(0.0, 100.0);
        let [accent_tone, on_accent_tone, container_tone, on_container_tone] =
            accent_tones(is_dark, c);

        let (surf_tone, on_surf_tone, surf_v_tone, on_surf_v_tone) = if !is_dark {
            (98.0, t(10.0 - 10.0 * c), 90.0, t(30.0 - 10.0 * c))
        } else {
            (6.0, t(90.0 + 10.0 * c), 30.0, t(80.0 + 10.0 * c))
        };

        let (s_dim, s_bright, c_lowest, c_low, c_base, c_high, c_highest) = if !is_dark {
            (87.0, 98.0, 100.0, 96.0, 94.0, 92.0, 90.0)
        } else {
            (6.0, 24.0, 4.0, 10.0, 12.0, 17.0, 22.0)
        };

        let (outline_tone, outline_v_tone) = if !is_dark {
            (t(50.0 - 10.0 * c), t(80.0 - 10.0 * c))
        } else {
            (t(60.0 + 10.0 * c), t(30.0 + 10.0 * c))
        };

        // Several roles of one palette share a tone (the fixed roles and the
        // containers, `surface` and `surface_bright`, the aliases): each
        // (palette, tone) is solved once.
        let mut primary = SolvedTones::new(primary_palette);
        let mut secondary = SolvedTones::new(secondary_palette);
        let mut tertiary = SolvedTones::new(tertiary_palette);
        let mut neutral = SolvedTones::new(neutral_palette);
        let mut neutral_variant = SolvedTones::new(neutral_variant_palette);
        let [error, on_error, error_container, on_error_container] =
            error_roles(error_palette, is_dark, contrast_level);

        Self {
            is_dark,
            contrast_level,
            variant,

            primary_palette,
            secondary_palette,
            tertiary_palette,
            neutral_palette,
            neutral_variant_palette,
            error_palette,

            primary: primary.tone(accent_tone),
            on_primary: primary.tone(on_accent_tone),
            primary_container: primary.tone(container_tone),
            on_primary_container: primary.tone(on_container_tone),
            inverse_primary: primary.tone(if is_dark { 40.0 } else { 80.0 }),
            primary_fixed: primary.tone(90.0),
            primary_fixed_dim: primary.tone(80.0),
            on_primary_fixed: primary.tone(10.0),
            on_primary_fixed_variant: primary.tone(30.0),

            secondary: secondary.tone(accent_tone),
            on_secondary: secondary.tone(on_accent_tone),
            secondary_container: secondary.tone(container_tone),
            on_secondary_container: secondary.tone(on_container_tone),
            secondary_fixed: secondary.tone(90.0),
            secondary_fixed_dim: secondary.tone(80.0),
            on_secondary_fixed: secondary.tone(10.0),
            on_secondary_fixed_variant: secondary.tone(30.0),

            tertiary: tertiary.tone(accent_tone),
            on_tertiary: tertiary.tone(on_accent_tone),
            tertiary_container: tertiary.tone(container_tone),
            on_tertiary_container: tertiary.tone(on_container_tone),
            tertiary_fixed: tertiary.tone(90.0),
            tertiary_fixed_dim: tertiary.tone(80.0),
            on_tertiary_fixed: tertiary.tone(10.0),
            on_tertiary_fixed_variant: tertiary.tone(30.0),

            error,
            on_error,
            error_container,
            on_error_container,

            surface: neutral.tone(surf_tone),
            on_surface: neutral.tone(on_surf_tone),
            surface_variant: neutral_variant.tone(surf_v_tone),
            on_surface_variant: neutral_variant.tone(on_surf_v_tone),
            surface_dim: neutral.tone(s_dim),
            surface_bright: neutral.tone(s_bright),
            surface_container_lowest: neutral.tone(c_lowest),
            surface_container_low: neutral.tone(c_low),
            surface_container: neutral.tone(c_base),
            surface_container_high: neutral.tone(c_high),
            surface_container_highest: neutral.tone(c_highest),
            inverse_surface: neutral.tone(if is_dark { 90.0 } else { 20.0 }),
            inverse_on_surface: neutral.tone(if is_dark { 20.0 } else { 95.0 }),

            outline: neutral_variant.tone(outline_tone),
            outline_variant: neutral_variant.tone(outline_v_tone),

            shadow: Argb::BLACK,
            scrim: Argb::BLACK,

            surface_tint: primary.tone(accent_tone),
            background: neutral.tone(surf_tone),
            on_background: neutral.tone(on_surf_tone),
        }
    }
}

/// Tones of the accent roles (primary, secondary, tertiary and error alike)
/// at contrast `c`: the role, its content, its container and the container's
/// content.
fn accent_tones(is_dark: bool, c: f64) -> [f64; 4] {
    let t = |tone: f64| tone.clamp(0.0, 100.0);
    if !is_dark {
        [
            t(40.0 - 10.0 * c),
            t(100.0),
            t(90.0 - 10.0 * c),
            t(30.0 - 20.0 * c),
        ]
    } else {
        [
            t(80.0 + 10.0 * c),
            t(20.0 - 10.0 * c),
            t(30.0 - 10.0 * c),
            t(90.0 + 5.0 * c),
        ]
    }
}

/// The error palette every seed scheme uses.
fn standard_error_palette() -> TonalPalette {
    TonalPalette::from_hue_and_chroma(25.0, 84.0)
}

/// The four error roles. The standard error palette does not depend on the
/// seed, so its roles are solved once per process for each mode and contrast
/// level, by the same `TonalPalette::tone` that any other palette goes through.
fn error_roles(palette: TonalPalette, is_dark: bool, contrast: ContrastLevel) -> [Argb; 4] {
    const LEVELS: [ContrastLevel; 4] = [
        ContrastLevel::Reduced,
        ContrastLevel::Standard,
        ContrastLevel::Medium,
        ContrastLevel::High,
    ];
    let solve = |palette: TonalPalette, is_dark: bool, contrast: ContrastLevel| {
        accent_tones(is_dark, contrast.value()).map(|tone| palette.tone(tone))
    };
    if palette != standard_error_palette() {
        return solve(palette, is_dark, contrast);
    }
    static STANDARD: std::sync::OnceLock<[[[Argb; 4]; 4]; 2]> = std::sync::OnceLock::new();
    let table = STANDARD.get_or_init(|| {
        [false, true].map(|dark| LEVELS.map(|level| solve(standard_error_palette(), dark, level)))
    });
    let level = match contrast {
        ContrastLevel::Reduced => 0,
        ContrastLevel::Standard => 1,
        ContrastLevel::Medium => 2,
        ContrastLevel::High => 3,
    };
    table
        .get(usize::from(is_dark))
        .and_then(|levels| levels.get(level))
        .copied()
        .unwrap_or_else(|| solve(palette, is_dark, contrast))
}

/// One palette during a scheme build: a tone asked for twice is solved once.
struct SolvedTones {
    palette: TonalPalette,
    /// (bits of the tone, its color), in the order they were asked for.
    solved: [(u64, Argb); Self::CAPACITY],
    len: usize,
}

impl SolvedTones {
    /// No palette is asked for more distinct tones than this in a build;
    /// past it a tone is simply solved again.
    const CAPACITY: usize = 12;

    fn new(palette: TonalPalette) -> Self {
        Self {
            palette,
            solved: [(0, Argb::BLACK); Self::CAPACITY],
            len: 0,
        }
    }

    fn tone(&mut self, tone: f64) -> Argb {
        let key = tone.to_bits();
        if let Some((_, color)) = self
            .solved
            .iter()
            .take(self.len)
            .find(|(solved, _)| *solved == key)
        {
            return *color;
        }
        let color = self.palette.tone(tone);
        if let Some(slot) = self.solved.get_mut(self.len) {
            *slot = (key, color);
            self.len += 1;
        }
        color
    }
}
