//! Scroll snapping, after CSS Scroll Snap (`scroll-snap-type`,
//! `scroll-snap-align`).
//!
//! The scroll view decides **where** it may rest ([`SnapSource`]: the
//! offsets of its snap points); the controller decides **when** to snap
//! (after a fling, a touch release, the end of a wheel run, a keyboard
//! line or page, a programmatic [`scroll_to_with`]) and animates there.
//!
//! [`scroll_to_with`]: super::ScrollController::scroll_to_with

use super::ScrollAxis;

/// Axes a [`SnapType`] applies to (CSS `x`, `y`, `both`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SnapAxis {
    /// Horizontal only.
    X,
    /// Vertical only.
    Y,
    /// Both axes.
    Both,
}

impl SnapAxis {
    fn contains(self, axis: ScrollAxis) -> bool {
        matches!(
            (self, axis),
            (Self::Both, _) | (Self::X, ScrollAxis::Horizontal) | (Self::Y, ScrollAxis::Vertical)
        )
    }
}

/// How strictly a scroll view snaps (CSS `mandatory` / `proximity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SnapStrictness {
    /// Always comes to rest on a snap point.
    Mandatory,
    /// Snaps only when the resting place is near a snap point (within
    /// [`SNAP_PROXIMITY_FRACTION`] of the viewport).
    Proximity,
}

/// CSS `scroll-snap-type` of a scroll view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SnapType {
    /// No snapping (the default).
    #[default]
    None,
    /// Always rests on a snap point of these axes.
    Mandatory(SnapAxis),
    /// Rests on a snap point of these axes when one is near.
    Proximity(SnapAxis),
}

impl SnapType {
    /// The strictness on `axis`, or `None` when this type does not snap it.
    pub fn on(self, axis: ScrollAxis) -> Option<SnapStrictness> {
        match self {
            Self::None => None,
            Self::Mandatory(a) => a.contains(axis).then_some(SnapStrictness::Mandatory),
            Self::Proximity(a) => a.contains(axis).then_some(SnapStrictness::Proximity),
        }
    }
}

/// Fraction of the viewport within which [`SnapStrictness::Proximity`]
/// snaps.
pub const SNAP_PROXIMITY_FRACTION: f32 = 0.3;

/// CSS `scroll-snap-align` of a child: which of its edges lines up with
/// the same edge of the viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SnapAlign {
    /// Start edges line up (top, or left in left-to-right text).
    #[default]
    Start,
    /// Centers line up.
    Center,
    /// End edges line up.
    End,
}

impl SnapAlign {
    /// Scroll offset that aligns an item at `start` (content coordinates)
    /// `len` long in a viewport `view` long. Not clamped.
    pub fn offset(self, start: f32, len: f32, view: f32) -> f32 {
        match self {
            Self::Start => start,
            Self::Center => start + (len - view) * 0.5,
            Self::End => start + len - view,
        }
    }
}

/// Where a scroll view may rest on each axis.
pub trait SnapSource {
    /// The snap offsets on `axis` around `offset`: the greatest one at or
    /// before it and the smallest one at or after it. Offsets may lie past
    /// the scroll range (the controller clamps them).
    fn around(&self, axis: ScrollAxis, offset: f32) -> (Option<f32>, Option<f32>);

    /// [`around`](Self::around) in `f64`, which the controller
    /// calls. The default rounds through `around`; a source whose points lie
    /// past 2^24 dp (the rows of a very long virtual list) overrides it to
    /// stay exact.
    fn around_precise(&self, axis: ScrollAxis, offset: f64) -> (Option<f64>, Option<f64>) {
        let (before, after) = self.around(axis, offset as f32);
        (before.map(f64::from), after.map(f64::from))
    }
}

/// A scroll view without snap points.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoSnap;

impl SnapSource for NoSnap {
    fn around(&self, _: ScrollAxis, _: f32) -> (Option<f32>, Option<f32>) {
        (None, None)
    }
}

/// Snap offsets kept as sorted lists, one per axis.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SnapList {
    x: Vec<f32>,
    y: Vec<f32>,
}

impl SnapList {
    /// An empty list.
    pub fn new() -> Self {
        Self::default()
    }
    /// Removes every point (keeps the memory).
    pub fn clear(&mut self) {
        self.x.clear();
        self.y.clear();
    }
    /// Adds a snap offset on `axis` (non-finite values are ignored).
    pub fn push(&mut self, axis: ScrollAxis, offset: f32) {
        if !offset.is_finite() {
            return;
        }
        match axis {
            ScrollAxis::Horizontal => self.x.push(offset),
            ScrollAxis::Vertical => self.y.push(offset),
        }
    }
    /// Sorts and removes duplicates; call after the last [`push`](Self::push).
    pub fn finish(&mut self) {
        for list in [&mut self.x, &mut self.y] {
            list.sort_by(f32::total_cmp);
            list.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        }
    }
    /// No point on either axis.
    pub fn is_empty(&self) -> bool {
        self.x.is_empty() && self.y.is_empty()
    }
    /// The sorted points of `axis`.
    pub fn points(&self, axis: ScrollAxis) -> &[f32] {
        match axis {
            ScrollAxis::Horizontal => &self.x,
            ScrollAxis::Vertical => &self.y,
        }
    }
}

impl SnapSource for SnapList {
    fn around(&self, axis: ScrollAxis, offset: f32) -> (Option<f32>, Option<f32>) {
        let list = self.points(axis);
        let split = list.partition_point(|p| *p < offset);
        let after = list.get(split).copied();
        let before = match after {
            Some(p) if p == offset => Some(p),
            _ => split.checked_sub(1).and_then(|i| list.get(i).copied()),
        };
        (before, after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_answers_the_points_around_an_offset() {
        let mut list = SnapList::new();
        for p in [300.0, 0.0, 100.0, 100.0, f32::NAN] {
            list.push(ScrollAxis::Vertical, p);
        }
        list.finish();
        assert_eq!(list.points(ScrollAxis::Vertical), &[0.0, 100.0, 300.0]);
        let y = ScrollAxis::Vertical;
        assert_eq!(list.around(y, 150.0), (Some(100.0), Some(300.0)));
        assert_eq!(list.around(y, 100.0), (Some(100.0), Some(100.0)));
        assert_eq!(list.around(y, -5.0), (None, Some(0.0)));
        assert_eq!(list.around(y, 500.0), (Some(300.0), None));
        assert_eq!(list.around(ScrollAxis::Horizontal, 0.0), (None, None));
    }

    #[test]
    fn alignment_and_axes() {
        assert_eq!(SnapAlign::Start.offset(200.0, 100.0, 400.0), 200.0);
        assert_eq!(SnapAlign::Center.offset(200.0, 100.0, 400.0), 50.0);
        assert_eq!(SnapAlign::End.offset(200.0, 100.0, 400.0), -100.0);
        let t = SnapType::Mandatory(SnapAxis::Y);
        assert_eq!(t.on(ScrollAxis::Vertical), Some(SnapStrictness::Mandatory));
        assert_eq!(t.on(ScrollAxis::Horizontal), None);
        assert_eq!(SnapType::None.on(ScrollAxis::Vertical), None);
        assert_eq!(
            SnapType::Proximity(SnapAxis::Both).on(ScrollAxis::Horizontal),
            Some(SnapStrictness::Proximity)
        );
    }
}
