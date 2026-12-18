//! # Physical Animations and Scheduler for iron_engine_ui
//!
//! Integrates the 6 Material 3 Expressive SpringSolver presets,
//! RippleState radial waves and CornerRadius4 corner morphing.

use crate::core::coords::{LogicalPoint, LogicalSize};
use md3_design::motion::{
    Interpolate, ReducedMotion, SpringPreset, SpringSolver, REDUCED_MOTION_FADE,
};
use md3_design::MotionTokens;

impl Interpolate for LogicalPoint {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        Self::new(self.x.interpolate(&to.x, t), self.y.interpolate(&to.y, t))
    }
}

impl Interpolate for LogicalSize {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        Self {
            width: self.width.interpolate(&to.width, t).max(0.0),
            height: self.height.interpolate(&to.height, t).max(0.0),
        }
    }
}

/// Physical spring animation controller for smooth transitions.
#[derive(Debug, Clone, PartialEq)]
pub struct SpringTrack {
    solver: SpringSolver,
    preset: SpringPreset,
    current_value: f32,
    target_value: f32,
    is_active: bool,
}

impl SpringTrack {
    /// Creates a track that starts at `initial`, using the spring of the
    /// given preset in the Standard scheme. [`Self::set_motion`] gives it the
    /// spring of the theme.
    pub fn new(initial: f32, preset: SpringPreset) -> Self {
        let solver = SpringSolver::new(initial, preset);
        Self {
            current_value: solver.position,
            target_value: solver.target,
            solver,
            preset,
            is_active: false,
        }
    }

    /// Same track with the spring its preset has in `motion`.
    #[must_use]
    pub fn with_motion(mut self, motion: &MotionTokens) -> Self {
        self.set_motion(motion);
        self
    }

    /// The preset the track was created with.
    pub fn preset(&self) -> SpringPreset {
        self.preset
    }

    /// Stiffness and damping ratio in use.
    pub fn spring(&self) -> (f32, f32) {
        (self.solver.stiffness, self.solver.damping_ratio)
    }

    /// Takes the spring its preset has in `motion` (the motion scheme and
    /// the springs the theme tuned). Call it from `layout` with
    /// `ctx.motion`: it costs two comparisons while the theme stays the same.
    /// `true` when the parameters changed.
    pub fn set_motion(&mut self, motion: &MotionTokens) -> bool {
        let (stiffness, damping_ratio) = motion.spring(self.preset);
        self.set_spring(stiffness, damping_ratio)
    }

    /// Changes the stiffness and the damping ratio. A spring in flight keeps
    /// its position and velocity and continues with the new parameters; a
    /// spring at rest stays at rest. `true` when a value changed; values that
    /// are not valid are ignored.
    pub fn set_spring(&mut self, stiffness: f32, damping_ratio: f32) -> bool {
        self.solver.set_params(stiffness, damping_ratio)
    }

    /// Sets the spring's target value.
    pub fn set_target(&mut self, target: f32) {
        if target.is_finite() && (self.target_value - target).abs() > 1e-4 {
            self.target_value = target;
            self.solver.set_target(target);
            self.is_active = true;
        }
    }

    /// Advances the spring by `dt_seconds` and returns the current value.
    pub fn tick(&mut self, dt_seconds: f32) -> f32 {
        if !self.is_active {
            return self.current_value;
        }
        let in_motion = self.solver.step(dt_seconds);
        self.current_value = self.solver.position;
        if !in_motion {
            self.current_value = self.target_value;
            self.is_active = false;
        }
        super::motion_trace::record(|| super::motion_trace::MotionSample {
            track: std::ptr::from_ref(self) as usize,
            dt: dt_seconds,
            value: self.current_value,
            target: self.target_value,
            velocity: self.solver.velocity,
            settled: !in_motion,
        });
        self.current_value
    }

    /// Current value of the spring.
    pub fn value(&self) -> f32 {
        self.current_value
    }

    /// Whether the spring is still moving.
    pub fn is_active(&self) -> bool {
        self.is_active
    }

