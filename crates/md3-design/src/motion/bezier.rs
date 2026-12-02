//! Official Material Design 3 cubic Bezier curves with Newton-Raphson solving

#[derive(Debug, Clone, Copy, PartialEq)]
/// Cubic Bézier curve defined by two control points.
pub struct CubicBezier {
    /// X coordinate of the first control point.
    pub x1: f32,
    /// Y coordinate of the first control point.
    pub y1: f32,
    /// X coordinate of the second control point.
    pub x2: f32,
    /// Y coordinate of the second control point.
    pub y2: f32,
}

impl CubicBezier {
    /// Creates a curve with the given control points.
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    // The official MD3 curves
    /// MD3 emphasized curve.
    pub const fn emphasized() -> Self {
        Self::new(0.2, 0.0, 0.0, 1.0)
    }

    /// Emphasized deceleration curve.
    pub const fn emphasized_decelerate() -> Self {
        Self::new(0.05, 0.7, 0.1, 1.0)
    }

    /// Emphasized acceleration curve.
    pub const fn emphasized_accelerate() -> Self {
        Self::new(0.3, 0.0, 0.8, 0.15)
    }

    /// MD3 standard curve.
    pub const fn standard() -> Self {
        Self::new(0.2, 0.0, 0.0, 1.0)
    }

    /// Standard deceleration curve (`EasingStandardDecelerate`).
    ///
    /// (0, 0, 0, 1), the Material 3 token. It was (0, 0, 0.2, 1),
    /// the Material 2 curve the token table now calls legacy.
    pub const fn standard_decelerate() -> Self {
        Self::new(0.0, 0.0, 0.0, 1.0)
    }

    /// Standard acceleration curve.
    pub const fn standard_accelerate() -> Self {
        Self::new(0.3, 0.0, 1.0, 1.0)
    }

    /// Evaluates the Y value for a given X (time 0.0 to 1.0)
    ///
    /// The ends are exact: 0 at `x <= 0` and 1 at `x >= 1`. A control point
    /// that is not a number reads as 0, and an infinite `y` too, so the
    /// result is always finite.
    pub fn evaluate(&self, x: f32) -> f32 {
        // NaN reads as 0 (clamping NaN would give NaN back).
        if x.is_nan() || x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        Controls::of(self).solve(x)
    }
}

/// The control points of one evaluation, already made safe.
#[derive(Clone, Copy)]
struct Controls {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
}

impl Controls {
    /// X control points clamped to [0, 1], as in CSS `cubic-bezier`, so that
    /// x(t) is monotonic and the search for t has a unique solution; Y
    /// control points that are not finite read as 0, so they cannot reach
    /// the result.
    fn of(curve: &CubicBezier) -> Self {
        let x = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        let y = |v: f32| if v.is_finite() { v } else { 0.0 };
        Self {
            x1: x(curve.x1),
            y1: y(curve.y1),
            x2: x(curve.x2),
            y2: y(curve.y2),
        }
    }

    /// Y at `x`, for `x` strictly inside 0..1.
    fn solve(&self, x: f32) -> f32 {
        const EPSILON: f32 = 1e-6;
        let mut t = x;

        // Newton-Raphson for the parameter t with x(t) = x
        for _ in 0..8 {
            let err = self.sample_curve_x(t) - x;
            if err.abs() < EPSILON {
                return self.sample_curve_y(t);
            }
            let dx = self.sample_derivative_x(t);
            if dx.abs() < 1e-6 {
                break;
            }
            t = (t - err / dx).clamp(0.0, 1.0);
        }

        // Newton did not converge (derivative near zero, as with x1 = x2 = 0):
        // bisection, which always converges because x(t) is monotonic in [0, 1].
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        t = x;
        for _ in 0..32 {
            let err = self.sample_curve_x(t) - x;
            if err.abs() < EPSILON {
                break;
            }
            if err < 0.0 {
                lo = t;
            } else {
                hi = t;
            }
            t = 0.5 * (lo + hi);
        }
        self.sample_curve_y(t)
    }

    fn sample_curve_x(&self, t: f32) -> f32 {
        let inv_t = 1.0 - t;
        3.0 * inv_t * inv_t * t * self.x1 + 3.0 * inv_t * t * t * self.x2 + t * t * t
    }

    fn sample_curve_y(&self, t: f32) -> f32 {
        let inv_t = 1.0 - t;
        3.0 * inv_t * inv_t * t * self.y1 + 3.0 * inv_t * t * t * self.y2 + t * t * t
    }

    fn sample_derivative_x(&self, t: f32) -> f32 {
        let inv_t = 1.0 - t;
        3.0 * inv_t * inv_t * self.x1
            + 6.0 * inv_t * t * (self.x2 - self.x1)
            + 3.0 * t * t * (1.0 - self.x2)
    }
}

#[cfg(test)]
mod precision_tests {
    use super::*;

    /// Curve with zero derivative at t = 0 (x1 = x2 = 0): Newton stopped
    /// early and got y wrong by up to 0.22 near x = 0.
    #[test]
    fn flat_start_curve_is_accurate() {
        let c = CubicBezier::new(0.0, 1.0, 0.0, 1.0);
        let x = 0.0005f32;
        // x(t) = t^3 => t = cbrt(x); y(t) = 3(1-t)t + t^3 (y1 = y2 = 1).
        let t = x.cbrt();
        let expected = 3.0 * (1.0 - t) * t + t * t * t;
        assert!((c.evaluate(x) - expected).abs() < 1e-3, "{}", c.evaluate(x));
    }

    #[test]
    fn nan_and_out_of_range_are_total() {
        let c = CubicBezier::new(1.5, 0.0, -0.5, 1.0);
        for x in [f32::NAN, -1.0, 0.0, 0.3, 1.0, 2.0] {
            assert!(c.evaluate(x).is_finite());
        }
        assert_eq!(CubicBezier::standard().evaluate(f32::NAN), 0.0);
    }
}
