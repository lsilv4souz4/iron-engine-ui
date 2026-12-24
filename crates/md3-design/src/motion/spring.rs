//! Analytical Solver for Spring Differential Equations (Spring Physics)
//!
//! Solves the differential equation m*x'' + c*x' + k*(x - target) = 0 analytically,
//! guaranteeing exact continuity of position and velocity across any interruption.

#[derive(Debug, Clone, Copy, PartialEq)]
/// Spring presets: spatial (position) and effects (color and opacity).
pub enum SpringPreset {
    /// Fast spring for position, such as a switch toggle.
    FastSpatial, // Switch thumb, icon snap, tooltip pop
    /// Default spring for position, such as a navigation indicator.
    DefaultSpatial, // Navigation indicator, tab slide, segmented button
    /// Slow spring for position, such as bottom sheets and modals.
    SlowSpatial, // BottomSheet drag snap, modal open, page transitions
    /// Fast spring for effects, such as a state layer.
    FastEffects, // StateLayer opacity, icon color change
    /// Default spring for effects, such as an elevation transition.
    DefaultEffects, // Card elevation color transition, scrim fade
    /// Slow spring for effects, such as a theme transition.
    SlowEffects, // Global theme transition
}

/// Material 3 motion schemes. Standard is calm and functional;
/// Expressive (Material 3 Expressive) overshoots on spatial motion. Effects
/// springs (color, opacity) are identical in both and never overshoot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MotionScheme {
    #[default]
    /// Standard scheme: smooth, no overshoot.
    Standard,
    /// Expressive scheme: overshoot in spatial motion.
    Expressive,
}

impl SpringPreset {
    /// Every preset: the three spatial ones, then the three effects ones.
    pub const ALL: [Self; 6] = [
        Self::FastSpatial,
        Self::DefaultSpatial,
        Self::SlowSpatial,
        Self::FastEffects,
        Self::DefaultEffects,
        Self::SlowEffects,
    ];

    /// Stiffness (k) and damping ratio (zeta) of the Standard scheme.
    pub fn params(self) -> (f32, f32) {
        self.params_for(MotionScheme::Standard)
    }

    /// Stiffness and damping ratio of this token in `scheme`, matching the
    /// spring specs of Compose Material 3 `MotionScheme.standard()` and
    /// `MotionScheme.expressive()`.
    pub fn params_for(self, scheme: MotionScheme) -> (f32, f32) {
        match (scheme, self) {
            (MotionScheme::Standard, Self::FastSpatial) => (1400.0, 0.90),
            (MotionScheme::Standard, Self::DefaultSpatial) => (700.0, 0.90),
            (MotionScheme::Standard, Self::SlowSpatial) => (300.0, 0.90),
            (MotionScheme::Expressive, Self::FastSpatial) => (800.0, 0.60),
            (MotionScheme::Expressive, Self::DefaultSpatial) => (380.0, 0.80),
            (MotionScheme::Expressive, Self::SlowSpatial) => (200.0, 0.80),
            (_, Self::FastEffects) => (3800.0, 1.00),
            (_, Self::DefaultEffects) => (1600.0, 1.00),
            (_, Self::SlowEffects) => (800.0, 1.00),
        }
    }
}

/// Default distance below which a spring is at rest, in the animated unit:
/// the spring stops once it is this close to its target and what is left of
/// its motion would not carry it further than this either (see
/// [`SpringSolver::rest_threshold`]). Fine enough for normalized 0..1
/// progress; for values in dp prefer [`SpringSolver::with_rest_threshold`]
/// with about 0.1 dp.
pub const DEFAULT_REST_THRESHOLD: f32 = 0.001;

/// Smallest damping ratio accepted by [`SpringSolver::step`]. An undamped
/// spring (zeta = 0) never comes to rest and would redraw forever.
pub const MIN_DAMPING_RATIO: f32 = 0.05;

/// What one step of `dt` does to a spring of given parameters: the closed
/// form is linear in the state, `x' = xx x + xv v` and `v' = vx x + vv v`
/// (`x` is the offset from the target). `decay` is the factor the slowest
/// part of the motion loses in the step.
#[derive(Clone, Copy)]
struct Transition {
    key: [u32; 4],
    xx: f64,
    xv: f64,
    vx: f64,
    vv: f64,
    decay: f64,
}

const TRANSITION_SLOTS: usize = 16;

iron_thread_store::thread_store! {
    /// The transitions used last, by a hash of their parameters. The springs
    /// of one frame share a handful of presets and one frame length, so the
    /// exponential and the sine are computed once per preset and frame
    /// length rather than once per spring.
    static TRANSITIONS: [std::cell::Cell<Transition>; TRANSITION_SLOTS] =
        const { [const { std::cell::Cell::new(Transition::NONE) }; TRANSITION_SLOTS] };
}

