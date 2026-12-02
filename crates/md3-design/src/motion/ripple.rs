//! Ripple Radial Wave Engine for Material Design 3

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Phases of the ripple animation.
pub enum RipplePhase {
    #[default]
    /// No animation.
    Idle,
    /// Pressed and growing up to the maximum radius.
    Expanding,
    /// Fully expanded, waiting for release.
    Holding,
    /// Released, with the opacity decreasing until it disappears.
    Fading,
}

#[derive(Debug, Clone, Copy, PartialEq)]
/// State of a ripple wave.
pub struct RippleState {
    /// Current phase of the animation.
    pub phase: RipplePhase,
    /// X coordinate of the origin point.
    pub origin_x: f32,
    /// Y coordinate of the origin point.
    pub origin_y: f32,
    /// Maximum radius of the wave.
    pub max_radius: f32,
    /// Current radius of the wave.
    pub current_radius: f32,
    /// Current opacity of the wave.
    pub opacity: f32,
    /// Time elapsed in the expansion phase, in seconds.
    pub elapsed_time: f32,
}

impl Default for RippleState {
    fn default() -> Self {
        Self {
            phase: RipplePhase::Idle,
            origin_x: 0.0,
            origin_y: 0.0,
            max_radius: 0.0,
            current_radius: 0.0,
            opacity: 0.0,
            elapsed_time: 0.0,
        }
    }
}

impl RippleState {
    /// Starts the ripple effect at point (x, y) of a component with dimensions (width, height)
    pub fn start_press(&mut self, x: f32, y: f32, width: f32, height: f32) {
        let dx = x.max(width - x);
        let dy = y.max(height - y);
        let max_r = (dx * dx + dy * dy).sqrt() * 1.05;

        self.phase = RipplePhase::Expanding;
        self.origin_x = x;
        self.origin_y = y;
        self.max_radius = max_r;
        self.current_radius = 0.1 * max_r;
        self.opacity = 0.12;
        self.elapsed_time = 0.0;
    }

    /// The user released the click/touch
    pub fn release(&mut self) {
        if self.phase == RipplePhase::Expanding || self.phase == RipplePhase::Holding {
            self.phase = RipplePhase::Fading;
        }
    }

    /// Updates the wave state based on the elapsed time dt and returns whether
    /// more frames are needed: `true` while the wave expands or fades, `false`
    /// when idle and while holding (fully grown, waiting for the release,
    /// nothing changes). A `dt` that is not finite or not positive does not
    /// advance the wave.
    ///
    /// While the [`trace`](crate::motion::trace) is on, an expanding or fading step
    /// is recorded: radius over the maximum while expanding (target 1),
    /// opacity over its start while fading (target 0).
    pub fn update(&mut self, dt: f32) -> bool {
        if !crate::motion::trace::enabled() {
            return self.update_inner(dt);
        }
        let phase = self.phase;
        let measure = |r: &Self| match phase {
            RipplePhase::Fading => (r.opacity / 0.12, 0.0),
            _ => (r.current_radius / r.max_radius.max(f32::EPSILON), 1.0),
        };
        let (from, _) = measure(self);
        let active = self.update_inner(dt);
        if matches!(phase, RipplePhase::Expanding | RipplePhase::Fading) {
            let (value, target) = measure(self);
            crate::motion::trace::record(
                crate::motion::trace::key_of(self),
                crate::motion::trace::StepKind::Ripple,
                dt,
                from,
                value,
                target,
                0.0,
                active && self.phase == phase,
                self.opacity,
                if phase == RipplePhase::Fading {
                    3.0
                } else {
                    1.0
                },
            );
        }
        active
    }

    fn update_inner(&mut self, dt: f32) -> bool {
        // A step that is not finite or not positive does not advance the
        // wave (NaN would stay in the elapsed time or the opacity for good,
        // a negative one would run it backwards).
        if !dt.is_finite() || dt <= 0.0 {
            return matches!(self.phase, RipplePhase::Expanding | RipplePhase::Fading);
        }
        match self.phase {
            RipplePhase::Idle => false,
            RipplePhase::Expanding => {
                self.elapsed_time += dt;
                let progress = (self.elapsed_time / 0.225).min(1.0); // 225 ms to expand
                self.current_radius = self.max_radius * progress;
                if progress >= 1.0 {
                    // Fully grown: nothing changes until the release.
                    self.phase = RipplePhase::Holding;
                    return false;
                }
                true
            }
            RipplePhase::Holding => false,
            RipplePhase::Fading => {
                self.opacity -= dt / 0.150 * 0.12; // 150ms fade-out
                if self.opacity <= 0.0 {
                    self.phase = RipplePhase::Idle;
                    self.opacity = 0.0;
                    return false;
                }
                true
            }
        }
    }
}
