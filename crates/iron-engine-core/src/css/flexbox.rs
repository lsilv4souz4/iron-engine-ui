//! # The CSS Flexbox / Box Model on the layout engine
//!
//! Implements the fundamental architectural rule of `iron_engine`:
//! **All `<div>`s and inner containers are turned into Flexbox
//! ([`Display::Flex`])** with [`BoxSizing::BorderBox`] sizing.

use crate::layout::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, Direction, Display, Edge, Edges, FlexDirection,
    FlexWrap, Gap, JustifyContent, LayoutStyle, Length, Overflow, PositionType, SafeAlignment,
    Size, SizeKeyword, SizeKeywords,
};

use crate::css::values::{CssContext, CssParseError, CssValue};

/// Positioning scheme of a box (`position`), as CSS 2 §9.3: an absolute box
/// is placed against its nearest positioned (non-static) ancestor, the root
/// when there is none. Locations stay relative to the parent box either way.
///
/// There is no `Fixed`: the retained engine has no window-level
/// containing block, and laying it out as `Absolute` against the parent
/// promised what it did not do. Overlays, sheets and dialogs are placed on
/// their own layers instead.
///
/// ```compile_fail
/// let _ = iron_engine_core::css::LayoutPosition::Fixed;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LayoutPosition {
    /// In the flow; insets are ignored and the box is **not** the containing
    /// block of its absolute descendants (they go to the next positioned
    /// ancestor up).
    Static,
    /// In the flow; insets shift the box from its place. Containing block of
    /// its absolute descendants.
    #[default]
    Relative,
    /// Out of the flow; insets place it against the padding box of its
    /// containing block (the nearest positioned ancestor).
    Absolute,
}

/// Maps a [`LayoutPosition`] to the engine's position.
fn engine_position(position: LayoutPosition) -> PositionType {
    match position {
        LayoutPosition::Static => PositionType::Static,
        LayoutPosition::Relative => PositionType::Relative,
        LayoutPosition::Absolute => PositionType::Absolute,
    }
}

