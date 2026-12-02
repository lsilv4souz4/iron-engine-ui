//! Delays that spread a group of animations in time and space.

use super::ease::Ease;
use super::math::SeededRandom;
use super::playhead::seconds;

/// Where a [`Stagger`] starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StaggerFrom {
    /// From the first item.
    #[default]
    Start,
    /// From the last item.
    End,
    /// From the middle outwards.
    Center,
    /// From both ends inwards.
    Edges,
    /// In a shuffled order, reproducible from the seed.
    Random(u64),
    /// Outwards from one item.
    Index(usize),
}

/// The direction a grid [`Stagger`] measures along; by default, straight-line distance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaggerAxis {
    /// Only the column counts.
    X,
    /// Only the row counts.
    Y,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Spread {
    Each(f64),
    Amount(f64),
}

/// How to spread the start of a group of animations.
///
/// The delay of an item is its distance from the origin divided by the longest
/// distance in the group, times the spread. With [`Stagger::amount`] the spread
/// is that total. With [`Stagger::each`] it is `each` times the number of steps
/// across the group: items minus one on a line, the longer side of a grid, or
/// the columns or rows along an axis.
///
/// ```
/// use md3_design::motion::Stagger;
///
/// assert_eq!(Stagger::amount(1.0).delays(3), vec![0.0, 0.5, 1.0]);
/// ```
#[derive(Debug, Clone)]
pub struct Stagger {
    spread: Spread,
    from: StaggerFrom,
    columns: Option<usize>,
    axis: Option<StaggerAxis>,
    ease: Option<Ease>,
}

impl Stagger {
    /// `seconds_each` per step between neighbors.
    pub fn each(seconds_each: f32) -> Self {
        Self::new(Spread::Each(seconds(seconds_each)))
    }

    /// `total` seconds spread over the whole group.
    pub fn amount(total: f32) -> Self {
        Self::new(Spread::Amount(seconds(total)))
    }

    fn new(spread: Spread) -> Self {
        Self {
            spread,
            from: StaggerFrom::Start,
            columns: None,
            axis: None,
            ease: None,
        }
    }

    /// Where the wave starts.
    #[must_use]
    pub fn with_from(mut self, from: StaggerFrom) -> Self {
        self.from = from;
        self
    }

    /// Lays the items out in a grid with this many columns, row after row.
    #[must_use]
    pub fn with_grid(mut self, columns: usize) -> Self {
        self.columns = (columns > 0).then_some(columns);
        self
    }

    /// Measures along one direction of the grid.
    #[must_use]
    pub fn with_axis(mut self, axis: StaggerAxis) -> Self {
        self.axis = Some(axis);
        self
    }

    /// Reshapes how the delays are spread between the first and last item.
    #[must_use]
    pub fn with_ease(mut self, ease: Ease) -> Self {
        self.ease = Some(ease);
        self
    }

    /// The delays for items placed by a layout: the columns are read from the
    /// measured top-left corners (how many sit on the first row), so the grid
    /// follows the real wrapping. Items are given in reading order.
    pub fn delays_for_layout(&self, positions: &[[f32; 2]]) -> Vec<f32> {
        let columns = positions.first().map_or(0, |first| {
            positions
                .iter()
                .take_while(|p| (p[1] - first[1]).abs() < 0.5)
                .count()
        });
        self.clone().with_grid(columns).delays(positions.len())
    }

    /// The delay of each of `count` items, in seconds.
    pub fn delays(&self, count: usize) -> Vec<f32> {
        if count == 0 {
            return Vec::new();
        }
        let items = count as f64;
        let wrap = self.columns.map(|c| c as f64);
        let per_row = wrap.unwrap_or(f64::INFINITY);
        let (origin_x, origin_y) = self.origin(items, wrap);

        let mut distances: Vec<f32> = (0..count)
            .map(|index| {
                let index = index as f64;
                let (x, y) = match wrap {
                    Some(columns) => (
                        index.rem_euclid(columns) - origin_x,
                        origin_y - (index / columns).floor(),
                    ),
                    None => (index - origin_x, origin_y),
                };
                (match self.axis {
                    None => x.hypot(y),
                    Some(StaggerAxis::X) => x.abs(),
                    Some(StaggerAxis::Y) => y.abs(),
                }) as f32
            })
            .collect();
        if let StaggerFrom::Random(seed) = self.from {
            SeededRandom::new(seed).shuffle(&mut distances);
        }

        let min = distances.iter().copied().fold(f32::INFINITY, f32::min);
        let max = distances.iter().copied().fold(0.0f32, f32::max);
        let range = max - min;
        let inward = self.from == StaggerFrom::Edges;
        let spread = match self.spread {
            Spread::Amount(total) => total,
            Spread::Each(each) => {
                each * if per_row > items {
                    items - 1.0
                } else {
                    match self.axis {
                        None => per_row.max(items / per_row),
                        Some(StaggerAxis::Y) => items / per_row,
                        Some(StaggerAxis::X) => per_row,
                    }
                }
            }
        } as f32;

        distances
            .into_iter()
            .map(|distance| {
                // Equal distances leave nothing to spread: every item is the
                // one that starts first, which counted inwards is the far
                // end of the range (a lone item from the edges waited the
                // whole spread before).
                let share = if range > 0.0 {
                    (distance - min) / range
                } else if inward {
                    1.0
                } else {
                    0.0
                };
                match (&self.ease, inward) {
                    (None, false) => share * spread,
                    (None, true) => (1.0 - share) * spread,
                    (Some(ease), false) => ease.sample(share) * spread,
                    // Mirrored, so the curve still reads from the first items to start.
                    (Some(ease), true) => ease.sample(1.0 - share) * spread,
                }
            })
            .collect()
    }

    /// The point distances are measured from, in columns and rows.
    fn origin(&self, items: f64, wrap: Option<f64>) -> (f64, f64) {
        if let StaggerFrom::Index(index) = self.from {
            let index = index as f64;
            return match wrap {
                Some(columns) => (index.rem_euclid(columns), (index / columns).floor()),
                None => (index, 0.0),
            };
        }
        let ratio = match self.from {
            StaggerFrom::End => 1.0,
            StaggerFrom::Center | StaggerFrom::Edges => 0.5,
            _ => 0.0,
        };
        match wrap {
            Some(columns) => (
                columns.min(items) * ratio - 0.5,
                items * ratio / columns - 0.5,
            ),
            None => (items * ratio - 0.5, 0.0),
        }
    }
}
