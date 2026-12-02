//! Node styles. The names are the ones the CSS and layout communities use;
//! the defaults are the web's (row, shrink 1, stretch).

use crate::edges::Edges;
use crate::length::{Gap, Length, Size, SizeKeywords};

/// How a node takes part in layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Display {
    /// Flexbox container (and flex item of its parent).
    #[default]
    Flex,
    /// Grid container (CSS Grid).
    Grid,
    /// Removed from layout: no size, no space, children not laid out.
    None,
    /// No box of its own: its children take part in the layout of its
    /// parent as if they were that parent's children (CSS Display 3 §2.5).
    /// The node itself is laid out as an empty box at the origin of its
    /// parent. Its own size, padding, margin and alignment do nothing.
    Contents,
}

/// Positioning scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PositionType {
    /// In the flow; insets are ignored, and the node is not the containing
    /// block of its absolute descendants (they go further up).
    Static,
    /// In the flow; insets shift the node from its place. Containing block of
    /// its absolute descendants.
    #[default]
    Relative,
    /// Out of the flow; insets place it against the padding box of its
    /// containing block: the nearest ancestor that is not `Static`, else the
    /// root (CSS 2 §10.1). Its layout is still relative to its parent.
    Absolute,
}

/// Text and layout direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Direction {
    /// The parent's direction (LTR at the root).
    #[default]
    Inherit,
    /// Left to right.
    Ltr,
    /// Right to left: rows flow from the right and `start`/`end` swap sides.
    Rtl,
}

/// Main axis of a flex container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FlexDirection {
    /// Items along the inline axis (left to right in LTR).
    #[default]
    Row,
    /// Items from top to bottom.
    Column,
    /// Items along the inline axis, reversed.
    RowReverse,
    /// Items from bottom to top.
    ColumnReverse,
}

impl FlexDirection {
    /// `true` for `Row` and `RowReverse`.
    pub fn is_row(self) -> bool {
        matches!(self, Self::Row | Self::RowReverse)
    }

    /// `true` for the reversed directions.
    pub fn is_reverse(self) -> bool {
        matches!(self, Self::RowReverse | Self::ColumnReverse)
    }
}

/// Whether items wrap onto more lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FlexWrap {
    /// One line; items shrink to fit.
    #[default]
    NoWrap,
    /// More lines along the cross axis.
    Wrap,
    /// More lines, stacked in reverse cross order.
    WrapReverse,
}

/// Distribution along the main axis (flex) or the inline axis (grid).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum JustifyContent {
    /// The web's `normal`: packed at the start in a flex container; in a
    /// grid, `auto` columns grow to fill the container.
    #[default]
    Stretch,
    /// Packed at the start.
    FlexStart,
    /// Centred.
    Center,
    /// Packed at the end.
    FlexEnd,
    /// First and last at the edges, equal space between.
    SpaceBetween,
    /// Equal space around each item (half at the edges).
    SpaceAround,
    /// Equal space everywhere, edges included.
    SpaceEvenly,
}

/// Cross-axis alignment of the items of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AlignItems {
    /// Start of the cross axis.
    FlexStart,
    /// Centre of the cross axis.
    Center,
    /// End of the cross axis.
    FlexEnd,
    /// Fills the line's cross size when the item has no cross size.
    #[default]
    Stretch,
    /// Shared first baseline.
    Baseline,
    /// Start side of the item's own direction (differs from `FlexStart` on
    /// the inline axis when the item and its container disagree on LTR/RTL).
    SelfStart,
    /// End side of the item's own direction.
    SelfEnd,
}

/// Cross-axis alignment of one item, overriding its parent's `align_items`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AlignSelf {
    /// The parent's `align_items`.
    #[default]
    Auto,
    /// Start of the cross axis.
    FlexStart,
    /// Centre of the cross axis.
    Center,
    /// End of the cross axis.
    FlexEnd,
    /// Fills the line's cross size.
    Stretch,
    /// Shared first baseline.
    Baseline,
    /// Start side of the item's own direction.
    SelfStart,
    /// End side of the item's own direction.
    SelfEnd,
}

/// Placement of the lines of a multi-line container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AlignContent {
    /// Lines at the start of the cross axis.
    FlexStart,
    /// Lines at the end.
    FlexEnd,
    /// Lines centred.
    Center,
    /// Lines share the free cross space.
    #[default]
    Stretch,
    /// Equal space between lines.
    SpaceBetween,
    /// Equal space around lines (half at the edges).
    SpaceAround,
    /// Equal space everywhere.
    SpaceEvenly,
}

