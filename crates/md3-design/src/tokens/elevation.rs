//! MD3 Tonal Elevation and Shadows (Levels 0 to 5)
//!
//! Each MD3 level combines two shadows, as in `md.sys.elevation.levelN`
//! (Material Web / Compose):
//!
//! | level | key light (30%)  | ambient light (15%) |
//! |-------|------------------|---------------------|
//! | 1     | `0 1px 2px 0`    | `0 1px 3px 1px`     |
//! | 2     | `0 1px 2px 0`    | `0 2px 6px 2px`     |
//! | 3     | `0 1px 3px 0`    | `0 4px 8px 3px`     |
//! | 4     | `0 2px 3px 0`    | `0 6px 10px 4px`    |
//! | 5     | `0 4px 4px 0`    | `0 8px 12px 6px`    |
//!
//! The values follow the CSS semantics of `box-shadow`: vertical offset,
//! blur radius (the Gaussian standard deviation is half of it) and spread.
// Indices are enum discriminants or positions in fixed-size tables of the same
// length, in range by construction.
#![allow(clippy::indexing_slicing)]

use super::sane_dp;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
/// A shadow layer: offset, blur radius, spread and opacity.
pub struct ShadowLayer {
    /// Vertical offset, in dp.
    pub offset_y: f32,
    /// Blur radius, in dp.
    pub blur_radius: f32,
    /// Shadow spread, in dp.
    pub spread: f32,
    /// Shadow opacity, from 0 to 1.
    pub opacity: f32,
}

impl ShadowLayer {
    /// Creates a shadow layer.
    pub const fn new(offset_y: f32, blur_radius: f32, spread: f32, opacity: f32) -> Self {
        Self {
            offset_y,
            blur_radius,
            spread,
            opacity,
        }
    }

