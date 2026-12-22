//! Animating real widgets. Properties are signals, so a tween, a follower
//! or your own code can drive them, and a scope undoes everything at once.
use crate::prelude::*;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::graph::{Owner, Signal};
use iron_engine_core::core::prop::{HostWake, Prop, Watch};
use iron_engine_core::css::flexbox::{FlexDivStyle, LayoutPosition};
use iron_engine_core::css::queries::MediaQuery;
use iron_engine_core::css::values::CssValue;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::{LayoutEngine, NodeId};
use iron_engine_core::scene::transform::Affine2;
use iron_engine_core::scene::{BoxFilter, BoxMask, GroupEffects, MotionPath, MotionPathPose};
use iron_engine_core::time::Instant;
use md3_design::motion::{
    global_time_scale, next_animation_id, register_animation_source, AnimationCommand,
    AnimationInfo, AnimationSource, AnimationState, Ease, Follower, Interpolate, Playable,
    ReducedMotion, Tween, REDUCED_MOTION_FADE,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_core::core::widget::FlexContainer;

/// What a group of values shares about the user's motion preference, and
/// the owner of their signals.
#[derive(Debug)]
struct MotionEnv {
    reduced: Cell<bool>,
    policy: Cell<ReducedMotion>,
    /// Bumped each time a spatial property jumps and should fade in.
    fade_requests: Signal<u32>,
    /// Owns the group's signals: they live as long as a value of the group
    /// does, wherever the values were made. Values made during layout (the
    /// pieces of an animated text) had no owner and were never freed.
    owner: Owner,
}

impl MotionEnv {
    fn new() -> Rc<Self> {
        let owner = Owner::new();
        let fade_requests = owner.run(|| Signal::new(0));
        Rc::new(Self {
            reduced: Cell::new(false),
            policy: Cell::new(ReducedMotion::default()),
            fade_requests,
            owner,
        })
    }
}

/// Progress a reverted [`MotionProps::follow_path`] tween lands on: below any
/// point of the route, so the target knows to restore the old pose.
const REVERT_PROGRESS: f32 = -1.0;

/// An animatable value backed by a [`Signal`]. Clones share the value.
///
/// Starting a new tween on a value takes over from the previous one, and
/// reverting restores what the value held before it was first animated.
pub struct MotionValue<T: 'static> {
    signal: Signal<T>,
    env: Rc<MotionEnv>,
    /// Moves things on screen: under reduced motion it jumps and fades in place.
    spatial: bool,
    /// The newest tween; older ones stop writing.
    owner: Rc<Cell<u64>>,
    /// The value before the first animation.
    origin: Rc<RefCell<Option<T>>>,
    /// Replaces a current value that has no number yet, such as an automatic size.
    resolve: Option<Rc<dyn Fn(T) -> T>>,
}

impl<T: 'static> Clone for MotionValue<T> {
    fn clone(&self) -> Self {
        Self {
            signal: self.signal,
            env: self.env.clone(),
            spatial: self.spatial,
            owner: self.owner.clone(),
            origin: self.origin.clone(),
            resolve: self.resolve.clone(),
        }
    }
}

impl<T: 'static> std::fmt::Debug for MotionValue<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MotionValue").finish_non_exhaustive()
    }
}

impl<T: Interpolate + PartialEq + Default + 'static> MotionValue<T> {
    /// A new value, for a color or anything else that does not move on screen.
    pub fn new(value: T) -> Self {
        Self::with_env(value, MotionEnv::new(), false)
    }

    fn with_env(value: T, env: Rc<MotionEnv>, spatial: bool) -> Self {
        let signal = env.owner.run(|| Signal::new(value));
        Self::from_signal_env(signal, env, spatial)
    }

    fn from_signal_env(signal: Signal<T>, env: Rc<MotionEnv>, spatial: bool) -> Self {
        Self {
            signal,
            env,
            spatial,
            owner: Rc::default(),
            origin: Rc::default(),
            resolve: None,
        }
    }

    /// Animates a signal you already have.
    pub fn from_signal(signal: Signal<T>) -> Self {
        Self::from_signal_env(signal, MotionEnv::new(), false)
    }

    /// The signal behind this value; bind it to any reactive property.
    pub fn signal(&self) -> Signal<T> {
        self.signal
    }

    /// The current value, without subscribing to it.
    pub fn get(&self) -> T {
        self.signal.get_untracked()
    }

    /// Sets the value now: running tweens let go of it, and it becomes the
    /// value a later revert restores.
    pub fn set(&self, value: T) {
        self.owner.set(self.owner.get() + 1);
        *self.origin.borrow_mut() = None;
        self.signal.set_if_changed(value);
    }

    /// A tween from the current value to `end`, writing to this value.
    pub fn to(&self, end: T) -> Tween<T> {
        let current = self.current();
        self.claim(Tween::to(current.clone(), end.clone()), current, end)
    }

    /// A tween from `start` back to the current value.
    pub fn from(&self, start: T) -> Tween<T> {
        let current = self.current();
        self.claim(Tween::from(start.clone(), current.clone()), start, current)
    }

    /// A tween from `start` to `end`, writing to this value.
    pub fn from_to(&self, start: T, end: T) -> Tween<T> {
        self.claim(Tween::from_to(start.clone(), end.clone()), start, end)
    }

    /// Makes the next writer the owner of this value, keeping what to revert to.
    fn take_over(&self) -> u64 {
        self.origin.borrow_mut().get_or_insert_with(|| self.get());
        let id = self.owner.get() + 1;
        self.owner.set(id);
        id
    }

    fn owned_by(&self, id: u64) -> bool {
        self.owner.get() == id
    }

    fn current(&self) -> T {
        let value = self.get();
        match &self.resolve {
            Some(resolve) => resolve(value),
            None => value,
        }
    }

    fn claim(&self, tween: Tween<T>, start: T, end: T) -> Tween<T> {
        let origin = self
            .origin
            .borrow_mut()
            .get_or_insert_with(|| self.get())
            .clone();
        let id = self.owner.get() + 1;
        self.owner.set(id);
        let reduced = self.env.reduced.get();
        let policy = self.env.policy.get();
        let tween = tween
            .with_revert_value(origin.clone())
            .with_reduced_motion_policy(policy)
            .with_reduced_motion(reduced);
        let (signal, owner, env, spatial) = (
            self.signal,
            self.owner.clone(),
            self.env.clone(),
            self.spatial,
        );
        let mut jumped = false;
        tween.with_target(move |value: &T| {
            if owner.get() != id {
                return;
            }
            if !(spatial && env.reduced.get()) {
                signal.set_if_changed(value.clone());
                return;
            }
            // Reduced motion: nothing travels. A revert still restores.
            if jumped {
                if *value == origin {
                    jumped = false;
                    signal.set_if_changed(origin.clone());
                }
            } else if *value != start {
                jumped = true;
                signal.set_if_changed(end.clone());
                if env.policy.get() == ReducedMotion::ShortFade {
                    env.fade_requests.update(|n| *n = n.wrapping_add(1));
                }
            }
        })
    }
}

impl<T: Clone + 'static> From<&MotionValue<T>> for Prop<T> {
    fn from(value: &MotionValue<T>) -> Self {
        value.signal.into()
    }
}