    /// Logical units per second; preserved when set_target interrupts the track.
    pub fn velocity(&self) -> f32 {
        self.solver.velocity
    }

    /// Immediate policy for reduced motion or an explicitly disabled transition.
    pub fn snap_to(&mut self, target: f32) {
        if target.is_finite() {
            self.solver.position = target;
            self.solver.target = target;
            self.solver.velocity = 0.0;
            self.current_value = target;
            self.target_value = target;
            self.is_active = false;
        }
    }
}

iron_thread_store::thread_store! {
    static REDUCED_MOTION_POLICY: std::cell::Cell<ReducedMotion> =
        const { std::cell::Cell::new(ReducedMotion::ShortFade) };
}

/// What the built-in motion of components does while motion is
/// reduced, as the host last published it from the theme
/// (`ThemeManager::reduced_motion_policy`): a short fade (default) or a jump
/// to the end. Per thread, like the host's tick; a `MotionController` or a
/// tween with its own policy ignores it.
pub fn reduced_motion_policy() -> ReducedMotion {
    REDUCED_MOTION_POLICY.with(std::cell::Cell::get)
}

/// Publishes the theme's reduced-motion behavior to the components
/// of this thread. Hosts call it when the theme changes; tests may call it
/// directly.
pub fn set_reduced_motion_policy(policy: ReducedMotion) {
    REDUCED_MOTION_POLICY.with(|cell| cell.set(policy));
}

/// The reduced-motion value a widget last took from its layout
/// engine (`LayoutEngine::reduced_motion`). A widget laid out outside the
/// host's tree walk (a subtree laid out by its owner, a test) learns the
/// policy from the engine; a layout must not apply it again on every pass,
/// since `set_reduced_motion` marks whole subtrees and the tree already
/// pushes it when it changes (`render_widget_tree`). In `layout`:
///
/// ```text
/// if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
///     self.set_reduced_motion(reduced);
/// }
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MotionPolicySeen(Option<bool>);

impl MotionPolicySeen {
    /// `engine`'s value when it differs from the last one taken (and
    /// records it); `None` when it is the same or the engine has none.
    pub fn take_change(&mut self, engine: Option<bool>) -> Option<bool> {
        let now = engine?;
        (self.0.replace(now) != Some(now)).then_some(now)
    }
}

/// Linear fade of a reduced-motion transition: from `from` towards the
/// target over the fade duration of the transition.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ReducedFade {
    from: f32,
    elapsed: f32,
}

