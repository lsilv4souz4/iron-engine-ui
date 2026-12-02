//! The arithmetic of dragging: when a press becomes a drag, how fast it was
//! going when released, and where a throw comes to rest.

use super::decay::{DecaySolver, DEFAULT_FRICTION};
use super::math::{snap, snap_point_within};

/// Which way a drag can go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DragAxis {
    /// Horizontal only.
    X,
    /// Vertical only.
    Y,
    /// Both at once.
    #[default]
    Free,
    /// Whichever one the drag starts along, until it ends.
    Locked,
}

/// What a movement means for a press that has not become a drag yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragGateState {
    /// Too small to tell.
    Pending,
    /// A drag.
    Dragging,
    /// A movement along the other axis: leave it to someone else.
    Rejected,
}

/// Decides when a press turns into a drag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragGate {
    axis: DragAxis,
    slop: f32,
    dominant: bool,
}

impl DragGate {
    /// A drag once the movement along `axis` passes `slop`, whatever happens
    /// on the other axis.
    pub const fn along(axis: DragAxis, slop: f32) -> Self {
        Self {
            axis,
            slop,
            dominant: false,
        }
    }

    /// A drag once the movement along `axis` passes `slop` and is the larger
    /// one; rejected if the other axis gets there first, as in a pager inside
    /// a vertical list.
    pub const fn dominant(axis: DragAxis, slop: f32) -> Self {
        Self {
            axis,
            slop,
            dominant: true,
        }
    }

    /// What a movement of (`dx`, `dy`) since the press means.
    pub fn classify(&self, dx: f32, dy: f32) -> DragGateState {
        let (along, across) = match self.axis {
            DragAxis::X => (dx.abs(), dy.abs()),
            DragAxis::Y => (dy.abs(), dx.abs()),
            DragAxis::Free | DragAxis::Locked => {
                return if dx.hypot(dy) > self.slop {
                    DragGateState::Dragging
                } else {
                    DragGateState::Pending
                };
            }
        };
        if self.dominant {
            if across > self.slop && across > along {
                return DragGateState::Rejected;
            }
            if along > self.slop && along > across {
                return DragGateState::Dragging;
            }
            return DragGateState::Pending;
        }
        if along > self.slop {
            DragGateState::Dragging
        } else {
            DragGateState::Pending
        }
    }
}

/// Speed of a drag along one axis, on the clock of the widget's ticks, so it
/// does not depend on how often events arrive.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VelocityTracker {
    clock: f32,
    last_time: f32,
    pending: f32,
    value: f32,
}

impl VelocityTracker {
    /// Seconds a pointer may rest before lifting and still count as a fling.
    const RELEASE_WINDOW: f32 = 0.08;

    /// Advances the clock by `dt` seconds.
    pub fn advance(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 {
            self.clock += dt;
        }
    }

    /// A change of position; several in one frame add up until the clock moves.
    pub fn sample(&mut self, delta: f32) {
        self.pending += delta;
        let dt = self.clock - self.last_time;
        if dt > 1e-4 {
            let speed = self.pending / dt;
            // Light smoothing against one jittery event.
            self.value = if self.value == 0.0 {
                speed
            } else {
                0.6 * speed + 0.4 * self.value
            };
            self.pending = 0.0;
            self.last_time = self.clock;
        }
    }

    /// The latest speed, per second.
    pub fn value(&self) -> f32 {
        self.value
    }

    /// The speed at release: a pointer that stopped before lifting does not fling.
    pub fn at_release(&self) -> f32 {
        if self.clock - self.last_time > Self::RELEASE_WINDOW {
            0.0
        } else {
            self.value
        }
    }
}

/// The box a throw has to stay in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InertiaBounds {
    min: [f32; 2],
    max: [f32; 2],
}

