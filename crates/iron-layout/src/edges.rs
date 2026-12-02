//! Edge values (margin, padding, border, insets) set by physical side,
//! by logical side or by collection, resolved like Yoga.

use crate::style::Direction;

/// An edge a value can be set on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Edge {
    /// Physical left.
    Left,
    /// Physical top.
    Top,
    /// Physical right.
    Right,
    /// Physical bottom.
    Bottom,
    /// Logical start of the inline axis: left in LTR, right in RTL.
    Start,
    /// Logical end of the inline axis: right in LTR, left in RTL.
    End,
    /// Left and right.
    Horizontal,
    /// Top and bottom.
    Vertical,
    /// All four sides.
    All,
}

/// A physical side, the result of resolving an [`Edge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhysicalEdge {
    /// Left side.
    Left,
    /// Top side.
    Top,
    /// Right side.
    Right,
    /// Bottom side.
    Bottom,
}

const SLOTS: usize = 9;

fn slot(edge: Edge) -> usize {
    match edge {
        Edge::Left => 0,
        Edge::Top => 1,
        Edge::Right => 2,
        Edge::Bottom => 3,
        Edge::Start => 4,
        Edge::End => 5,
        Edge::Horizontal => 6,
        Edge::Vertical => 7,
        Edge::All => 8,
    }
}

/// Values set per [`Edge`]. Unset edges hold `T::default()`, which for
/// [`crate::Length`] is `Undefined` and for `Option<f32>` is `None`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edges<T> {
    values: [T; SLOTS],
}

impl<T: Copy + Default> Default for Edges<T> {
    fn default() -> Self {
        Self {
            values: [T::default(); SLOTS],
        }
    }
}

/// A value that can be "not set" on an edge.
pub trait EdgeValue: Copy + Default + PartialEq {
    /// `true` when the value was set.
    fn is_set(&self) -> bool;
}

impl EdgeValue for crate::Length {
    fn is_set(&self) -> bool {
        !matches!(self, Self::Undefined)
    }
}

impl EdgeValue for Option<f32> {
    fn is_set(&self) -> bool {
        self.is_some()
    }
}

impl<T: EdgeValue> Edges<T> {
    /// The value of every edge, in the order of [`Edge`]: for hashing.
    pub(crate) fn slots(&self) -> &[T; SLOTS] {
        &self.values
    }

    /// Edges with every value unset.
    pub fn new() -> Self {
        Self::default()
    }

    /// Edges with [`Edge::All`] set to `value`.
    pub fn all(value: T) -> Self {
        let mut edges = Self::default();
        edges.set(Edge::All, value);
        edges
    }

    /// Sets the value of one edge.
    pub fn set(&mut self, edge: Edge, value: T) {
        if let Some(v) = self.values.get_mut(slot(edge)) {
            *v = value;
        }
    }

    /// Builder form of [`Self::set`].
    pub fn with(mut self, edge: Edge, value: T) -> Self {
        self.set(edge, value);
        self
    }

    /// The value stored for `edge` itself (no resolution).
    pub fn get(&self, edge: Edge) -> T {
        self.values.get(slot(edge)).copied().unwrap_or_default()
    }

    /// The value that applies to a physical side for a text direction. The
    /// order is Yoga's: start/end, then the physical side, then
    /// horizontal/vertical, then all. `Direction::Inherit` resolves as LTR;
    /// the algorithm resolves inheritance before calling this.
    pub fn resolve(&self, side: PhysicalEdge, direction: Direction) -> T {
        let rtl = matches!(direction, Direction::Rtl);
        let (logical, physical, collection) = match side {
            PhysicalEdge::Left => (
                Some(if rtl { Edge::End } else { Edge::Start }),
                Edge::Left,
                Edge::Horizontal,
            ),
            PhysicalEdge::Right => (
                Some(if rtl { Edge::Start } else { Edge::End }),
                Edge::Right,
                Edge::Horizontal,
            ),
            PhysicalEdge::Top => (None, Edge::Top, Edge::Vertical),
            PhysicalEdge::Bottom => (None, Edge::Bottom, Edge::Vertical),
        };
        logical
            .into_iter()
            .chain([physical, collection, Edge::All])
            .map(|edge| self.get(edge))
            .find(EdgeValue::is_set)
            .unwrap_or_default()
    }
}