impl ReducedFade {
    /// Value at `elapsed` of a fade lasting `duration` seconds, and whether
    /// the fade is over. A duration of zero is over at once.
    fn sample(self, target: f32, duration: f32) -> (f32, bool) {
        let progress = if duration > 0.0 {
            (self.elapsed / duration).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if progress >= 1.0 {
            (target, true)
        } else {
            (self.from + (target - self.from) * progress, false)
        }
    }
}

/// Shared transition policy for interactive effects. Values use normalized units,
/// velocity uses units/second, and retargeting never resets either. Only the
/// exposed opacity is clamped; the underlying physical trajectory is retained.
///
/// Under reduced motion the value no longer jumps by default: it takes
/// a linear fade, as the published [`reduced_motion_policy`] says;
/// `ReducedMotion::JumpToEnd` keeps the jump. The fade lasts
/// [`REDUCED_MOTION_FADE`] seconds until [`Self::set_motion`] gives the
/// transition the value of the theme.
///
/// The spring is the one of the preset in the Standard scheme until
/// [`Self::set_motion`] (or [`Self::set_spring`]) changes it.
#[derive(Debug, Clone, PartialEq)]
pub struct InteractiveTransition {
    track: SpringTrack,
    reduced: bool,
    enabled: bool,
    fade: Option<ReducedFade>,
    /// Seconds the reduced-motion fade lasts.
    fade_duration: f32,
}
impl Default for InteractiveTransition {
    fn default() -> Self {
        Self::new(0.0, SpringPreset::FastEffects)
    }
}
impl InteractiveTransition {
    /// Creates an interactive transition that starts at `initial`.
    pub fn new(initial: f32, preset: SpringPreset) -> Self {
        Self {
            track: SpringTrack::new(initial.clamp(0.0, 1.0), preset),
            reduced: false,
            enabled: true,
            fade: None,
            fade_duration: REDUCED_MOTION_FADE,
        }
    }
    /// Same transition with the spring and the reduced-motion fade of
    /// `motion`.
    #[must_use]
    pub fn with_motion(mut self, motion: &MotionTokens) -> Self {
        self.set_motion(motion);
        self
    }
    /// Takes the motion of the theme: the spring its preset has in `motion`
    /// and the duration of the reduced-motion fade. Call it from `layout`
    /// with `ctx.motion`; while the theme stays the same it changes nothing.
    /// A transition in flight continues from its position and velocity.
    /// `true` when something changed.
    pub fn set_motion(&mut self, motion: &MotionTokens) -> bool {
        let spring = self.track.set_motion(motion);
        let fade = motion.reduced_fade();
        let fade_changed = fade.is_finite() && fade >= 0.0 && fade != self.fade_duration;
        if fade_changed {
            self.fade_duration = fade;
        }
        spring || fade_changed
    }
    /// Changes the stiffness and the damping ratio of the spring; see
    /// [`SpringTrack::set_spring`].
    pub fn set_spring(&mut self, stiffness: f32, damping_ratio: f32) -> bool {
        self.track.set_spring(stiffness, damping_ratio)
    }
    /// Stiffness and damping ratio in use.
    pub fn spring(&self) -> (f32, f32) {
        self.track.spring()
    }
    /// Seconds the reduced-motion fade lasts.
    pub fn reduced_fade(&self) -> f32 {
        self.fade_duration
    }
    /// Turns the transition on or off.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.fade = None;
            self.track.snap_to(self.track.target_value);
        }
    }
    /// Enables or disables reduced motion. While it is on, a new target is
    /// reached by a short fade (or a jump, under `ReducedMotion::JumpToEnd`)
    /// instead of the spring; a spring in flight is ended at its target.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        if reduced && self.fade.is_none() {
            self.track.snap_to(self.track.target_value);
        }
        if !reduced {
            self.fade = None;
        }
    }
    /// Sets the transition target, ignoring non-finite values.
    pub fn set_target(&mut self, target: f32) {
        if !target.is_finite() {
            return;
        }
        let target = target.clamp(0.0, 1.0);
        if !self.enabled {
            self.fade = None;
            self.track.snap_to(target);
        } else if self.reduced {
            if target == self.track.target_value {
                return;
            }
            if reduced_motion_policy() == ReducedMotion::JumpToEnd {
                self.fade = None;
                self.track.snap_to(target);
            } else {
                // A retarget mid-fade continues from where the value is.
                let from = self.track.value();
                self.track.snap_to(target);
                self.track.current_value = from;
                self.track.is_active = true;
                self.fade = Some(ReducedFade { from, elapsed: 0.0 });
            }
        } else {
            self.fade = None;
            self.track.set_target(target);
        }
    }
    /// Advances the transition and returns whether it is still active.
    pub fn tick(&mut self, dt: f32) -> bool {
        if let Some(fade) = &mut self.fade {
            if dt.is_finite() && dt > 0.0 {
                fade.elapsed += dt;
            }
            let (value, done) = fade.sample(self.track.target_value, self.fade_duration);
            self.track.current_value = value;
            if done {
                self.fade = None;
                self.track.is_active = false;
                return false;
            }
            return true;
        }
        self.track.tick(dt);
        self.track.is_active()
    }
    /// Ends the transition at its target now: for a caller that knows the
    /// remaining trajectory draws nothing new (an 8-bit alpha already equal
    /// to the target's, say), so no further frame is requested.
    pub fn finish(&mut self) {
        self.fade = None;
        self.track.snap_to(self.track.target_value);
    }
    /// Target the transition moves to.
    pub fn target(&self) -> f32 {
        self.track.target_value
    }
    /// Current value of the transition.
    pub fn value(&self) -> f32 {
        self.track.value().clamp(0.0, 1.0)
    }
    /// Current velocity of the transition.
    pub fn velocity(&self) -> f32 {
        self.track.velocity()
    }
    /// Whether the transition is still in progress.
    pub fn is_active(&self) -> bool {
        self.track.is_active()
    }
}