/// Ergonomic builder of CSS styles aimed at Flexbox nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct FlexDivStyle {
    /// Positioning scheme (`position`).
    pub position: LayoutPosition,
    /// Top inset (`top`).
    pub inset_top: CssValue,
    /// Right inset (`right`).
    pub inset_right: CssValue,
    /// Bottom inset (`bottom`).
    pub inset_bottom: CssValue,
    /// Left inset (`left`).
    pub inset_left: CssValue,
    /// Main axis direction (`flex-direction`).
    pub direction: FlexDirection,
    /// Line wrapping behavior (`flex-wrap`).
    pub wrap: FlexWrap,
    /// Main-axis distribution of items (`justify-content`), or `None` to keep the default.
    pub justify_content: Option<JustifyContent>,
    /// Cross-axis alignment of items (`align-items`), or `None` to keep the default.
    pub align_items: Option<AlignItems>,
    /// Alignment of wrapped lines (`align-content`), or `None` to keep the default.
    pub align_content: Option<AlignContent>,
    /// Flex grow factor (`flex-grow`).
    pub flex_grow: f32,
    /// Flex shrink factor (`flex-shrink`).
    pub flex_shrink: f32,
    /// Row gap between items (`row-gap`).
    pub gap_row: CssValue,
    /// Column gap between items (`column-gap`).
    pub gap_col: CssValue,
    /// Preferred width.
    pub width: CssValue,
    /// Preferred height.
    pub height: CssValue,
    /// Minimum width.
    pub min_width: CssValue,
    /// Minimum height.
    pub min_height: CssValue,
    /// Maximum width.
    pub max_width: CssValue,
    /// Maximum height.
    pub max_height: CssValue,
    /// Top padding.
    pub padding_top: CssValue,
    /// Right padding.
    pub padding_right: CssValue,
    /// Bottom padding.
    pub padding_bottom: CssValue,
    /// Left padding.
    pub padding_left: CssValue,
    /// Top margin.
    pub margin_top: CssValue,
    /// Right margin.
    pub margin_right: CssValue,
    /// Bottom margin.
    pub margin_bottom: CssValue,
    /// Left margin.
    pub margin_left: CssValue,
    /// Cross-axis alignment of this box in its parent
    /// (`align-self`), or `None` for the parent's `align_items`.
    pub align_self: Option<AlignSelf>,
    /// Main size before growing or shrinking (`flex-basis`).
    pub flex_basis: CssValue,
    /// Width divided by height (`aspect-ratio`), when set.
    pub aspect_ratio: Option<f32>,
    /// `Flex` (the default) or `None`: the box leaves the layout
    /// (no size, no space) and stays in the widget tree.
    pub display: Display,
    /// Border widths, laid out like padding (`border-*-width`),
    /// in top, right, bottom, left order.
    pub border: [CssValue; 4],
    /// Which box `width`/`height` measure (`box-sizing`).
    pub box_sizing: BoxSizing,
    /// Text direction of this box and its children (`direction`);
    /// `Inherit` follows the parent (the root follows the frame's direction).
    pub layout_direction: Direction,
    /// Logical sides, `[start, end]`: the left and right sides in
    /// LTR, swapped in RTL. A logical side wins over the physical one.
    pub padding_inline: [Option<CssValue>; 2],
    /// Logical margins, `[start, end]` (see `padding_inline`).
    pub margin_inline: [Option<CssValue>; 2],
    /// Logical insets, `[start, end]` (see `padding_inline`).
    pub inset_inline: [Option<CssValue>; 2],
    /// What happens to content larger than the box (`overflow`).
    /// `Auto` (the default) clips and scrolls the excess on that axis, and clips
    /// nothing while the children fit (a shadow keeps its reach); `Hidden`
    /// only clips; `Visible` lets it spill. None of
    /// the three changes the automatic minimum sizes. `Scroll` is `Auto` with
    /// the CSS minimum of zero, so the box can shrink below its content.
    pub overflow: Overflow,
    /// Which alignments carry CSS's `safe` keyword
    /// (`justify-content: safe center` and the like). A safe alignment that
    /// would overflow the container falls back to `start`, so no content is
    /// pushed out on the start side where it could not be scrolled to.
    /// None by default (the browsers' `unsafe`).
    pub safe: SafeAlignment,
    /// This box's first baseline is the one its parent aligns on,
    /// whatever its position in the line (Yoga's reference baseline). For a
    /// row with `align-items: baseline` whose baseline must come from a
    /// particular child (an icon next to a text, say).
    pub reference_baseline: bool,
    /// `width: min-content | max-content | fit-content |
    /// fit-content(<length>) | stretch`; wins over [`FlexDivStyle::width`].
    pub width_keyword: Option<CssSizeKeyword>,
    /// The same for `height`.
    pub height_keyword: Option<CssSizeKeyword>,
    /// The same for `flex-basis` (`stretch` is the content size).
    pub flex_basis_keyword: Option<CssSizeKeyword>,
}

/// A size keyword of `width`, `height` or `flex-basis` (CSS Sizing
/// 3/4). A type apart from [`CssValue`], so margins, padding, insets and
/// gaps can never hold one.
#[derive(Debug, Clone, PartialEq)]
pub enum CssSizeKeyword {
    /// `min-content`: as narrow as the content allows (the longest word).
    MinContent,
    /// `max-content`: as wide as the content wants (a text on one line).
    MaxContent,
    /// `fit-content`: the available space, between `min-content` and
    /// `max-content`.
    FitContent,
    /// `fit-content(<length>)`: like `fit-content` with the length in place
    /// of the available space.
    FitContentLimit(CssValue),
    /// `stretch`: the containing block's space, margins left out.
    Stretch,
}

impl CssSizeKeyword {
    /// Parses `min-content`, `max-content`, `fit-content`,
    /// `fit-content(<length>)` or `stretch` (ASCII case-insensitive).
    ///
    /// ```
    /// use iron_engine_core::css::{CssSizeKeyword, CssValue};
    /// assert_eq!(CssSizeKeyword::parse("max-content"), Ok(CssSizeKeyword::MaxContent));
    /// assert_eq!(
    ///     CssSizeKeyword::parse("fit-content(240px)"),
    ///     Ok(CssSizeKeyword::FitContentLimit(CssValue::Px(240.0)))
    /// );
    /// assert!(CssSizeKeyword::parse("16px").is_err());
    /// ```
    pub fn parse(text: &str) -> Result<Self, CssParseError> {
        let t = text.trim();
        let lower = t.to_ascii_lowercase();
        match lower.as_str() {
            "min-content" => return Ok(Self::MinContent),
            "max-content" => return Ok(Self::MaxContent),
            "fit-content" => return Ok(Self::FitContent),
            "stretch" => return Ok(Self::Stretch),
            _ => {}
        }
        let inner = lower
            .strip_prefix("fit-content(")
            .and_then(|rest| rest.strip_suffix(')'))
            .and_then(|_| t.get("fit-content(".len()..t.len() - 1))
            .ok_or_else(|| CssParseError::UnknownFunction(t.to_owned()))?;
        match CssValue::parse(inner)? {
            CssValue::Auto => Err(CssParseError::NotALength),
            value => Ok(Self::FitContentLimit(value)),
        }
    }

