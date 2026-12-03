//! Iron Engine UI layout engine .
//!
//! Flexbox modelled on Yoga's algorithm (the steps of `CalculateLayout`, its
//! sizing modes and measurement cache), following the CSS specification where
//! Yoga deviates from it, plus CSS Grid (Yoga has none). Direction is native:
//! in RTL, rows flow from the right and `start`/`end` edges swap sides.
//!
//! What it covers: the node tree, styles, lengths and edges; single-line
//! flexbox with pixel rounding; wrapping and `align-content`; measure and
//! baseline functions, `aspect_ratio` and `display: none`; relative and
//! absolute positioning with native RTL; incremental layout with Yoga's
//! cache rules; CSS Grid (placement, the track sizing algorithm, alignment,
//! absolute items in grid areas, line names, named areas and placement by
//! name). `iron-engine-core`'s `LayoutEngine` lays out with this crate.
//!
//! **Depends on:** no other workspace crate and no third-party crate.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

mod cache;
mod edges;
mod flex;
mod grid;
mod grid_style;
mod length;
mod stored_style;
mod style;
mod tree;

pub use cache::LayoutStats;
pub use edges::{Edge, EdgeValue, Edges, PhysicalEdge};
pub use flex::AvailableSpace;
pub use grid_style::{
    GridArea, GridAreasError, GridAutoFlow, GridLine, GridName, GridPlacement, GridTemplate,
    MaxTrack, MinTrack, Repetition, TrackListItem, TrackSize,
};
pub use length::{Gap, Length, Size, SizeKeyword, SizeKeywords};
pub use style::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, Direction, Display, FlexDirection, FlexWrap,
    JustifyContent, Overflow, PositionType, SafeAlignment, Style,
};
pub use tree::{
    BaselineFn, EdgeSizes, Layout, LayoutError, LayoutTree, MeasureFn, NodeId, ResolvedEdges,
};