/// Central scheduler for the animations of one frame.
#[derive(Debug, Clone, Default)]
pub struct AnimationScheduler {
    active_springs: usize,
    active_ripples: usize,
}

impl AnimationScheduler {
    /// Creates a scheduler with no active animations.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a spring that is active in this frame.
    pub fn register_spring(&mut self) {
        self.active_springs += 1;
    }

    /// Registers a ripple wave that is active in this frame.
    pub fn register_ripple(&mut self) {
        self.active_ripples += 1;
    }

    /// Clears the registrations of the previous frame.
    pub fn clear_frame(&mut self) {
        self.active_springs = 0;
        self.active_ripples = 0;
    }

    /// Whether any animation requires a new frame.
    pub fn needs_redraw(&self) -> bool {
        self.active_springs > 0 || self.active_ripples > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `finish` ends a running transition at its target, so no further
    /// frame is requested; a later retarget starts it again.
    #[test]
    fn finish_lands_on_the_target_and_stops() {
        let mut t = InteractiveTransition::default();
        t.set_target(0.08);
        assert!(t.tick(1.0 / 60.0));
        assert!(t.is_active() && t.value() < 0.08);
        t.finish();
        assert!(!t.is_active());
        assert_eq!(t.value(), 0.08);
        assert_eq!(t.target(), 0.08);
        assert!(!t.tick(1.0 / 60.0));
        t.set_target(0.0);
        assert!(t.tick(1.0 / 60.0));
    }
}

#[cfg(test)]
mod interpolate_tests {
    use super::*;
    use crate::layout::LayoutRect;
    use crate::scene::transform::Affine2;

    fn close(a: [f32; 6], b: [f32; 6]) {
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() < 1e-4, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn geometry_interpolates_and_hits_the_ends() {
        let a = LogicalPoint::new(0.0, 10.0);
        let b = LogicalPoint::new(10.0, 30.0);
        assert_eq!(a.interpolate(&b, 0.5), LogicalPoint::new(5.0, 20.0));
        let r = LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0,
        };
        let s = LayoutRect {
            x: 10.0,
            y: 20.0,
            width: 0.0,
            height: 150.0,
        };
        assert_eq!(r.interpolate(&s, 1.0), s);
        assert_eq!(r.interpolate(&s, 0.0), r);
        // An overshooting curve cannot produce a negative size.
        assert_eq!(r.interpolate(&s, 1.5).width, 0.0);
    }

    #[test]
    fn a_rotation_stays_a_rotation_halfway() {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        let a = Affine2::rotation(0.0);
        let b = Affine2::rotation(FRAC_PI_2);
        close(a.interpolate(&b, 0.5).0, Affine2::rotation(FRAC_PI_4).0);
        close(a.interpolate(&b, 1.0).0, b.0);
        // The short way across the +-180 degree seam.
        let mid = Affine2::rotation(3.0).interpolate(&Affine2::rotation(-3.0), 0.5);
        close(mid.0, Affine2::rotation(PI).0);
    }

    #[test]
    fn scale_shear_and_translation_round_trip() {
        let a = Affine2([2.0, 0.5, -0.25, 3.0, 7.0, -4.0]);
        let b = Affine2::translation(1.0, 2.0);
        close(a.interpolate(&b, 0.0).0, a.0);
        close(a.interpolate(&b, 1.0).0, b.0);
        // A matrix scaled to nothing still blends.
        let zero = Affine2::scale(0.0, 0.0);
        close(
            zero.interpolate(&Affine2::IDENTITY, 0.5).0,
            [0.5, 0.0, 0.0, 0.5, 0.0, 0.0],
        );
    }
}