    /// The layout engine's keyword, and the length that goes with it in the
    /// same property (the limit of `fit-content(<limit>)`, resolved with
    /// `ctx`; `None` for the others).
    pub fn to_keyword(&self, ctx: &CssContext) -> (SizeKeyword, Option<Length>) {
        match self {
            Self::MinContent => (SizeKeyword::MinContent, None),
            Self::MaxContent => (SizeKeyword::MaxContent, None),
            Self::FitContent => (SizeKeyword::FitContent, None),
            Self::FitContentLimit(limit) => match limit.to_length(ctx) {
                Length::Auto | Length::Undefined => (SizeKeyword::FitContent, None),
                limit => (SizeKeyword::FitContentLimit, Some(limit)),
            },
            Self::Stretch => (SizeKeyword::Stretch, None),
        }
    }
}

impl Default for FlexDivStyle {
    fn default() -> Self {
        Self {
            position: LayoutPosition::Relative,
            inset_top: CssValue::Auto,
            inset_right: CssValue::Auto,
            inset_bottom: CssValue::Auto,
            inset_left: CssValue::Auto,
            direction: FlexDirection::Row,
            wrap: FlexWrap::NoWrap,
            justify_content: Some(JustifyContent::FlexStart),
            align_items: Some(AlignItems::Stretch),
            align_content: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            gap_row: CssValue::Px(0.0),
            gap_col: CssValue::Px(0.0),
            width: CssValue::Auto,
            height: CssValue::Auto,
            min_width: CssValue::Auto,
            min_height: CssValue::Auto,
            max_width: CssValue::Auto,
            max_height: CssValue::Auto,
            padding_top: CssValue::Px(0.0),
            padding_right: CssValue::Px(0.0),
            padding_bottom: CssValue::Px(0.0),
            padding_left: CssValue::Px(0.0),
            margin_top: CssValue::Px(0.0),
            margin_right: CssValue::Px(0.0),
            margin_bottom: CssValue::Px(0.0),
            margin_left: CssValue::Px(0.0),
            align_self: None,
            flex_basis: CssValue::Auto,
            aspect_ratio: None,
            display: Display::Flex,
            border: [
                CssValue::Px(0.0),
                CssValue::Px(0.0),
                CssValue::Px(0.0),
                CssValue::Px(0.0),
            ],
            box_sizing: BoxSizing::BorderBox,
            layout_direction: Direction::Inherit,
            padding_inline: [None, None],
            margin_inline: [None, None],
            inset_inline: [None, None],
            overflow: Overflow::Auto,
            safe: SafeAlignment::default(),
            reference_baseline: false,
            width_keyword: None,
            height_keyword: None,
            flex_basis_keyword: None,
        }
    }
}

impl FlexDivStyle {
    /// Creates a Row Flexbox container (`flex-direction: row`).
    pub fn row() -> Self {
        Self {
            direction: FlexDirection::Row,
            ..Default::default()
        }
    }

    /// Creates a Column Flexbox container (`flex-direction: column`).
    pub fn col() -> Self {
        Self {
            direction: FlexDirection::Column,
            ..Default::default()
        }
    }

    /// Creates a Flexbox container centered on both axes.
    pub fn center() -> Self {
        Self {
            direction: FlexDirection::Row,
            justify_content: Some(JustifyContent::Center),
            align_items: Some(AlignItems::Center),
            ..Default::default()
        }
    }

    /// Builds a container with `justify-content: space-between`.
    pub fn space_between() -> Self {
        Self {
            direction: FlexDirection::Row,
            justify_content: Some(JustifyContent::SpaceBetween),
            align_items: Some(AlignItems::Center),
            ..Default::default()
        }
    }

    /// Sets both row and column gaps to `gap_dp` logical dp.
    pub fn with_gap(mut self, gap_dp: f32) -> Self {
        self.gap_row = CssValue::Dp(gap_dp);
        self.gap_col = CssValue::Dp(gap_dp);
        self
    }

    /// Sets the cross-axis alignment of items.
    pub fn with_align_items(mut self, align: AlignItems) -> Self {
        self.align_items = Some(align);
        self
    }

