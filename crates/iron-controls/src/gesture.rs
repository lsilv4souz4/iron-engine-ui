//! Moving widgets by hand, and one observer for every kind of input.
//!
//! [`Draggable`] drags, throws and snaps the position of a widget, and moves it
//! from the keyboard too. [`GestureObserver`] turns wheel, touch, mouse and
//! scrolling into one stream of movements with the same directions.

use crate::animate::{Md3Animated, MotionProps};
use crate::prelude::*;
use crate::widget_kit::expressive_support::{KEY_DOWN, KEY_ESCAPE, KEY_LEFT, KEY_RIGHT, KEY_UP};
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::prop::HostWake;
use iron_engine_core::core::scroll_controller::ScrollState;
use iron_engine_core::core::widget::FlexContainer;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::{LayoutEngine, NodeId};
use md3_design::motion::{
    DragAxis, DragGate, DragGateState, Inertia, InertiaBounds, InertiaSnap, VelocityTracker,
};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// Distance a press has to travel to count as a drag, in dp.
const DEFAULT_SLOP: f32 = 4.0;
/// Distance an arrow key moves the item, in dp.
const DEFAULT_KEY_STEP: f32 = 16.0;
/// Below this speed, in dp/s, a release is not a throw.
const THROW_SPEED: f32 = 20.0;

#[derive(Clone, Copy)]
struct Session {
    pointer: [f32; 2],
    origin: [f32; 2],
    last: [f32; 2],
    dragging: bool,
    locked: Option<DragAxis>,
}

type Callback = Option<Box<dyn FnMut()>>;
type PointCallback = Option<Box<dyn FnMut([f32; 2])>>;

#[derive(Default)]
struct DragCallbacks {
    press: Callback,
    start: Callback,
    release: Callback,
    throw_complete: Callback,
    drag: PointCallback,
}

struct DragInner {
    props: MotionProps,
    axis: Cell<DragAxis>,
    bounds: Cell<Option<InertiaBounds>>,
    snap: RefCell<InertiaSnap>,
    inertia_enabled: Cell<bool>,
    friction: Cell<Option<f32>>,
    key_step: Cell<f32>,
    slop: Cell<f32>,
    label: RefCell<String>,
    /// The label's source when it is a signal or a computed value.
    label_bind: RefCell<Option<iron_engine_core::core::prop::Bind<String>>>,
    session: Cell<Option<Session>>,
    velocity: Cell<[VelocityTracker; 2]>,
    throw: RefCell<Option<Inertia>>,
    suppress_click: Cell<bool>,
    callbacks: RefCell<DragCallbacks>,
    wake: RefCell<Option<HostWake>>,
}

/// What the wrapper should do with an event after the drag has seen it.
pub(crate) enum DragEffect {
    /// Carry on as if there were no drag.
    Pass,
    /// Stop here.
    Consume,
    /// Stop here and cancel whatever the content started with this press.
    Claim,
}

/// Lets the user move a widget: drag it within limits, throw it so it lands on
/// a snap, or use the arrow keys.
///
/// It writes to the `x` and `y` of a [`MotionProps`]. Clones share the same drag.
///
/// ```no_run
/// use iron_controls::animate::MotionProps;
/// use iron_controls::gesture::Draggable;
/// use md3_design::motion::InertiaSnap;
///
/// let props = MotionProps::new();
/// let drag = Draggable::new(&props).with_snap(InertiaSnap::Grid([80.0, 80.0]));
/// ```
#[derive(Clone)]
pub struct Draggable(Rc<DragInner>);

impl std::fmt::Debug for Draggable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Draggable")
            .field("dragging", &self.is_dragging())
            .field("throwing", &self.is_throwing())
            .finish_non_exhaustive()
    }
}

impl Draggable {
    /// Drags the position in `props`, freely, with throwing on.
    pub fn new(props: &MotionProps) -> Self {
        Self(Rc::new(DragInner {
            props: props.clone(),
            axis: Cell::new(DragAxis::Free),
            bounds: Cell::new(None),
            snap: RefCell::new(InertiaSnap::None),
            inertia_enabled: Cell::new(true),
            friction: Cell::new(None),
            key_step: Cell::new(DEFAULT_KEY_STEP),
            slop: Cell::new(DEFAULT_SLOP),
            label: RefCell::new(String::new()),
            label_bind: RefCell::new(None),
            session: Cell::new(None),
            velocity: Cell::new([VelocityTracker::default(); 2]),
            throw: RefCell::new(None),
            suppress_click: Cell::new(false),
            callbacks: RefCell::default(),
            wake: RefCell::new(None),
        }))
    }

