//! The physics of scrolling past an edge and of momentum.
//!
//! * **Rubber band** ([`rubber_band`]): the stretch shown for a drag of
//!   `x` dp past the edge of a viewport `d` dp long is
//!   `(1 - 1 / (x * c / d + 1)) * d` with `c` = [`RUBBER_BAND_COEFFICIENT`]
//!   (0.55, the constant of iOS `UIScrollView`). Resistance grows with the
//!   distance: the first dp follow the finger at about half speed and the
//!   stretch never reaches the viewport length.
//! * **Spring back**: a critically damped [`md3_design::motion::SpringSolver`]
//!   ([`OVERSCROLL_STIFFNESS`], no oscillation) pulls the stretch back to 0.
//! * **Momentum** ([`FLING_FRICTION`]): exponential friction of iOS's normal
//!   deceleration rate (0.998 per ms), so a flick glides like it does there.

use md3_design::motion::SpringSolver;

/// Rubber-band constant of iOS `UIScrollView`.
pub const RUBBER_BAND_COEFFICIENT: f32 = 0.55;
/// Stiffness of the spring that brings an overscroll back to the edge
/// (critically damped: about 0.35 s for the visible part).
pub const OVERSCROLL_STIFFNESS: f32 = 180.0;
/// Silence after the last wheel event (a mouse or a trackpad without
/// gesture phases) that counts as the end of the gesture: the stretch is
/// released and scroll snapping runs.
pub const WHEEL_IDLE_SECONDS: f32 = 0.12;
/// Friction per second of a fling: iOS's normal deceleration rate,
/// `-1000 * ln(0.998)`.
pub const FLING_FRICTION: f32 = 2.0;
/// Release speed (dp/s) below which lifting the finger does not fling.
pub const FLING_MIN_VELOCITY: f32 = 50.0;
/// Highest fling speed accepted (dp/s).
pub const FLING_MAX_VELOCITY: f32 = 8000.0;
/// Speed (dp/s) below which a fling stops.
pub const FLING_STOP_VELOCITY: f32 = 10.0;
/// Edge bounce of a key or page jump that asked for more than was left:
/// initial spring speed per dp asked past the edge (1/s).
pub const KEY_BOUNCE_GAIN: f32 = 4.0;
/// Largest edge-bounce speed of a key or page jump (dp/s): about 25 dp of
/// stretch at the peak.
pub const KEY_BOUNCE_MAX_VELOCITY: f32 = 900.0;
/// Distance and speed (dp, dp/s) below which a scroll spring is at rest.
pub const SCROLL_REST_DP: f32 = 0.1;

/// Stretch shown for a drag of `distance` dp past the edge of a viewport
/// `dimension` dp long (see the module). Never negative, always below
/// `dimension`.
pub fn rubber_band(distance: f32, dimension: f32) -> f32 {
    let d = f64::from(dimension.max(1.0));
    let x = f64::from(if distance.is_finite() {
        distance.max(0.0)
    } else {
        0.0
    });
    let c = f64::from(RUBBER_BAND_COEFFICIENT);
    ((1.0 - 1.0 / (x * c / d + 1.0)) * d) as f32
}

/// Drag distance that shows `stretch` (inverse of [`rubber_band`]).
pub fn rubber_band_inverse(stretch: f32, dimension: f32) -> f32 {
    let d = f64::from(dimension.max(1.0));
    let b = f64::from(if stretch.is_finite() { stretch } else { 0.0 }).clamp(0.0, d * 0.999);
    let c = f64::from(RUBBER_BAND_COEFFICIENT);
    (d * b / (c * (d - b))) as f32
}

/// The spring that brings a stretch at `position` (moving at `velocity`)
/// back to 0.
pub(super) fn overscroll_spring(position: f32, velocity: f32) -> SpringSolver {
    SpringSolver {
        position,
        target: 0.0,
        velocity,
        stiffness: OVERSCROLL_STIFFNESS,
        damping_ratio: 1.0,
        mass: 1.0,
        rest_threshold: SCROLL_REST_DP,
    }
}

/// Finite value clamped to `-max..=max` (0 when not finite).
pub(super) fn clamp_speed(v: f32, max: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-max, max)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rubber_band_resists_more_the_further_it_goes() {
        let d = 400.0;
        let first = rubber_band(40.0, d);
        let second = rubber_band(80.0, d) - first;
        assert!(first > 0.0 && first < 40.0, "{first}");
        assert!(
            second < first,
            "each dp further costs more: {second} < {first}"
        );
        assert!(rubber_band(1.0e6, d) < d, "never as long as the viewport");
        assert_eq!(rubber_band(-5.0, d), 0.0);
        assert_eq!(rubber_band(f32::NAN, d), 0.0);
        // iOS: (1 - 1 / (40 * 0.55 / 400 + 1)) * 400 = 20.85 dp.
        assert!((first - 20.85).abs() < 0.01, "{first}");
    }

    #[test]
    fn the_inverse_recovers_the_drag() {
        for x in [0.0, 1.0, 37.5, 200.0, 1000.0] {
            let back = rubber_band_inverse(rubber_band(x, 300.0), 300.0);
            assert!((back - x).abs() < 0.05 * x.max(1.0), "{x} -> {back}");
        }
    }

    #[test]
    fn the_spring_back_settles_without_crossing_the_edge() {
        let mut spring = overscroll_spring(60.0, 0.0);
        let mut frames = 0;
        while spring.step(1.0 / 60.0) {
            assert!(spring.position >= -SCROLL_REST_DP, "{}", spring.position);
            frames += 1;
            assert!(frames < 120, "settles within two seconds");
        }
        assert_eq!(spring.position, 0.0);
    }
}
