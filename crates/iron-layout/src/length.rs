//! Lengths and sizes.

/// A length in a style: points, a percentage of the containing block, `auto`
/// or undefined (not set, the algorithm picks the default).
///
/// Kept to these four forms on purpose. A fifth, linear form for
/// `calc(100% - 16px)` was tried and measured: any extra variant made every
/// first layout 15-35 % slower in `benches/vs_taffy.rs`, because a style is
/// dozens of lengths read on every step. A `calc()` that mixes a percentage
/// with other units is refused by the CSS bridge instead.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Length {
    /// Not set.
    #[default]
    Undefined,
    /// `auto`: sized by the algorithm (content, stretch or free space).
    Auto,
    /// Absolute length in points (dp in Iron).
    Points(f32),
    /// Percentage (0 to 100) of the containing block on the same axis.
    Percent(f32),
}

impl Length {
    /// The length in points against a parent size, or `None` when it is
    /// `auto`, undefined, or a percentage of an unknown (NaN) parent.
    pub fn resolve(self, parent: f32) -> Option<f32> {
        match self {
            Self::Points(v) if v.is_finite() => Some(v),
            Self::Percent(p) if p.is_finite() && parent.is_finite() => Some(p * parent / 100.0),
            _ => None,
        }
    }

    /// `true` for [`Length::Auto`].
    pub fn is_auto(self) -> bool {
        matches!(self, Self::Auto)
    }

    /// `true` when the length is set to points or a percentage.
    pub fn is_defined(self) -> bool {
        matches!(self, Self::Points(_) | Self::Percent(_))
    }
}

/// A size keyword of CSS Sizing 3/4 for `width`, `height` and
/// `flex-basis`. A type apart from [`Length`], so margins, padding, insets
/// and gaps can never hold one. One byte: it carries no length (the limit
/// of `fit-content(<limit>)` is the [`Length`] of the same property), so the
/// three of a style add no layout time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SizeKeyword {
    /// `min-content`: the smallest size the content fits in without
    /// overflowing (the longest word of a text).
    MinContent,
    /// `max-content`: the size the content takes with unlimited room (a
    /// text on one line).
    MaxContent,
    /// `fit-content`: the available space, but no less than `min-content`
    /// and no more than `max-content`.
    FitContent,
    /// `fit-content(<limit>)`: like `fit-content` with the limit in place
    /// of the available space. The limit is the [`Length`] of the same
    /// property (`size.width` for `width`, `flex_basis` for `flex-basis`),
    /// with the `width`/`height` rules: a percentage is of the containing
    /// block, and `box-sizing` applies. Without a definite limit it is
    /// `fit-content`.
    FitContentLimit,
    /// `stretch`: the available space of the containing block, margins
    /// left out. Like `auto` when that space is not known.
    Stretch,
}

/// The size keywords of a node, one per property; `None` keeps the
/// [`Length`] of [`crate::Style::size`] or [`crate::Style::flex_basis`]. A
/// keyword wins over the length of the same property (which then only
/// holds the limit of [`SizeKeyword::FitContentLimit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SizeKeywords {
    /// `width: <keyword>`.
    pub width: Option<SizeKeyword>,
    /// `height: <keyword>`.
    pub height: Option<SizeKeyword>,
    /// `flex-basis: <keyword>` (`content` is `max-content` here).
    pub flex_basis: Option<SizeKeyword>,
}

/// A width and a height.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size<T> {
    /// Horizontal extent.
    pub width: T,
    /// Vertical extent.
    pub height: T,
}

impl<T> Size<T> {
    /// Creates a size.
    pub const fn new(width: T, height: T) -> Self {
        Self { width, height }
    }
}

/// Spacing between rows and between columns (`row-gap`, `column-gap`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Gap {
    /// Space between rows (lines of a row container, rows of a grid).
    pub row: Length,
    /// Space between columns (items of a row container, grid columns).
    pub column: Length,
}
