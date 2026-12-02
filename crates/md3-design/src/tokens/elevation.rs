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
    pub fn dp(self) -> f32 {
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
