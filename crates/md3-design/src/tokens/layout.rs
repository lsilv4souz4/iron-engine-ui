//! MD3 Responsive Layout and Window Size Classes

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
/// Window width class, in dp.
pub enum WindowSizeClass {
    #[default]
    /// Width less than 600 dp.
    Compact, // Width < 600dp (phones in portrait)
    /// Width from 600 to 839 dp.
    Medium, // 600dp <= width < 840dp (small tablets, foldables)
    /// Width from 840 to 1199 dp.
    Expanded, // 840dp <= width < 1200dp (large tablets, desktop)
    /// Width from 1200 to 1599 dp.
    Large, // 1200dp <= width < 1600dp (standard desktop monitors)
    /// Width of 1600 dp or more.
    ExtraLarge, // Width >= 1600dp (ultrawide monitors, 4K screens)
}

impl WindowSizeClass {
    /// Classifies the width, in dp, into the corresponding class.
    pub fn from_width(width_dp: f32) -> Self {
        if width_dp < 600.0 {
            Self::Compact
        } else if width_dp < 840.0 {
            Self::Medium
        } else if width_dp < 1200.0 {
            Self::Expanded
        } else if width_dp < 1600.0 {
            Self::Large
        } else {
            Self::ExtraLarge
        }
    }

    /// Should it use a bottom NavigationBar?
    pub fn uses_bottom_nav(self) -> bool {
        self == Self::Compact
    }

    /// Should it use a side NavigationRail?
    pub fn uses_navigation_rail(self) -> bool {
        self == Self::Medium || self == Self::Expanded
    }

    /// Should it use a permanently expanded NavigationDrawer?
    pub fn uses_permanent_drawer(self) -> bool {
        self >= Self::Large
    }

    /// Material 3 Expressive replaces the permanent drawer with an expanded
    /// navigation rail from the Expanded class up.
    pub fn uses_expanded_rail(self) -> bool {
        self >= Self::Expanded
    }

    /// Smallest side of a touch target in this class. In `Compact`
    /// (touch, narrow screens) the M3 minimum is 48 dp; in the other classes
    /// the pointer dispenses with the minimum and the value is 0.
    pub fn min_touch_target(self) -> f32 {
        if self == Self::Compact {
            MIN_TOUCH_TARGET_DP
        } else {
            0.0
        }
    }

    /// Grows `size` up to the minimum touch target of the class.
    pub fn touch_target(self, size: f32) -> f32 {
        size.max(self.min_touch_target())
    }
}

/// Material 3 minimum touch target (48 × 48 dp).
///
/// Canonical definition: `md3_design::MATERIAL3_TOUCH_TARGET_DP` is an alias of this value.
pub const MIN_TOUCH_TARGET_DP: f32 = 48.0;

/// Height classes: Compact below 480 dp, Medium below 900 dp, Expanded above.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum HeightSizeClass {
    #[default]
    /// Height less than 480 dp.
    Compact,
    /// Height from 480 to 899 dp.
    Medium,
    /// Height of 900 dp or more.
    Expanded,
}

impl HeightSizeClass {
    /// Classifies the height, in dp, into the corresponding class.
    pub fn from_height(height_dp: f32) -> Self {
        if height_dp < 480.0 {
            Self::Compact
        } else if height_dp < 900.0 {
            Self::Medium
        } else {
            Self::Expanded
        }
    }
}

/// Window size in dp with its width and height classes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Breakpoint {
    /// Width, in dp.
    pub width: f32,
    /// Height, in dp.
    pub height: f32,
    /// Width class.
    pub size_class: WindowSizeClass,
    /// Height class.
    pub height_class: HeightSizeClass,
}

impl Breakpoint {
    /// Classifies a window. Non-finite or negative sizes count as zero.
    pub fn from_size(width_dp: f32, height_dp: f32) -> Self {
        let clean = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let (width, height) = (clean(width_dp), clean(height_dp));
        Self {
            width,
            height,
            size_class: WindowSizeClass::from_width(width),
            height_class: HeightSizeClass::from_height(height),
        }
    }
    /// A landscape phone: wide enough for a rail but too short for a top
    /// app bar plus content; Material recommends the compact layout.
    pub fn is_short_landscape(&self) -> bool {
        self.height_class == HeightSizeClass::Compact && self.width > self.height
    }
}
