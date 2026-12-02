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

pub use elevation::Elevation;
pub use layout::{Breakpoint, HeightSizeClass, WindowSizeClass, MIN_TOUCH_TARGET_DP};
pub use shape::{CornerRadius4, ShapeCorner};
pub use state::StateLayerOpacity;
pub use typography::{TextStyle, TypographyScale};