impl InertiaBounds {
    /// From the smallest to the largest position. Swapped ends are put in order.
    pub fn new(min: [f32; 2], max: [f32; 2]) -> Self {
        Self {
            min: [min[0].min(max[0]), min[1].min(max[1])],
            max: [min[0].max(max[0]), min[1].max(max[1])],
        }
    }

    /// `point`, moved to the nearest place inside.
    pub fn clamp(&self, point: [f32; 2]) -> [f32; 2] {
        [
            point[0].clamp(self.min[0], self.max[0]),
            point[1].clamp(self.min[1], self.max[1]),
        ]
    }

    fn contains(&self, point: [f32; 2]) -> bool {
        self.clamp(point) == point
    }
}

/// Where a throw may come to rest.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum InertiaSnap {
    /// Anywhere.
    #[default]
    None,
    /// On multiples of these steps. A step of 0 leaves that axis free.
    Grid([f32; 2]),
    /// On one of these points.
    Points {
        /// The candidates.
        points: Vec<[f32; 2]>,
        /// Only points this close to the natural rest capture it. `None`: any.
        radius: Option<f32>,
    },
}

const VELOCITY_THRESHOLD: f32 = 1.0;
const ARRIVED: f32 = 0.25;

/// A thrown position that slows down by exponential friction and comes to rest
/// inside its bounds and on its snap.
///
/// The landing is known the moment it starts. Each axis then decays toward it,
/// with the friction adjusted just enough to arrive exactly there.
///
/// ```
/// use md3_design::motion::{Inertia, InertiaSnap};
///
/// let mut throw = Inertia::new([0.0, 0.0], [700.0, 0.0])
///     .with_snap(InertiaSnap::Grid([100.0, 100.0]));
/// let landing = throw.landing();
/// while throw.step(1.0 / 60.0) {}
/// assert_eq!(throw.position(), landing);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Inertia {
    origin: [f32; 2],
    velocity: [f32; 2],
    friction: f32,
    bounds: Option<InertiaBounds>,
    snap: InertiaSnap,
    landing: [f32; 2],
    axes: [DecaySolver; 2],
    moving: [bool; 2],
}

impl Inertia {
    /// Starts at `position` with `velocity`, per second. Non-finite values become 0.
    pub fn new(position: [f32; 2], velocity: [f32; 2]) -> Self {
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        let origin = position.map(finite);
        let velocity = velocity.map(finite);
        let mut inertia = Self {
            origin,
            velocity,
            friction: DEFAULT_FRICTION,
            bounds: None,
            snap: InertiaSnap::None,
            landing: origin,
            axes: [DecaySolver::new(0.0, 0.0); 2],
            moving: [false; 2],
        };
        inertia.aim();
        inertia
    }

    /// Friction per second; larger stops sooner (builder).
    #[must_use]
    pub fn with_friction(mut self, friction: f32) -> Self {
        if friction.is_finite() && friction > 0.0 {
            self.friction = friction;
            self.aim();
        }
        self
    }

    /// The box to stay in (builder).
    #[must_use]
    pub fn with_bounds(mut self, bounds: InertiaBounds) -> Self {
        self.bounds = Some(bounds);
        self.aim();
        self
    }

    /// Where it may rest (builder).
    #[must_use]
    pub fn with_snap(mut self, snap: InertiaSnap) -> Self {
        self.snap = snap;
        self.aim();
        self
    }

    fn natural_rest(&self, axis: usize) -> f32 {
        let (Some(position), Some(velocity)) = (self.origin.get(axis), self.velocity.get(axis))
        else {
            return 0.0;
        };
        DecaySolver::new(*position, *velocity)
            .with_friction(self.friction)
            .with_velocity_threshold(VELOCITY_THRESHOLD)
            .target()
    }