    /// Which way it can go (builder).
    #[must_use]
    pub fn with_axis(self, axis: DragAxis) -> Self {
        self.0.axis.set(axis);
        self
    }

    /// The limits of the position (builder).
    #[must_use]
    pub fn with_bounds(self, bounds: InertiaBounds) -> Self {
        self.0.bounds.set(Some(bounds));
        self
    }

    /// Where a release comes to rest (builder).
    #[must_use]
    pub fn with_snap(self, snap: InertiaSnap) -> Self {
        *self.0.snap.borrow_mut() = snap;
        self
    }

    /// Whether a release keeps the speed of the hand; on by default. Off, it
    /// still glides to its snap (builder).
    #[must_use]
    pub fn with_inertia(self, enabled: bool) -> Self {
        self.0.inertia_enabled.set(enabled);
        self
    }

    /// Friction of a throw, per second; larger stops sooner (builder).
    #[must_use]
    pub fn with_friction(self, friction: f32) -> Self {
        self.0.friction.set(Some(friction));
        self
    }

    /// How far an arrow key moves it when there is no snap to step through (builder).
    #[must_use]
    pub fn with_keyboard_step(self, dp: f32) -> Self {
        self.0.key_step.set(dp.max(0.0));
        self
    }

    /// How far a press travels before it counts as a drag (builder).
    #[must_use]
    pub fn with_slop(self, dp: f32) -> Self {
        self.0.slop.set(dp.max(0.0));
        self
    }

    /// The name screen readers use for it: a fixed text or a signal it
    /// follows (builder).
    #[must_use]
    pub fn with_label(self, label: impl Into<iron_engine_core::core::prop::Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        *self.0.label.borrow_mut() = label;
        if let (Some(bind), Some(wake)) = (bind.as_ref(), self.0.wake.borrow().as_ref()) {
            bind.set_wake(wake.clone());
        }
        *self.0.label_bind.borrow_mut() = bind;
        self
    }

    /// Called on pressing it (builder).
    #[must_use]
    pub fn with_on_press(self, callback: impl FnMut() + 'static) -> Self {
        self.0.callbacks.borrow_mut().press = Some(Box::new(callback));
        self
    }

    /// Called when a press becomes a drag (builder).
    #[must_use]
    pub fn with_on_drag_start(self, callback: impl FnMut() + 'static) -> Self {
        self.0.callbacks.borrow_mut().start = Some(Box::new(callback));
        self
    }

    /// Called with the position at each step of a drag (builder).
    #[must_use]
    pub fn with_on_drag(self, callback: impl FnMut([f32; 2]) + 'static) -> Self {
        self.0.callbacks.borrow_mut().drag = Some(Box::new(callback));
        self
    }

    /// Called on letting go (builder).
    #[must_use]
    pub fn with_on_release(self, callback: impl FnMut() + 'static) -> Self {
        self.0.callbacks.borrow_mut().release = Some(Box::new(callback));
        self
    }

    /// Called when a throw has come to rest (builder).
    #[must_use]
    pub fn with_on_throw_complete(self, callback: impl FnMut() + 'static) -> Self {
        self.0.callbacks.borrow_mut().throw_complete = Some(Box::new(callback));
        self
    }

    /// The widget that shows `content` and takes the input.
    pub fn view(&self, content: impl Widget + 'static) -> Md3Animated {
        Md3Animated::new(self.0.props.clone(), content).with_draggable(self)
    }

    /// Whether the pointer is dragging it now.
    pub fn is_dragging(&self) -> bool {
        self.0.session.get().is_some_and(|s| s.dragging)
    }

    /// Whether a throw is still under way.
    pub fn is_throwing(&self) -> bool {
        self.0.throw.borrow().is_some()
    }

    /// The current position.
    pub fn position(&self) -> [f32; 2] {
        [self.0.props.x.get(), self.0.props.y.get()]
    }

    /// Stops a drag and puts it back where it started.
    pub fn cancel(&self) {
        if let Some(session) = self.0.session.take() {
            if session.dragging {
                self.write(session.origin);
            }
        }
    }

