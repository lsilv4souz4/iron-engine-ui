//! # Context and theme manager of iron_engine_ui
//!
//! The theme lives in the `md3-design` crate. This module only
//! re-exports it, so that `iron_engine_ui::core::theme::ThemeManager` keeps
//! working. The full configuration is in [`md3_design::DesignConfig`] and the
//! resolved values are in [`ThemeManager::tokens`].

pub use md3_design::app_style::{
    BorderRole, FillPolicy, FillRole, GlassKind, GroupedSurfacePatch, MaterialKind, ResolvedSlot,
    SlotPatch, StyleSheet, StyleSlot, SurfaceGroup, SurfacePatch, SurfaceStyle,
};
pub use md3_design::fonts::{FontFamily, FontSettings, OpticalCurve, OpticalSizing};
pub use md3_design::motion::{DurationToken, EasingToken, MotionSpec};
pub use md3_design::profile::{
    ComponentAnatomy, Facet, FieldLabelMode, FocusEdge, HeldHandle, MaterialFacet, MeasuresFacet,
    MotionFacet, ProfileKind, ProfileSources, ShapeFacet, SurfaceFacet, SwitchThumb,
    TypographyFacet, VisualProfile,
};
pub use md3_design::shape::{CornerSides, ShapeScale, ShapeScalePatch};
pub use md3_design::theme::{SystemUiPreferences, TextDirection, ThemeManager};
pub use md3_design::theme_override::ThemeOverride;
pub use md3_design::tokens::{CornerRole, ElevationConfig, ElevationLevel};
pub use md3_design::{AppTokens, ColorOverrides, ColorRole, MotionTokens, TokenValue};
pub use md3_design::{ProfileFormatError, PROFILE_FORMAT_VERSION};
