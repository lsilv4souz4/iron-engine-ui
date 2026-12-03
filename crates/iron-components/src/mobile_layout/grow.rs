//! Growing by weights in a flex container, whatever the content.
//!
//! `flex_grow` alone divides only the space that is *left over* after the
//! natural size of each child: a preview with a large image would end up bigger than the
//! weight asks for. Zeroing the basis (and the minimum) makes the weight count for real. In a
//! column, the basis is the height; in a row, the width, and the height stretches to that
//! of the row (zeroing the height there made the child vanish).

use iron_engine_core::core::widget::FlexContainer;
use iron_engine_core::css::values::CssValue;

/// Division of free space by weights.
pub trait Grow: Sized {
    /// Inside a column: divides the free height in proportion to `weight`.
    fn grow_along(self, weight: f32) -> Self;
    /// Inside a row: divides the free width in proportion to `weight` and
    /// lets the height stretch to that of the row.
    fn grow_across(self, weight: f32) -> Self;
}

impl Grow for FlexContainer {
    fn grow_along(mut self, weight: f32) -> Self {
        self.style.flex_grow = weight;
        self.style.height = CssValue::Dp(0.0);
        self.style.min_height = CssValue::Dp(0.0);
        self.style.min_width = CssValue::Dp(0.0);
        self
    }

    fn grow_across(mut self, weight: f32) -> Self {
        self.style.flex_grow = weight;
        self.style.width = CssValue::Dp(0.0);
        self.style.min_width = CssValue::Dp(0.0);
        self.style.min_height = CssValue::Dp(0.0);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn along_zeroes_the_height_basis_and_across_the_width_basis() {
        let along = FlexContainer::col().grow_along(5.0);
        assert_eq!(along.style.flex_grow, 5.0);
        assert_eq!(along.style.height, CssValue::Dp(0.0));
        assert_eq!(along.style.min_height, CssValue::Dp(0.0));

        let across = FlexContainer::col().grow_across(2.0);
        assert_eq!(across.style.flex_grow, 2.0);
        assert_eq!(across.style.width, CssValue::Dp(0.0));
        assert_eq!(across.style.min_width, CssValue::Dp(0.0));
        // The height is not touched: it stretches to the row's.
        assert_eq!(across.style.height, FlexContainer::col().style.height);
    }
}
