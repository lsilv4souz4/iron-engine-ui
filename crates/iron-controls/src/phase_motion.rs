//! Motion told as a list of phases: at rest, raised, back. Each phase says how
//! the content looks in it and how long it takes to get there.
//!
//! [`Md3PhaseMotion`] goes through the phases in order, once for each change
//! of a value, or over and over while a condition holds. It is a thin layer
//! over [`Keyframes`] and [`Md3Animated`]; for anything that does not fit a
//! list of phases, use those.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::widget::{tick_child, Widget};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::CssContext;
use iron_engine_core::layout::{LayoutEngine, NodeId};
use md3_design::motion::{Ease, Keyframe, Keyframes};
use md3_design::MotionTokens;

use crate::animate::{Md3Animated, MotionProps};

/// Seconds a phase takes unless it says otherwise.
const PHASE_SECONDS: f32 = 0.25;

/// How the content looks in one phase, and the way there from the one before.
#[derive(Debug, Clone)]
pub struct Phase {
    /// Offset in dp.
    offset: [f32; 2],
    scale: f32,
    /// Radians.
    rotation: f32,
    opacity: f32,
    duration: f32,
    ease: Ease,
}

impl Default for Phase {
    fn default() -> Self {
        Self::new()
    }
}

impl Phase {
    /// The content as it is laid out, reached in 0.25 s.
    pub fn new() -> Self {
        Self {
            offset: [0.0; 2],
            scale: 1.0,
            rotation: 0.0,
            opacity: 1.0,
            duration: PHASE_SECONDS,
            ease: Ease::emphasized(),
        }
    }

    /// Moved by `x` and `y` dp.
    #[must_use]
    pub fn with_offset(mut self, x: f32, y: f32) -> Self {
        self.offset = [x, y];
        self
    }

    /// Scaled around its center.
    #[must_use]
    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// Turned around its center, in radians.
    #[must_use]
    pub fn with_rotation(mut self, rotation: f32) -> Self {
        self.rotation = rotation;
        self
    }

    /// Opacity, from 0 to 1.
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    /// Seconds to get here from the phase before.
    #[must_use]
    pub fn with_duration(mut self, seconds: f32) -> Self {
        self.duration = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            PHASE_SECONDS
        };
        self
    }

    /// The curve of the way here.
    #[must_use]
    pub fn with_ease(mut self, ease: Ease) -> Self {
        self.ease = ease;
        self
    }

    fn values(&self) -> [f32; 5] {
        [
            self.offset[0],
            self.offset[1],
            self.scale,
            self.rotation,
            self.opacity,
        ]
    }

    fn keyframe(&self) -> Keyframe<[f32; 5]> {
        Keyframe::new(self.values())
            .with_duration(self.duration)
            .with_ease(self.ease.clone())
    }
}

/// Takes its content through a list of [`Phase`]s.
///
/// The first phase is how the content rests; a run visits the others in order
/// and returns to it. Under reduced motion only the opacity changes, and a
/// run never repeats.
#[derive(Debug)]
pub struct Md3PhaseMotion {
    inner: Md3Animated,
    props: MotionProps,
    phases: Vec<Phase>,
    track: Keyframes<[f32; 5]>,
    /// Seconds of a whole run.
    length: f32,
    watch: Option<Watch>,
    signal: Rc<Cell<bool>>,
    repeats: bool,
    clock: Option<f32>,
    motion: MotionTokens,
}

