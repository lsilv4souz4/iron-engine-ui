//! The widest a component gets, as one type every component shares.

use super::flexbox::FlexDivStyle;
use super::values::CssValue;

/// The widest a component gets, in dp, or no limit at all.
///
/// Every component with a width limit keeps one of these and takes it in
/// `with_max_width(impl Into<MaxWidth>)`, so the same three spellings work
/// everywhere:
///
/// ```
/// use iron_engine_core::css::MaxWidth;
/// assert_eq!(MaxWidth::from(640.0).get(), Some(640.0));
/// assert_eq!(MaxWidth::from(Some(640.0)).get(), Some(640.0));
/// assert_eq!(MaxWidth::from(None).get(), None);
/// assert_eq!(MaxWidth::NONE.get(), None);
/// // Not a positive number: no limit.
/// assert_eq!(MaxWidth::from(f32::NAN).get(), None);
/// assert_eq!(MaxWidth::from(0.0).get(), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MaxWidth(Option<f32>);

impl MaxWidth {
    /// No limit: the component takes the room it is given.
    pub const NONE: Self = Self(None);

    /// A limit of `dp`, for a component's default. `dp` must be a positive
    /// number; a value from outside goes through [`From`], which checks it.
    pub const fn dp(dp: f32) -> Self {
        Self(Some(dp))
    }

    /// The limit in dp; `None` without one.
    pub const fn get(self) -> Option<f32> {
        self.0
    }

    /// `width` held to the limit.
    pub fn limit(self, width: f32) -> f32 {
        match self.0 {
            Some(max) => width.min(max),
            None => width,
        }
    }

    /// The limit, or `fallback` without one (for example the room on screen).
    pub fn or(self, fallback: f32) -> f32 {
        self.0.unwrap_or(fallback)
    }

    /// The limit as a style value; `Auto` without one.
    pub fn css(self) -> CssValue {
        match self.0 {
            Some(max) => CssValue::Dp(max),
            None => CssValue::Auto,
        }
    }

    /// Writes the limit to a style; without one the style keeps no maximum.
    pub fn apply(self, style: &mut FlexDivStyle) {
        style.max_width = self.css();
    }

    /// The limit as bits, for a layout key.
    pub fn key(self) -> Option<u32> {
        self.0.map(f32::to_bits)
    }
}

impl From<f32> for MaxWidth {
    fn from(dp: f32) -> Self {
        Self(Some(dp).filter(|w| w.is_finite() && *w > 0.0))
    }
}

impl From<Option<f32>> for MaxWidth {
    fn from(dp: Option<f32>) -> Self {
        dp.map_or(Self::NONE, Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_or_and_key() {
        let max = MaxWidth::dp(320.0);
        assert_eq!(max.limit(900.0), 320.0);
        assert_eq!(max.limit(200.0), 200.0);
        assert_eq!(MaxWidth::NONE.limit(900.0), 900.0);
        assert_eq!(max.or(900.0), 320.0);
        assert_eq!(MaxWidth::NONE.or(900.0), 900.0);
        assert_ne!(max.key(), MaxWidth::dp(321.0).key());
        assert_eq!(MaxWidth::NONE.key(), None);
        assert_eq!(MaxWidth::from(f32::INFINITY), MaxWidth::NONE);
        assert_eq!(MaxWidth::from(-4.0), MaxWidth::NONE);
    }

    #[test]
    fn apply_writes_or_clears_the_style() {
        let mut style = FlexDivStyle::col();
        MaxWidth::dp(480.0).apply(&mut style);
        assert_eq!(style.max_width, CssValue::Dp(480.0));
        MaxWidth::NONE.apply(&mut style);
        assert_eq!(style.max_width, CssValue::Auto);
    }
}