/// The `safe` keyword of CSS Box Alignment, per property. A safe
/// alignment that would overflow the container (or the grid area) falls
/// back to `start`; without the keyword the alignment is `unsafe`, as the
/// browsers do, and the content may overflow on both sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SafeAlignment {
    /// `align-content: safe …` (the tracks on the block axis).
    pub align_content: bool,
    /// `justify-content: safe …` (the tracks on the inline axis).
    pub justify_content: bool,
    /// `align-items: safe …` (the items of this container).
    pub align_items: bool,
    /// `justify-items: safe …`.
    pub justify_items: bool,
    /// `align-self: safe …` (this item).
    pub align_self: bool,
    /// `justify-self: safe …`.
    pub justify_self: bool,
}

/// Which box `width`/`height` measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BoxSizing {
    /// The size includes padding and border (Iron's default).
    #[default]
    BorderBox,
    /// The size is the content box; padding and border are added.
    ContentBox,
}

/// What happens to content larger than the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Overflow {
    /// Content may overflow; it still counts for automatic minimum sizes.
    #[default]
    Visible,
    /// Laid out exactly like `Visible` (the content still counts for the
    /// automatic minimum sizes); the widget that owns the node clips and
    /// scrolls whatever ends up outside its box.
    Auto,
    /// Content is clipped.
    Hidden,
    /// Content scrolls; the automatic minimum size is zero.
    Scroll,
}

/// The layout style of a node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// Flex, grid or none.
    pub display: Display,
    /// Static, relative or absolute.
    pub position_type: PositionType,
    /// Text direction for this node and its children.
    pub direction: Direction,
    /// Main axis.
    pub flex_direction: FlexDirection,
    /// Wrapping.
    pub flex_wrap: FlexWrap,
    /// Main-axis distribution.
    pub justify_content: JustifyContent,
    /// Cross-axis alignment of the children.
    pub align_items: AlignItems,
    /// Cross-axis alignment of this node in its parent.
    pub align_self: AlignSelf,
    /// Placement of wrapped lines.
    pub align_content: AlignContent,
    /// Share of the free space this node takes.
    pub flex_grow: f32,
    /// Share of the overflow this node gives back.
    pub flex_shrink: f32,
    /// Main size before growing or shrinking.
    pub flex_basis: Length,
    /// Preferred size.
    pub size: Size<Length>,
    /// Minimum size.
    pub min_size: Size<Length>,
    /// Maximum size.
    pub max_size: Size<Length>,
    /// `min-content`, `max-content`, `fit-content` and `stretch` for
    /// `width`, `height` and `flex-basis`; each wins over the length of the
    /// same property in [`Style::size`] or [`Style::flex_basis`].
    pub size_keywords: SizeKeywords,
    /// Width divided by height, when set.
    pub aspect_ratio: Option<f32>,
    /// Outer spacing.
    pub margin: Edges<Length>,
    /// Inner spacing.
    pub padding: Edges<Length>,
    /// Border widths in points (laid out like padding; Iron draws them).
    pub border: Edges<Option<f32>>,
    /// Offsets for relative and absolute nodes.
    pub inset: Edges<Length>,
    /// Space between rows and columns.
    pub gap: Gap,
    /// Border box or content box.
    pub box_sizing: BoxSizing,
    /// Overflow behaviour.
    pub overflow: Overflow,
    /// This node's first baseline is its parent's baseline, whatever its
    /// position in the line (Yoga's reference baseline).
    pub reference_baseline: bool,
    /// Grid item: rows of its area (`grid-row-start`/`-end`).
    pub grid_row: crate::GridPlacement,
    /// Grid item: columns of its area.
    pub grid_column: crate::GridPlacement,
    /// Grid container: inline-axis alignment of the items in their areas.
    pub justify_items: AlignItems,
    /// Which alignments carry the `safe` keyword.
    pub safe: SafeAlignment,
    /// Grid item: inline-axis alignment in its area, over `justify_items`.
    pub justify_self: AlignSelf,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            display: Display::Flex,
            position_type: PositionType::Relative,
            direction: Direction::Inherit,
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::NoWrap,
            justify_content: JustifyContent::Stretch,
            align_items: AlignItems::Stretch,
            align_self: AlignSelf::Auto,
            align_content: AlignContent::Stretch,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Length::Auto,
            size: Size::new(Length::Auto, Length::Auto),
            min_size: Size::default(),
            max_size: Size::default(),
            size_keywords: SizeKeywords {
                width: None,
                height: None,
                flex_basis: None,
            },
            aspect_ratio: None,
            margin: Edges::default(),
            padding: Edges::default(),
            border: Edges::default(),
            inset: Edges::default(),
            gap: Gap::default(),
            box_sizing: BoxSizing::BorderBox,
            overflow: Overflow::Visible,
            reference_baseline: false,
            grid_row: crate::GridPlacement::default(),
            grid_column: crate::GridPlacement::default(),
            justify_items: AlignItems::Stretch,
            safe: SafeAlignment::default(),
            justify_self: AlignSelf::Auto,
        }
    }
}
