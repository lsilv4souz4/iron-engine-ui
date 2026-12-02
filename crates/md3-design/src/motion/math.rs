//! Small numeric helpers for building animations. Every function is total:
//! degenerate ranges and NaN have a defined result.

use super::ease::{seeded_unit, Ease};

/// Blends `a` (at 0) and `b` (at 1); exact at both ends and free to extrapolate.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

/// Where `value` lies between `a` (0) and `b` (1), unclamped. An empty range gives 0.
pub fn inverse_lerp(a: f32, b: f32, value: f32) -> f32 {
    let span = b - a;
    if span == 0.0 || !span.is_finite() {
        0.0
    } else {
        (value - a) / span
    }
}

/// Maps `value` from one range to another, unclamped.
pub fn remap(value: f32, in_start: f32, in_end: f32, out_start: f32, out_end: f32) -> f32 {
    lerp(out_start, out_end, inverse_lerp(in_start, in_end, value))
}

/// Limits `value` to the range between `a` and `b`, in either order. NaN gives the lower bound.
pub fn clamp(value: f32, a: f32, b: f32) -> f32 {
    let (low, high) = if a <= b { (a, b) } else { (b, a) };
    if value.is_nan() {
        low
    } else {
        value.clamp(low, high)
    }
}

/// Nearest multiple of `step`. A step that is not positive leaves `value` as it is.
pub fn snap(value: f32, step: f32) -> f32 {
    if step > 0.0 && step.is_finite() {
        (value / step).round() * step
    } else {
        value
    }
}

/// Nearest item of `list`; the earliest wins a tie. An empty list leaves `value` as it is.
pub fn snap_to_list(value: f32, list: &[f32]) -> f32 {
    list.iter()
        .copied()
        .fold(None, |best: Option<f32>, candidate| match best {
            Some(found) if (value - found).abs() <= (value - candidate).abs() => Some(found),
            _ => Some(candidate),
        })
        .unwrap_or(value)
}

/// Like [`snap_to_list`], but only captures values within `radius` of an item.
pub fn snap_within(value: f32, list: &[f32], radius: f32) -> f32 {
    let nearest = snap_to_list(value, list);
    if (nearest - value).abs() <= radius {
        nearest
    } else {
        value
    }
}

/// The nearest of `points` if it is within `radius` of `value`, measured as a
/// straight line; otherwise `value`. An empty list leaves `value` as it is.
pub fn snap_point_within(value: [f32; 2], points: &[[f32; 2]], radius: f32) -> [f32; 2] {
    let distance = |point: &[f32; 2]| (point[0] - value[0]).hypot(point[1] - value[1]);
    points
        .iter()
        .filter(|point| distance(point) <= radius)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .copied()
        .unwrap_or(value)
}

/// Wraps `value` into `min..max`, so that going past the end re-enters at the start.
pub fn wrap(value: f32, min: f32, max: f32) -> f32 {
    let span = max - min;
    if span <= 0.0 || !span.is_finite() || !value.is_finite() {
        return min;
    }
    let inside = (value - min).rem_euclid(span);
    // rem_euclid may round a tiny negative up to the span itself.
    let inside = if inside >= span { 0.0 } else { inside };
    (min + inside).min(max - span * f32::EPSILON).max(min)
}

/// Bounces `value` back and forth between `min` and `max`.
pub fn ping_pong(value: f32, min: f32, max: f32) -> f32 {
    let span = max - min;
    if span <= 0.0 || !span.is_finite() || !value.is_finite() {
        return min;
    }
    let inside = (value - min).rem_euclid(span * 2.0);
    min + if inside > span {
        span * 2.0 - inside
    } else {
        inside
    }
}

/// `count` values from `start` to `end`, spaced by `ease`. One value gives `start`.
pub fn distribute(start: f32, end: f32, count: usize, ease: &Ease) -> Vec<f32> {
    let last = count.saturating_sub(1).max(1) as f32;
    (0..count)
        .map(|i| lerp(start, end, ease.sample(i as f32 / last)))
        .collect()
}

/// Runs `first`, then `second` on its result. Nest it to chain more.
pub fn pipe<A, B, C>(first: impl Fn(A) -> B, second: impl Fn(B) -> C) -> impl Fn(A) -> C {
    move |value| second(first(value))
}

/// Reproducible random numbers: the same seed gives the same sequence on every platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeededRandom {
    seed: u64,
    next: u64,
}

impl SeededRandom {
    /// Starts the sequence of `seed`.
    pub fn new(seed: u64) -> Self {
        Self { seed, next: 0 }
    }

    /// Next value in `0.0..1.0`.
    pub fn unit(&mut self) -> f32 {
        let value = seeded_unit(self.seed, self.next);
        self.next = self.next.wrapping_add(1);
        value
    }

    /// Next value between `a` and `b`.
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        clamp(lerp(a, b, self.unit()), a, b)
    }

    /// A random item of `items`, or `None` when empty.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        items.get(self.index(items.len()))
    }

    /// Shuffles `items` in place.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.index(i + 1);
            items.swap(i, j);
        }
    }

    fn index(&mut self, len: usize) -> usize {
        ((self.unit() * len as f32) as usize).min(len.saturating_sub(1))
    }
}