/// Filter amounts that can be blended; each at its neutral value does nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionFilter {
    /// Gaussian blur, in dp.
    pub blur: f32,
    /// 1 leaves the color unchanged.
    pub brightness: f32,
    /// 1 leaves the color unchanged.
    pub contrast: f32,
    /// 1 leaves the color unchanged.
    pub saturate: f32,
    /// 0 leaves the color unchanged, 1 is fully gray.
    pub grayscale: f32,
    /// In degrees.
    pub hue_rotate: f32,
}

impl Default for MotionFilter {
    fn default() -> Self {
        Self {
            blur: 0.0,
            brightness: 1.0,
            contrast: 1.0,
            saturate: 1.0,
            grayscale: 0.0,
            hue_rotate: 0.0,
        }
    }
}

impl MotionFilter {
    /// Sets the blur (builder).
    #[must_use]
    pub fn with_blur(mut self, blur: f32) -> Self {
        self.blur = blur;
        self
    }
    /// Sets the brightness (builder).
    #[must_use]
    pub fn with_brightness(mut self, brightness: f32) -> Self {
        self.brightness = brightness;
        self
    }
    /// Sets the contrast (builder).
    #[must_use]
    pub fn with_contrast(mut self, contrast: f32) -> Self {
        self.contrast = contrast;
        self
    }
    /// Sets the saturation (builder).
    #[must_use]
    pub fn with_saturate(mut self, saturate: f32) -> Self {
        self.saturate = saturate;
        self
    }
    /// Sets the grayscale amount (builder).
    #[must_use]
    pub fn with_grayscale(mut self, grayscale: f32) -> Self {
        self.grayscale = grayscale;
        self
    }
    /// Sets the hue rotation (builder).
    #[must_use]
    pub fn with_hue_rotate(mut self, degrees: f32) -> Self {
        self.hue_rotate = degrees;
        self
    }
    fn filters(&self) -> Vec<BoxFilter> {
        [
            (self.blur > 0.0).then_some(BoxFilter::Blur(self.blur)),
            (self.brightness != 1.0).then_some(BoxFilter::Brightness(self.brightness)),
            (self.contrast != 1.0).then_some(BoxFilter::Contrast(self.contrast)),
            (self.saturate != 1.0).then_some(BoxFilter::Saturate(self.saturate)),
            (self.grayscale > 0.0).then_some(BoxFilter::Grayscale(self.grayscale)),
            (self.hue_rotate != 0.0).then_some(BoxFilter::HueRotate(self.hue_rotate)),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

impl Interpolate for MotionFilter {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            blur: mix(self.blur, to.blur).max(0.0),
            brightness: mix(self.brightness, to.brightness),
            contrast: mix(self.contrast, to.contrast),
            saturate: mix(self.saturate, to.saturate),
            grayscale: mix(self.grayscale, to.grayscale),
            hue_rotate: mix(self.hue_rotate, to.hue_rotate),
        }
    }
}

/// The animatable properties of an [`Md3Animated`]. Clones share the values.
#[derive(Clone, Debug)]
pub struct MotionProps {
    /// Offset in dp, at paint.
    pub x: MotionValue<f32>,
    /// Offset in dp, at paint.
    pub y: MotionValue<f32>,
    /// Horizontal scale, at paint.
    pub scale_x: MotionValue<f32>,
    /// Vertical scale, at paint.
    pub scale_y: MotionValue<f32>,
    /// Rotation in radians, at paint.
    pub rotation: MotionValue<f32>,
    /// Opacity of the content, from 0 to 1, at paint.
    pub opacity: MotionValue<f32>,
    /// Width in dp, in layout; `NaN` is the content's own width.
    pub width: MotionValue<f32>,
    /// Height in dp, in layout; `NaN` is the content's own height.
    pub height: MotionValue<f32>,
    /// Fractions of the box hidden from each side: `[left, top, right, bottom]`.
    pub reveal: MotionValue<[f32; 4]>,
    /// Filters over the content.
    pub filter: MotionValue<MotionFilter>,
    env: Rc<MotionEnv>,
    measured: Rc<Cell<LayoutRect>>,
}

impl Default for MotionProps {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionProps {
    /// Everything at rest: no offset, scale 1, opaque, sized by its content.
    pub fn new() -> Self {
        let env = MotionEnv::new();
        let measured = Rc::new(Cell::new(LayoutRect::default()));
        let number = |value: f32, spatial: bool| MotionValue::with_env(value, env.clone(), spatial);
        let auto = |pick: fn(LayoutRect) -> f32| {
            let mut value = number(f32::NAN, true);
            let measured = measured.clone();
            value.resolve = Some(Rc::new(move |current: f32| {
                if current.is_nan() {
                    pick(measured.get())
                } else {
                    current
                }
            }));
            value
        };
        Self {
            x: number(0.0, true),
            y: number(0.0, true),
            scale_x: number(1.0, true),
            scale_y: number(1.0, true),
            rotation: number(0.0, true),
            opacity: number(1.0, false),
            width: auto(|rect| rect.width),
            height: auto(|rect| rect.height),
            reveal: MotionValue::with_env([0.0; 4], env.clone(), true),
            filter: MotionValue::with_env(MotionFilter::default(), env.clone(), false),
            env,
            measured,
        }
    }

    /// Whether the user asked for reduced motion, as last reported to the widget.
    pub(crate) fn is_reduced(&self) -> bool {
        self.env.reduced.get()
    }

    /// A tween that carries the widget along `path`, writing `x`, `y` and, when
    /// the path turns its traveller, `rotation`. Under reduced motion it goes
    /// straight to the end of the route. Reverting restores all three.
    pub fn follow_path(&self, path: &MotionPath) -> Tween<f32> {
        let targets = (self.x.clone(), self.y.clone(), self.rotation.clone());
        let origin = (targets.0.get(), targets.1.get(), targets.2.get());
        let ids = (
            targets.0.take_over(),
            targets.1.take_over(),
            targets.2.take_over(),
        );
        let env = self.env.clone();
        let path = path.clone();
        let reduced = env.reduced.get();
        let policy = env.policy.get();
        let mut jumped = false;
        Tween::from_to(0.0f32, 1.0)
            .with_revert_value(REVERT_PROGRESS)
            .with_reduced_motion_policy(policy)
            .with_reduced_motion(reduced)
            .with_target(move |progress: &f32| {
                let (x, y, rotation) = &targets;
                if !(x.owned_by(ids.0) && y.owned_by(ids.1) && rotation.owned_by(ids.2)) {
                    return;
                }
                let write = |pose: MotionPathPose| {
                    x.signal.set_if_changed(pose.x);
                    y.signal.set_if_changed(pose.y);
                    rotation.signal.set_if_changed(pose.rotation);
                };
                if *progress <= REVERT_PROGRESS {
                    jumped = false;
                    write(MotionPathPose {
                        x: origin.0,
                        y: origin.1,
                        rotation: origin.2,
                    });
                } else if !env.reduced.get() {
                    write(path.pose_at(*progress));
                } else if !jumped && *progress > 0.0 {
                    // Nothing travels: it lands and, unless asked not to, fades in.
                    jumped = true;
                    write(path.pose_at(1.0));
                    if env.policy.get() == ReducedMotion::ShortFade {
                        env.fade_requests.update(|n| *n = n.wrapping_add(1));
                    }
                }
            })
    }

