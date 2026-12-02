//! Shapes (Shape) and Rounded Corners of MD3 with Corner Morphing support

/// Material 3 corner scale, including the steps added by Material 3
/// Expressive (LargeIncreased, ExtraLargeIncreased, ExtraExtraLarge).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShapeCorner {
    /// No rounding (0 dp).
    None, // 0dp
    /// 4 dp corner.
    ExtraSmall, // 4dp
    /// 8 dp corner.
    Small, // 8dp
    /// 12 dp corner.
    Medium, // 12dp
    /// 16 dp corner.
    Large, // 16dp
    /// 20 dp corner, from Expressive.
    LargeIncreased, // 20dp (Expressive)
    /// 28 dp corner.
    ExtraLarge, // 28dp
    /// 32 dp corner, from Expressive.
    ExtraLargeIncreased, // 32dp (Expressive)
    /// 48 dp corner, from Expressive.
    ExtraExtraLarge, // 48dp (Expressive)
    /// Fully rounded corners, with half the height.
    Full, // Stadium / Pill
}

impl ShapeCorner {
    /// Corner radius in dp. `Full` is half of `component_height` (also dp).
    pub fn radius_dp(self, component_height: f32) -> f32 {
        match self {
            Self::None => 0.0,
            Self::ExtraSmall => 4.0,
            Self::Small => 8.0,
            Self::Medium => 12.0,
            Self::Large => 16.0,
            Self::LargeIncreased => 20.0,
            Self::ExtraLarge => 28.0,
            Self::ExtraLargeIncreased => 32.0,
            Self::ExtraExtraLarge => 48.0,
            Self::Full => (component_height / 2.0).max(0.0),
        }
    }
    /// Same as [`Self::radius_dp`]; the value has always been in dp despite
    /// the name (COR-12). Kept for 0.1 callers.
    pub fn radius_pixels(self, component_height: f32) -> f32 {
        self.radius_dp(component_height)
    }
}

/// Allows individual morphing of the 4 corners in pressed/expanded states
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CornerRadius4 {
    /// Top-left corner radius, in dp.
    pub top_left: f32,
    /// Top-right corner radius, in dp.
    pub top_right: f32,
    /// Bottom-right corner radius, in dp.
    pub bottom_right: f32,
    /// Bottom-left corner radius, in dp.
    pub bottom_left: f32,
}

impl CornerRadius4 {
    /// Uses the same radius on all four corners.
    pub const fn all(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }

    /// Linearly interpolates between two sets of corners, with t from 0 to 1.
    pub fn interpolate(self, target: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            top_left: self.top_left + (target.top_left - self.top_left) * t,
            top_right: self.top_right + (target.top_right - self.top_right) * t,
            bottom_right: self.bottom_right + (target.bottom_right - self.bottom_right) * t,
            bottom_left: self.bottom_left + (target.bottom_left - self.bottom_left) * t,
        }
    }

    /// Converts the 4 corners to a [f32; 4] array for GPU buffers.
    #[inline]
    pub const fn to_array(self) -> [f32; 4] {
        [
            self.top_left,
            self.top_right,
            self.bottom_right,
            self.bottom_left,
        ]
    }
}
