//! System areas at the root of the page.
//!
//! With the window edge to edge (Android 15, `targetSdk` 35) the interface
//! draws under the status bar, the gesture bar and the camera cutout. The
//! root reserves these bands as inner margin; height calculations (a
//! scrollable area that fills the screen, for example) use the size that is left over.
//!
//! The bands arrive in dp: convert the system ones with
//! [`SafeAreaInsets::to_logical`].

use iron_engine_core::core::widget::FlexContainer;
use iron_engine_core::css::values::CssValue;
use iron_platform::SafeAreaInsets;

/// Adds `insets` (in dp) to the root's own inner margin.
///
/// `applied` holds the bands this function added last time: start it at
/// `SafeAreaInsets::default()`, keep it next to the root, and pass the same
/// one on every call. The bands of the last call come off before the new ones
/// go on, so bands that go away (`SafeAreaInsets::default()`) leave the
/// root's own margin, and a root with a 16 dp margin under a 24 dp status bar
/// gets 40 dp. If the app rewrites the root's margin, it resets `applied`.
///
/// Before, zero bands returned early (the old bands stayed after the
/// system bars went away) and other bands replaced the root's own margin.
///
/// ```
/// use iron_components::mobile_layout::apply_safe_area;
/// use iron_engine_core::core::widget::FlexContainer;
/// use iron_engine_core::css::values::CssValue;
/// use iron_platform::SafeAreaInsets;
///
/// let mut root = FlexContainer::col();
/// let mut applied = SafeAreaInsets::default();
/// let bars = SafeAreaInsets { top: 24.0, right: 0.0, bottom: 48.0, left: 0.0 };
/// apply_safe_area(&mut root, &mut applied, bars);
/// assert_eq!(root.style.padding_top, CssValue::Dp(24.0));
/// apply_safe_area(&mut root, &mut applied, SafeAreaInsets::default());
/// assert_eq!(root.style.padding_top, CssValue::Dp(0.0));
/// ```
pub fn apply_safe_area(
    root: &mut FlexContainer,
    applied: &mut SafeAreaInsets,
    insets: SafeAreaInsets,
) {
    let style = &mut root.style;
    for (side, old, new) in [
        (&mut style.padding_top, applied.top, insets.top),
        (&mut style.padding_right, applied.right, insets.right),
        (&mut style.padding_bottom, applied.bottom, insets.bottom),
        (&mut style.padding_left, applied.left, insets.left),
    ] {
        let own = std::mem::replace(side, CssValue::Auto);
        *side = shift(own, old, new);
    }
    *applied = insets;
}

/// `value` with the band `old` taken off and `new` put on.
fn shift(value: CssValue, old: f32, new: f32) -> CssValue {
    let band = |base: CssValue| {
        if new == 0.0 {
            base
        } else {
            CssValue::sum(base, CssValue::Dp(new))
        }
    };
    match value {
        value if old == new => value,
        // The layout resolves `px` and `dp` alike (the default padding is
        // `Px(0.0)`).
        CssValue::Dp(v) | CssValue::Px(v) => CssValue::Dp(v - old + new),
        other if old == 0.0 => band(other),
        // What the last call wrote: the root's own margin plus the old band.
        CssValue::Add(items) if items.last() == Some(&CssValue::Dp(old)) => {
            let [base, _] = *items;
            band(base)
        }
        other => band(CssValue::difference(other, CssValue::Dp(old))),
    }
}

/// Width and height (dp) left over in a window of `window` dp after the
/// system bands; never negative.
pub fn visible_size(window: (f32, f32), insets: SafeAreaInsets) -> (f32, f32) {
    (
        (window.0 - insets.left - insets.right).max(0.0),
        (window.1 - insets.top - insets.bottom).max(0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::css::flexbox::FlexDivStyle;

    fn bars() -> SafeAreaInsets {
        SafeAreaInsets {
            top: 24.0,
            right: 0.0,
            bottom: 48.0,
            left: 0.0,
        }
    }

    #[test]
    fn root_reserves_each_side_and_untouched_without_insets() {
        let mut root = FlexContainer::col();
        let own_left = root.style.padding_left.clone();
        let mut applied = SafeAreaInsets::default();
        apply_safe_area(&mut root, &mut applied, bars());
        assert_eq!(root.style.padding_top, CssValue::Dp(24.0));
        assert_eq!(root.style.padding_bottom, CssValue::Dp(48.0));
        // No band on the left: the root's own margin stays.
        assert_eq!(root.style.padding_left, own_left);
        assert_eq!(applied, bars());

        let mut plain = FlexContainer::col();
        let before = plain.style.padding_top.clone();
        apply_safe_area(
            &mut plain,
            &mut SafeAreaInsets::default(),
            SafeAreaInsets::default(),
        );
        assert_eq!(plain.style.padding_top, before);
    }

    /// When the system bars go away the padding goes back to 0
    /// (before, it kept 24 and 48 dp).
    #[test]
    fn bars_that_go_away_leave_no_padding() {
        let mut root = FlexContainer::col();
        let mut applied = SafeAreaInsets::default();
        apply_safe_area(&mut root, &mut applied, bars());
        apply_safe_area(&mut root, &mut applied, SafeAreaInsets::default());
        assert_eq!(root.style.padding_top, CssValue::Dp(0.0));
        assert_eq!(root.style.padding_bottom, CssValue::Dp(0.0));
    }

    /// The bands add to the root's own padding and come off again,
    /// also over a padding in another unit (before, they replaced it).
    #[test]
    fn bands_add_to_the_root_padding_and_come_off_again() {
        let mut root = FlexContainer::new(FlexDivStyle::col().with_padding_all(16.0));
        root.style.padding_left = CssValue::Rem(1.0);
        let mut applied = SafeAreaInsets::default();
        apply_safe_area(&mut root, &mut applied, bars());
        assert_eq!(root.style.padding_top, CssValue::Dp(40.0));
        assert_eq!(root.style.padding_bottom, CssValue::Dp(64.0));
        assert_eq!(root.style.padding_right, CssValue::Dp(16.0));
        assert_eq!(root.style.padding_left, CssValue::Rem(1.0));
        let cutout = SafeAreaInsets {
            left: 32.0,
            ..bars()
        };
        apply_safe_area(&mut root, &mut applied, cutout);
        assert_eq!(
            root.style.padding_left,
            CssValue::sum(CssValue::Rem(1.0), CssValue::Dp(32.0))
        );
        // Rotated: the cutout moves, and the left side gets its own back.
        let rotated = SafeAreaInsets {
            left: 0.0,
            right: 32.0,
            ..bars()
        };
        apply_safe_area(&mut root, &mut applied, rotated);
        assert_eq!(root.style.padding_left, CssValue::Rem(1.0));
        assert_eq!(root.style.padding_right, CssValue::Dp(48.0));
        apply_safe_area(&mut root, &mut applied, SafeAreaInsets::default());
        assert_eq!(root.style.padding_top, CssValue::Dp(16.0));
        assert_eq!(root.style.padding_right, CssValue::Dp(16.0));
        assert_eq!(root.style.padding_left, CssValue::Rem(1.0));
    }

    #[test]
    fn visible_size_subtracts_the_bars_and_never_goes_negative() {
        assert_eq!(visible_size((411.0, 914.0), bars()), (411.0, 842.0));
        assert_eq!(visible_size((10.0, 50.0), bars()), (10.0, 0.0));
    }
}