    /// The box the last layout gave the widget. Feed the positions of a group
    /// to `Stagger::delays_for_layout` to spread it by where things really are.
    pub fn measured(&self) -> LayoutRect {
        self.measured.get()
    }

    /// What spatial properties do under reduced motion. A short fade by default.
    pub fn set_reduced_motion_policy(&self, policy: ReducedMotion) {
        self.env.policy.set(policy);
    }

    fn matrix(&self) -> Affine2 {
        Affine2::scale(self.scale_x.get(), self.scale_y.get())
            .then(Affine2::rotation(self.rotation.get()))
            .then(Affine2::translation(self.x.get(), self.y.get()))
    }
}

/// A pose relative to the laid-out box: `[dx, dy, scale_x, scale_y, opacity]`.
type FlipPose = [f32; 5];
const FLIP_REST: FlipPose = [0.0, 0.0, 1.0, 1.0, 1.0];

/// How an item looks as it enters or leaves a layout, relative to its place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionPose {
    /// Offset in dp.
    pub offset: [f32; 2],
    /// Scale around the center of the item.
    pub scale: f32,
    /// Opacity, from 0 to 1.
    pub opacity: f32,
}

impl Default for TransitionPose {
    /// Slightly small and transparent.
    fn default() -> Self {
        Self {
            offset: [0.0; 2],
            scale: 0.92,
            opacity: 0.0,
        }
    }
}

impl TransitionPose {
    fn flip(self, size: LayoutRect) -> FlipPose {
        [
            self.offset[0] + size.width * (1.0 - self.scale) / 2.0,
            self.offset[1] + size.height * (1.0 - self.scale) / 2.0,
            self.scale,
            self.scale,
            self.opacity,
        ]
    }
}

#[derive(Debug)]
struct TransitionInner {
    duration: f32,
    ease: Ease,
    enter: TransitionPose,
    exit: TransitionPose,
    scale: bool,
    policy: ReducedMotion,
    epoch: Cell<u64>,
}

/// How widgets animate from one layout to the next: each one is drawn where
/// it was and glides to where the new layout put it, at paint, so the layout
/// is only computed once. Clones share the transition.
///
/// `KeyedList::with_layout_transition` uses one for reordering, entering and
/// leaving. For any other [`Md3Animated`], call [`capture`](Self::capture)
/// just before the change that moves it.
#[derive(Debug, Clone)]
pub struct LayoutTransition(Rc<TransitionInner>);

impl Default for LayoutTransition {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutTransition {
    /// 0.3 s on the emphasized curve; entering and leaving fade and scale a little.
    pub fn new() -> Self {
        Self(Rc::new(TransitionInner {
            duration: 0.3,
            ease: Ease::emphasized(),
            enter: TransitionPose::default(),
            exit: TransitionPose::default(),
            scale: true,
            policy: ReducedMotion::default(),
            epoch: Cell::new(0),
        }))
    }

    fn change(mut self, apply: impl FnOnce(&mut TransitionInner)) -> Self {
        if let Some(inner) = Rc::get_mut(&mut self.0) {
            apply(inner);
        }
        self
    }

    /// Seconds of each glide.
    #[must_use]
    pub fn with_duration(self, seconds: f32) -> Self {
        self.change(|inner| inner.duration = seconds.max(0.0))
    }

    /// The curve of each glide.
    #[must_use]
    pub fn with_ease(self, ease: Ease) -> Self {
        self.change(|inner| inner.ease = ease)
    }

    /// How a new item starts.
    #[must_use]
    pub fn with_enter(self, pose: TransitionPose) -> Self {
        self.change(|inner| inner.enter = pose)
    }

    /// How a removed item ends.
    #[must_use]
    pub fn with_exit(self, pose: TransitionPose) -> Self {
        self.change(|inner| inner.exit = pose)
    }

    /// Whether a change of size is animated by scaling (on by default). Off,
    /// the item takes the new size at once and only its position glides.
    #[must_use]
    pub fn with_scale(self, scale: bool) -> Self {
        self.change(|inner| inner.scale = scale)
    }

    /// What to do under reduced motion; a short fade in place by default.
    #[must_use]
    pub fn with_reduced_motion_policy(self, policy: ReducedMotion) -> Self {
        self.change(|inner| inner.policy = policy)
    }

    /// The next layout change animates. Call it just before making the change.
    pub fn capture(&self) {
        self.0.epoch.set(self.0.epoch.get() + 1);
    }
}

/// Seconds a shared element left behind by a closed screen stays usable.
const SHARED_ELEMENT_WINDOW: f32 = 1.0;

#[derive(Debug)]
struct SharedState {
    transition: LayoutTransition,
    window: f32,
    /// The last place seen and the instance that published it (ids repeat
    /// across rebuilds of the same page, so they cannot tell two screens apart).
    last: Cell<Option<(LayoutRect, u64)>>,
    gone_at: Cell<Option<Instant>>,
}

/// One element that appears on two screens. Give the same handle to the
/// [`Md3Animated`] on each: when the new one is laid out for the first time, it
/// starts at the place of the old one and glides to its own.
///
/// Optional by construction: without a handle, screens change as they always did.
#[derive(Debug, Clone)]
pub struct SharedElement(Rc<SharedState>);

impl PartialEq for SharedElement {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Default for SharedElement {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedElement {
    /// A new element, with the timing of [`LayoutTransition::new`].
    pub fn new() -> Self {
        Self(Rc::new(SharedState {
            transition: LayoutTransition::new(),
            window: SHARED_ELEMENT_WINDOW,
            last: Cell::new(None),
            gone_at: Cell::new(None),
        }))
    }

    fn change(mut self, apply: impl FnOnce(&mut SharedState)) -> Self {
        if let Some(inner) = Rc::get_mut(&mut self.0) {
            apply(inner);
        }
        self
    }

    /// Seconds of the flight.
    #[must_use]
    pub fn with_duration(self, seconds: f32) -> Self {
        self.change(|inner| {
            inner.transition = std::mem::take(&mut inner.transition).with_duration(seconds);
        })
    }

    /// The curve of the flight.
    #[must_use]
    pub fn with_ease(self, ease: Ease) -> Self {
        self.change(|inner| {
            inner.transition = std::mem::take(&mut inner.transition).with_ease(ease);
        })
    }

    /// What to do under reduced motion; a short fade in place by default.
    #[must_use]
    pub fn with_reduced_motion_policy(self, policy: ReducedMotion) -> Self {
        self.change(|inner| {
            inner.transition =
                std::mem::take(&mut inner.transition).with_reduced_motion_policy(policy);
        })
    }

    /// How long, in seconds, a closed screen's element can still start a
    /// flight (1 s by default), so a much later visit does not fly from an
    /// old place.
    #[must_use]
    pub fn with_window(self, seconds: f32) -> Self {
        self.change(|inner| inner.window = seconds.max(0.0))
    }

    /// Where the element was last laid out, in the window; `None` before it
    /// is on screen.
    pub fn place(&self) -> Option<LayoutRect> {
        self.0.last.get().map(|(rect, _)| rect)
    }

