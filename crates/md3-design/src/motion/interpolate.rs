//! Values that can be blended, the one requirement for animating a type.

use crate::color::{Argb, Oklch};
use crate::tokens::CornerRadius4;

/// A value that can be blended with another of its kind.
///
/// `t` is usually within `0.0..=1.0`, but overshooting curves pass values
/// outside it: numeric types extrapolate, colors stop at their ends.
pub trait Interpolate: Clone {
    /// The blend of `self` (at 0) and `to` (at 1).
    fn interpolate(&self, to: &Self, t: f32) -> Self;
}

impl Interpolate for f32 {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        super::math::lerp(*self, *to, t)
    }
}

impl Interpolate for f64 {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        let t = f64::from(t);
        self * (1.0 - t) + to * t
    }
}

impl<T: Interpolate, const N: usize> Interpolate for [T; N] {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        let mut ends = to.iter();
        self.each_ref().map(|start| match ends.next() {
            Some(end) => start.interpolate(end, t),
            None => start.clone(),
        })
    }
}

impl<A: Interpolate, B: Interpolate> Interpolate for (A, B) {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        (self.0.interpolate(&to.0, t), self.1.interpolate(&to.1, t))
    }
}

impl<T: Interpolate> Interpolate for Vec<T> {
    /// Blends item by item; items without a partner stay as they are.
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        let mut ends = to.iter();
        self.iter()
            .map(|start| match ends.next() {
                Some(end) => start.interpolate(end, t),
                None => start.clone(),
            })
            .collect()
    }
}

impl Interpolate for Oklch {
    /// Takes the short way around the hue circle.
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        Oklch::interpolate(*self, *to, f64::from(t))
    }
}

impl Interpolate for Argb {
    /// Perceptual blend in OKLCH; alpha blends on its own. The ends are exact.
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        if t <= 0.0 || t.is_nan() {
            return *self;
        }
        if t >= 1.0 {
            return *to;
        }
        let alpha = super::math::lerp(f32::from(self.a()), f32::from(to.a()), t).round() as u8;
        Oklch::from_argb(*self)
            .interpolate(Oklch::from_argb(*to), f64::from(t))
            .to_argb(alpha)
            .unwrap_or(*self)
    }
}

impl Interpolate for CornerRadius4 {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        CornerRadius4::interpolate(*self, *to, t)
    }
}
