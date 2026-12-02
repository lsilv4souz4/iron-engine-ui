//! Bottom sheets in a mobile shell: how far the partial detent rises and what
//! height to give the scrollable content.
//!
//! The content of a sheet usually lives in its own scroll (which keeps the
//! position), and a scroll needs an explicit height. The height comes from the
//! panel at the current detent (as `Md3BottomSheet` computes it: window minus
//! `expanded_top_inset` when expanded, a fraction of the window when partial) minus
//! the frame, the header and the navigation bar, which stays free so the end
//! of the scroll does not fall under it.

use super::arrange::SHORT_HEIGHT;
use crate::widgets::SheetState;
use md3_design::SheetMetrics;

/// How much space the sheet asks for at the partial detent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SheetSize {
    /// Choosing among many items (media library, long lists).
    Large,
    /// Adjustments with a few controls (volume, speed).
    Medium,
    /// A single field (rename).
    Small,
}

/// Fraction of the window that the partial detent occupies. With a short window (phone
/// on its side, ~400 dp) the portrait fractions would leave only the title in view,
/// so the sheet rises higher.
pub fn partial_fraction(size: SheetSize, window_height: f32) -> f32 {
    let short = window_height < SHORT_HEIGHT;
    match (size, short) {
        (SheetSize::Large, false) => 0.62,
        (SheetSize::Large, true) => 0.9,
        (SheetSize::Medium, false) => 0.46,
        (SheetSize::Medium, true) => 0.8,
        (SheetSize::Small, false) => 0.4,
        (SheetSize::Small, true) => 0.6,
    }
}

/// What the sheet takes from its own height before the content, in dp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetChrome {
    /// Drag handle and panel margins.
    pub chrome: f32,
    /// Header (title and close).
    pub header: f32,
    /// Smallest content height, so it never vanishes.
    pub min_body: f32,
}

impl Default for SheetChrome {
    fn default() -> Self {
        Self {
            chrome: 56.0,
            header: 56.0,
            min_body: 120.0,
        }
    }
}

/// Height (dp) of the scrollable content of a sheet of size `size` in a window
/// of `window_height` dp, at detent `state`. `bottom_inset` is the navigation
/// bar (dp). Closed or with only the handle, it counts as partial: it is the height
/// the content will have when opened.
pub fn body_height(
    size: SheetSize,
    window_height: f32,
    state: SheetState,
    bottom_inset: f32,
    metrics: &SheetMetrics,
    chrome: SheetChrome,
) -> f32 {
    let h = window_height.max(200.0);
    let panel = match state {
        SheetState::Expanded => h - metrics.expanded_top_inset,
        _ => h * partial_fraction(size, h),
    };
    (panel - chrome.chrome - chrome.header - bottom_inset.max(0.0)).max(chrome.min_body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> SheetMetrics {
        md3_design::DesignConfig::default().components.sheet
    }

    #[test]
    fn short_windows_raise_the_partial_detent() {
        for size in [SheetSize::Large, SheetSize::Medium, SheetSize::Small] {
            assert!(partial_fraction(size, 411.0) > partial_fraction(size, 914.0));
        }
        assert!(
            partial_fraction(SheetSize::Large, 914.0) > partial_fraction(SheetSize::Small, 914.0)
        );
    }

    #[test]
    fn body_leaves_the_navigation_bar_free_and_keeps_a_minimum() {
        let m = metrics();
        let chrome = SheetChrome::default();
        let state = SheetState::Partial;
        let without = body_height(SheetSize::Medium, 914.0, state, 0.0, &m, chrome);
        let with = body_height(SheetSize::Medium, 914.0, state, 24.0, &m, chrome);
        assert!((without - with - 24.0).abs() < 1e-3);
        // 914 × 0,46 − 56 − 56 = 308,44 dp.
        assert!((without - 308.44).abs() < 1e-2);
        let expanded = body_height(
            SheetSize::Medium,
            914.0,
            SheetState::Expanded,
            0.0,
            &m,
            chrome,
        );
        assert!((expanded - (914.0 - m.expanded_top_inset - 112.0)).abs() < 1e-3);
        assert_eq!(
            body_height(SheetSize::Small, 200.0, state, 80.0, &m, chrome),
            chrome.min_body
        );
    }
}