impl Transition {
    /// No parameters have this key: a frame length of NaN is never stepped.
    const NONE: Self = Self {
        key: [0, 0, 0, 0x7FC0_0001],
        xx: 1.0,
        xv: 0.0,
        vx: 0.0,
        vv: 1.0,
        decay: 1.0,
    };

    /// For valid parameters: positive stiffness, mass and `dt`.
    fn of(stiffness: f32, damping_ratio: f32, mass: f32, dt: f32) -> Self {
        let key = [
            stiffness.to_bits(),
            damping_ratio.to_bits(),
            mass.to_bits(),
            dt.to_bits(),
        ];
        let [a, b, c, d] = key;
        let hash = (a ^ b.rotate_left(7) ^ c.rotate_left(13) ^ d.rotate_left(19))
            .wrapping_mul(0x9E37_79B9);
        let slot = (hash >> 28) as usize;
        TRANSITIONS.with(|slots| {
            let Some(cell) = slots.get(slot) else {
                return Self::compute(key, stiffness, damping_ratio, mass, dt);
            };
            let cached = cell.get();
            if cached.key == key {
                return cached;
            }
            let fresh = Self::compute(key, stiffness, damping_ratio, mass, dt);
            cell.set(fresh);
            fresh
        })
    }

    fn compute(key: [u32; 4], stiffness: f32, damping_ratio: f32, mass: f32, dt: f32) -> Self {
        let dt = f64::from(dt);
        let omega_0 = (f64::from(stiffness) / f64::from(mass)).sqrt();
        let zeta = f64::from(damping_ratio.max(MIN_DAMPING_RATIO));
        if (zeta - 1.0).abs() < 1e-4 {
            // Critically damped: x = (x0 + (v0 + w x0) t) e^(-w t).
            let decay = (-omega_0 * dt).exp();
            Self {
                key,
                xx: (1.0 + omega_0 * dt) * decay,
                xv: dt * decay,
                vx: -omega_0 * omega_0 * dt * decay,
                vv: (1.0 - omega_0 * dt) * decay,
                decay,
            }
        } else if zeta < 1.0 {
            // Underdamped (allows a slight overshoot):
            // x = e^(-zeta w t) (x0 cos(wd t) + (v0 + zeta w x0) / wd sin(wd t)).
            let omega_d = omega_0 * (1.0 - zeta * zeta).sqrt();
            let decay = (-zeta * omega_0 * dt).exp();
            let (sin, cos) = (omega_d * dt).sin_cos();
            let swing = decay * sin / omega_d;
            let lean = zeta * omega_0 * swing;
            Self {
                key,
                xx: decay * cos + lean,
                xv: swing,
                vx: -omega_0 * omega_0 * swing,
                vv: decay * cos - lean,
                decay,
            }
        } else {
            // Overdamped: x = c1 e^(r1 t) + c2 e^(r2 t). The slow root in the
            // stable form r1 = -w / (zeta + sqrt(zeta^2 - 1)), r1 r2 = w^2,
            // instead of -zeta w + wd (a difference of near-equal values).
            let s = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega_0 / (zeta + s);
            let r2 = -omega_0 * (zeta + s);
            let (e1, e2) = ((r1 * dt).exp(), (r2 * dt).exp());
            let per_span = 1.0 / (r2 - r1);
            Self {
                key,
                xx: (r2 * e1 - r1 * e2) * per_span,
                xv: (e2 - e1) * per_span,
                vx: r1 * r2 * (e1 - e2) * per_span,
                vv: (r2 * e2 - r1 * e1) * per_span,
                decay: e1,
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
/// Analytical spring solver, with position, target and velocity.
pub struct SpringSolver {
    /// Current position.
    pub position: f32,
    /// Target position.
    pub target: f32,
    /// The current velocity.
    pub velocity: f32,
    /// Stiffness (k).
    pub stiffness: f32,
    /// Damping ratio (zeta).
    pub damping_ratio: f32,
    /// Mass (m).
    pub mass: f32,
    /// Distance below which the spring settles; see
    /// [`DEFAULT_REST_THRESHOLD`]. It is compared to the swing left in the
    /// spring, `sqrt(x^2 + (v / omega_0)^2)`: the offset from the target
    /// together with the distance the current speed can still carry it. A
    /// speed in units per second is never compared to a distance, so a
    /// spring that is visually on its target asks for no more frames.
    pub rest_threshold: f32,
}

impl SpringSolver {
    /// Creates a spring at rest at the initial position, with the preset's parameters.
    pub fn new(initial_position: f32, preset: SpringPreset) -> Self {
        let initial_position = if initial_position.is_finite() {
            initial_position
        } else {
            0.0
        };
        let (k, zeta) = preset.params();
        Self {
            position: initial_position,
            target: initial_position,
            velocity: 0.0,
            stiffness: k,
            damping_ratio: zeta,
            mass: 1.0,
            rest_threshold: DEFAULT_REST_THRESHOLD,
        }
    }

    /// Creates a spring at rest at the initial position with an explicit
    /// stiffness and damping ratio, such as the ones a theme resolves for a
    /// preset. Values that are not valid keep the ones of
    /// [`SpringPreset::DefaultSpatial`].
    pub fn with_params(initial_position: f32, stiffness: f32, damping_ratio: f32) -> Self {
        let mut solver = Self::new(initial_position, SpringPreset::DefaultSpatial);
        solver.set_params(stiffness, damping_ratio);
        solver
    }

    /// Changes the stiffness and the damping ratio, keeping position, target
    /// and velocity: a spring in flight continues from where it is with the
    /// new parameters. `true` when a value changed. A stiffness that is not
    /// finite and positive, or a damping ratio that is not finite and at
    /// least zero, is ignored.
    pub fn set_params(&mut self, stiffness: f32, damping_ratio: f32) -> bool {
        if !(stiffness.is_finite() && stiffness > 0.0)
            || !(damping_ratio.is_finite() && damping_ratio >= 0.0)
            || (self.stiffness == stiffness && self.damping_ratio == damping_ratio)
        {
            return false;
        }
        self.stiffness = stiffness;
        self.damping_ratio = damping_ratio;
        true
    }

    /// Sets the settle threshold in the animated unit (for example 0.1 for
    /// positions in dp). Non-finite or non-positive values are ignored.
    pub fn with_rest_threshold(mut self, threshold: f32) -> Self {
        if threshold.is_finite() && threshold > 0.0 {
            self.rest_threshold = threshold;
        }
        self
    }

    /// Time in seconds, from the current state, until the swing left in the
    /// spring is within [`rest_threshold`](Self::rest_threshold)
    /// — the instant [`step`](Self::step) settles, up to one frame
    /// (like `CASpringAnimation.settlingDuration`). Computed from the
    /// closed-form solution with 1 ms resolution, without stepping `self`;
    /// 0 when already at rest or the parameters are invalid. Capped at 600 s.
    pub fn settling_duration(&self) -> f32 {
        const RESOLUTION: f64 = 0.001;
        const CAP: f64 = 600.0;
        let th = f64::from(self.rest_threshold);
        let x0 = f64::from(self.position - self.target);
        let v0 = f64::from(self.velocity);
        if ![x0, v0, th]
            .iter()
            .chain(
                [self.stiffness, self.damping_ratio, self.mass]
                    .map(f64::from)
                    .iter(),
            )
            .all(|v| v.is_finite())
            || self.mass <= 0.0
            || self.stiffness <= 0.0
            || self.damping_ratio < 0.0
            || th <= 0.0
            || self.at_rest()
        {
            return 0.0;
        }
        let omega_0 = (f64::from(self.stiffness) / f64::from(self.mass)).sqrt();
        let zeta = f64::from(self.damping_ratio.max(MIN_DAMPING_RATIO));
        // Exact offset from the target and speed at time t.
        let at = |t: f64| -> (f64, f64) {
            if (zeta - 1.0).abs() < 1e-4 {
                let e = (-omega_0 * t).exp();
                let c2 = v0 + omega_0 * x0;
                ((x0 + c2 * t) * e, (v0 - omega_0 * c2 * t) * e)
            } else if zeta < 1.0 {
                let wd = omega_0 * (1.0 - zeta * zeta).sqrt();
                let e = (-zeta * omega_0 * t).exp();
                let c2 = (v0 + zeta * omega_0 * x0) / wd;
                let (s, c) = (wd * t).sin_cos();
                let x = e * (x0 * c + c2 * s);
                (x, -zeta * omega_0 * x + e * (-x0 * wd * s + c2 * wd * c))
            } else {
                let s = (zeta * zeta - 1.0).sqrt();
                let r1 = -omega_0 / (zeta + s);
                let r2 = -omega_0 * (zeta + s);
                let c2 = (v0 - r1 * x0) / (r2 - r1);
                let c1 = x0 - c2;
                let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
                (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
            }
        };
        // `step` snaps to the target the first time the swing left is inside
        // the threshold, so that instant is when it settles.
        let (rest, inverse_omega_squared) = (th * th, 1.0 / (omega_0 * omega_0));
        let mut i: u32 = 1;
        loop {
            let t = f64::from(i) * RESOLUTION;
            if t >= CAP {
                return CAP as f32;
            }
            let (x, v) = at(t);
            if x * x + v * v * inverse_omega_squared < rest {
                return t as f32;
            }
            i += 1;
        }
    }

    /// Square of the swing left in the spring: its offset from the target
    /// and the distance its speed is worth, `v / omega_0`, together. The
    /// offset never grows past this again (but for the slight excess a
    /// critically damped spring moving away can add), so below the threshold
    /// nothing visible is left.
    fn swing_squared(&self, inverse_omega_squared: f64) -> f64 {
        let x = f64::from(self.position - self.target);
        let v = f64::from(self.velocity);
        x * x + v * v * inverse_omega_squared
    }

    /// Whether the swing left is within the rest threshold. Only for valid
    /// parameters (positive stiffness and mass).
    fn at_rest(&self) -> bool {
        let threshold = f64::from(self.rest_threshold);
        self.swing_squared(f64::from(self.mass) / f64::from(self.stiffness)) < threshold * threshold
    }

    /// Sets the target position; non-finite values are ignored.
    pub fn set_target(&mut self, target: f32) {
        if target.is_finite() {
            self.target = target;
        }
    }

    /// Runs one analytical simulation step for the interval delta_time_seconds
    ///
    /// While the [`trace`](crate::motion::trace) is on, the step is recorded.
    pub fn step(&mut self, dt: f32) -> bool {
        if !crate::motion::trace::enabled() {
            return self.step_inner(dt);
        }
        let from = self.position;
        let active = self.step_inner(dt);
        crate::motion::trace::record(
            crate::motion::trace::key_of(self),
            crate::motion::trace::StepKind::Spring,
            dt,
            from,
            self.position,
            self.target,
            self.velocity,
            active,
            self.stiffness,
            self.damping_ratio,
        );
        active
    }

    fn step_inner(&mut self, dt: f32) -> bool {
        if ![
            self.position,
            self.target,
            self.velocity,
            self.stiffness,
            self.damping_ratio,
            self.mass,
        ]
        .iter()
        .all(|v| v.is_finite())
            || self.mass <= 0.0
            || self.stiffness <= 0.0
            || self.damping_ratio < 0.0
        {
            self.target = if self.target.is_finite() {
                self.target
            } else {
                0.0
            };
            self.position = self.target;
            self.velocity = 0.0;
            return false;
        }
        if !dt.is_finite() || dt <= 0.0 {
            return !self.at_rest();
        }
        // The step runs in f64: in f32 the overdamped solution loses the
        // small root to cancellation and the velocity can stall just above
        // the rest threshold, so the spring never rested (redrawing forever).
        let x0 = f64::from(self.position - self.target);
        let v0 = f64::from(self.velocity);
        let omega_squared = f64::from(self.stiffness) / f64::from(self.mass);
        let inverse_omega_squared = 1.0 / omega_squared;
        let rest = f64::from(self.rest_threshold) * f64::from(self.rest_threshold);
        if !omega_squared.is_finite()
            || !x0.is_finite()
            || x0 * x0 + v0 * v0 * inverse_omega_squared < rest
        {
            self.position = self.target;
            self.velocity = 0.0;
            return false; // At rest (0% CPU)
        }
        let step = Transition::of(self.stiffness, self.damping_ratio, self.mass, dt);
        let x = step.xx * x0 + step.xv * v0;
        let v = step.vx * x0 + step.vv * v0;
        let decay = step.decay;
        // Far from zero an f32 position is rounded to about |target| * 1e-7 per
        // step. A stiff, lightly damped spring on a slow clock then bounces on
        // that rounding forever: each step loses a factor `decay` of its swing
        // and the rounding puts back up to half a step, so the swing levels
        // off near `ulp / 2 / (1 - decay)` with the speed above the threshold.
        // Once the whole swing (position and speed as a distance) is within
        // that noise, and under 1 dp, nothing visible is left: settle.
        let ulp = f64::from(self.target.abs().max(1.0)) * f64::from(f32::EPSILON);
        let noise = (ulp * (1.0 + 0.5 / (1.0 - decay).max(1e-6))).min(1.0);
        if x * x + v * v * inverse_omega_squared <= noise * noise {
            self.position = self.target;
            self.velocity = 0.0;
            return false;
        }
        let before = self.position;
        self.position = self.target + x as f32;
        self.velocity = v as f32;
        // Far from zero an f32 position moves in steps of about |target| * 1e-7:
        // once a frame no longer changes it (and less than 1 dp is left) the
        // motion is over even if the computed speed is not, so settle.
        if self.position == before && x0.abs() < 1.0 {
            self.position = self.target;
            self.velocity = 0.0;
            return false;
        }

        // Settle on this step rather than scheduling an extra near-identical frame.
        if !self.position.is_finite() || !self.velocity.is_finite() {
            self.position = self.target;
            self.velocity = 0.0;
            return false;
        }
        if self.swing_squared(inverse_omega_squared) < rest {
            self.position = self.target;
            self.velocity = 0.0;
            return false;
        }
        true // Still moving
    }
}

#[cfg(test)]
mod revision_8_tests {
    use super::*;

    fn frames_until_rest(mut spring: SpringSolver) -> usize {
        let mut frames = 0;
        while spring.step(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 10_000, "spring never settled");
        }
        frames
    }

    /// An undamped spring still settles instead of redrawing forever.
    #[test]
    fn undamped_spring_settles() {
        let mut spring = SpringSolver::new(0.0, SpringPreset::DefaultSpatial);
        spring.damping_ratio = 0.0;
        spring.set_target(1.0);
        assert!(frames_until_rest(spring) > 0);
    }

    /// A coarser threshold in dp stops a long move sooner.
    #[test]
    fn rest_threshold_in_dp_saves_frames() {
        let mut fine = SpringSolver::new(0.0, SpringPreset::DefaultSpatial);
        fine.set_target(400.0);
        let coarse = fine.with_rest_threshold(0.1);
        assert!(frames_until_rest(coarse) < frames_until_rest(fine));
    }

    /// Critically damped from rest: x(t) = x0 (1 + w t) e^(-w t) and
    /// |v(t)| / w = x0 w t e^(-w t); the settling time is where the swing
    /// they make together crosses the threshold.
    #[test]
    fn settling_duration_matches_closed_form_critical() {
        let mut spring = SpringSolver::new(0.0, SpringPreset::DefaultEffects); // k=1600, zeta=1
        spring.set_target(100.0);
        let spring = spring.with_rest_threshold(0.1);
        let t = f64::from(spring.settling_duration());
        let w = 40.0f64;
        let x = |t: f64| 100.0 * (1.0 + w * t) * (-w * t).exp();
        let v = |t: f64| 100.0 * w * t * (-w * t).exp();
        assert!(x(t).hypot(v(t)) < 0.1, "still moving at {t}");
        assert!(
            x(t - 0.002).hypot(v(t - 0.002)) >= 0.1,
            "settled before {t}"
        );
    }

    /// Underdamped and overdamped: agrees with stepping the solver at 1 ms.
    #[test]
    fn settling_duration_matches_stepping() {
        for (k, zeta) in [(700.0, 0.9), (800.0, 0.6), (300.0, 1.8)] {
            let mut spring = SpringSolver::new(0.0, SpringPreset::DefaultSpatial);
            spring.stiffness = k;
            spring.damping_ratio = zeta;
            spring.set_target(1.0);
            spring.velocity = 3.0;
            let predicted = spring.settling_duration();
            let mut s = spring;
            let mut steps = 0u32;
            while s.step(0.001) {
                steps += 1;
            }
            let stepped = steps as f32 * 0.001;
            assert!(
                (predicted - stepped).abs() <= 0.003,
                "k={k} zeta={zeta}: {predicted} vs {stepped}"
            );
        }
        assert_eq!(
            SpringSolver::new(5.0, SpringPreset::FastSpatial).settling_duration(),
            0.0
        );
    }

    /// Expressive spatial springs overshoot; effects never do.
    #[test]
    fn expressive_scheme_overshoots_only_on_spatial_tokens() {
        let overshoot = |preset: SpringPreset| {
            let (k, zeta) = preset.params_for(MotionScheme::Expressive);
            let mut spring = SpringSolver::new(0.0, preset);
            spring.stiffness = k;
            spring.damping_ratio = zeta;
            spring.set_target(1.0);
            let mut peak: f32 = 0.0;
            while spring.step(1.0 / 120.0) {
                peak = peak.max(spring.position);
            }
            peak
        };
        assert!(overshoot(SpringPreset::FastSpatial) > 1.05);
        assert!(overshoot(SpringPreset::DefaultEffects) <= 1.0 + 1e-3);
        assert_eq!(SpringPreset::DefaultSpatial.params(), (700.0, 0.90));
    }
}
