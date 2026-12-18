//! # MD3-Tokens: Official Material Design 3 Design Tokens in Rust
//!
//! Contains strongly typed definitions for:
//! - Type Scales (15 official styles)
//! - Shapes and Corners (CornerScale, CornerRadius4 with morphing rules)
//! - Tonal Elevation and Shadows (Levels 0 to 5)
//! - State Layer Opacities (StateLayer: hover, focus, press, drag, disabled)
//! - Responsive Layout and Window Size Classes (WindowSizeClass)

pub mod elevation;
pub mod layout;
pub mod shape;
pub mod state;
pub mod typography;

pub use elevation::{Elevation, ElevationConfig, ElevationLevel};
pub use layout::{Breakpoint, HeightSizeClass, WindowSizeClass, MIN_TOUCH_TARGET_DP};
pub use shape::{CornerRadius4, CornerRole, ShapeCorner};
pub use state::{
    InteractionEffects, PressEffect, PressEffectId, RipplePatch, RippleStyle, StateLayerOpacity,
};
pub use typography::{TextStyle, TypographyScale};

/// `v` when it is finite and not negative, else `fallback`: the one rule for a
/// length in dp that comes from outside.
pub fn sane_dp(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v >= 0.0 {
        v
    } else {
        fallback
    }
}

#[cfg(test)]
mod sane_tests {
    use super::sane_dp;

    #[test]
    fn keeps_valid_lengths_and_falls_back_otherwise() {
        assert_eq!(sane_dp(3.5, 1.0), 3.5);
        assert_eq!(sane_dp(0.0, 1.0), 0.0);
        assert_eq!(sane_dp(-2.0, 1.0), 1.0);
        assert_eq!(sane_dp(f32::NAN, 1.0), 1.0);
        assert_eq!(sane_dp(f32::INFINITY, 0.0), 0.0);
    }
}