    /// Sets the main-axis distribution of items.
    pub fn with_justify_content(mut self, justify: JustifyContent) -> Self {
        self.justify_content = Some(justify);
        self
    }

    /// Sets the padding for each side, in dp, in top, right, bottom, left order.
    pub fn with_padding(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        self.padding_top = CssValue::Dp(top);
        self.padding_right = CssValue::Dp(right);
        self.padding_bottom = CssValue::Dp(bottom);
        self.padding_left = CssValue::Dp(left);
        self
    }

    /// Sets the same padding, in dp, on all four sides.
    pub fn with_padding_all(mut self, p: f32) -> Self {
        self.padding_top = CssValue::Dp(p);
        self.padding_right = CssValue::Dp(p);
        self.padding_bottom = CssValue::Dp(p);
        self.padding_left = CssValue::Dp(p);
        self
    }

    /// Sets the flex grow factor.
    pub fn with_flex_grow(mut self, grow: f32) -> Self {
        self.flex_grow = grow;
        self
    }

    /// Sets the preferred width.
    pub fn with_width(mut self, w: CssValue) -> Self {
        self.width = w;
        self
    }

    /// Sets the preferred height.
    pub fn with_height(mut self, h: CssValue) -> Self {
        self.height = h;
        self
    }

    /// Set relative/absolute layout without changing painting or stacking order.
    pub fn with_position(mut self, position: LayoutPosition) -> Self {
        self.position = position;
        self
    }
    /// Offsets in top/right/bottom/left order; Auto leaves that edge unconstrained.
    pub fn with_inset(
        mut self,
        top: CssValue,
        right: CssValue,
        bottom: CssValue,
        left: CssValue,
    ) -> Self {
        self.inset_top = top;
        self.inset_right = right;
        self.inset_bottom = bottom;
        self.inset_left = left;
        self
    }

    /// Compiles this style to the layout engine's [`LayoutStyle`].
    pub fn to_layout_style(&self, ctx: &CssContext) -> LayoutStyle {
        let position_type = engine_position(self.position);
        // The engine ignores the insets of a static box; they are compiled
        // as `auto` too so the style says what the layout does.
        let uses_insets = position_type != PositionType::Static;
        let inset = |value: &CssValue| {
            if uses_insets {
                value.to_length(ctx)
            } else {
                Length::Auto
            }
        };
        let logical = |edges: Edges<Length>,
                       pair: &[Option<CssValue>; 2],
                       each: &dyn Fn(&CssValue) -> Length| {
            let [start, end] = pair;
            let edges = match start {
                Some(v) => edges.with(Edge::Start, each(v)),
                None => edges,
            };
            match end {
                Some(v) => edges.with(Edge::End, each(v)),
                None => edges,
            }
        };
        let border_width = |v: &CssValue| v.resolve_px(ctx).map(|w| w.max(0.0));
        let keyword = |k: &Option<CssSizeKeyword>| k.as_ref().map(|k| k.to_keyword(ctx));
        let with_limit = |k: &Option<CssSizeKeyword>, length: Length| match keyword(k) {
            Some((_, limit)) => limit.unwrap_or(Length::Auto),
            None => length,
        };
        let [bt, br, bb, bl] = &self.border;
        LayoutStyle {
            display: self.display,
            position_type,
            direction: self.layout_direction,
            inset: logical(
                sides(
                    inset(&self.inset_top),
                    inset(&self.inset_right),
                    inset(&self.inset_bottom),
                    inset(&self.inset_left),
                ),
                &self.inset_inline,
                &inset,
            ),
            border: Edges::new()
                .with(Edge::Top, border_width(bt))
                .with(Edge::Right, border_width(br))
                .with(Edge::Bottom, border_width(bb))
                .with(Edge::Left, border_width(bl)),
            box_sizing: self.box_sizing,
            align_self: self.align_self.unwrap_or(AlignSelf::Auto),
            flex_basis: with_limit(&self.flex_basis_keyword, self.flex_basis.to_length(ctx)),
            aspect_ratio: self.aspect_ratio.filter(|r| r.is_finite() && *r > 0.0),
            flex_direction: self.direction,
            flex_wrap: self.wrap,
            // `None` is the web's `normal`: stretch for the items, start for
            // the content in a flex container.
            align_items: self.align_items.unwrap_or(AlignItems::Stretch),
            justify_content: self.justify_content.unwrap_or(JustifyContent::Stretch),
            align_content: self.align_content.unwrap_or(AlignContent::Stretch),
            flex_grow: self.flex_grow,
            flex_shrink: self.flex_shrink,
            gap: Gap {
                row: self.gap_row.to_length_or_zero(ctx),
                column: self.gap_col.to_length_or_zero(ctx),
            },
            // A keyword's own length (the `fit-content()` limit) goes in the
            // length of the same property.
            size: Size::new(
                with_limit(&self.width_keyword, self.width.to_length(ctx)),
                with_limit(&self.height_keyword, self.height.to_length(ctx)),
            ),
            min_size: Size::new(
                self.min_width.to_length(ctx),
                self.min_height.to_length(ctx),
            ),
            max_size: Size::new(
                self.max_width.to_length(ctx),
                self.max_height.to_length(ctx),
            ),
            padding: logical(
                sides(
                    self.padding_top.to_length_or_zero(ctx),
                    self.padding_right.to_length_or_zero(ctx),
                    self.padding_bottom.to_length_or_zero(ctx),
                    self.padding_left.to_length_or_zero(ctx),
                ),
                &self.padding_inline,
                &|v| v.to_length_or_zero(ctx),
            ),
            margin: logical(
                sides(
                    margin(&self.margin_top, ctx),
                    margin(&self.margin_right, ctx),
                    margin(&self.margin_bottom, ctx),
                    margin(&self.margin_left, ctx),
                ),
                &self.margin_inline,
                &|v| margin(v, ctx),
            ),
            // `Hidden` and `Auto` lay out like `Visible` (the automatic minimum
            // sizes keep counting the content; the widget clips or scrolls what
            // is left outside). Only `Scroll` has the CSS minimum of zero.
            overflow: match self.overflow {
                Overflow::Scroll => Overflow::Scroll,
                Overflow::Visible | Overflow::Hidden | Overflow::Auto => Overflow::Visible,
            },
            safe: self.safe,
            reference_baseline: self.reference_baseline,
            size_keywords: SizeKeywords {
                width: keyword(&self.width_keyword).map(|k| k.0),
                height: keyword(&self.height_keyword).map(|k| k.0),
                flex_basis: keyword(&self.flex_basis_keyword).map(|k| k.0),
            },
            ..LayoutStyle::default()
        }
    }