    /// The place to fly from, if another element left one recently enough.
    fn source_for(&self, me: u64) -> Option<LayoutRect> {
        let (rect, owner) = self.0.last.get()?;
        if owner == me {
            return None;
        }
        let fresh = self.0.gone_at.get().is_none_or(|gone| {
            let waited = Instant::now().duration_since(gone).as_secs_f32();
            self.0.window > 0.0 && waited <= self.0.window
        });
        fresh.then_some(rect)
    }

    fn publish(&self, rect: LayoutRect, me: u64) {
        self.0.last.set(Some((rect, me)));
        self.0.gone_at.set(None);
    }

    fn release(&self, me: u64) {
        if self.0.last.get().is_some_and(|(_, owner)| owner == me) {
            self.0.gone_at.set(Some(Instant::now()));
        }
    }
}

/// Shared elements by name, for lists where each item has its own.
#[derive(Debug, Clone, Default)]
pub struct SharedElementGroup(Rc<RefCell<HashMap<String, SharedElement>>>);

impl SharedElementGroup {
    /// An empty group.
    pub fn new() -> Self {
        Self::default()
    }

    /// The element of this `key`, the same one every time.
    pub fn element(&self, key: impl Into<String>) -> SharedElement {
        self.0.borrow_mut().entry(key.into()).or_default().clone()
    }
}

/// Wraps a widget and applies [`MotionProps`] to it.
pub struct Md3Animated {
    pub(crate) container: FlexContainer,
    props: MotionProps,
    pivot: [f32; 2],
    base_style: FlexDivStyle,
    paint_watch: Watch,
    layout_watch: Watch,
    retained: Retained,
    effects: Option<Arc<GroupEffects>>,
    rect: Cell<LayoutRect>,
    layout_boxes: iron_engine_core::core::widget::SubtreeBoxes,
    fade: Option<Tween<f32>>,
    fade_opacity: f32,
    seen_fades: u32,
    animating: bool,
    transition: Option<LayoutTransition>,
    shared: Option<SharedElement>,
    /// Where the last layout put the widget, while a transition watches it.
    last_rect: Option<LayoutRect>,
    seen_epoch: u64,
    flip: Option<Tween<FlipPose>>,
    flip_pose: FlipPose,
    enter_pending: bool,
    /// Its style before leaving, kept in case it comes back.
    exit_restore: Option<FlexDivStyle>,
    exit_done: bool,
    /// A glide starts during layout, when the host may have nothing to tick.
    host_wake: Option<HostWake>,
    draggable: Option<crate::gesture::Draggable>,
    /// Unique per widget instance.
    instance: u64,
}

fn next_instance() -> u64 {
    iron_thread_store::thread_store! { static NEXT: Cell<u64> = const { Cell::new(0) } }
    NEXT.with(|next| {
        next.set(next.get() + 1);
        next.get()
    })
}

impl std::fmt::Debug for Md3Animated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Animated")
            .field("id", &self.container.id())
            .field("flip_pose", &self.flip_pose)
            .field("exiting", &self.exit_restore.is_some())
            .finish_non_exhaustive()
    }
}

impl Drop for Md3Animated {
    fn drop(&mut self) {
        if let Some(shared) = &self.shared {
            shared.release(self.instance);
        }
    }
}

impl Md3Animated {
    /// Applies `props` to `content`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(props: MotionProps, content: impl Widget + 'static) -> Self {
        Self::boxed(props, Box::new(content))
    }

    /// Applies `props` to a widget that is already boxed.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn boxed(props: MotionProps, content: Box<dyn Widget>) -> Self {
        let retained = Retained::new();
        let (paint_watch, layout_watch) = Self::watches(&props, retained.handle());
        let seen_fades = props.env.fade_requests.get_untracked();
        let mut container = FlexContainer::col();
        container.children.push(content);
        Self {
            base_style: container.style.clone(),
            container,
            props,
            pivot: [0.5, 0.5],
            paint_watch,
            layout_watch,
            retained,
            effects: None,
            rect: Cell::new(LayoutRect::default()),
            layout_boxes: iron_engine_core::core::widget::SubtreeBoxes::new(),
            fade: None,
            fade_opacity: 1.0,
            seen_fades,
            animating: false,
            transition: None,
            shared: None,
            last_rect: None,
            seen_epoch: 0,
            flip: None,
            flip_pose: FLIP_REST,
            enter_pending: false,
            exit_restore: None,
            exit_done: false,
            host_wake: None,
            draggable: None,
            instance: next_instance(),
        }
    }