    /// Throws it from `position` with `velocity`, as a release would.
    pub fn throw_from(&self, position: [f32; 2], velocity: [f32; 2]) {
        self.launch(position, velocity);
    }

    fn fire(&self, slot: fn(&mut DragCallbacks) -> &mut Callback) {
        let taken = slot(&mut self.0.callbacks.borrow_mut()).take();
        if let Some(mut callback) = taken {
            callback();
            let mut callbacks = self.0.callbacks.borrow_mut();
            let place = slot(&mut callbacks);
            if place.is_none() {
                *place = Some(callback);
            }
        }
    }

    fn fire_drag(&self, position: [f32; 2]) {
        let taken = self.0.callbacks.borrow_mut().drag.take();
        if let Some(mut callback) = taken {
            callback(position);
            let mut callbacks = self.0.callbacks.borrow_mut();
            if callbacks.drag.is_none() {
                callbacks.drag = Some(callback);
            }
        }
    }

    fn write(&self, [x, y]: [f32; 2]) {
        self.0.props.x.set(x);
        self.0.props.y.set(y);
    }

    fn clamp(&self, point: [f32; 2]) -> [f32; 2] {
        self.0.bounds.get().map_or(point, |b| b.clamp(point))
    }

    fn poke(&self) {
        let wake = self.0.wake.borrow().clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    /// The axis a movement obeys, deciding a locked one if it has to.
    fn effective_axis(&self, session: &mut Session, dx: f32, dy: f32) -> DragAxis {
        match self.0.axis.get() {
            DragAxis::Locked => *session.locked.get_or_insert(if dx.abs() > dy.abs() {
                DragAxis::X
            } else {
                DragAxis::Y
            }),
            axis => axis,
        }
    }

    fn launch(&self, position: [f32; 2], velocity: [f32; 2]) {
        let axis = self.0.axis.get();
        let free =
            |wanted: DragAxis| matches!(axis, DragAxis::Free | DragAxis::Locked) || axis == wanted;
        let velocity = [
            if free(DragAxis::X) { velocity[0] } else { 0.0 },
            if free(DragAxis::Y) { velocity[1] } else { 0.0 },
        ];
        let snap = match self.0.snap.borrow().clone() {
            InertiaSnap::Grid([x, y]) => InertiaSnap::Grid([
                if free(DragAxis::X) { x } else { 0.0 },
                if free(DragAxis::Y) { y } else { 0.0 },
            ]),
            InertiaSnap::Points { points, radius } => InertiaSnap::Points {
                points: points
                    .into_iter()
                    .map(|[x, y]| {
                        [
                            if free(DragAxis::X) { x } else { position[0] },
                            if free(DragAxis::Y) { y } else { position[1] },
                        ]
                    })
                    .collect(),
                radius,
            },
            InertiaSnap::None => InertiaSnap::None,
        };
        let mut throw = Inertia::new(position, velocity).with_snap(snap);
        if let Some(bounds) = self.0.bounds.get() {
            throw = throw.with_bounds(bounds);
        }
        if let Some(friction) = self.0.friction.get() {
            throw = throw.with_friction(friction);
        }
        let landing = throw.landing();
        if landing == position {
            return;
        }
        if self.0.props.is_reduced() {
            // Nothing travels: the values take the reduced-motion path.
            let mut x = self.0.props.x.to(landing[0]);
            let mut y = self.0.props.y.to(landing[1]);
            x.tick(1.0);
            y.tick(1.0);
            self.fire(|c| &mut c.throw_complete);
            return;
        }
        *self.0.throw.borrow_mut() = Some(throw);
        self.poke();
    }

    fn key_target(&self, direction: [f32; 2], position: [f32; 2]) -> Option<[f32; 2]> {
        let axis = self.0.axis.get();
        if (direction[0] != 0.0 && axis == DragAxis::Y)
            || (direction[1] != 0.0 && axis == DragAxis::X)
        {
            return None;
        }
        let along = |point: [f32; 2]| {
            (point[0] - position[0]) * direction[0] + (point[1] - position[1]) * direction[1]
        };
        let step = self.0.key_step.get();
        let free = [
            position[0] + direction[0] * step,
            position[1] + direction[1] * step,
        ];
        let target = match &*self.0.snap.borrow() {
            InertiaSnap::None => free,
            InertiaSnap::Grid(cell) => {
                let on_axis = usize::from(direction[0] == 0.0);
                let (Some(&size), Some(&here), Some(&sign)) = (
                    cell.get(on_axis),
                    position.get(on_axis),
                    direction.get(on_axis),
                ) else {
                    return Some(free);
                };
                if size <= 0.0 {
                    free
                } else {
                    let cells = here / size;
                    let next = if sign > 0.0 {
                        (cells + 1e-3).floor() + 1.0
                    } else {
                        (cells - 1e-3).ceil() - 1.0
                    };
                    let mut moved = position;
                    if let Some(slot) = moved.get_mut(on_axis) {
                        *slot = next * size;
                    }
                    moved
                }
            }
            InertiaSnap::Points { points, .. } => points
                .iter()
                .copied()
                .filter(|point| along(*point) > 0.01)
                .min_by(|a, b| along(*a).total_cmp(&along(*b)))
                .unwrap_or(position),
        };
        Some(self.clamp(target))
    }

    fn handle_key(&self, key_code: u32) -> DragEffect {
        let direction = match key_code {
            KEY_LEFT => [-1.0, 0.0],
            KEY_RIGHT => [1.0, 0.0],
            KEY_UP => [0.0, -1.0],
            KEY_DOWN => [0.0, 1.0],
            _ => return DragEffect::Pass,
        };
        let position = self.position();
        let Some(target) = self.key_target(direction, position) else {
            return DragEffect::Pass;
        };
        self.0.throw.borrow_mut().take();
        self.write(target);
        self.fire_drag(target);
        DragEffect::Consume
    }

    fn pointer_move(&self, x: f32, y: f32) -> DragEffect {
        let Some(mut session) = self.0.session.get() else {
            return DragEffect::Pass;
        };
        let dx = x - session.pointer[0];
        let dy = y - session.pointer[1];
        let mut velocity = self.0.velocity.get();
        velocity[0].sample(x - session.last[0]);
        velocity[1].sample(y - session.last[1]);
        self.0.velocity.set(velocity);
        session.last = [x, y];
        let mut effect = DragEffect::Consume;
        if !session.dragging {
            let axis = match self.0.axis.get() {
                DragAxis::Locked => DragAxis::Free,
                axis => axis,
            };
            let gate = DragGate::along(axis, self.0.slop.get());
            if gate.classify(dx, dy) != DragGateState::Dragging {
                self.0.session.set(Some(session));
                return DragEffect::Pass;
            }
            session.dragging = true;
            self.0.session.set(Some(session));
            self.fire(|c| &mut c.start);
            effect = DragEffect::Claim;
        }
        let axis = self.effective_axis(&mut session, dx, dy);
        let moved = [
            session.origin[0] + if axis == DragAxis::Y { 0.0 } else { dx },
            session.origin[1] + if axis == DragAxis::X { 0.0 } else { dy },
        ];
        let moved = self.clamp(moved);
        self.0.session.set(Some(session));
        self.write(moved);
        self.fire_drag(moved);
        effect
    }

    fn pointer_up(&self) -> DragEffect {
        let Some(session) = self.0.session.take() else {
            return DragEffect::Pass;
        };
        self.fire(|c| &mut c.release);
        if !session.dragging {
            return DragEffect::Pass;
        }
        self.0.suppress_click.set(true);
        let velocity = if self.0.inertia_enabled.get() {
            let [x, y] = self.0.velocity.get();
            let speed = [x.at_release(), y.at_release()];
            if speed[0].hypot(speed[1]) < THROW_SPEED {
                [0.0, 0.0]
            } else {
                speed
            }
        } else {
            [0.0, 0.0]
        };
        self.launch(self.position(), velocity);
        DragEffect::Consume
    }

    pub(crate) fn handle(&self, own: bool, event: &DomEvent) -> DragEffect {
        match event.kind {
            DomEventKind::PointerDown { x, y, button: 0 } => {
                self.0.throw.borrow_mut().take();
                self.0.suppress_click.set(false);
                self.0.velocity.set([VelocityTracker::default(); 2]);
                self.0.session.set(Some(Session {
                    pointer: [x, y],
                    origin: self.position(),
                    last: [x, y],
                    dragging: false,
                    locked: None,
                }));
                self.fire(|c| &mut c.press);
                self.poke();
                if own {
                    DragEffect::Consume
                } else {
                    DragEffect::Pass
                }
            }
            DomEventKind::PointerMove { x, y } => self.pointer_move(x, y),
            DomEventKind::PointerUp { button: 0, .. } => self.pointer_up(),
            DomEventKind::PointerCancel | DomEventKind::Blur => {
                self.cancel();
                DragEffect::Pass
            }
            DomEventKind::KeyDown { key_code, .. } if key_code == KEY_ESCAPE => {
                if self.is_dragging() {
                    self.cancel();
                    DragEffect::Consume
                } else {
                    DragEffect::Pass
                }
            }
            DomEventKind::KeyDown { key_code, .. } if own => self.handle_key(key_code),
            DomEventKind::Click if self.0.suppress_click.replace(false) => DragEffect::Consume,
            _ => DragEffect::Pass,
        }
    }

    pub(crate) fn set_wake(&self, wake: HostWake) {
        iron_engine_core::core::prop::Bind::wake(self.0.label_bind.borrow().as_ref(), &wake);
        *self.0.wake.borrow_mut() = Some(wake);
    }

    pub(crate) fn needs_frames(&self) -> bool {
        self.0.session.get().is_some() || self.is_throwing()
    }

    pub(crate) fn tick(&self, dt: f32) -> bool {
        if self.0.session.get().is_some() {
            let mut velocity = self.0.velocity.get();
            velocity[0].advance(dt);
            velocity[1].advance(dt);
            self.0.velocity.set(velocity);
        }
        let finished = {
            let mut throw = self.0.throw.borrow_mut();
            match throw.as_mut() {
                Some(active) => {
                    let running = active.step(dt);
                    let position = active.position();
                    self.write(position);
                    if !running {
                        *throw = None;
                    }
                    !running
                }
                None => false,
            }
        };
        if finished {
            self.fire(|c| &mut c.throw_complete);
        }
        self.needs_frames()
    }

    /// A new label from the bound signal waits to be applied.
    pub(crate) fn label_pending(&self) -> bool {
        self.0
            .label_bind
            .borrow()
            .as_ref()
            .is_some_and(iron_engine_core::core::prop::Bind::has_pending)
    }

    /// Applies a pending label; true when it changed. The owner
    /// calls it from `tick` and marks itself, so the accessibility tree is
    /// rebuilt in that frame (it was applied only when a node was next
    /// asked for, which a clean frame never does).
    pub(crate) fn sync_label(&self) -> bool {
        let bind = self.0.label_bind.borrow();
        let mut label = self.0.label.borrow_mut();
        iron_engine_core::core::prop::Bind::sync(bind.as_ref(), &mut label)
    }

    pub(crate) fn accessibility_node(&self, id: WidgetId, rect: LayoutRect) -> AccessibleNode {
        let [x, y] = self.position();
        AccessibleNode::new(id, AccessibilityRole::Slider, rect)
            .with_label(self.0.label.borrow().clone())
            .with_value(format!("{x:.0}, {y:.0}"))
    }
}

/// The kind of input behind a [`GestureInfo`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureSource {
    /// A mouse or a finger, pressed and moving.
    Pointer,
    /// A wheel, or a touch pan or trackpad the platform reports as scrolling.
    Wheel,
    /// A scroll view moved, for any reason.
    Scroll,
}

