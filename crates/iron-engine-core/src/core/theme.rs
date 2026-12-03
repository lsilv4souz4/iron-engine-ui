//! # Context and theme manager of iron_engine_ui
//!
//! The theme lives in the `md3-design` crate. This module only
//! re-exports it, so that `iron_engine_ui::core::theme::ThemeManager` keeps
//! working. The full configuration is in [`md3_design::DesignConfig`] and the
//! resolved values are in [`ThemeManager::tokens`].

pub use md3_design::fonts::{FontFamily, FontSettings, OpticalCurve, OpticalSizing};
pub use md3_design::theme::{SystemUiPreferences, TextDirection, ThemeManager};
pub use md3_design::theme_override::ThemeOverride;