    fn resolve_landing(&self) -> [f32; 2] {
        let mut rest = [self.natural_rest(0), self.natural_rest(1)];
        if let Some(bounds) = &self.bounds {
            rest = bounds.clamp(rest);
        }
        let snapped = match &self.snap {
            InertiaSnap::None => rest,
            InertiaSnap::Grid([x, y]) => [snap(rest[0], *x), snap(rest[1], *y)],
            InertiaSnap::Points { points, radius } => {
                let allowed: Vec<[f32; 2]> = points
                    .iter()
                    .copied()
                    .filter(|point| self.bounds.is_none_or(|bounds| bounds.contains(*point)))
                    .collect();
                snap_point_within(rest, &allowed, radius.unwrap_or(f32::INFINITY))
            }
        };
        match &self.bounds {
            Some(bounds) => bounds.clamp(snapped),
            None => snapped,
        }
    }

    /// Prepares each axis to decay toward the landing.
    fn aim(&mut self) {
        self.landing = self.resolve_landing();
        for ((((solver, moving), origin), velocity), landing) in self
            .axes
            .iter_mut()
            .zip(&mut self.moving)
            .zip(self.origin)
            .zip(self.velocity)
            .zip(self.landing)
        {
            let distance = landing - origin;
            if distance.abs() < 1e-3 {
                *solver = DecaySolver::new(origin, 0.0);
                *moving = false;
                continue;
            }
            // The asymptote of a decay is `x0 + v0 / k`: picking `k` so that it
            // is the landing makes the throw arrive there, whichever way it
            // was going. The range keeps a slow throw from crawling.
            let wanted = (velocity / distance).abs();
            let friction = wanted.clamp(self.friction * 0.5, self.friction * 4.0);
            *solver = DecaySolver::new(origin, distance * friction)
                .with_friction(friction)
                .with_velocity_threshold(VELOCITY_THRESHOLD);
            *moving = true;
        }
    }

    /// Where it will come to rest.
    pub fn landing(&self) -> [f32; 2] {
        self.landing
    }

    /// Where it is now.
    pub fn position(&self) -> [f32; 2] {
        [self.axes[0].position, self.axes[1].position]
    }

    /// Advances `dt` seconds; `false` once it has come to rest, exactly on the landing.
    pub fn step(&mut self, dt: f32) -> bool {
        for ((solver, moving), landing) in
            self.axes.iter_mut().zip(&mut self.moving).zip(self.landing)
        {
            if !*moving {
                continue;
            }
            let running = solver.step(dt);
            if !running || (solver.position - landing).abs() < ARRIVED {
                solver.position = landing;
                solver.velocity = 0.0;
                *moving = false;
            }
        }
        self.moving.iter().any(|moving| *moving)
    }

    /// Where a fling released at `position` with `velocity` stops on its own.
    /// In `f64` for positions that count pages in a long collection.
    pub fn rest(position: f64, velocity: f32) -> f64 {
        position + f64::from(DecaySolver::new(0.0, velocity).target())
    }

    /// Which of `heights`, sorted from lowest to highest, a release settles
    /// on. Faster than `fling_speed`, it goes on to the next one in its
    /// direction; otherwise to the nearest, the later one winning a tie.
    pub fn pick_detent(
        heights: &[f32],
        current: f32,
        velocity: f32,
        fling_speed: f32,
    ) -> Option<usize> {
        if velocity.abs() > fling_speed {
            let next = if velocity > 0.0 {
                heights
                    .iter()
                    .enumerate()
                    .filter(|(_, height)| **height > current + 0.5)
                    .min_by(|a, b| a.1.total_cmp(b.1))
            } else {
                heights
                    .iter()
                    .enumerate()
                    .filter(|(_, height)| **height < current - 0.5)
                    .max_by(|a, b| a.1.total_cmp(b.1))
            };
            if let Some((index, _)) = next {
                return Some(index);
            }
        }
        let mut best = None;
        let mut best_distance = f32::MAX;
        for (index, height) in heights.iter().enumerate() {
            let distance = (height - current).abs();
            if distance <= best_distance {
                best_distance = distance;
                best = Some(index);
            }
        }
        best
    }
}