    /// A row whose items run from the end (`row-reverse`).
    pub fn row_reverse() -> Self {
        Self {
            direction: FlexDirection::RowReverse,
            ..Default::default()
        }
    }

    /// A column whose items run from the bottom (`column-reverse`).
    pub fn col_reverse() -> Self {
        Self {
            direction: FlexDirection::ColumnReverse,
            ..Default::default()
        }
    }

    /// Sets line wrapping (`flex-wrap`).
    pub fn with_wrap(mut self, wrap: FlexWrap) -> Self {
        self.wrap = wrap;
        self
    }

    /// Sets the flex shrink factor.
    pub fn with_flex_shrink(mut self, shrink: f32) -> Self {
        self.flex_shrink = shrink;
        self
    }

    /// Sets the main size before growing or shrinking (`flex-basis`).
    pub fn with_flex_basis(mut self, basis: CssValue) -> Self {
        self.flex_basis = basis;
        self
    }

    /// Sets the alignment of wrapped lines (`align-content`).
    pub fn with_align_content(mut self, align: AlignContent) -> Self {
        self.align_content = Some(align);
        self
    }

    /// Sets this box's own cross-axis alignment (`align-self`).
    pub fn with_align_self(mut self, align: AlignSelf) -> Self {
        self.align_self = Some(align);
        self
    }

