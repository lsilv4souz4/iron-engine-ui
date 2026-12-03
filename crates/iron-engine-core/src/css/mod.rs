//! # iron_engine CSS module
//!
//! Complete integration of modern units, reactive CSS variables,
//! the HCT/sRGB color engine and compilation of Flexbox divs to the layout engine.

pub mod color;
pub mod flexbox;
pub mod grid;
mod max_width;
pub mod queries;
mod value_parse;
pub mod values;
pub mod variables;

/// Alignment and flex types used by [`FlexDivStyle`] fields (the
/// layout engine's own), so apps need no other dependency.
pub use crate::layout::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, Display, FlexDirection, FlexWrap,
    JustifyContent, Length, Overflow, SafeAlignment,
};
pub use color::CssColorEngine;
pub use flexbox::LayoutPosition;
pub use flexbox::{CssSizeKeyword, FlexDivStyle};
/// CSS Grid style types.
pub use grid::{
    GridAutoFlow, GridItem, GridLine, GridRepeat, GridStyle, GridTrack, TrackBreadth, TrackSize,
};
pub use grid::{JustifyItems, JustifySelf};
pub use max_width::MaxWidth;
/// M3 window size class, returned by [`CssContext::size_class`].
pub use md3_design::tokens::{WindowSizeClass, MIN_TOUCH_TARGET_DP};
pub use queries::MediaQuery;
pub use values::{CssContext, CssEnv, CssEnvVar, CssParseError, CssValue};
pub use variables::CssVarRegistry;