impl Md3PhaseMotion {
    /// `content` with `phases`, at rest in the first one. Say what starts a
    /// run with [`on_change`](Self::on_change),
    /// [`while_active`](Self::while_active) or [`run`](Self::run).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(content: impl Widget + 'static, phases: impl IntoIterator<Item = Phase>) -> Self {
        let mut phases: Vec<Phase> = phases.into_iter().collect();
        if phases.is_empty() {
            phases.push(Phase::new());
        }
        let first = phases.first().cloned().unwrap_or_default();
        let mut stops: Vec<Keyframe<[f32; 5]>> =
            phases.iter().skip(1).map(Phase::keyframe).collect();
        // The way back takes the time and the curve of the resting phase.
        stops.push(first.keyframe());
        let length = phases.iter().map(|p| p.duration).sum::<f32>().max(1e-3);
        let props = MotionProps::new();
        let motion = Self {
            inner: Md3Animated::new(props.clone(), content),
            props,
            track: Keyframes::list(first.values(), stops),
            phases,
            length,
            watch: None,
            signal: Rc::default(),
            repeats: false,
            clock: None,
            motion: MotionTokens::default(),
        };
        motion.pose();
        motion
    }

    /// Sets the style of the wrapper (builder).
    #[must_use]
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.inner.set_layout_style(style);
        self
    }

    /// Runs once each time the value `read` returns changes.
    #[must_use]
    pub fn on_change<T: PartialEq + 'static>(mut self, read: impl Fn() -> T + 'static) -> Self {
        let last = RefCell::new(None);
        let changed = self.signal.clone();
        self.repeats = false;
        self.watch(move || {
            let next = Some(read());
            let mut last = last.borrow_mut();
            if last.is_some() && *last != next {
                changed.set(true);
            }
            *last = next;
        })
    }

    /// Runs over and over while `read` returns `true`; the run under way
    /// finishes, so the content always ends at rest.
    #[must_use]
    pub fn while_active(mut self, read: impl Fn() -> bool + 'static) -> Self {
        let on = self.signal.clone();
        self.repeats = true;
        self = self.watch(move || on.set(read()));
        self.clock = self.signal.get().then_some(0.0);
        self
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn watch(mut self, reads: impl Fn() + 'static) -> Self {
        let watch = Watch::new(reads);
        self.watch = Some(match self.inner.dirty_flags().cloned() {
            Some(flags) => watch.marking(flags, Dirty::TICK),
            None => watch,
        });
        self
    }

    /// Starts a run now.
    pub fn run(&mut self) {
        self.clock = Some(0.0);
        self.inner.mark_dirty(Dirty::TICK);
    }

    /// Whether a run is under way.
    pub fn is_running(&self) -> bool {
        self.clock.is_some()
    }

    /// The phase the content is in or on its way to, by its place in the
    /// list; 0 at rest.
    pub fn phase(&self) -> usize {
        let Some(mut at) = self.clock.map(|t| t / self.scale()) else {
            return 0;
        };
        for (index, phase) in self.phases.iter().enumerate().skip(1) {
            if at < phase.duration {
                return index;
            }
            at -= phase.duration;
        }
        0
    }

    fn scale(&self) -> f32 {
        self.motion.duration_scale().max(1e-3)
    }

    /// Writes where the run is to the content.
    fn pose(&self) {
        let at = self.clock.unwrap_or(0.0) / (self.length * self.scale());
        let Some([x, y, scale, rotation, opacity]) = self.track.try_sample(at.clamp(0.0, 1.0))
        else {
            return;
        };
        let props = &self.props;
        props.opacity.set(opacity);
        let rest = self.motion.reduced;
        let [x, y, scale, rotation] = if rest {
            let first = self
                .phases
                .first()
                .map_or([0.0, 0.0, 1.0, 0.0, 1.0], Phase::values);
            [first[0], first[1], first[2], first[3]]
        } else {
            [x, y, scale, rotation]
        };
        props.x.set(x);
        props.y.set(y);
        props.scale_x.set(scale);
        props.scale_y.set(scale);
        props.rotation.set(rotation);
    }

    fn advance(&mut self, dt: f32) -> bool {
        let told = self.watch.as_ref().is_some_and(Watch::take);
        let starts = told
            && if self.repeats {
                self.signal.get() && self.clock.is_none()
            } else {
                self.signal.take()
            };
        if starts {
            self.clock = Some(0.0);
        }
        let Some(clock) = self.clock else {
            return false;
        };
        let length = self.length * self.scale();
        let next = clock + dt.max(0.0);
        let again = self.repeats && self.signal.get() && !self.motion.reduced;
        self.clock = if next < length {
            Some(next)
        } else {
            again.then_some(next % length)
        };
        self.pose();
        true
    }
}

impl Widget for Md3PhaseMotion {
    iron_engine_core::delegate_widget! {
        inner;
        fn retained_layout(&self) -> bool {
            self.inner.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.inner.layout_clean()
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            if self.motion != ctx.motion {
                self.motion = ctx.motion;
                self.pose();
            }
            self.inner.laid_out(engine, ctx)
        }
        fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
            if let Some(watch) = &self.watch {
                watch.set_wake(wake.clone());
            }
            self.inner.set_wakeup_notifier(wake);
        }
        fn tick_idle(&self) -> bool {
            self.clock.is_none()
                && self.watch.as_ref().is_none_or(|w| !w.is_pending())
                && self.inner.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let moved = self.advance(dt);
            tick_child(&mut self.inner, dt) || moved
        }
    }
}