    /// Keeps width / height at `ratio` (`aspect-ratio`); a
    /// non-positive or non-finite ratio is ignored.
    pub fn with_aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect_ratio = Some(ratio);
        self
    }

    /// `Display::None` takes the box out of the layout.
    pub fn with_display(mut self, display: Display) -> Self {
        self.display = display;
        self
    }

    /// How content larger than the box is handled (see
    /// [`FlexDivStyle::overflow`]).
    pub fn with_overflow(mut self, overflow: Overflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// Which alignments are `safe` (see [`FlexDivStyle::safe`]).
    ///
    /// ```
    /// use iron_engine_core::css::{FlexDivStyle, JustifyContent, SafeAlignment};
    /// // `justify-content: safe center`: centred, but never cut on the left.
    /// let row = FlexDivStyle::row()
    ///     .with_justify_content(JustifyContent::Center)
    ///     .with_safe(SafeAlignment { justify_content: true, ..SafeAlignment::default() });
    /// # let _ = row;
    /// ```
    pub fn with_safe(mut self, safe: SafeAlignment) -> Self {
        self.safe = safe;
        self
    }

    /// Makes this box the reference baseline of its parent's line
    /// (see [`FlexDivStyle::reference_baseline`]).
    pub fn with_reference_baseline(mut self, reference: bool) -> Self {
        self.reference_baseline = reference;
        self
    }

    /// `width: <keyword>` (see [`CssSizeKeyword`]).
    ///
    /// ```
    /// use iron_engine_core::css::{CssSizeKeyword, FlexDivStyle};
    /// // A chip as wide as its label, whatever the row around it does.
    /// let chip = FlexDivStyle::row().with_width_keyword(CssSizeKeyword::MaxContent);
    /// # let _ = chip;
    /// ```
    pub fn with_width_keyword(mut self, keyword: CssSizeKeyword) -> Self {
        self.width_keyword = Some(keyword);
        self
    }

    /// `height: <keyword>`.
    pub fn with_height_keyword(mut self, keyword: CssSizeKeyword) -> Self {
        self.height_keyword = Some(keyword);
        self
    }

    /// `flex-basis: <keyword>`.
    pub fn with_flex_basis_keyword(mut self, keyword: CssSizeKeyword) -> Self {
        self.flex_basis_keyword = Some(keyword);
        self
    }

    /// Sets the margins, in dp, in top, right, bottom, left order.
    pub fn with_margin(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        self.margin_top = CssValue::Dp(top);
        self.margin_right = CssValue::Dp(right);
        self.margin_bottom = CssValue::Dp(bottom);
        self.margin_left = CssValue::Dp(left);
        self
    }

    /// Sets the same margin, in dp, on all four sides.
    pub fn with_margin_all(self, m: f32) -> Self {
        self.with_margin(m, m, m, m)
    }

    /// The same border width, in dp, on all four sides (laid out
    /// like padding; the widget draws it).
    pub fn with_border(mut self, width: f32) -> Self {
        self.border = [
            CssValue::Dp(width),
            CssValue::Dp(width),
            CssValue::Dp(width),
            CssValue::Dp(width),
        ];
        self
    }

    /// Sets `box-sizing`.
    pub fn with_box_sizing(mut self, sizing: BoxSizing) -> Self {
        self.box_sizing = sizing;
        self
    }

    /// Sets this box's text direction (`Inherit` follows the parent).
    pub fn with_layout_direction(mut self, direction: Direction) -> Self {
        self.layout_direction = direction;
        self
    }

    /// Padding on the start and end sides, in dp (left and right
    /// in LTR, swapped in RTL).
    pub fn with_padding_inline(mut self, start: f32, end: f32) -> Self {
        self.padding_inline = [Some(CssValue::Dp(start)), Some(CssValue::Dp(end))];
        self
    }

    /// Margins on the start and end sides, in dp.
    pub fn with_margin_inline(mut self, start: f32, end: f32) -> Self {
        self.margin_inline = [Some(CssValue::Dp(start)), Some(CssValue::Dp(end))];
        self
    }

    /// Insets on the start and end sides; `Auto` leaves a side free.
    pub fn with_inset_inline(mut self, start: CssValue, end: CssValue) -> Self {
        self.inset_inline = [Some(start), Some(end)];
        self
    }
}

/// A margin: `auto`, or a length that cannot be resolved counts as zero.
fn margin(value: &CssValue, ctx: &CssContext) -> Length {
    if matches!(value, CssValue::Auto) {
        Length::Auto
    } else {
        value.to_length_or_zero(ctx)
    }
}

/// Edges from physical sides, in CSS order.
fn sides(top: Length, right: Length, bottom: Length, left: Length) -> Edges<Length> {
    use crate::layout::Edge;
    Edges::new()
        .with(Edge::Top, top)
        .with(Edge::Right, right)
        .with(Edge::Bottom, bottom)
        .with(Edge::Left, left)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The positioning tests are in `tests/r37_honest_bridge.rs`.

    #[test]
    fn default_alignment_is_the_web_normal() {
        let style = FlexDivStyle {
            align_content: None,
            ..FlexDivStyle::default()
        };
        let layout_style = style.to_layout_style(&CssContext::new(100.0, 100.0));
        assert_eq!(layout_style.align_content, AlignContent::Stretch);
        assert_eq!(layout_style.align_items, AlignItems::Stretch);
        assert_eq!(layout_style.justify_content, JustifyContent::FlexStart);
    }
}