/// One movement seen by a [`GestureObserver`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GestureInfo {
    /// Where it came from.
    pub source: GestureSource,
    /// Change since the last one, in dp. Positive means rightward and
    /// downward, as a finger moves; a scrolling view moving its content up
    /// counts as upward.
    pub delta: [f32; 2],
    /// Pointer position, when there is one.
    pub position: Option<[f32; 2]>,
}

type InfoCallback = Option<Box<dyn FnMut(&GestureInfo)>>;
/// The scroll state heard, its last offset, and the observer kept alive.
type ScrollLink = (ScrollState, Cell<(f32, f32)>, Rc<dyn Fn()>);

#[derive(Default)]
struct ObserverCallbacks {
    up: InfoCallback,
    down: InfoCallback,
    left: InfoCallback,
    right: InfoCallback,
    change: InfoCallback,
    drag: InfoCallback,
    wheel: InfoCallback,
    press: InfoCallback,
    release: InfoCallback,
    hover: InfoCallback,
    stop: Callback,
}

struct ObserverInner {
    tolerance: Cell<f32>,
    wheel_speed: Cell<f32>,
    pointer_enabled: Cell<bool>,
    wheel_enabled: Cell<bool>,
    stop_delay: Cell<f32>,
    waiting: Cell<Option<f32>>,
    pressed: Cell<Option<[f32; 2]>>,
    accumulated: Cell<[f32; 2]>,
    callbacks: RefCell<ObserverCallbacks>,
    wake: RefCell<Option<HostWake>>,
    scroll: RefCell<Option<ScrollLink>>,
    /// The marks of the areas it hears through: what it is told of from
    /// outside (a scroll) must reach their `tick`.
    areas: RefCell<Vec<Weak<DirtyFlags>>>,
}