    fn watches(props: &MotionProps, flags: DirtyFlags) -> (Watch, Watch) {
        let reads = props.clone();
        let paint_flags = flags.clone();
        let paint = Watch::new(move || {
            let _ = (
                reads.x.signal.try_get(),
                reads.y.signal.try_get(),
                reads.scale_x.signal.try_get(),
                reads.scale_y.signal.try_get(),
                reads.rotation.signal.try_get(),
                reads.opacity.signal.try_get(),
                reads.reveal.signal.try_get(),
                reads.filter.signal.try_get(),
                reads.env.fade_requests.try_get(),
            );
            paint_flags.mark(Dirty::PAINT | Dirty::TICK);
        });
        let reads = props.clone();
        let layout = Watch::new(move || {
            let _ = (reads.width.signal.try_get(), reads.height.signal.try_get());
            flags.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TICK);
        });
        (paint, layout)
    }

    /// Sets the style of the wrapper (builder).
    #[must_use]
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.set_layout_style(style);
        self
    }

    /// Replaces the style of the wrapper. While it is leaving a layout the
    /// new style waits and applies if the exit is cancelled.
    pub fn set_layout_style(&mut self, style: FlexDivStyle) {
        if self.exit_restore.is_some() {
            self.exit_restore = Some(style);
            return;
        }
        self.base_style = style.clone();
        self.container.style = style;
        self.retained.mark(Dirty::ALL);
    }

    /// Point that scale and rotation turn around, as fractions of the box (builder).
    #[must_use]
    pub fn with_pivot(mut self, pivot: [f32; 2]) -> Self {
        self.pivot = pivot;
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// The properties of this widget.
    pub fn props(&self) -> &MotionProps {
        &self.props
    }

    /// Glides between layouts according to `transition` (builder).
    #[must_use]
    pub fn with_layout_transition(mut self, transition: &LayoutTransition) -> Self {
        self.seen_epoch = transition.0.epoch.get();
        self.transition = Some(transition.clone());
        self
    }

    /// Lets the user move this widget (builder).
    #[must_use]
    pub fn with_draggable(mut self, draggable: &crate::gesture::Draggable) -> Self {
        self.draggable = Some(draggable.clone());
        self
    }

    /// Takes part in a flight between screens (builder).
    #[must_use]
    pub fn with_shared_element(mut self, shared: &SharedElement) -> Self {
        self.shared = Some(shared.clone());
        self
    }

    /// The wrapped widget.
    pub fn content_mut(&mut self) -> Option<&mut (dyn Widget + 'static)> {
        self.container
            .children_mut()
            .first_mut()
            .map(|c| c.as_mut())
    }

    /// Starts from the transition's enter pose on its first layout.
    pub fn animate_enter(&mut self) {
        self.enter_pending = true;
    }

    /// Leaves the layout flow and plays the exit pose where it stands.
    /// `parent_origin` is the top-left corner of the parent in the same space
    /// as the widget's own measured box.
    pub fn animate_exit(&mut self, parent_origin: [f32; 2]) {
        let Some(transition) = self.transition.clone() else {
            self.exit_done = true;
            return;
        };
        let rect = self.props.measured();
        let mut style = self.base_style.clone();
        self.exit_restore = Some(std::mem::replace(&mut self.base_style, style.clone()));
        style.position = LayoutPosition::Absolute;
        style.inset_left = CssValue::Dp(rect.x - parent_origin[0]);
        style.inset_top = CssValue::Dp(rect.y - parent_origin[1]);
        style.width = CssValue::Dp(rect.width);
        style.height = CssValue::Dp(rect.height);
        self.base_style = style.clone();
        self.container.style = style;
        self.container.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TICK);

        let end = transition.0.exit.flip(rect);
        if self.props.env.reduced.get() {
            if transition.0.policy == ReducedMotion::JumpToEnd {
                self.exit_done = true;
                return;
            }
            let mut fade = self.flip_pose;
            fade[4] = 0.0;
            self.play_flip(self.flip_pose, fade, REDUCED_MOTION_FADE, Ease::linear());
        } else {
            self.play_flip(
                self.flip_pose,
                end,
                transition.0.duration,
                transition.0.ease.clone(),
            );
        }
    }

    /// Comes back into the layout after [`animate_exit`](Self::animate_exit).
    pub fn cancel_exit(&mut self) {
        let Some(style) = self.exit_restore.take() else {
            return;
        };
        self.base_style = style.clone();
        self.container.style = style;
        self.container.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
        self.exit_done = false;
        let (duration, ease) = self
            .transition
            .as_ref()
            .map_or((0.0, Ease::linear()), |t| (t.0.duration, t.0.ease.clone()));
        self.play_flip(self.flip_pose, FLIP_REST, duration, ease);
    }

    /// Whether it is on its way out of a layout.
    pub fn is_exiting(&self) -> bool {
        self.exit_restore.is_some()
    }

    /// Whether the exit has played to its end.
    pub fn is_exit_finished(&self) -> bool {
        self.exit_done
    }

    fn play_flip(&mut self, from: FlipPose, to: FlipPose, duration: f32, ease: Ease) {
        self.flip_pose = from;
        self.flip = Some(
            Tween::from_to(from, to)
                .with_duration(duration)
                .with_ease(ease),
        );
        self.retained.mark(Dirty::PAINT | Dirty::TICK);
        if let Some(wake) = &self.host_wake {
            wake();
        }
    }

    /// Plays from `old` (with whatever glide is under way) to the box in `new`.
    fn fly_from(&mut self, old: LayoutRect, new: LayoutRect, transition: &LayoutTransition) {
        let [dx, dy, sx, sy, opacity] = self.flip_pose;
        if self.props.env.reduced.get() {
            if transition.0.policy == ReducedMotion::ShortFade {
                self.play_flip(
                    [0.0, 0.0, 1.0, 1.0, 0.0],
                    FLIP_REST,
                    REDUCED_MOTION_FADE,
                    Ease::linear(),
                );
            }
            return;
        }
        let (scale_x, scale_y) = if transition.0.scale && new.width > 0.0 && new.height > 0.0 {
            (old.width * sx / new.width, old.height * sy / new.height)
        } else {
            (1.0, 1.0)
        };
        self.play_flip(
            [
                old.x + dx - new.x,
                old.y + dy - new.y,
                scale_x,
                scale_y,
                opacity,
            ],
            FLIP_REST,
            transition.0.duration,
            transition.0.ease.clone(),
        );
    }

    fn play_enter(&mut self, rect: LayoutRect, transition: &LayoutTransition) {
        if self.props.env.reduced.get() {
            if transition.0.policy == ReducedMotion::ShortFade {
                self.play_flip(
                    [0.0, 0.0, 1.0, 1.0, 0.0],
                    FLIP_REST,
                    REDUCED_MOTION_FADE,
                    Ease::linear(),
                );
            }
            return;
        }
        self.play_flip(
            transition.0.enter.flip(rect),
            FLIP_REST,
            transition.0.duration,
            transition.0.ease.clone(),
        );
    }

    /// Starts whatever the layout that just finished calls for.
    fn after_layout(&mut self, rect: LayoutRect) {
        if self.is_exiting() {
            return;
        }
        let first = self.last_rect.is_none();
        if first && self.enter_pending {
            self.enter_pending = false;
            if let Some(transition) = self.transition.clone() {
                self.play_enter(rect, &transition);
            }
        }
        if first {
            if let Some(shared) = self.shared.clone() {
                if let Some(source) = shared.source_for(self.instance) {
                    let transition = shared.0.transition.clone();
                    self.fly_from(source, rect, &transition);
                }
            }
        }
        if let Some(transition) = self.transition.clone() {
            let epoch = transition.0.epoch.get();
            if epoch != self.seen_epoch {
                self.seen_epoch = epoch;
                if let Some(old) = self.last_rect.filter(|old| *old != rect) {
                    self.fly_from(old, rect, &transition);
                }
            }
        }
        if let Some(shared) = &self.shared {
            shared.publish(rect, self.instance);
        }
        self.last_rect = Some(rect);
    }

    fn flip_matrix(&self, rect: LayoutRect) -> Affine2 {
        let [dx, dy, sx, sy, _] = self.flip_pose;
        Affine2::scale(sx, sy)
            .then(Affine2::translation(dx, dy))
            .around(rect.x, rect.y)
    }

    fn matrix_at(&self, rect: LayoutRect) -> Affine2 {
        let own = self.props.matrix().around(
            rect.x + rect.width * self.pivot[0],
            rect.y + rect.height * self.pivot[1],
        );
        if self.flip_pose == FLIP_REST {
            own
        } else {
            own.then(self.flip_matrix(rect))
        }
    }

    fn opacity(&self) -> f32 {
        let opacity = self.props.opacity.get();
        (if opacity.is_finite() { opacity } else { 0.0 }).clamp(0.0, 1.0)
            * self.fade_opacity
            * self.flip_pose[4].clamp(0.0, 1.0)
    }

    /// Rebuilds the filter and clip from the current values.
    fn sync_effects(&mut self) {
        let filters = self.props.filter.get().filters();
        let reveal = self.props.reveal.get();
        let mask = (reveal != [0.0; 4]).then(|| {
            let size = self.props.measured();
            let [left, top, right, bottom] = reveal.map(|side| side.clamp(0.0, 1.0));
            let x0 = size.width * left;
            let y0 = size.height * top;
            let x1 = size.width * (1.0 - right).max(left);
            let y1 = size.height * (1.0 - bottom).max(top);
            BoxMask::Path(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]].into())
        });
        self.effects = (!filters.is_empty() || mask.is_some()).then(|| {
            Arc::new(GroupEffects {
                filters,
                mask,
                ..GroupEffects::default()
            })
        });
    }

    /// Starts the fade asked for by a property that jumped.
    fn sync_fade(&mut self) {
        let requests = self.props.env.fade_requests.get_untracked();
        if requests != self.seen_fades {
            self.seen_fades = requests;
            self.fade_opacity = 0.0;
            self.fade = Some(
                Tween::from_to(0.0, 1.0)
                    .with_duration(REDUCED_MOTION_FADE)
                    .with_ease(Ease::linear()),
            );
        }
    }

    /// Applies the size signals to the style.
    fn sync_size(&mut self) {
        let dimension = |value: f32, base: &CssValue| {
            if value.is_nan() {
                base.clone()
            } else {
                CssValue::Dp(value.max(0.0))
            }
        };
        let width = dimension(self.props.width.get(), &self.base_style.width);
        let height = dimension(self.props.height.get(), &self.base_style.height);
        if self.container.style.width != width || self.container.style.height != height {
            self.container.style.width = width;
            self.container.style.height = height;
            self.container.mark_dirty(Dirty::LAYOUT);
        }
    }

    fn note_reduced(&mut self, reduced: bool) {
        if self.props.env.reduced.replace(reduced) != reduced {
            self.retained.mark(Dirty::PAINT);
        }
    }
}

