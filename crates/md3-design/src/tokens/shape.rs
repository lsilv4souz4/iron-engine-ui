//! Shapes (Shape) and Rounded Corners of MD3 with Corner Morphing support

/// The role a component points at on the corner scale: Material 3 plus
/// `Minimal` (2 dp). Radii come from [`ShapeTokens`](crate::ShapeTokens), which
/// the theme can adjust; [`Self::radius_dp`] is the fixed Material 3 value.
///
/// Material 3 corner scale, including the steps added by Material 3
/// Expressive (LargeIncreased, ExtraLargeIncreased, ExtraExtraLarge).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CornerRole {
    /// No rounding (0 dp).
    None, // 0dp
    /// 2 dp corner: an extension of the M3 scale (checkbox).
    Minimal, // 2dp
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

impl CornerRole {
    /// Every role of the scale, in ascending order.
    pub const ALL: [CornerRole; 11] = [
        Self::None,
        Self::Minimal,
        Self::ExtraSmall,
        Self::Small,
        Self::Medium,
        Self::Large,
        Self::LargeIncreased,
        Self::ExtraLarge,
        Self::ExtraLargeIncreased,
        Self::ExtraExtraLarge,
        Self::Full,
    ];

    /// Number of roles with a stored radius: every role but `Full`, which is
    /// half of the component height.
    pub const SCALE_LEN: usize = Self::ALL.len() - 1;

    /// Position of this role in a [`ShapeScale`](crate::ShapeScale); `None`
    /// for `Full`.
    pub const fn scale_index(self) -> Option<usize> {
        match self {
            Self::None => Some(0),
            Self::Minimal => Some(1),
            Self::ExtraSmall => Some(2),
            Self::Small => Some(3),
            Self::Medium => Some(4),
            Self::Large => Some(5),
            Self::LargeIncreased => Some(6),
            Self::ExtraLarge => Some(7),
            Self::ExtraLargeIncreased => Some(8),
            Self::ExtraExtraLarge => Some(9),
            Self::Full => None,
        }
    }

    /// Corner radius in dp from the Material 3 scale
    /// ([`ShapeScale::MATERIAL3`](crate::ShapeScale::MATERIAL3)). `Full` is
    /// half of `component_height` (also dp).
    pub fn radius_dp(self, component_height: f32) -> f32 {
        match self.scale_index() {
            Some(_) => crate::shape::ShapeScale::MATERIAL3
                .corner(self)
                .unwrap_or(0.0),
            None => (component_height / 2.0).max(0.0),
        }
    }
    /// Same as [`Self::radius_dp`]; the value has always been in dp despite
    /// the name (COR-12). Kept for 0.1 callers.
    pub fn radius_pixels(self, component_height: f32) -> f32 {
        self.radius_dp(component_height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_index_is_the_position_in_all_and_full_has_none() {
        let mut stored = 0;
        for (i, role) in CornerRole::ALL.iter().enumerate() {
            match role.scale_index() {
                Some(at) => {
                    assert_eq!(at, i, "{role:?}");
                    stored += 1;
                }
                None => assert_eq!(*role, CornerRole::Full),
            }
        }
        assert_eq!(stored, CornerRole::SCALE_LEN);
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

/// Former name of [`CornerRole`].
pub type ShapeCorner = CornerRole;