/// One place to hear about wheel, touch, mouse and scrolling, all with the same
/// directions.
///
/// Feed it through [`view`](Self::view), or call
/// [`handle_event`](Self::handle_event) from a widget. Clones share the observer.
#[derive(Clone)]
pub struct GestureObserver(Rc<ObserverInner>);

impl std::fmt::Debug for GestureObserver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GestureObserver").finish_non_exhaustive()
    }
}

impl Default for GestureObserver {
    fn default() -> Self {
        Self::new()
    }
}

macro_rules! info_callback {
    ($(#[$doc:meta])* $name:ident, $field:ident) => {
        $(#[$doc])*
        #[must_use]
        pub fn $name(self, callback: impl FnMut(&GestureInfo) + 'static) -> Self {
            self.0.callbacks.borrow_mut().$field = Some(Box::new(callback));
            self
        }
    };
}

impl GestureObserver {
    /// An observer of pointer and wheel, with no tolerance.
    pub fn new() -> Self {
        Self(Rc::new(ObserverInner {
            tolerance: Cell::new(0.0),
            wheel_speed: Cell::new(1.0),
            pointer_enabled: Cell::new(true),
            wheel_enabled: Cell::new(true),
            stop_delay: Cell::new(0.15),
            waiting: Cell::new(None),
            pressed: Cell::new(None),
            accumulated: Cell::new([0.0; 2]),
            callbacks: RefCell::default(),
            wake: RefCell::new(None),
            scroll: RefCell::new(None),
            areas: RefCell::default(),
        }))
    }

    /// Distance to accumulate before a direction is reported, in dp (builder).
    #[must_use]
    pub fn with_tolerance(self, dp: f32) -> Self {
        self.0.tolerance.set(dp.max(0.0));
        self
    }

    /// Multiplies wheel movements (builder).
    #[must_use]
    pub fn with_wheel_speed(self, speed: f32) -> Self {
        self.0.wheel_speed.set(speed);
        self
    }

    /// Whether to listen to the pointer; on by default (builder).
    #[must_use]
    pub fn with_pointer(self, enabled: bool) -> Self {
        self.0.pointer_enabled.set(enabled);
        self
    }

    /// Whether to listen to the wheel; on by default (builder).
    #[must_use]
    pub fn with_wheel(self, enabled: bool) -> Self {
        self.0.wheel_enabled.set(enabled);
        self
    }

    /// Seconds without movement before [`on_stop`](Self::with_on_stop) (builder).
    #[must_use]
    pub fn with_stop_delay(self, seconds: f32) -> Self {
        self.0.stop_delay.set(seconds.max(0.0));
        self
    }

    /// Also listens to a scroll view through its `state`. Runs only when it
    /// moves (builder).
    #[must_use]
    pub fn with_scroll_state(self, state: &ScrollState) -> Self {
        let weak: Weak<ObserverInner> = Rc::downgrade(&self.0);
        let observer: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(inner) = weak.upgrade() {
                GestureObserver(inner).scrolled();
            }
        });
        state.observe(&observer);
        *self.0.scroll.borrow_mut() = Some((
            state.clone(),
            Cell::new((state.offset_x(), state.offset())),
            observer,
        ));
        self
    }

    info_callback!(
        /// Called on moving up past the tolerance (builder).
        with_on_up,
        up
    );
    info_callback!(
        /// Called on moving down past the tolerance (builder).
        with_on_down,
        down
    );
    info_callback!(
        /// Called on moving left past the tolerance (builder).
        with_on_left,
        left
    );
    info_callback!(
        /// Called on moving right past the tolerance (builder).
        with_on_right,
        right
    );
    info_callback!(
        /// Called on every movement, from any source (builder).
        with_on_change,
        change
    );
    info_callback!(
        /// Called on every movement of a pressed pointer (builder).
        with_on_drag,
        drag
    );
    info_callback!(
        /// Called on every wheel movement (builder).
        with_on_wheel,
        wheel
    );
    info_callback!(
        /// Called on pressing (builder).
        with_on_press,
        press
    );
    info_callback!(
        /// Called on letting go (builder).
        with_on_release,
        release
    );
    info_callback!(
        /// Called when the pointer moves without being pressed (builder).
        with_on_hover,
        hover
    );

    /// Called once movement has stopped for the stop delay (builder).
    #[must_use]
    pub fn with_on_stop(self, callback: impl FnMut() + 'static) -> Self {
        self.0.callbacks.borrow_mut().stop = Some(Box::new(callback));
        self
    }

    /// The widget that feeds this observer from `content` and everything in it.
    pub fn view(&self, content: impl Widget + 'static) -> Md3GestureArea {
        let retained = Retained::new();
        let marks = Rc::new(retained.handle());
        let mut areas = self.0.areas.borrow_mut();
        areas.retain(|area| area.strong_count() > 0);
        areas.push(Rc::downgrade(&marks));
        Md3GestureArea {
            container: FlexContainer::col().with_child(content),
            observer: self.clone(),
            retained,
            _marks: marks,
        }
    }

    /// Reads an input event.
    pub fn handle_event(&self, event: &DomEvent) {
        let inner = &self.0;
        match event.kind {
            DomEventKind::PointerDown { x, y, button: 0 } if inner.pointer_enabled.get() => {
                inner.pressed.set(Some([x, y]));
                inner.accumulated.set([0.0; 2]);
                self.fire(
                    |c| &mut c.press,
                    &GestureInfo {
                        source: GestureSource::Pointer,
                        delta: [0.0; 2],
                        position: Some([x, y]),
                    },
                );
            }
            DomEventKind::PointerMove { x, y } if inner.pointer_enabled.get() => {
                let info = |delta| GestureInfo {
                    source: GestureSource::Pointer,
                    delta,
                    position: Some([x, y]),
                };
                match inner.pressed.get() {
                    Some([px, py]) => {
                        inner.pressed.set(Some([x, y]));
                        let info = info([x - px, y - py]);
                        self.fire(|c| &mut c.drag, &info);
                        self.moved(&info);
                    }
                    None => self.fire(|c| &mut c.hover, &info([0.0; 2])),
                }
            }
            DomEventKind::PointerUp { x, y, button: 0 } => {
                if inner.pressed.take().is_some() {
                    self.fire(
                        |c| &mut c.release,
                        &GestureInfo {
                            source: GestureSource::Pointer,
                            delta: [0.0; 2],
                            position: Some([x, y]),
                        },
                    );
                }
            }
            DomEventKind::PointerCancel => inner.pressed.set(None),
            DomEventKind::Wheel { delta_x, delta_y } if inner.wheel_enabled.get() => {
                let speed = inner.wheel_speed.get();
                let info = GestureInfo {
                    source: GestureSource::Wheel,
                    delta: [delta_x * speed, delta_y * speed],
                    position: Some([event.client_x, event.client_y]),
                };
                self.fire(|c| &mut c.wheel, &info);
                self.moved(&info);
            }
            _ => {}
        }
    }

    fn scrolled(&self) {
        let delta = {
            let scroll = self.0.scroll.borrow();
            let Some((state, last, _)) = scroll.as_ref() else {
                return;
            };
            let now = (state.offset_x(), state.offset());
            let (x, y) = last.replace(now);
            [x - now.0, y - now.1]
        };
        if delta == [0.0, 0.0] {
            return;
        }
        self.moved(&GestureInfo {
            source: GestureSource::Scroll,
            delta,
            position: None,
        });
    }

    fn fire(&self, slot: fn(&mut ObserverCallbacks) -> &mut InfoCallback, info: &GestureInfo) {
        let taken = slot(&mut self.0.callbacks.borrow_mut()).take();
        if let Some(mut callback) = taken {
            callback(info);
            let mut callbacks = self.0.callbacks.borrow_mut();
            let place = slot(&mut callbacks);
            if place.is_none() {
                *place = Some(callback);
            }
        }
    }

    fn moved(&self, info: &GestureInfo) {
        self.fire(|c| &mut c.change, info);
        let tolerance = self.0.tolerance.get();
        let mut accumulated = self.0.accumulated.get();
        for (total, delta) in accumulated.iter_mut().zip(info.delta) {
            if *total * delta < 0.0 {
                *total = 0.0;
            }
            *total += delta;
        }
        let [x, y] = accumulated;
        let mut fired = [false; 2];
        if x != 0.0 && x.abs() >= tolerance {
            fired[0] = true;
            if x < 0.0 {
                self.fire(|c| &mut c.left, info);
            } else {
                self.fire(|c| &mut c.right, info);
            }
        }
        if y != 0.0 && y.abs() >= tolerance {
            fired[1] = true;
            if y < 0.0 {
                self.fire(|c| &mut c.up, info);
            } else {
                self.fire(|c| &mut c.down, info);
            }
        }
        self.0.accumulated.set([
            if fired[0] { 0.0 } else { x },
            if fired[1] { 0.0 } else { y },
        ]);
        if self.0.callbacks.borrow().stop.is_some() {
            if self
                .0
                .waiting
                .replace(Some(self.0.stop_delay.get()))
                .is_none()
            {
                for area in self.0.areas.borrow().iter().filter_map(Weak::upgrade) {
                    area.mark(Dirty::TICK);
                }
            }
            let wake = self.0.wake.borrow().clone();
            if let Some(wake) = wake {
                wake();
            }
        }
    }

    fn tick(&self, dt: f32) -> bool {
        let Some(wait) = self.0.waiting.get() else {
            return false;
        };
        let left = wait - dt.max(0.0);
        if left > 0.0 {
            self.0.waiting.set(Some(left));
            return true;
        }
        self.0.waiting.set(None);
        self.0.accumulated.set([0.0; 2]);
        let taken = self.0.callbacks.borrow_mut().stop.take();
        if let Some(mut callback) = taken {
            callback();
            let mut callbacks = self.0.callbacks.borrow_mut();
            if callbacks.stop.is_none() {
                callbacks.stop = Some(callback);
            }
        }
        false
    }
}