impl Widget for Md3Animated {
    iron_engine_core::delegate_widget! {
        container;
        fn dirty_flags(&self) -> Option<&DirtyFlags> {
            Some(self.retained.flags())
        }
        fn retained_layout(&self) -> bool {
            true
        }
        fn layout_clean(&self) -> bool {
            self.retained.is_clean() && self.container.layout_clean()
        }
        fn tick_idle(&self) -> bool {
            !self.animating
                && !self
                    .draggable
                    .as_ref()
                    .is_some_and(|d| d.needs_frames() || d.label_pending())
                && !self.retained.flags().needs_tick()
                && self.container.tick_idle()
        }
        /// It paints nothing of its own (`render` is empty): its
        /// transform, opacity and effects are applied by the paint walk, which
        /// never copies a transformed subtree. It was repainted every frame,
        /// which kept every ancestor from copying its subtree whole.
        fn retains_paint(&self) -> bool {
            true
        }
        fn set_wakeup_notifier(&mut self, wake: HostWake) {
            self.host_wake = Some(wake.clone());
            if let Some(draggable) = &self.draggable {
                draggable.set_wake(wake.clone());
            }
            self.paint_watch.set_wake(wake.clone());
            self.layout_watch.set_wake(wake.clone());
            self.container.set_wakeup_notifier(wake);
        }
        fn requires_ordered_paint(&self) -> bool {
            self.effects.is_some()
                || self.opacity() != 1.0
                || self.props.matrix() != Affine2::IDENTITY
                || self.flip_pose != FLIP_REST
                || self.container.requires_ordered_paint()
        }
        fn paint_effects(&self) -> Option<&Arc<GroupEffects>> {
            self.effects.as_ref().or(self.container.paint_effects())
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            if let Some(reduced) = engine.reduced_motion {
                self.note_reduced(reduced);
            }
            self.sync_size();
            let node = self.container.laid_out(engine, ctx);
            self.retained.flags().clear(Dirty::LAYOUT);
            node
        }
        fn is_hit_testable(&self) -> bool {
            self.draggable.is_some()
        }
        fn is_focusable(&self) -> bool {
            self.draggable.is_some()
        }
        fn active_capture_widget(&self) -> Option<WidgetId> {
            if self.draggable.as_ref().is_some_and(|d| d.is_dragging()) {
                return Some(self.id());
            }
            self.container.active_capture_widget()
        }
        fn accessibility_node(
            &self,
            rect: LayoutRect,
        ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
            self.draggable
                .as_ref()
                .map(|d| d.accessibility_node(self.id(), rect))
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &ThemeManager,
            _: &mut Vec<GpuPrimitiveInstance>,
        ) {
        }
        fn paint_transform(&self, rect: LayoutRect) -> Affine2 {
            self.rect.set(rect);
            self.matrix_at(rect)
        }
        fn paint_opacity(&self) -> f32 {
            self.opacity()
        }
        fn last_paint_transform(&self) -> Option<Affine2> {
            Some(self.matrix_at(self.rect.get()))
        }
        fn set_reduced_motion(&mut self, reduced: bool) {
            self.note_reduced(reduced);
            self.container.set_reduced_motion(reduced);
        }
        fn tick(&mut self, dt: f32) -> bool {
            let mut active = self.container.tick(dt);
            if let Some(draggable) = &self.draggable {
                active |= draggable.tick(dt);
                if draggable.sync_label() {
                    self.retained.mark(Dirty::PAINT);
                }
            }
            let pending = self.paint_watch.take() | self.layout_watch.take();
            self.sync_fade();
            if pending {
                self.sync_effects();
            }
            if let Some(fade) = &mut self.fade {
                let running = fade.tick(dt);
                self.fade_opacity = *fade.value();
                self.retained.mark(Dirty::PAINT);
                if running {
                    active = true;
                } else {
                    self.fade = None;
                }
            }
            if let Some(flip) = &mut self.flip {
                let running = flip.tick(dt);
                self.flip_pose = *flip.value();
                self.retained.mark(Dirty::PAINT);
                if running {
                    active = true;
                } else {
                    self.flip = None;
                    if self.is_exiting() {
                        self.exit_done = true;
                    } else {
                        self.flip_pose = FLIP_REST;
                    }
                }
            }
            self.animating = active;
            active
        }
        fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
            // Every layout descendant, not only the semantic ones. A
            // widget such as `Md3DataGrid` reads the boxes of layout children
            // that are not semantic nodes (its header row and body); with the
            // semantic tree alone it never learned where they were and drew
            // nothing.
            self.layout_boxes.collect(&self.container, boxes);
            self.container.prepare_layout(boxes)
        }
        /// The content's boxes move with this widget's box where it is
        /// in this frame (`boxes`), not where it was last painted: in a frame
        /// where a scroll and a layout came together, the last paint was before
        /// the scroll and the content was drawn one scroll step behind.
        fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
            if let Some(rect) = self.layout_boxes.get(self.id()) {
                let size_changed = {
                    let old = self.props.measured.replace(rect);
                    old.width != rect.width || old.height != rect.height
                };
                if size_changed && self.props.reveal.get() != [0.0; 4] {
                    self.sync_effects();
                }
                self.after_layout(rect);
            }
            self.layout_boxes
                .update_content(self.id(), boxes, self.rect.get(), &mut self.container);
        }
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            rect: LayoutRect,
        ) -> EventResponse {
            if self.is_exiting() {
                return EventResponse::Ignored;
            }
            if let Some(draggable) = self.draggable.clone() {
                match draggable.handle(target == self.id(), event) {
                    crate::gesture::DragEffect::Pass => {}
                    crate::gesture::DragEffect::Consume => return EventResponse::Consumed,
                    crate::gesture::DragEffect::Claim => {
                        let cancel = DomEvent::new(DomEventKind::PointerCancel);
                        let _ = self
                            .container
                            .dispatch_event_to_target(target, &cancel, rect);
                        return EventResponse::Consumed;
                    }
                }
            }
            let matrix = self.matrix_at(self.rect.get());
            // Keyboard and focus reach the content even under a singular matrix.
            let positional = matches!(
                event.kind,
                DomEventKind::PointerDown { .. }
                    | DomEventKind::PointerUp { .. }
                    | DomEventKind::PointerMove { .. }
                    | DomEventKind::Pinch { .. }
                    | DomEventKind::Wheel { .. }
                    | DomEventKind::Click
                    | DomEventKind::DoubleClick
                    | DomEventKind::PointerEnter
            );
            // Events arrive after a paint: the painted box is where the content is.
            let rect = self.layout_boxes.at_paint(self.id(), target, self.rect.get(), rect);
            let Some(inverse) = matrix
                .inverse()
                .filter(|_| !positional || self.opacity() > 0.0)
            else {
                if positional {
                    return EventResponse::Ignored;
                }
                return self.container.dispatch_event_to_target(target, event, rect);
            };
            let mut local = event.clone();
            let [x, y] = inverse.point(event.client_x, event.client_y);
            local.client_x = x;
            local.client_y = y;
            match &mut local.kind {
                DomEventKind::PointerDown { x: ex, y: ey, .. }
                | DomEventKind::PointerUp { x: ex, y: ey, .. }
                | DomEventKind::PointerMove { x: ex, y: ey }
                | DomEventKind::Pinch { x: ex, y: ey, .. } => {
                    *ex = x;
                    *ey = y;
                }
                DomEventKind::Wheel { delta_x, delta_y } => {
                    let [a, b, c, d, _, _] = inverse.0;
                    let (dx, dy) = (*delta_x, *delta_y);
                    *delta_x = a * dx + c * dy;
                    *delta_y = b * dx + d * dy;
                }
                _ => {}
            }
            self.container
                .dispatch_event_to_target(target, &local, rect)
        }
    }
}

