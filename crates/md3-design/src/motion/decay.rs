//! Decay animation (fling): continues with the gesture's velocity on release
//! and slows down through exponential friction until it stops.
//!
//! Same model as Compose `exponentialDecay` and Flutter
//! `FrictionSimulation`: `v(t) = v0 * e^(-k t)` and
//! `x(t) = x0 + v0 / k * (1 - e^(-k t))`, with `k` the friction per second.
//! The form is analytic: [`DecaySolver::step`] gives the same result at any
//! frame rate, and the predicted final value ([`DecaySolver::target`]) is
//! known the moment the finger lifts (useful for snapping in lists and
//! carousels).

/// Default friction per second, equal to Compose (`4.2 * frictionMultiplier`
/// with multiplier 1).
pub const DEFAULT_FRICTION: f32 = 4.2;

/// Velocity (animated unit per second) below which the fling stops,
/// equal to Compose's default `absVelocityThreshold` (0.1).
pub const DEFAULT_DECAY_VELOCITY_THRESHOLD: f32 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq)]
/// Fling with exponential friction: position, velocity, stop time and predicted
/// final value, in analytic form.
pub struct DecaySolver {
    /// Current position.
    pub position: f32,
    /// Current velocity (unit per second).
    pub velocity: f32,
    /// Friction per second (`k`); larger stops sooner.
    pub friction: f32,
    /// Absolute velocity below which the fling stops.
    pub velocity_threshold: f32,
}

impl DecaySolver {
    /// Starts a fling at `position` with `velocity` (per second), with the
    /// default friction and threshold. Non-finite values become 0.
    pub fn new(position: f32, velocity: f32) -> Self {
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        Self {
            position: finite(position),
            velocity: finite(velocity),
            friction: DEFAULT_FRICTION,
            velocity_threshold: DEFAULT_DECAY_VELOCITY_THRESHOLD,
        }
    }

    /// Sets the friction per second; non-finite or non-positive values are
    /// ignored.
    pub fn with_friction(mut self, friction: f32) -> Self {
        if friction.is_finite() && friction > 0.0 {
            self.friction = friction;
        }
        self
    }

    /// Sets the friction from Flutter's `FrictionSimulation` `drag`: the fraction
    /// of velocity left after 1 s (`v(t) = v0 * drag^t`, `k = -ln(drag)`).
    /// Values outside (0, 1) are ignored.
    pub fn with_drag(self, drag: f32) -> Self {
        if drag > 0.0 && drag < 1.0 {
            self.with_friction(-drag.ln())
        } else {
            self
        }
    }

    /// Sets the stop threshold (for example 1 for positions in px/s).
    /// Non-finite or non-positive values are ignored.
    pub fn with_velocity_threshold(mut self, threshold: f32) -> Self {
        if threshold.is_finite() && threshold > 0.0 {
            self.velocity_threshold = threshold;
        }
        self
    }

    fn valid(&self) -> bool {
        self.position.is_finite()
            && self.velocity.is_finite()
            && self.friction.is_finite()
            && self.friction > 0.0
            && self.velocity_threshold.is_finite()
            && self.velocity_threshold > 0.0
    }

    /// Velocity `t` seconds after the current state (without stopping at the threshold).
    pub fn velocity_at(&self, t: f32) -> f32 {
        if !self.valid() {
            return 0.0;
        }
        if !t.is_finite() || t <= 0.0 {
            return self.velocity;
        }
        (f64::from(self.velocity) * (-f64::from(self.friction) * f64::from(t)).exp()) as f32
    }

    /// Position `t` seconds after the current state (without stopping at the threshold).
    pub fn position_at(&self, t: f32) -> f32 {
        if !self.position.is_finite() {
            return 0.0;
        }
        if !self.valid() || !t.is_finite() || t <= 0.0 {
            return self.position;
        }
        let k = f64::from(self.friction);
        let travel = f64::from(self.velocity) / k * -(-k * f64::from(t)).exp_m1();
        (f64::from(self.position) + travel) as f32
    }

