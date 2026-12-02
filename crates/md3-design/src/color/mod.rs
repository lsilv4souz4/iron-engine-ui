//! # MD3-Color: HCT and CAM16 Color Math Engine for Material Design 3
//!
//! Pure Rust implementation with no external dependencies, based on the official specifications
//! of Material Design 3 (material-color-utilities).
//! Provides the HCT color space (Hue, Chroma, Tone), CAM16, TonalPalette, DynamicScheme (Light/Dark
//! with variants and four contrast levels) and the semantic color roles of Material 3.

pub mod cam16;
mod celebi;
pub mod hct;
mod hct_solver;
pub mod oklch;
pub use oklch::{contrast_ratio, readable_foreground, Oklch};
pub mod palette;
pub mod quantizer;
pub mod scheme;
pub mod srgb;
pub mod viewing_conditions;

pub use hct::Hct;
pub use palette::TonalPalette;
pub use scheme::{ContrastLevel, DynamicScheme, Variant};
pub use srgb::Argb;
