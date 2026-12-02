//! Layout fields of a declarative component (schema version 1,
//! all optional). Every component accepts them; a container applies them to
//! its own box, any other component is placed in a box that carries them.
//!
//! ```json
//! { "type": "row", "padding": { "horizontal": 16, "start": 24 },
//!   "justify_content": "space_between", "align_items": "center",
//!   "children": [
//!     { "type": "text", "text": "Name", "grow": 1, "min_width": 0 },
//!     { "type": "button", "label": "OK", "width": "30%", "margin": { "start": 8 } },
//!     { "type": "divider", "display": "none" }
//!   ] }
//! ```

use crate::css::{
    AlignContent, AlignItems, AlignSelf, CssValue, Display, FlexDivStyle, FlexWrap, JustifyContent,
    LayoutPosition,
};
use crate::layout::Direction;

/// Every layout key a component may carry.
pub const LAYOUT_KEYS: [&str; 24] = [
    "width",
    "height",
    "min_width",
    "min_height",
    "max_width",
    "max_height",
    "grow",
    "shrink",
    "basis",
    "align_items",
    "align_self",
    "justify_content",
    "align_content",
    "wrap",
    "margin",
    "padding",
    "position",
    "inset",
    "aspect_ratio",
    "display",
    "row_gap",
    "column_gap",
    "direction",
    "border",
];

/// Values per side. `start` and `end` are the logical sides (left and right
/// in LTR, swapped in RTL); they win over the physical ones.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SidesSpec {
    /// Top side.
    pub top: Option<CssValue>,
    /// Right side.
    pub right: Option<CssValue>,
    /// Bottom side.
    pub bottom: Option<CssValue>,
    /// Left side.
    pub left: Option<CssValue>,
    /// Start side.
    pub start: Option<CssValue>,
    /// End side.
    pub end: Option<CssValue>,
}

impl SidesSpec {
    /// The same value on the four physical sides.
    pub fn all(value: CssValue) -> Self {
        Self {
            top: Some(value.clone()),
            right: Some(value.clone()),
            bottom: Some(value.clone()),
            left: Some(value),
            start: None,
            end: None,
        }
    }
}

/// Layout of one component. `None` keeps the component's own value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayoutSpec {
    /// Preferred width (`dp` number, `"50%"`, `"auto"`, any CSS length).
    pub width: Option<CssValue>,
    /// Preferred height.
    pub height: Option<CssValue>,
    /// Minimum width.
    pub min_width: Option<CssValue>,
    /// Minimum height.
    pub min_height: Option<CssValue>,
    /// Maximum width.
    pub max_width: Option<CssValue>,
    /// Maximum height.
    pub max_height: Option<CssValue>,
    /// Share of the free space (`flex-grow`).
    pub grow: Option<f32>,
    /// Share of the overflow given back (`flex-shrink`).
    pub shrink: Option<f32>,
    /// Main size before growing or shrinking (`flex-basis`).
    pub basis: Option<CssValue>,
    /// Cross-axis alignment of the children.
    pub align_items: Option<AlignItems>,
    /// Cross-axis alignment of this component in its parent.
    pub align_self: Option<AlignSelf>,
    /// Main-axis distribution of the children.
    pub justify_content: Option<JustifyContent>,
    /// Placement of wrapped lines.
    pub align_content: Option<AlignContent>,
    /// Line wrapping.
    pub wrap: Option<FlexWrap>,
    /// Outer spacing (`auto` allowed).
    pub margin: Option<SidesSpec>,
    /// Inner spacing.
    pub padding: Option<SidesSpec>,
    /// Border widths (laid out like padding).
    pub border: Option<SidesSpec>,
    /// `relative` or `absolute`.
    pub position: Option<LayoutPosition>,
    /// Offsets of a positioned component.
    pub inset: Option<SidesSpec>,
    /// Width divided by height.
    pub aspect_ratio: Option<f32>,
    /// `flex` or `none` (out of the layout).
    pub display: Option<Display>,
    /// Space between rows.
    pub row_gap: Option<CssValue>,
    /// Space between columns.
    pub column_gap: Option<CssValue>,
    /// `ltr`, `rtl` or `inherit`.
    pub direction: Option<Direction>,
}

impl LayoutSpec {
    /// `true` when no field is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The fields about the content of a box: padding, border, alignment of
    /// the children, wrapping and gaps. A card or a scroll view applies them
    /// to the box that holds its children.
    pub fn content_part(&self) -> Self {
        Self {
            padding: self.padding.clone(),
            border: self.border.clone(),
            align_items: self.align_items,
            justify_content: self.justify_content,
            align_content: self.align_content,
            wrap: self.wrap,
            row_gap: self.row_gap.clone(),
            column_gap: self.column_gap.clone(),
            ..Self::default()
        }
    }

    /// Every other field: the box's size, place and flex in its parent.
    pub fn box_part(&self) -> Self {
        Self {
            padding: None,
            border: None,
            align_items: None,
            justify_content: None,
            align_content: None,
            wrap: None,
            row_gap: None,
            column_gap: None,
            ..self.clone()
        }
    }