    /// Time, in seconds, until the velocity drops to the threshold
    /// (`ln(|v0| / threshold) / k`); 0 if already below it.
    pub fn duration(&self) -> f32 {
        let speed = self.velocity.abs();
        if !self.valid() || speed <= self.velocity_threshold {
            return 0.0;
        }
        ((f64::from(speed) / f64::from(self.velocity_threshold)).ln() / f64::from(self.friction))
            as f32
    }

    /// Position where the fling stops (at time [`duration`](Self::duration)).
    pub fn target(&self) -> f32 {
        self.position_at(self.duration())
    }

    /// Resting position without a threshold (`x0 + v0 / k`), the mathematical limit.
    pub fn asymptotic_target(&self) -> f32 {
        if !self.valid() {
            return self.position_at(0.0);
        }
        (f64::from(self.position) + f64::from(self.velocity) / f64::from(self.friction)) as f32
    }

    /// Advances `dt` seconds. Returns `false` when it has stopped (velocity zeroed,
    /// without requesting another frame).
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.valid() {
            self.position = self.position_at(0.0);
            self.velocity = 0.0;
            return false;
        }
        let remaining = self.duration();
        if remaining <= 0.0 {
            self.velocity = 0.0;
            return false;
        }
        if !dt.is_finite() || dt <= 0.0 {
            return true;
        }
        if dt >= remaining {
            self.position = self.position_at(remaining);
            self.velocity = 0.0;
            return false;
        }
        let (x, v) = (self.position_at(dt), self.velocity_at(dt));
        self.position = x;
        self.velocity = v;
        if v.abs() <= self.velocity_threshold {
            self.velocity = 0.0;
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32, tol: f32) {
        assert!((a - b).abs() <= tol, "{a} != {b} (tol {tol})");
    }

    #[test]
    fn analytic_values() {
        let d = DecaySolver::new(10.0, 1000.0);
        let k = DEFAULT_FRICTION;
        close(d.velocity_at(0.5), 1000.0 * (-k * 0.5).exp(), 1e-3);
        close(
            d.position_at(0.5),
            10.0 + 1000.0 / k * (1.0 - (-k * 0.5).exp()),
            1e-3,
        );
        close(d.asymptotic_target(), 10.0 + 1000.0 / k, 1e-3);
        let t = (1000.0f32 / 0.1).ln() / k;
        close(d.duration(), t, 1e-5);
        close(d.velocity_at(d.duration()), 0.1, 1e-4);
        // Stops at 0.1 / k from the asymptote.
        close(d.target(), d.asymptotic_target() - 0.1 / k, 1e-3);
    }

    #[test]
    fn stepping_matches_prediction_at_any_frame_rate() {
        for hz in [30.0f32, 60.0, 144.0] {
            let mut d = DecaySolver::new(0.0, -2500.0).with_velocity_threshold(1.0);
            let target = d.target();
            let mut frames = 0;
            while d.step(1.0 / hz) {
                frames += 1;
                assert!(frames < 100_000);
            }
            close(d.position, target, 0.05);
            assert_eq!(d.velocity, 0.0);
        }
    }

    #[test]
    fn flutter_drag_equivalence() {
        let d = DecaySolver::new(0.0, 100.0).with_drag(0.135);
        close(d.velocity_at(1.0), 13.5, 1e-3);
        close(d.velocity_at(2.0), 100.0 * 0.135 * 0.135, 1e-3);
    }

    #[test]
    fn rest_and_invalid_input_do_no_work() {
        let mut d = DecaySolver::new(5.0, 0.05);
        assert_eq!(d.duration(), 0.0);
        assert!(!d.step(1.0 / 60.0));
        assert_eq!(d.target(), 5.0);
        let mut bad = DecaySolver::new(f32::NAN, f32::INFINITY);
        assert!(!bad.step(0.016));
        assert_eq!(bad.position, 0.0);
        let mut zero_friction = DecaySolver::new(1.0, 10.0);
        zero_friction.friction = 0.0;
        assert!(!zero_friction.step(0.016));
    }
}
