//! IronDesign: theme, tokens and the "central CSS" of Iron Engine UI.
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-icons` (icon symbol styles).
//!
//! One crate holding the color science ([`color`]), the raw tokens
//! ([`tokens`]), the motion engines ([`motion`]) and the design configuration.
#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

/// Color science (HCT, CAM16, OKLCH, tonal palettes, dynamic schemes).
pub mod color;
/// Material Symbols catalog and optional fonts: the `md3-icons` crate.
pub use md3_icons as icons;
/// Springs, curves, ripple, morphing and the calendar, dial and carousel engines.
pub mod motion;
/// Raw Material 3 tokens (type scale, corners, elevation, state layers,
/// window size classes).
pub mod tokens;

pub mod app_style;
pub mod app_tokens;
pub mod color_role;
pub mod components;
pub mod config;
pub mod design_tokens;
pub mod fonts;
pub mod glass;
pub mod metrics;
pub mod presets;
pub mod shape;
pub mod theme;
pub mod theme_fade;
pub mod theme_override;

pub use app_style::{
    BorderRole, FillPolicy, FillRole, GlassKind, GroupedSurfacePatch, MaterialKind, ResolvedSlot,
    ResolvedStyle, SlotEnv, SlotPatch, SlotSet, SlotStyle, StyleFilter, StyleOverride, StyleSheet,
    StyleSlot, SurfaceGroup, SurfacePatch, SurfaceStyle,
};
pub use app_tokens::{AppTokens, TokenValue};
pub use color_role::{ColorOverrides, ColorRole};
pub use components::{
    ComponentMetrics, ControlMetrics, DatePickerMetrics, DockMetrics, FabMenuMetrics,
    MenuItemMetrics, MenuMetrics, NavigationMetrics, SearchMetrics, SheetMetrics, SliderMetrics,
    SnackbarMetrics, TabsMetrics, ToolbarMetrics, TooltipMetrics, WindowMetrics,
};
pub use config::{DesignConfig, MotionPolicy, MATERIAL3_SEED};
pub use design_tokens::{
    scheme_color_roles, DesignTokens, FocusIndicator, MotionTokens, SpacingTokens,
};
pub use fonts::{FontFamily, FontSettings, OpticalCurve, OpticalSizing};
pub use glass::{GlassTuning, GlassTunings, GlassVariant};
pub use metrics::{TypeRole, TypeStyle, UiDensity, UiMetrics, UiMetricsError};
pub use presets::ThemePreset;
pub use shape::{
    CornerGeometry, CornerSides, ShapeFamily, ShapeScale, ShapeScalePatch, ShapeTokens,
};
pub use theme::{SystemUiPreferences, TextDirection, ThemeManager};
pub use theme_fade::{DerivedFade, ThemeFade};
pub use theme_override::ThemeOverride;
pub use tokens::{
    sane_dp, CornerRole, ElevationConfig, ElevationLevel, InteractionEffects, PressEffect,
    PressEffectId, RipplePatch, RippleStyle,
};
