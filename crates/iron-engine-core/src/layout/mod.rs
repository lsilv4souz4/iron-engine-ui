//! # iron_engine_ui Layout module
//!
//! The retained layout tree ([`LayoutEngine`]) on Iron's own engine,
//! `iron-layout` (flexbox modelled on Yoga, CSS Grid, native RTL). The
//! engine's types are re-exported here, so widgets and apps need no direct
//! dependency on it.

pub mod engine;
mod slots;

pub use engine::{
    layout_key, LayoutBoxes, LayoutEngine, LayoutParts, LayoutRect, LayoutStats, Point, SlotSpan,
};
pub use iron_layout::{
    AlignContent, AlignItems, AlignSelf, AvailableSpace, BoxSizing, Direction, Display, Edge,
    Edges, FlexDirection, FlexWrap, Gap, GridTemplate, JustifyContent, Layout, LayoutError, Length,
    NodeId, Overflow, PositionType, SafeAlignment, Size, SizeKeyword, SizeKeywords,
    Style as LayoutStyle,
};