type ScopeBuild = Box<dyn FnMut(&MotionScope)>;

enum Condition {
    Always,
    Media(MediaQuery),
    ReducedMotion(bool),
}

/// One animation of a scope, with what tools know it by.
struct ScopeItem {
    id: u64,
    name: String,
    playable: Box<dyn Playable>,
}

impl ScopeItem {
    fn info(&self) -> AnimationInfo {
        let inspect = self.playable.inspect();
        let state = if self.playable.is_active() {
            AnimationState::Playing
        } else if self.playable.is_held() {
            AnimationState::Paused
        } else {
            AnimationState::Finished
        };
        AnimationInfo {
            id: self.id,
            name: self.name.clone(),
            kind: inspect.as_ref().map_or("animation", |i| i.kind),
            state,
            time: inspect.as_ref().map_or(0.0, |i| i.time),
            duration: inspect.as_ref().map_or(0.0, |i| i.duration),
            speed: self.playable.speed() as f32,
            seekable: inspect.is_some(),
            labels: inspect.map(|i| i.labels).unwrap_or_default(),
        }
    }

    fn control(&mut self, command: AnimationCommand) -> bool {
        match command {
            AnimationCommand::Seek(time) => self.playable.scrub_to(time),
            AnimationCommand::SetPaused(paused) => self.playable.set_held(paused),
            AnimationCommand::SetSpeed(speed) => self.playable.set_speed(speed),
        }
    }
}

struct ScopeInner {
    items: RefCell<Vec<ScopeItem>>,
    /// Added since the last tick, so a callback can add safely during one.
    pending: RefCell<Vec<ScopeItem>>,
    /// Already in the list of animations tools can see.
    registered: Cell<bool>,
    reduced: Cell<bool>,
    busy: Cell<bool>,
    wake: RefCell<Option<HostWake>>,
    /// The marks of the view that ticks this scope ([`MotionScope::view`]).
    /// `busy` is read by its `tick_idle`, so turning it on must also mark:
    /// otherwise the containers above keep their cached idleness and the
    /// scheduler never ticks the view again (a resume did nothing).
    view_flags: RefCell<Option<iron_engine_core::core::dirty::DirtyFlags>>,
    condition: Condition,
    build: RefCell<Option<ScopeBuild>>,
    matched: Cell<bool>,
}

impl ScopeInner {
    fn poke(&self) {
        self.busy.set(true);
        if let Some(flags) = self.view_flags.borrow().as_ref() {
            flags.mark(iron_engine_core::core::dirty::Dirty::TICK);
        }
        let wake = self.wake.borrow().clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

impl AnimationSource for ScopeInner {
    fn list_animations(&self, out: &mut Vec<AnimationInfo>) {
        let items = self.items.borrow();
        let pending = self.pending.borrow();
        out.extend(items.iter().chain(pending.iter()).map(ScopeItem::info));
    }

    fn control_animation(&self, id: u64, command: AnimationCommand) -> bool {
        let mut items = self.items.borrow_mut();
        let mut pending = self.pending.borrow_mut();
        let found = items
            .iter_mut()
            .chain(pending.iter_mut())
            .find(|item| item.id == id)
            .is_some_and(|item| item.control(command));
        drop((items, pending));
        if found {
            self.poke();
        }
        found
    }

    fn wake_animations(&self) {
        if self.items.borrow().iter().any(|i| i.playable.is_active())
            || !self.pending.borrow().is_empty()
        {
            self.poke();
        }
    }
}

/// A group of animations with one owner: it ticks them, follows the reduced
/// motion preference and undoes them all together.
///
/// Mount it with [`view`](Self::view). When that widget goes away, as on
/// leaving a page, everything goes back to how it was. Clones share the scope.
#[derive(Clone)]
pub struct MotionScope(Rc<ScopeInner>);

impl std::fmt::Debug for MotionScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MotionScope")
            .field("busy", &self.0.busy.get())
            .finish_non_exhaustive()
    }
}

impl Default for MotionScope {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionScope {
    fn with_condition(condition: Condition, build: Option<ScopeBuild>) -> Self {
        Self(Rc::new(ScopeInner {
            items: RefCell::default(),
            pending: RefCell::default(),
            registered: Cell::new(false),
            reduced: Cell::new(false),
            busy: Cell::new(false),
            wake: RefCell::default(),
            view_flags: RefCell::default(),
            condition,
            build: RefCell::new(build),
            matched: Cell::new(false),
        }))
    }

    /// An empty scope.
    pub fn new() -> Self {
        Self::with_condition(Condition::Always, None)
    }

    /// A scope that runs `build` while `query` matches the window, and is
    /// undone when it stops matching.
    pub fn when(query: MediaQuery, build: impl FnMut(&MotionScope) + 'static) -> Self {
        Self::with_condition(Condition::Media(query), Some(Box::new(build)))
    }

    /// A scope that runs `build` while the reduced motion preference is `reduced`,
    /// and is undone when it changes.
    pub fn when_reduced_motion(reduced: bool, build: impl FnMut(&MotionScope) + 'static) -> Self {
        Self::with_condition(Condition::ReducedMotion(reduced), Some(Box::new(build)))
    }

    /// Takes charge of an animation.
    pub fn add(&self, animation: impl Playable + 'static) {
        self.add_named("", animation);
    }

    /// Takes charge of an animation that tools (the inspector, the MCP server)
    /// show under `name`.
    pub fn add_named(&self, name: impl Into<String>, mut animation: impl Playable + 'static) {
        animation.apply_reduced_motion(self.0.reduced.get());
        if !self.0.registered.replace(true) {
            let weak: std::rc::Weak<dyn AnimationSource> =
                Rc::downgrade(&self.0) as std::rc::Weak<ScopeInner>;
            register_animation_source(weak);
        }
        self.0.pending.borrow_mut().push(ScopeItem {
            id: next_animation_id(),
            name: name.into(),
            playable: Box::new(animation),
        });
        self.poke();
    }

