//! # Media Queries (@media)
//!
//! Dynamic evaluation of CSS media queries against the window and the MD3 theme.
//!
//! There are no container queries (`@container`, `cqw`/`cqh`): the
//! retained engine has no query container whose size a widget could read
//! during its own layout, so nothing would answer them honestly.
//! `CssContext::container_width`/`container_height` went too: they were
//! always the window size; read `viewport_width`/`viewport_height`.
//!
//! ```compile_fail
//! use iron_engine_core::css::ContainerQuery;
//! ```
//!
//! ```compile_fail
//! let _ = iron_engine_core::css::CssValue::Cqw(50.0);
//! ```
//!
//! ```compile_fail
//! let _ = iron_engine_core::css::CssContext::default().container_width;
//! ```

use crate::css::values::CssContext;
use md3_design::tokens::WindowSizeClass;

/// Media Query evaluation criteria.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaQuery {
    /// Minimum viewport width in dp (`min-width`).
    MinWidth(f32),
    /// Maximum viewport width in dp (`max-width`).
    MaxWidth(f32),
    /// Minimum viewport height in dp (`min-height`).
    MinHeight(f32),
    /// Maximum viewport height in dp (`max-height`).
    MaxHeight(f32),
    /// Portrait viewport (height greater than or equal to width).
    OrientationPortrait,
    /// Landscape viewport (width greater than height).
    OrientationLandscape,
    /// Dark color scheme preferred by the system.
    PrefersColorSchemeDark,
    /// Light color scheme preferred by the system.
    PrefersColorSchemeLight,
    /// High contrast preferred by the system.
    PrefersContrastHigh,
    /// MD3 window size class.
    WindowSizeClass(WindowSizeClass),
    /// All inner conditions must hold.
    And(Vec<MediaQuery>),
    /// At least one inner condition must hold.
    Or(Vec<MediaQuery>),
}

impl MediaQuery {
    /// Checks whether the query holds in the given CSS context, with the given dark theme and high contrast.
    pub fn matches(&self, ctx: &CssContext, is_dark: bool, is_high_contrast: bool) -> bool {
        match self {
            Self::MinWidth(w) => ctx.viewport_width >= *w,
            Self::MaxWidth(w) => ctx.viewport_width <= *w,
            Self::MinHeight(h) => ctx.viewport_height >= *h,
            Self::MaxHeight(h) => ctx.viewport_height <= *h,
            Self::OrientationPortrait => ctx.viewport_height >= ctx.viewport_width,
            Self::OrientationLandscape => ctx.viewport_width > ctx.viewport_height,
            Self::PrefersColorSchemeDark => is_dark,
            Self::PrefersColorSchemeLight => !is_dark,
            Self::PrefersContrastHigh => is_high_contrast,
            Self::WindowSizeClass(cls) => ctx.window_size_class() == *cls,
            Self::And(queries) => queries
                .iter()
                .all(|q| q.matches(ctx, is_dark, is_high_contrast)),
            Self::Or(queries) => queries
                .iter()
                .any(|q| q.matches(ctx, is_dark, is_high_contrast)),
        }
    }
}