    /// Writes the set fields into `style`.
    pub fn apply(&self, style: &mut FlexDivStyle) {
        let set = |target: &mut CssValue, value: &Option<CssValue>| {
            if let Some(v) = value {
                *target = v.clone();
            }
        };
        set(&mut style.width, &self.width);
        set(&mut style.height, &self.height);
        set(&mut style.min_width, &self.min_width);
        set(&mut style.min_height, &self.min_height);
        set(&mut style.max_width, &self.max_width);
        set(&mut style.max_height, &self.max_height);
        set(&mut style.flex_basis, &self.basis);
        set(&mut style.gap_row, &self.row_gap);
        set(&mut style.gap_col, &self.column_gap);
        if let Some(grow) = self.grow {
            style.flex_grow = grow;
        }
        if let Some(shrink) = self.shrink {
            style.flex_shrink = shrink;
        }
        if let Some(align) = self.align_items {
            style.align_items = Some(align);
        }
        if let Some(align) = self.align_self {
            style.align_self = Some(align);
        }
        if let Some(justify) = self.justify_content {
            style.justify_content = Some(justify);
        }
        if let Some(align) = self.align_content {
            style.align_content = Some(align);
        }
        if let Some(wrap) = self.wrap {
            style.wrap = wrap;
        }
        if let Some(position) = self.position {
            style.position = position;
        }
        if let Some(ratio) = self.aspect_ratio {
            style.aspect_ratio = Some(ratio);
        }
        if let Some(display) = self.display {
            style.display = display;
        }
        if let Some(direction) = self.direction {
            style.layout_direction = direction;
        }
        if let Some(sides) = &self.margin {
            set(&mut style.margin_top, &sides.top);
            set(&mut style.margin_right, &sides.right);
            set(&mut style.margin_bottom, &sides.bottom);
            set(&mut style.margin_left, &sides.left);
            merge_inline(&mut style.margin_inline, sides);
        }
        if let Some(sides) = &self.padding {
            set(&mut style.padding_top, &sides.top);
            set(&mut style.padding_right, &sides.right);
            set(&mut style.padding_bottom, &sides.bottom);
            set(&mut style.padding_left, &sides.left);
            merge_inline(&mut style.padding_inline, sides);
        }
        if let Some(sides) = &self.inset {
            set(&mut style.inset_top, &sides.top);
            set(&mut style.inset_right, &sides.right);
            set(&mut style.inset_bottom, &sides.bottom);
            set(&mut style.inset_left, &sides.left);
            merge_inline(&mut style.inset_inline, sides);
        }
        if let Some(sides) = &self.border {
            let [top, right, bottom, left] = &mut style.border;
            set(top, &sides.top);
            set(right, &sides.right);
            set(bottom, &sides.bottom);
            set(left, &sides.left);
        }
    }
}

fn merge_inline(target: &mut [Option<CssValue>; 2], sides: &SidesSpec) {
    if sides.start.is_some() {
        target[0] = sides.start.clone();
    }
    if sides.end.is_some() {
        target[1] = sides.end.clone();
    }
}

/// `start`, `center`… for `align_items`.
pub fn align_items_from_name(name: &str) -> Option<AlignItems> {
    Some(match name {
        "start" | "flex_start" => AlignItems::FlexStart,
        "end" | "flex_end" => AlignItems::FlexEnd,
        "center" => AlignItems::Center,
        "stretch" => AlignItems::Stretch,
        "baseline" => AlignItems::Baseline,
        _ => return None,
    })
}

/// `auto`, `start`, `center`… for `align_self`.
pub fn align_self_from_name(name: &str) -> Option<AlignSelf> {
    Some(match name {
        "auto" => AlignSelf::Auto,
        "start" | "flex_start" => AlignSelf::FlexStart,
        "end" | "flex_end" => AlignSelf::FlexEnd,
        "center" => AlignSelf::Center,
        "stretch" => AlignSelf::Stretch,
        "baseline" => AlignSelf::Baseline,
        _ => return None,
    })
}

/// `start`, `space_between`… for `justify_content`.
pub fn justify_from_name(name: &str) -> Option<JustifyContent> {
    Some(match name {
        "start" | "flex_start" => JustifyContent::FlexStart,
        "end" | "flex_end" => JustifyContent::FlexEnd,
        "center" => JustifyContent::Center,
        "space_between" => JustifyContent::SpaceBetween,
        "space_around" => JustifyContent::SpaceAround,
        "space_evenly" => JustifyContent::SpaceEvenly,
        _ => return None,
    })
}

/// `start`, `stretch`, `space_between`… for `align_content`.
pub fn align_content_from_name(name: &str) -> Option<AlignContent> {
    Some(match name {
        "start" | "flex_start" => AlignContent::FlexStart,
        "end" | "flex_end" => AlignContent::FlexEnd,
        "center" => AlignContent::Center,
        "stretch" => AlignContent::Stretch,
        "space_between" => AlignContent::SpaceBetween,
        "space_around" => AlignContent::SpaceAround,
        "space_evenly" => AlignContent::SpaceEvenly,
        _ => return None,
    })
}

/// `nowrap`, `wrap` or `wrap_reverse`.
pub fn wrap_from_name(name: &str) -> Option<FlexWrap> {
    Some(match name {
        "nowrap" => FlexWrap::NoWrap,
        "wrap" => FlexWrap::Wrap,
        "wrap_reverse" => FlexWrap::WrapReverse,
        _ => return None,
    })
}

/// `relative` or `absolute`.
pub fn position_from_name(name: &str) -> Option<LayoutPosition> {
    Some(match name {
        "relative" => LayoutPosition::Relative,
        "absolute" => LayoutPosition::Absolute,
        _ => return None,
    })
}

/// `flex` or `none`.
pub fn display_from_name(name: &str) -> Option<Display> {
    Some(match name {
        "flex" => Display::Flex,
        "none" => Display::None,
        _ => return None,
    })
}

/// `ltr`, `rtl` or `inherit`.
pub fn direction_from_name(name: &str) -> Option<Direction> {
    Some(match name {
        "ltr" => Direction::Ltr,
        "rtl" => Direction::Rtl,
        "inherit" => Direction::Inherit,
        _ => return None,
    })
}