/// Feeds a [`GestureObserver`] with what happens over its content, without
/// taking anything away from the content.
#[derive(Debug)]
pub struct Md3GestureArea {
    container: FlexContainer,
    observer: GestureObserver,
    retained: Retained,
    /// The same marks, as the observer knows them.
    _marks: Rc<DirtyFlags>,
}

impl Md3GestureArea {
    /// Sets the style of the wrapper (builder).
    #[must_use]
    pub fn with_layout_style(
        mut self,
        style: iron_engine_core::css::flexbox::FlexDivStyle,
    ) -> Self {
        self.container.style = style;
        self.container.mark_dirty(Dirty::LAYOUT);
        self
    }
}

// The area is its container's node; everything not written here is
// forwarded to it (`delegate_widget!`).
impl Widget for Md3GestureArea {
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
            self.observer.0.waiting.get().is_none()
                && !self.retained.flags().needs_tick()
                && self.container.tick_idle()
        }
        /// It paints nothing of its own (`render` is empty).
        fn retains_paint(&self) -> bool {
            true
        }
        fn set_wakeup_notifier(&mut self, wake: HostWake) {
            *self.observer.0.wake.borrow_mut() = Some(wake.clone());
            self.container.set_wakeup_notifier(wake);
        }
        fn paints_self(&self) -> bool {
            false
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            let node = self.container.laid_out(engine, ctx);
            self.retained.flags().clear(Dirty::LAYOUT);
            node
        }
        /// It only wraps its content, so a clean row that holds one is
        /// still copied whole.
        fn paint_subtree_cacheable(&self) -> bool {
            self.container.paint_subtree_cacheable()
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &ThemeManager,
            _: &mut Vec<GpuPrimitiveInstance>,
        ) {
        }
        fn tick(&mut self, dt: f32) -> bool {
            let own = self.observer.tick(dt);
            self.container.tick(dt) || own
        }
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            rect: LayoutRect,
        ) -> EventResponse {
            self.observer.handle_event(event);
            self.container.dispatch_event_to_target(target, event, rect)
        }
    }
}