    /// A [`Follower`] writing to `value`, driven by this scope.
    pub fn follower<T>(&self, value: &MotionValue<T>, duration: f32, ease: Ease) -> Follower<T>
    where
        T: Interpolate + PartialEq + Default + 'static,
    {
        let signal = value.signal;
        let follower = Follower::new(value.get(), duration, ease).with_target(move |v: &T| {
            signal.set_if_changed(v.clone());
        });
        let scope = self.clone();
        follower.set_notify(move || scope.poke());
        self.add(follower.clone());
        follower
    }

    /// Takes charge of a scroll-driven animation and wakes up when it needs frames.
    pub fn drive<T: crate::scroll_timeline::ScrollDriven>(&self, driven: &T) {
        let scope = self.clone();
        driven.set_notify(Rc::new(move || scope.poke()));
        self.add(driven.clone());
    }

    fn poke(&self) {
        self.0.poke();
    }

    /// Whether an animation in this scope still needs frames.
    pub fn is_busy(&self) -> bool {
        self.0.busy.get()
    }

    /// Advances everything by `dt` seconds; `false` when no more frames are needed.
    pub fn tick(&self, dt: f32) -> bool {
        let mut items = std::mem::take(&mut *self.0.items.borrow_mut());
        items.append(&mut self.0.pending.borrow_mut());
        let mut active = false;
        for item in &mut items {
            active |= item.playable.tick(dt);
        }
        // Added by a callback while ticking.
        items.append(&mut self.0.pending.borrow_mut());
        // At global speed 0 nothing moves: no frames until the speed comes back.
        active |= global_time_scale() > 0.0 && items.iter().any(|item| item.playable.is_active());
        *self.0.items.borrow_mut() = items;
        self.0.busy.set(active);
        active
    }

    /// Stops everything and restores every value, newest first.
    pub fn revert(&self) {
        let mut items = std::mem::take(&mut *self.0.items.borrow_mut());
        items.append(&mut self.0.pending.borrow_mut());
        for item in items.iter_mut().rev() {
            item.playable.revert_all();
        }
        self.0.busy.set(false);
    }

    /// Stops everything, leaving the values where they are, and forgets it all.
    pub fn kill(&self) {
        let mut items = std::mem::take(&mut *self.0.items.borrow_mut());
        items.append(&mut self.0.pending.borrow_mut());
        for item in &mut items {
            item.playable.kill_all();
        }
        self.0.busy.set(false);
    }

    /// Forgets finished animations, keeping the values they reached. For a
    /// long-lived scope that keeps starting new ones.
    pub fn clear_finished(&self) {
        self.0
            .items
            .borrow_mut()
            .retain(|item| item.playable.is_active());
    }

    fn set_reduced_motion(&self, reduced: bool) {
        if self.0.reduced.replace(reduced) == reduced {
            return;
        }
        for item in self.0.items.borrow_mut().iter_mut() {
            item.playable.apply_reduced_motion(reduced);
        }
        if let Condition::ReducedMotion(wanted) = self.0.condition {
            self.apply_match(reduced == wanted);
        }
    }

    fn apply_match(&self, matches: bool) {
        if self.0.matched.replace(matches) == matches {
            return;
        }
        if matches {
            // Taken out while it runs: `build` receives this scope.
            let build = self.0.build.borrow_mut().take();
            if let Some(mut build) = build {
                build(self);
                *self.0.build.borrow_mut() = Some(build);
            }
        } else {
            self.revert();
        }
    }

    fn evaluate(&self, ctx: &CssContext, dark: bool, high_contrast: bool) {
        match &self.0.condition {
            Condition::Always => {}
            Condition::Media(query) => {
                self.apply_match(query.matches(ctx, dark, high_contrast));
            }
            Condition::ReducedMotion(wanted) => {
                self.apply_match(self.0.reduced.get() == *wanted);
            }
        }
    }

    /// The widget that runs this scope: put `content` inside it.
    pub fn view(&self, content: impl Widget + 'static) -> Md3MotionScope {
        let retained = Retained::new();
        *self.0.view_flags.borrow_mut() = Some(retained.flags().clone());
        Md3MotionScope {
            container: FlexContainer::col().with_child(content),
            scope: self.clone(),
            retained,
            dark: Cell::new(false),
            high_contrast: Cell::new(false),
            last_theme: None,
        }
    }
}

/// Runs a [`MotionScope`] and reverts it when dropped.
#[derive(Debug)]
pub struct Md3MotionScope {
    container: FlexContainer,
    scope: MotionScope,
    retained: Retained,
    dark: Cell<bool>,
    high_contrast: Cell<bool>,
    last_theme: Option<(bool, bool)>,
}

impl Md3MotionScope {
    /// Sets the style of the wrapper, for content that sizes itself against
    /// its parent, such as a scroll view (builder).
    #[must_use]
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.container.style = style;
        self.container.mark_dirty(Dirty::LAYOUT);
        self
    }
}

impl Drop for Md3MotionScope {
    fn drop(&mut self) {
        self.scope.revert();
    }
}

impl Widget for Md3MotionScope {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean() && self.container.layout_clean()
    }
    fn tick_idle(&self) -> bool {
        !self.scope.is_busy() && !self.retained.flags().needs_tick() && self.container.tick_idle()
    }
    fn id(&self) -> WidgetId {
        self.container.id()
    }
    fn set_wakeup_notifier(&mut self, wake: HostWake) {
        *self.scope.0.wake.borrow_mut() = Some(wake.clone());
        self.container.set_wakeup_notifier(wake);
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.scope.set_reduced_motion(reduced);
        self.container.set_reduced_motion(reduced);
    }
    fn requires_ordered_paint(&self) -> bool {
        self.container.requires_ordered_paint()
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        if let Some(reduced) = engine.reduced_motion {
            self.scope.set_reduced_motion(reduced);
        }
        self.last_theme = Some((self.dark.get(), self.high_contrast.get()));
        self.scope
            .evaluate(ctx, self.dark.get(), self.high_contrast.get());
        let node = self.container.laid_out(engine, ctx);
        self.retained.flags().clear(Dirty::LAYOUT);
        node
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.container.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.container.children_mut()
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        theme: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.dark.set(theme.is_dark());
        self.high_contrast
            .set(theme.contrast() == md3_design::color::ContrastLevel::High);
    }
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        self.container.prepare_layout(boxes)
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        self.container.update_layout_boxes(boxes);
    }
    fn tick(&mut self, dt: f32) -> bool {
        // A theme change seen at paint re-evaluates the query in the next layout.
        if self
            .last_theme
            .is_some_and(|t| t != (self.dark.get(), self.high_contrast.get()))
        {
            self.retained.mark(Dirty::LAYOUT);
        }
        if let Condition::ReducedMotion(wanted) = self.scope.0.condition {
            self.scope.apply_match(self.scope.0.reduced.get() == wanted);
        }
        let scope = self.scope.tick(dt);
        let children = self.container.tick(dt);
        scope || children
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        self.container.dispatch_event_to_target(target, event, rect)
    }
}
