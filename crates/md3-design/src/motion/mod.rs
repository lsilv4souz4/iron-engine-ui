//! # MD3-Motion: Spring Physics Engine, Animation Curves and Geometry Engines
//!
//! Contains:
//! - Analytic Spring Solver (SpringSolver with the 6 Material 3 Expressive presets)
//! - CubicBezier curves (Emphasized, Standard, Decelerate, Accelerate)
//! - Decay/fling animation (DecaySolver), with a predicted final value
//! - Radial Ripple wave engine
//! - Calendar Engine (CalendarEngine) for DatePicker
//! - Trigonometric Pointer Engine (TimeDialEngine) for TimePicker
//! - Keylines and Carousel Compression Engine (CarouselEngine)
//! - Easing curves ([`Ease`](crate::motion::Ease)), [`Interpolate`](crate::motion::Interpolate), [`math`](crate::motion::math) helpers, [`Tween`](crate::motion::Tween),
//!   [`Timeline`](crate::motion::Timeline), [`Keyframes`](crate::motion::Keyframes) and [`Stagger`](crate::motion::Stagger), advanced by an explicit clock

pub mod bezier;
pub mod calendar;
pub mod calendars;
pub mod carousel;
pub mod decay;
pub mod ease;
pub mod follower;
pub mod gesture;
pub mod interpolate;
pub mod keyframes;
pub mod math;
pub mod morph;
mod playhead;
pub mod registry;
pub mod ripple;
pub mod spring;
pub mod stagger;
pub mod timedial;
pub mod timeline;
pub mod tokens;
pub mod trace;
pub mod tween;

pub use bezier::CubicBezier;
pub use calendar::{CalendarDate, CalendarEngine, MonthGrid};
pub use calendars::{CalendarFields, CalendarKind, CalendarSystem, SystemDate};
pub use carousel::{CarouselEngine, CarouselItemKeyline};
pub use decay::{DecaySolver, DEFAULT_DECAY_VELOCITY_THRESHOLD, DEFAULT_FRICTION};
pub use ease::{Ease, EaseCurve, EaseMode, EasePathError, JitterTaper, StepPosition, WiggleShape};
pub use follower::Follower;
pub use gesture::{
    DragAxis, DragGate, DragGateState, Inertia, InertiaBounds, InertiaSnap, VelocityTracker,
};
pub use interpolate::Interpolate;
pub use keyframes::{Keyframe, Keyframes, PropertyFrame, PropertyKeyframes};
pub use morph::MorphPathEngine;
pub use playhead::{AnimationDone, AnimationEnd, ReducedMotion, Repeat, REDUCED_MOTION_FADE};
pub use registry::{
    animation_source_count, animations_paused, list_animations, next_animation_id,
    pause_all_animations, register_animation_source, registered_source_slots,
    resume_all_animations, seek_animation, seek_animation_label, set_animation_paused,
    set_animation_speed, AnimationCommand, AnimationInfo, AnimationSource, AnimationState,
};
pub use ripple::{RipplePhase, RippleState};
pub use spring::{
    MotionScheme, SpringPreset, SpringSolver, DEFAULT_REST_THRESHOLD, MIN_DAMPING_RATIO,
};
pub use stagger::{Stagger, StaggerAxis, StaggerFrom};
pub use timedial::{DialMode, TimeDialEngine};
pub use timeline::{
    global_time_scale, set_global_time_scale, At, Playable, PlayableInspect, TimeTarget, Timeline,
    TimelineDefaults,
};
pub use tokens::{DurationToken, EasingToken, MotionSpec};
pub use tween::{Tween, DEFAULT_TWEEN_DURATION};