    /// `[offset_y, blur_radius, spread, opacity]`, the format of a shadow
    /// layer in iron-engine-ui's `GpuPrimitiveInstance`.
    #[inline]
    pub const fn to_array(self) -> [f32; 4] {
        [self.offset_y, self.blur_radius, self.spread, self.opacity]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// MD3 tonal elevation levels, from 0 to 5.
pub enum Elevation {
    #[default]
    /// 0 dp, no shadow.
    Level0, // 0dp (no shadow)
    /// 1 dp.
    Level1, // 1dp (Cards, Search Bar)
    /// 3 dp.
    Level2, // 3dp (Hovered Cards, Menus)
    /// 6 dp.
    Level3, // 6dp (FAB, Dialog, DatePicker)
    /// 8 dp.
    Level4, // 8dp (Hovered FAB)
    /// 12 dp.
    Level5, // 12dp (Modal Bottom Sheet, Dragged state)
}

impl Elevation {
    /// Elevation height, in dp.
    pub const fn dp(self) -> f32 {
        match self {
            Self::Level0 => 0.0,
            Self::Level1 => 1.0,
            Self::Level2 => 3.0,
            Self::Level3 => 6.0,
            Self::Level4 => 8.0,
            Self::Level5 => 12.0,
        }
    }

    /// Returns the shadow layers `(key light, ambient light)` of this level.
    ///
    /// The key light is the short, darker umbra (30%); the ambient light is the
    /// wide, soft penumbra (15%) that carries the spread.
    pub fn shadow_geometry(self) -> (ShadowLayer, ShadowLayer) {
        const KEY: f32 = 0.30;
        const AMBIENT: f32 = 0.15;
        match self {
            Self::Level0 => (ShadowLayer::default(), ShadowLayer::default()),
            Self::Level1 => (
                ShadowLayer::new(1.0, 2.0, 0.0, KEY),
                ShadowLayer::new(1.0, 3.0, 1.0, AMBIENT),
            ),
            Self::Level2 => (
                ShadowLayer::new(1.0, 2.0, 0.0, KEY),
                ShadowLayer::new(2.0, 6.0, 2.0, AMBIENT),
            ),
            Self::Level3 => (
                ShadowLayer::new(1.0, 3.0, 0.0, KEY),
                ShadowLayer::new(4.0, 8.0, 3.0, AMBIENT),
            ),
            Self::Level4 => (
                ShadowLayer::new(2.0, 3.0, 0.0, KEY),
                ShadowLayer::new(6.0, 10.0, 4.0, AMBIENT),
            ),
            Self::Level5 => (
                ShadowLayer::new(4.0, 4.0, 0.0, KEY),
                ShadowLayer::new(8.0, 12.0, 6.0, AMBIENT),
            ),
        }
    }

    /// The two layers in the order `[key, ambient]`.
    #[inline]
    pub fn shadow_layers(self) -> [ShadowLayer; 2] {
        let (key, ambient) = self.shadow_geometry();
        [key, ambient]
    }

    /// Ambient layer as `[offset_y, blur_radius, spread, opacity]`, for
    /// `GpuPrimitiveInstance::shadow_data`. Use together with
    /// [`Elevation::to_key_shader_params`] (`shadow_key`); the shader adds the two.
    ///
    /// Until revision 8 the first element was the level's `dp` and only one layer
    /// reached the GPU; now it is the token's real offset.
    #[inline]
    pub fn to_shader_params(self) -> [f32; 4] {
        self.shadow_geometry().1.to_array()
    }

    /// Key light layer as `[offset_y, blur_radius, spread, opacity]`, for
    /// `GpuPrimitiveInstance::shadow_key`.
    #[inline]
    pub fn to_key_shader_params(self) -> [f32; 4] {
        self.shadow_geometry().0.to_array()
    }
}

/// Another name for [`Elevation`] in the style model: the level a component
/// points at; the dp and the shadow come from [`ElevationConfig`].
pub type ElevationLevel = Elevation;

impl Elevation {
    /// Every level, from 0 to 5.
    pub const ALL: [Elevation; 6] = [
        Self::Level0,
        Self::Level1,
        Self::Level2,
        Self::Level3,
        Self::Level4,
        Self::Level5,
    ];

    /// Index 0 to 5.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// `n` levels higher, clamped at level 5 (hover and press steps).
    pub fn raise(self, n: u8) -> Self {
        Self::ALL[(self.index() + n as usize).min(5)]
    }

    /// Shadow layers `(key, ambient)` scaled by `config`: offset, blur and
    /// spread follow `level_dp / default dp` of the level, opacity follows
    /// `shadow_strength`. The default config returns [`Self::shadow_geometry`].
    pub fn shadow_geometry_with(self, config: &ElevationConfig) -> (ShadowLayer, ShadowLayer) {
        let (key, ambient) = self.shadow_geometry();
        let default_dp = self.dp();
        if default_dp <= 0.0 {
            return (key, ambient);
        }
        let config = config.sanitized();
        let k = config.level_dp[self.index()] / default_dp;
        let scale = |l: ShadowLayer| {
            ShadowLayer::new(
                l.offset_y * k,
                l.blur_radius * k,
                l.spread * k,
                (l.opacity * config.shadow_strength).clamp(0.0, 1.0),
            )
        };
        (scale(key), scale(ambient))
    }

    /// Ambient layer for the GPU instance, scaled by `config`.
    pub fn to_shader_params_with(self, config: &ElevationConfig) -> [f32; 4] {
        self.shadow_geometry_with(config).1.to_array()
    }

    /// Key layer for the GPU instance, scaled by `config`.
    pub fn to_key_shader_params_with(self, config: &ElevationConfig) -> [f32; 4] {
        self.shadow_geometry_with(config).0.to_array()
    }
}

/// How the app draws elevation: the height of each level and the strength of
/// its shadow. The default is Material 3.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ElevationConfig {
    /// Height in dp of levels 0 to 5 (level 0 stays flat).
    pub level_dp: [f32; 6],
    /// Multiplier of the shadow opacity: 0 is flat, 1 is Material 3, at most 2.
    pub shadow_strength: f32,
}

impl ElevationConfig {
    /// Material 3: the dp of each level ([`Elevation::dp`]) and full shadow
    /// strength.
    pub const MATERIAL3: Self = Self {
        level_dp: [
            Elevation::Level0.dp(),
            Elevation::Level1.dp(),
            Elevation::Level2.dp(),
            Elevation::Level3.dp(),
            Elevation::Level4.dp(),
            Elevation::Level5.dp(),
        ],
        shadow_strength: 1.0,
    };
    /// Sets the height of one level (negative or non finite counts as 0).
    pub fn with_level_dp(mut self, level: Elevation, dp: f32) -> Self {
        self.level_dp[level.index()] = sane_dp(dp, 0.0);
        self
    }
    /// Height in dp of `level`.
    pub fn dp(&self, level: Elevation) -> f32 {
        self.level_dp[level.index()]
    }
    /// Sets the shadow strength, clamped to `0..=2` (non finite becomes 1).
    pub fn with_shadow_strength(mut self, strength: f32) -> Self {
        self.shadow_strength = strength;
        self.sanitized()
    }
    /// Values forced into range.
    pub fn sanitized(mut self) -> Self {
        for dp in &mut self.level_dp {
            *dp = sane_dp(*dp, 0.0);
        }
        self.shadow_strength = if self.shadow_strength.is_finite() {
            self.shadow_strength.clamp(0.0, 2.0)
        } else {
            1.0
        };
        self
    }
}

impl Default for ElevationConfig {
    fn default() -> Self {
        Self::MATERIAL3
    }
}

#[cfg(test)]
mod config_tests {
    use super::*;

    #[test]
    fn default_config_keeps_the_material_shadows() {
        for level in Elevation::ALL {
            assert_eq!(
                level.shadow_geometry_with(&ElevationConfig::default()),
                level.shadow_geometry()
            );
            assert_eq!(
                ElevationConfig::MATERIAL3.level_dp[level.index()],
                level.dp()
            );
        }
    }

    #[test]
    fn config_scales_blur_and_opacity_and_raise_clamps() {
        let cfg = ElevationConfig::default()
            .with_level_dp(Elevation::Level2, 6.0)
            .with_shadow_strength(0.5);
        let (key, amb) = Elevation::Level2.shadow_geometry_with(&cfg);
        assert_eq!(amb.blur_radius, 12.0);
        assert!((key.opacity - 0.15).abs() < 1e-6);
        let flat = ElevationConfig::default().with_shadow_strength(0.0);
        assert_eq!(Elevation::Level3.shadow_geometry_with(&flat).0.opacity, 0.0);
        assert_eq!(Elevation::Level4.raise(3), Elevation::Level5);
        assert_eq!(Elevation::Level1.raise(1), Elevation::Level2);
    }
}
