//! # Scroll controller
//!
//! Scroll state and rules shared by `Md3ScrollView`,
//! `VirtualList` and anything else that scrolls: offset on both axes, size of the
//! viewport and of the content, `scroll_by`/`scroll_to`/`reveal`, keyboard, wheel and
//! the scrollbar geometry (`thumb`). Scrolling never redoes layout: the widget applies
//! [`ScrollController::paint_offset`] as `child_paint_offset`.
//!
//! The module adds what CSS Scroll Snap, `overscroll-behavior` and CSSOM View give
//! a browser page, for any scroll view:
//!
//! * **Overscroll** ([`OverscrollEffect::Spring`]): dragging, wheeling or
//!   flinging past an edge stretches the content with iOS's rubber band
//!   ([`rubber_band`]) and a critically damped spring brings it back. The
//!   stretch is visual only: [`offset`](ScrollController::offset) stays in
//!   the scroll range, [`paint_offset`](ScrollController::paint_offset)
//!   includes it. Reduced motion turns it off.
//! * **Momentum**: a touch release with speed flings
//!   ([`end_gesture`](ScrollController::end_gesture)); a fling that reaches an
//!   edge carries its speed into the overscroll spring.
//! * **Snap** ([`SnapType`], [`SnapSource`]): after a fling, a release, the
//!   end of a wheel run, a keyboard line or page and a programmatic scroll.
//! * **Smooth scrolling** ([`ScrollBehavior::Smooth`]): a spring with the
//!   theme's motion scheme ([`set_motion_scheme`](ScrollController::set_motion_scheme)),
//!   never overshooting; reduced motion makes it instant.
//! * **Nested scroll views** ([`chain_wheel`]): a wheel or drag scrolls the
//!   innermost view that can still move, then the next one out; only when
//!   none can does the innermost one stretch.
//!
//! The controller animates in [`tick`](ScrollController::tick); a widget that
//! uses overscroll, flings or smooth scrolling must call it from its own
//! `tick` and return its answer, so frames run only while something moves.
//! [`ScrollController::new`] starts with [`OverscrollEffect::None`] (a widget
//! that never ticks keeps the old behavior); scroll views turn it on.
//!
//! Offsets and content lengths are kept in `f64`. A virtual list of
//! 10 million rows of 52 dp is 520 million dp long, past the 24-bit mantissa
//! of an `f32` (spacing 32 dp from 2^28 dp): in `f32` a wheel step of 10 dp
//! was lost and no row could be aligned exactly. The `f32` accessors stay
//! (rounded); the `*_precise` ones give and take the exact value, and the
//! animations run relative to an `f64` origin.
//!
//! [`ScrollState`] keeps the offset outside the widget (like Compose's
//! `rememberScrollState`); it came from `iron-components` (`scroll.rs`
//! keeps a `pub use`).
//!
//! Pure and with no platform `cfg` (clean wasm32); does not allocate.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use md3_design::motion::{DecaySolver, MotionScheme, SpringPreset, SpringSolver};

use crate::core::keyboard::KeyCode;
use crate::core::widget::WidgetId;
use crate::layout::engine::LayoutRect;

mod edges;
mod minimize;
mod physics;
mod scrollbar;
mod snap;

pub use edges::{system_bar_bands, ScrollEdgeEffect, ScrollEdgeStyle};
pub use minimize::ScrollMinimize;
pub use physics::{
    rubber_band, rubber_band_inverse, FLING_FRICTION, FLING_MAX_VELOCITY, FLING_MIN_VELOCITY,
    FLING_STOP_VELOCITY, KEY_BOUNCE_GAIN, KEY_BOUNCE_MAX_VELOCITY, OVERSCROLL_STIFFNESS,
    RUBBER_BAND_COEFFICIENT, SCROLL_REST_DP, WHEEL_IDLE_SECONDS,
};
pub use scrollbar::{
    paint_scrollbars, ScrollWake, ScrollbarInteraction, ScrollbarMode, ScrollbarPart,
    ScrollbarStyle, SCROLLBAR_FADE, THUMB_GRAB_DP,
};
pub use snap::{
    NoSnap, SnapAlign, SnapAxis, SnapList, SnapSource, SnapStrictness, SnapType,
    SNAP_PROXIMITY_FRACTION,
};

/// Distance of an arrow key or a keyboard "tooth", in dp.
pub const SCROLL_LINE_DP: f32 = 40.0;
/// Fraction of the viewport scrolled by PageUp/PageDown.
pub const SCROLL_PAGE_FRACTION: f32 = 0.8;
/// Minimum length of the scrollbar, in dp.
pub const SCROLL_THUMB_MIN_DP: f32 = 24.0;

/// How a scroll by code moves (CSSOM `ScrollBehavior`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ScrollBehavior {
    /// Jumps at once (the default).
    #[default]
    Instant,
    /// Animates with a spring of the theme's motion scheme
    /// (`DefaultSpatial` stiffness, never overshooting). Instant with
    /// reduced motion.
    Smooth,
}

/// Where [`ScrollController::scroll_into_view`] puts a rectangle
/// on one axis (CSSOM `ScrollLogicalPosition`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ScrollAlign {
    /// The smallest scroll that shows it whole; nothing when already
    /// visible (the default, like keyboard focus).
    #[default]
    Nearest,
    /// Its start at the viewport's start.
    Start,
    /// Centered in the viewport.
    Center,
    /// Its end at the viewport's end.
    End,
}

/// What a scroll view does at its edges (CSS `overscroll-behavior`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OverscrollEffect {
    /// Stops dead at the edge (the controller's default).
    #[default]
    None,
    /// Rubber-band stretch and spring back, like iOS (the scroll views'
    /// default, on every platform). Off with reduced motion.
    Spring,
}

/// A scroll asked through [`ScrollState`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollRequest {
    /// Go to an offset.
    To {
        /// Horizontal offset in dp (non-finite keeps the current one).
        x: f32,
        /// Vertical offset in dp (non-finite keeps the current one).
        y: f32,
        /// Instant or smooth.
        behavior: ScrollBehavior,
    },
    /// Go to an offset given exactly, in `f64` ([`To`](Self::To)
    /// rounds to `f32`, 32 dp apart at 520 million dp). Posted by
    /// [`ScrollState::request_scroll_to_precise`] and by the hot-state
    /// restore.
    ToPrecise {
        /// Horizontal offset in dp (non-finite keeps the current one).
        x: f64,
        /// Vertical offset in dp (non-finite keeps the current one).
        y: f64,
        /// Instant or smooth.
        behavior: ScrollBehavior,
    },
    /// Bring a descendant widget into view (applied by the scroll view that
    /// contains it, once it knows its box).
    IntoView {
        /// The widget to show.
        target: WidgetId,
        /// Placement on the horizontal axis.
        inline: ScrollAlign,
        /// Placement on the vertical axis.
        block: ScrollAlign,
        /// Instant or smooth.
        behavior: ScrollBehavior,
    },
}

/// Scroll position that survives the view, like Compose's `rememberScrollState`.
/// Share one state between successive views of the same content
/// so that recomposing the tree keeps the reader's place. UI thread only.
#[derive(Default)]
struct ScrollStateCells {
    /// In `f64` (see the module).
    offset: Cell<(f64, f64)>,
    request: Cell<Option<ScrollRequest>>,
    /// Viewport and content sizes of the view using this state.
    extents: Cell<((f32, f32), (f32, f32))>,
    /// Room past the content's foot that the view can scroll into.
    end_inset: Cell<f32>,
    /// Widgets whose box the view reports, in content coordinates.
    targets: RefCell<HashMap<WidgetId, Option<LayoutRect>>>,
    observers: RefCell<Vec<Weak<dyn Fn()>>>,
    /// The marks of the view that uses this state. A request is
    /// applied at the view's next layout, so it marks that view's layout: a
    /// retained view is otherwise not laid out again while nothing changes.
    owner: RefCell<Option<crate::core::dirty::DirtyFlags>>,
    pull: PullCells,
}

/// Pulling the content down past its start (pull to refresh).
#[derive(Default)]
struct PullCells {
    /// A component listens, so a gesture may pull whatever the content.
    accepted: Cell<bool>,
    /// How far the content is below its place now.
    distance: Cell<f32>,
    /// Where it waits while the gesture has let go.
    held: Cell<f32>,
    /// How far it was when the finger let go.
    released: Cell<Option<f32>>,
}

impl ScrollStateCells {
    /// Stores `request` and tells the view that will apply it.
    fn post(&self, request: ScrollRequest) {
        self.request.set(Some(request));
        if let Some(owner) = self.owner.borrow().as_ref() {
            owner.mark(crate::core::dirty::Dirty::LAYOUT);
        }
    }
}

impl std::fmt::Debug for ScrollStateCells {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScrollStateCells")
            .field("offset", &self.offset.get())
            .field("extents", &self.extents.get())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default)]
/// Scroll state shared between a view and its host.
pub struct ScrollState(Rc<ScrollStateCells>);

impl ScrollState {
    /// Creates a scroll state at offset zero with no pending request.
    pub fn new() -> Self {
        Self::default()
    }
    /// A scroll state kept by hot reload under `@scroll/<name>`: the dev
    /// snapshot saves its offset and a restore (also one that arrives before
    /// this state is created) moves the view back. Same as [`new`](Self::new)
    /// in release builds.
    pub fn named(name: &str) -> Self {
        let state = Self::new();
        if !crate::core::hot_state::SLOTS_ENABLED {
            return state;
        }
        let capture = Rc::downgrade(&state.0);
        let apply = Rc::downgrade(&state.0);
        crate::core::hot_state::register_slot(
            format!("@scroll/{name}"),
            move || {
                capture.upgrade().map(|cells| {
                    let (x, y) = cells.offset.get();
                    format!("{x},{y}")
                })
            },
            move |text| {
                // Read and asked in `f64`, so a far place comes back
                // to the dp.
                let parsed = text
                    .split_once(',')
                    .and_then(|(x, y)| Some((x.parse::<f64>().ok()?, y.parse::<f64>().ok()?)));
                match (apply.upgrade(), parsed) {
                    (Some(cells), Some((x, y))) => {
                        cells.offset.set((x, y));
                        cells.post(ScrollRequest::ToPrecise {
                            x,
                            y,
                            behavior: ScrollBehavior::Instant,
                        });
                        true
                    }
                    _ => false,
                }
            },
        );
        state
    }
    /// Last vertical offset in dp written by a view with this state
    /// (rounded to `f32`; see [`offset_precise`](Self::offset_precise)).
    pub fn offset(&self) -> f32 {
        self.0.offset.get().1 as f32
    }
    /// Last horizontal offset in dp (rounded to `f32`).
    pub fn offset_x(&self) -> f32 {
        self.0.offset.get().0 as f32
    }
    /// The last offset (x, y) exactly, in `f64`.
    pub fn offset_precise(&self) -> (f64, f64) {
        self.0.offset.get()
    }
    /// Writes the offset (x, y).
    pub fn store(&self, x: f32, y: f32) {
        self.store_precise(f64::from(x), f64::from(y));
    }
    /// Writes the offset (x, y) exactly.
    pub fn store_precise(&self, x: f64, y: f64) {
        if self.0.offset.replace((x, y)) != (x, y) {
            self.notify();
        }
    }
    /// Calls `observer` whenever the offset, the extents or a tracked box
    /// changes, and never otherwise, so a resting view costs nothing. It stays
    /// registered for as long as the caller keeps the `Rc`.
    pub fn observe(&self, observer: &Rc<dyn Fn()>) {
        let weak = Rc::downgrade(observer);
        let mut observers = self.0.observers.borrow_mut();
        if !observers.iter().any(|known| known.ptr_eq(&weak)) {
            observers.push(weak);
        }
    }
    fn notify(&self) {
        let live: Vec<Rc<dyn Fn()>> = {
            let mut observers = self.0.observers.borrow_mut();
            if observers.is_empty() {
                return;
            }
            observers.retain(|observer| observer.strong_count() > 0);
            observers.iter().filter_map(Weak::upgrade).collect()
        };
        for observer in live {
            observer();
        }
    }
    /// Lets a finger or a trackpad pull the content below its start, also when
    /// the content fits or motion is reduced (`Md3PullToRefresh` asks for it).
    pub fn accept_pull(&self, accepted: bool) {
        self.0.pull.accepted.set(accepted);
    }
    /// How far the content is below its start now, in dp.
    pub fn pull(&self) -> f32 {
        self.0.pull.distance.get()
    }
    /// Keeps the content `distance` dp below its start until this is 0
    /// again. While the view is scrolled away from the start it waits there.
    pub fn hold_pull(&self, distance: f32) {
        let distance = finite(distance);
        if self.0.pull.held.replace(distance) != distance {
            if let Some(owner) = self.0.owner.borrow().as_ref() {
                owner.mark(crate::core::dirty::Dirty::TICK);
            }
        }
    }
    /// The distance pulled when the gesture ended, once per gesture. A gesture
    /// that was cancelled leaves nothing here.
    pub fn take_released_pull(&self) -> Option<f32> {
        self.0.pull.released.take()
    }
    /// Viewport size (width, height) last measured by the view.
    pub fn viewport(&self) -> (f32, f32) {
        self.0.extents.get().0
    }
    /// Content size (width, height) last measured by the view.
    pub fn content(&self) -> (f32, f32) {
        self.0.extents.get().1
    }
    /// Largest offset on each axis (0 when the content fits), including
    /// the [`end_inset`](Self::end_inset).
    pub fn max_offset(&self) -> (f32, f32) {
        let ((vw, vh), (cw, ch)) = self.0.extents.get();
        let inset = self.0.end_inset.get();
        ((cw - vw).max(0.0), (ch + inset - vh).max(0.0))
    }
    /// Room past the foot of the content the view can scroll into, so its
    /// last part can rise above something covering the view's foot (a
    /// standard bottom sheet partly open). It is not part of
    /// [`content`](Self::content).
    pub fn end_inset(&self) -> f32 {
        self.0.end_inset.get()
    }
    /// Writes the measured sizes. Called by the view.
    pub fn store_extents(&self, viewport: (f32, f32), content: (f32, f32)) {
        if self.0.extents.replace((viewport, content)) != (viewport, content) {
            self.notify();
        }
    }
    /// Writes the [`end_inset`](Self::end_inset). Called by the view.
    pub fn store_end_inset(&self, inset: f32) {
        if self.0.end_inset.replace(inset) != inset {
            self.notify();
        }
    }
    /// Asks the view to report the box of `target`, a widget inside its content.
    pub fn track_target(&self, target: WidgetId) {
        self.0.targets.borrow_mut().entry(target).or_insert(None);
    }
    /// Stops reporting the box of `target`.
    pub fn untrack_target(&self, target: WidgetId) {
        self.0.targets.borrow_mut().remove(&target);
    }
    /// Box of a tracked widget, in content coordinates, so it does not change
    /// with scrolling. `None` before its first layout.
    pub fn target_rect(&self, target: WidgetId) -> Option<LayoutRect> {
        self.0.targets.borrow().get(&target).copied().flatten()
    }
    /// Whether any widget is tracked.
    pub fn has_targets(&self) -> bool {
        !self.0.targets.borrow().is_empty()
    }
    /// Writes the boxes of the tracked widgets; `locate` gives each one's box in
    /// content coordinates. Called by the view after layout.
    pub fn store_targets(&self, mut locate: impl FnMut(WidgetId) -> Option<LayoutRect>) {
        let mut changed = false;
        for (id, slot) in self.0.targets.borrow_mut().iter_mut() {
            let Some(rect) = locate(*id) else {
                continue;
            };
            let moved = slot.is_none_or(|old| {
                (old.x - rect.x).abs() > 0.01
                    || (old.y - rect.y).abs() > 0.01
                    || (old.width - rect.width).abs() > 0.01
                    || (old.height - rect.height).abs() > 0.01
            });
            if moved {
                *slot = Some(rect);
                changed = true;
            }
        }
        if changed {
            self.notify();
        }
    }
    /// Asks the view that uses this state to go to (x, y). The request is
    /// applied at the view's next measure, and marks that view's layout so the
    /// next frame measures it. The last request wins.
    pub fn request_scroll_to(&self, x: f32, y: f32) {
        self.request_scroll_to_with(x, y, ScrollBehavior::Instant);
    }
    /// [`request_scroll_to`](Self::request_scroll_to) with a
    /// behavior (CSSOM `scrollTo({behavior})`).
    pub fn request_scroll_to_with(&self, x: f32, y: f32, behavior: ScrollBehavior) {
        self.0.post(ScrollRequest::To { x, y, behavior });
    }
    /// [`request_scroll_to_with`](Self::request_scroll_to_with) with
    /// the offset given exactly, for a content longer than 2^24 dp (a virtual
    /// list of millions of rows), where an `f32` cannot name every dp.
    pub fn request_scroll_to_precise(&self, x: f64, y: f64, behavior: ScrollBehavior) {
        self.0.post(ScrollRequest::ToPrecise { x, y, behavior });
    }
    /// Asks the scroll view that contains `target` to bring it into
    /// view (CSSOM `scrollIntoView`), at its next measure.
    pub fn request_scroll_into_view(
        &self,
        target: WidgetId,
        inline: ScrollAlign,
        block: ScrollAlign,
        behavior: ScrollBehavior,
    ) {
        self.0.post(ScrollRequest::IntoView {
            target,
            inline,
            block,
            behavior,
        });
    }
    /// The view that uses this state hands over its marks, so a
    /// request reaches it (see [`request_scroll_to`](Self::request_scroll_to)).
    /// The last view to attach is the one marked.
    pub fn attach_view(&self, marks: crate::core::dirty::DirtyFlags) {
        let pending = self.0.request.get().is_some();
        if pending {
            marks.mark(crate::core::dirty::Dirty::LAYOUT);
        }
        *self.0.owner.borrow_mut() = Some(marks);
    }
    /// Takes the pending request.
    pub fn take_scroll_request(&self) -> Option<ScrollRequest> {
        self.0.request.take()
    }
}

/// Scroll axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrollAxis {
    /// Horizontal scroll axis.
    Horizontal,
    /// Vertical scroll axis.
    Vertical,
}

const AXES: [ScrollAxis; 2] = [ScrollAxis::Horizontal, ScrollAxis::Vertical];

#[derive(Debug, Clone, Copy, Default)]
enum Animation {
    #[default]
    Idle,
    /// Momentum with friction. The solver runs relative to the
    /// `f64` origin (where the fling started), so it keeps `f32` precision
    /// however far down the content it runs.
    Fling(DecaySolver, f64),
    /// Smooth scroll or snap toward the spring's target. Relative to
    /// the `f64` origin (the target when it started: it lands exactly).
    Spring(SpringSolver, f64),
}

#[derive(Debug, Clone, Copy, Default)]
struct AxisMotion {
    /// Visual displacement past an edge: negative before the start,
    /// positive past the end.
    stretch: f32,
    /// Speed of the stretch while it springs back (dp/s).
    stretch_velocity: f32,
    animation: Animation,
}

/// Whether the stretch follows the input or springs back.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Hold {
    /// Springs back.
    #[default]
    Released,
    /// A touch or trackpad gesture holds it until it ends.
    Gesture,
    /// A wheel holds it for this many seconds more.
    Wheel(f32),
}

/// A run of wheel events, for snapping in the wheel's direction once it ends.
#[derive(Debug, Clone, Copy, PartialEq)]
struct WheelRun {
    from: (f64, f64),
    idle: f32,
}

/// Offset, viewport and content of a scrollable area.
#[derive(Debug, Clone, Default)]
pub struct ScrollController {
    /// In `f64` (see the module).
    offset: (f64, f64),
    viewport: (f32, f32),
    /// In `f64`, like the offset.
    content: (f64, f64),
    /// Room past the content's foot (see [`ScrollState::end_inset`]).
    end_inset: f32,
    horizontal: bool,
    vertical_disabled: bool,
    state: Option<ScrollState>,
    overscroll: OverscrollEffect,
    reduced_motion: bool,
    scheme: MotionScheme,
    snap: SnapType,
    motion: [AxisMotion; 2],
    hold: Hold,
    wheel_run: Option<WheelRun>,
    /// The current touch/trackpad gesture moved this controller.
    gesture_moved: bool,
    /// [`chain::sequence`] at this controller's last movement.
    last_move: u64,
    /// An [`ScrollRequest::IntoView`] waiting for the widget.
    into_view: Option<ScrollRequest>,
}

fn finite(v: f32) -> f32 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

fn finite64(v: f64) -> f64 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

fn index(axis: ScrollAxis) -> usize {
    match axis {
        ScrollAxis::Horizontal => 0,
        ScrollAxis::Vertical => 1,
    }
}

fn get<T: Copy>(pair: (T, T), i: usize) -> T {
    if i == 0 {
        pair.0
    } else {
        pair.1
    }
}

fn set<T>(pair: &mut (T, T), i: usize, v: T) {
    if i == 0 {
        pair.0 = v;
    } else {
        pair.1 = v;
    }
}

/// Wheel chaining between nested scroll views.
pub mod chain {
    use std::cell::Cell;

    use crate::core::widget::EventResponse;

    /// What a wheel pass lets a controller do.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Pass {
        /// Not inside [`chain_wheel`]: scroll, then stretch.
        Direct,
        /// First pass: scroll only (and undo a stretch).
        ScrollOnly,
        /// Second pass, nobody could scroll: the innermost view stretches.
        Stretch,
    }

    iron_thread_store::thread_store! {
        static CHAIN: Cell<(u32, Pass)> = const { Cell::new((0, Pass::Direct)) };
        static SEQUENCE: Cell<u64> = const { Cell::new(0) };
    }

    pub(super) fn pass() -> Pass {
        CHAIN.with(Cell::get).1
    }

    /// Counter bumped by every controller movement (the last one to move
    /// owns the fling of a gesture).
    pub(super) fn bump() -> u64 {
        SEQUENCE.with(|s| {
            let next = s.get().wrapping_add(1);
            s.set(next);
            next
        })
    }

    pub(super) fn sequence() -> u64 {
        SEQUENCE.with(Cell::get)
    }

    /// Runs a scroll view's wheel handling (`run`: offer the event to the
    /// children, then to its own controller) with nested chaining: the
    /// outermost scroll view on the path runs it once allowing only real
    /// scrolling and, when nothing scrolled, once more allowing the
    /// innermost view at its edge to stretch. Inner scroll views just run.
    pub fn chain_wheel(mut run: impl FnMut() -> EventResponse) -> EventResponse {
        let (depth, pass) = CHAIN.with(Cell::get);
        if depth > 0 {
            CHAIN.with(|c| c.set((depth + 1, pass)));
            let response = run();
            CHAIN.with(|c| c.set((depth, pass)));
            return response;
        }
        CHAIN.with(|c| c.set((1, Pass::ScrollOnly)));
        let mut response = run();
        if response == EventResponse::Ignored {
            CHAIN.with(|c| c.set((1, Pass::Stretch)));
            response = run();
        }
        CHAIN.with(|c| c.set((0, Pass::Direct)));
        response
    }
}

pub use chain::chain_wheel;

iron_thread_store::thread_store! {
    /// Inside [`WheelClaim::offer_children`] of the hit-test target.
    static BELOW_TARGET: Cell<bool> = const { Cell::new(false) };
}

/// The hit-test rule every scroll area follows for the wheel and the end
/// of a scroll gesture.
///
/// The host delivers a wheel turn to the widget under the pointer (the
/// hit-test target), and the event walks the whole tree on its way there.
/// A scroll area may move with it only when the pointer is inside its
/// bounds and the target is the area itself, one of its descendants, or a
/// scroll area around it (the pointer is over a gap of a scrolling
/// `FlexContainer`, which has no hit box of its own). A scroll view in
/// another branch (a conversation behind an open side sheet) never takes a
/// wheel aimed at the layer on top, whatever the tree order: the wheel goes
/// where a click would go. Chaining to the scroll areas around the target
/// is unchanged, since they own it too.
///
/// [`ScrollController::take_wheel`] only accepts a claim, so a scroll area
/// cannot skip the rule; [`ScrollController::handle_wheel`] stays for
/// leaves that are themselves the target and for direct use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelClaim {
    delta_x: f32,
    delta_y: f32,
    shift: bool,
}

impl WheelClaim {
    /// The claim of the scroll area `area` (with `children`, its owned
    /// children, and `bounds`, its viewport in window dp) on `event`: `None`
    /// unless `event` is a wheel turn, the pointer is inside `bounds` and
    /// `target` is `area` or a descendant.
    pub fn new(
        area: WidgetId,
        children: &[Box<dyn crate::core::widget::Widget>],
        target: WidgetId,
        bounds: LayoutRect,
        event: &crate::js::events::DomEvent,
    ) -> Option<Self> {
        let crate::js::events::DomEventKind::Wheel { delta_x, delta_y } = event.kind else {
            return None;
        };
        (bounds.contains_point(event.client_x, event.client_y)
            && (BELOW_TARGET.with(Cell::get)
                || crate::core::widget::subtree_owns(area, children, target)))
        .then_some(Self {
            delta_x,
            delta_y,
            shift: event.modifiers.shift,
        })
    }

    /// Runs `children` (the scroll area `area` offering a wheel to its
    /// children) and marks them as below the target when `area` is the
    /// target: the pointer is then over a part of `area` no widget took, and
    /// a scrolling container there may claim the wheel.
    pub fn offer_children<R>(area: WidgetId, target: WidgetId, children: impl FnOnce() -> R) -> R {
        if area != target {
            return children();
        }
        let before = BELOW_TARGET.with(|b| b.replace(true));
        let out = children();
        BELOW_TARGET.with(|b| b.set(before));
        out
    }

    /// The release speed the scroll area `area` may fling with at the end
    /// of a scroll gesture targeted at `target`: the gesture's own speed
    /// when the area owns the target, zero otherwise. Every area still
    /// releases its hold (the end is a broadcast), but only one that owns
    /// the target can fling.
    pub fn end_velocity(
        area: WidgetId,
        children: &[Box<dyn crate::core::widget::Widget>],
        target: WidgetId,
        velocity: (f32, f32),
    ) -> (f32, f32) {
        if BELOW_TARGET.with(Cell::get) || crate::core::widget::subtree_owns(area, children, target)
        {
            velocity
        } else {
            (0.0, 0.0)
        }
    }
}

impl ScrollController {
    /// Vertical scroll.
    pub fn new() -> Self {
        Self::default()
    }

    /// Enables horizontal scroll.
    pub fn with_horizontal(mut self, enabled: bool) -> Self {
        self.horizontal = enabled;
        self
    }

    /// Turns vertical scrolling on or off (on by default).
    pub fn with_vertical(mut self, enabled: bool) -> Self {
        self.vertical_disabled = !enabled;
        self
    }

    /// What happens at the edges (see [`OverscrollEffect`]).
    pub fn with_overscroll(mut self, effect: OverscrollEffect) -> Self {
        self.set_overscroll(effect);
        self
    }

    /// Changes the edge effect; turning it off drops any stretch.
    pub fn set_overscroll(&mut self, effect: OverscrollEffect) {
        self.overscroll = effect;
        if effect == OverscrollEffect::None {
            self.drop_stretch();
        }
    }

    /// The edge effect.
    pub fn overscroll_effect(&self) -> OverscrollEffect {
        self.overscroll
    }

    /// Reduced motion: no stretch, smooth scrolls and snaps jump.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        let changed = self.reduced_motion != reduced;
        self.reduced_motion = reduced;
        if reduced && changed {
            self.drop_stretch();
            for i in 0..2 {
                if let Animation::Spring(s, origin) = self.am_mut(i).animation {
                    self.am_mut(i).animation = Animation::Idle;
                    let v = (origin + f64::from(s.target)).clamp(0.0, get(self.max_precise(), i));
                    set(&mut self.offset, i, v);
                }
            }
            self.store();
        }
    }

    /// Whether reduced motion is on.
    pub fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// The spring scheme of smooth scrolls and snaps (the theme's).
    pub fn set_motion_scheme(&mut self, scheme: MotionScheme) {
        self.scheme = scheme;
    }

    /// CSS `scroll-snap-type`.
    pub fn set_snap_type(&mut self, snap: SnapType) {
        self.snap = snap;
    }

    /// The snap type.
    pub fn snap_type(&self) -> SnapType {
        self.snap
    }

    /// Enables or disables horizontal scrolling; disabling resets the x offset.
    pub fn set_horizontal(&mut self, enabled: bool) {
        self.horizontal = enabled;
        if !enabled {
            self.offset.0 = 0.0;
            self.motion = [AxisMotion::default(), self.motion[1]];
        }
    }

    /// Enables or disables vertical scrolling; disabling resets the y offset.
    pub fn set_vertical(&mut self, enabled: bool) {
        self.vertical_disabled = !enabled;
        if !enabled {
            self.offset.1 = 0.0;
            self.motion = [self.motion[0], AxisMotion::default()];
        }
    }

    /// Whether horizontal scrolling is enabled.
    pub fn horizontal(&self) -> bool {
        self.horizontal
    }

    /// Whether vertical scrolling is enabled.
    pub fn vertical(&self) -> bool {
        !self.vertical_disabled
    }

    /// Restores and starts writing the offset to `state`. The restored value
    /// is clamped to the content at the next measure.
    pub fn with_state(mut self, state: ScrollState) -> Self {
        let (x, y) = state.offset_precise();
        self.offset = (finite64(x), finite64(y));
        self.state = Some(state);
        self
    }

    fn store(&self) {
        if let Some(state) = &self.state {
            state.store_precise(self.offset.0, self.offset.1);
            let pull = (-self.motion[1].stretch).max(0.0);
            if state.0.pull.distance.replace(pull) != pull {
                state.notify();
            }
        }
    }

    /// Where the stretch of axis `i` rests: 0, or the place a refresh in
    /// progress keeps the content in.
    fn stretch_rest(&self, i: usize) -> f32 {
        match &self.state {
            Some(state) if i == 1 && self.offset.1 <= 0.0 => -state.0.pull.held.get(),
            _ => 0.0,
        }
    }

    /// A gesture that goes on past the start and a component that listens.
    fn pulls(&self, i: usize, rest: f32) -> bool {
        i == 1
            && rest < 0.0
            && self.enabled(1)
            && crate::js::events::scroll_gesture_active()
            && self.state.as_ref().is_some_and(|s| s.0.pull.accepted.get())
    }

    /// The shared state, when the view has one.
    pub fn state(&self) -> Option<&ScrollState> {
        self.state.as_ref()
    }

    /// Offset (x, y) in dp, rounded to `f32` (exact up to 2^24 dp; see
    /// [`offset_precise`](Self::offset_precise)).
    pub fn offset(&self) -> (f32, f32) {
        (self.offset.0 as f32, self.offset.1 as f32)
    }

    /// Horizontal offset, in dp (rounded to `f32`).
    pub fn offset_x(&self) -> f32 {
        self.offset.0 as f32
    }

    /// Vertical offset, in dp (rounded to `f32`).
    pub fn offset_y(&self) -> f32 {
        self.offset.1 as f32
    }

    /// The offset (x, y) exactly, in `f64`. A view whose content is
    /// longer than 2^24 dp (a virtual list of millions of rows) places its
    /// children with this, relative to the viewport.
    pub fn offset_precise(&self) -> (f64, f64) {
        self.offset
    }

    /// The stretch past the edges (x, y) in dp: negative before the
    /// start, positive past the end, 0 at rest.
    pub fn overscroll(&self) -> (f32, f32) {
        (self.motion[0].stretch, self.motion[1].stretch)
    }

    /// Offset plus stretch: where the content is drawn (rounded to
    /// `f32`; see [`visual_offset_precise`](Self::visual_offset_precise)).
    pub fn visual_offset(&self) -> (f32, f32) {
        let (x, y) = self.visual_offset_precise();
        (x as f32, y as f32)
    }

    /// [`visual_offset`](Self::visual_offset) exactly, in `f64`.
    pub fn visual_offset_precise(&self) -> (f64, f64) {
        (
            self.offset.0 + f64::from(self.motion[0].stretch),
            self.offset.1 + f64::from(self.motion[1].stretch),
        )
    }

    /// A fling, a smooth scroll, a snap, a stretch or its hold is in
    /// progress ([`tick`](Self::tick) has work to do).
    pub fn is_animating(&self) -> bool {
        self.hold != Hold::Released
            || self.wheel_run.is_some()
            || self.motion.iter().enumerate().any(|(i, m)| {
                m.stretch != self.stretch_rest(i)
                    || m.stretch_velocity != 0.0
                    || !matches!(m.animation, Animation::Idle)
            })
    }

    /// Viewport size as (width, height), in dp.
    pub fn viewport(&self) -> (f32, f32) {
        self.viewport
    }

    /// Content size as (width, height), in dp (rounded to `f32`).
    pub fn content(&self) -> (f32, f32) {
        (self.content.0 as f32, self.content.1 as f32)
    }

    /// The content size exactly, in `f64`.
    pub fn content_precise(&self) -> (f64, f64) {
        self.content
    }

    fn am_mut(&mut self, i: usize) -> &mut AxisMotion {
        let [x, y] = &mut self.motion;
        if i == 0 {
            x
        } else {
            y
        }
    }

    fn enabled(&self, i: usize) -> bool {
        if i == 0 {
            self.horizontal
        } else {
            !self.vertical_disabled
        }
    }

    /// Largest possible offset on each axis (0 on a disabled axis),
    /// rounded to `f32`.
    pub fn max_offset(&self) -> (f32, f32) {
        let (x, y) = self.max_precise();
        (x as f32, y as f32)
    }

    /// [`max_offset`](Self::max_offset) exactly, in `f64`.
    pub fn max_offset_precise(&self) -> (f64, f64) {
        self.max_precise()
    }

    fn max_precise(&self) -> (f64, f64) {
        let x = if self.horizontal {
            (self.content.0 - f64::from(self.viewport.0)).max(0.0)
        } else {
            0.0
        };
        let y = if self.vertical_disabled {
            0.0
        } else {
            (self.content.1 + f64::from(self.end_inset) - f64::from(self.viewport.1)).max(0.0)
        };
        (x, y)
    }

    /// There is something to scroll on some axis.
    pub fn can_scroll(&self) -> bool {
        let (x, y) = self.max_precise();
        x > 0.0 || y > 0.0
    }

    fn stretch_allowed(&self, i: usize) -> bool {
        self.overscroll == OverscrollEffect::Spring
            && !self.reduced_motion
            && self.enabled(i)
            && get(self.max_precise(), i) > 0.0
    }

    fn drop_stretch(&mut self) {
        for m in &mut self.motion {
            m.stretch = 0.0;
            m.stretch_velocity = 0.0;
        }
        self.hold = Hold::Released;
    }

    /// Room past the content's foot the view can scroll into (0 by
    /// default); it counts in [`max_offset`](Self::max_offset), not in
    /// [`content`](Self::content). Takes effect at the next
    /// [`set_extents`](Self::set_extents).
    pub fn set_end_inset(&mut self, inset: f32) {
        self.end_inset = finite(inset).max(0.0);
    }

    /// Room past the content's foot (see [`set_end_inset`](Self::set_end_inset)).
    pub fn end_inset(&self) -> f32 {
        self.end_inset
    }

    /// Updates the measurements and clamps the offset. `true` if it changed.
    pub fn set_extents(&mut self, viewport: (f32, f32), content: (f32, f32)) -> bool {
        self.set_extents_precise(viewport, (f64::from(content.0), f64::from(content.1)))
    }

    /// [`set_extents`](Self::set_extents) with the content size in
    /// `f64` (a virtual list longer than 2^24 dp). `true` if the offset
    /// changed.
    pub fn set_extents_precise(&mut self, viewport: (f32, f32), content: (f64, f64)) -> bool {
        self.viewport = (finite(viewport.0), finite(viewport.1));
        self.content = (finite64(content.0), finite64(content.1));
        let before = self.offset;
        self.apply_request();
        self.clamp();
        // Content that fits has no stretch, only a pull.
        let pulled = self
            .state
            .as_ref()
            .is_some_and(|state| state.0.pull.accepted.get());
        if !self.can_scroll() && !pulled {
            self.drop_stretch();
        }
        self.store();
        if let Some(state) = &self.state {
            state.store_extents(self.viewport, self.content());
            state.store_end_inset(self.end_inset);
        }
        before != self.offset
    }

    /// Applies the shared state's pending request, if any. A request
    /// to bring a widget into view waits in [`take_into_view`](Self::take_into_view).
    fn apply_request(&mut self) {
        let Some(request) = self
            .state
            .as_ref()
            .and_then(ScrollState::take_scroll_request)
        else {
            return;
        };
        match request {
            ScrollRequest::To { x, y, behavior } => {
                self.apply_request_to(f64::from(x), f64::from(y), behavior);
            }
            ScrollRequest::ToPrecise { x, y, behavior } => self.apply_request_to(x, y, behavior),
            ScrollRequest::IntoView { .. } => self.into_view = Some(request),
        }
    }

    /// A [`ScrollRequest::To`] or [`ScrollRequest::ToPrecise`], in `f64`.
    fn apply_request_to(&mut self, x: f64, y: f64, behavior: ScrollBehavior) {
        let x = if x.is_finite() { x } else { self.offset.0 };
        let y = if y.is_finite() { y } else { self.offset.1 };
        if behavior == ScrollBehavior::Instant || self.reduced_motion {
            self.stop();
            self.offset = (x, y);
        } else {
            self.animate_to(x, y);
        }
    }

    /// A [`ScrollRequest::IntoView`] received through the state,
    /// for the widget to resolve against its layout boxes.
    pub fn take_into_view(&mut self) -> Option<ScrollRequest> {
        self.into_view.take()
    }

    fn clamp(&mut self) {
        let (mx, my) = self.max_precise();
        self.offset = (self.offset.0.clamp(0.0, mx), self.offset.1.clamp(0.0, my));
    }

    /// Stops any fling, smooth scroll or snap where it is (a stretch
    /// still springs back).
    pub fn stop(&mut self) {
        for m in &mut self.motion {
            m.animation = Animation::Idle;
        }
        self.wheel_run = None;
    }

    /// Goes to (x, y), clamped, at once; stops a fling or smooth scroll.
    /// Non-finite values are ignored. `true` if it changed.
    pub fn scroll_to(&mut self, x: f32, y: f32) -> bool {
        self.scroll_to_precise(f64::from(x), f64::from(y))
    }

    /// [`scroll_to`](Self::scroll_to) with the offset in `f64`.
    pub fn scroll_to_precise(&mut self, x: f64, y: f64) -> bool {
        self.stop();
        self.jump(x, y)
    }

    fn jump(&mut self, x: f64, y: f64) -> bool {
        let before = self.offset;
        if x.is_finite() {
            self.offset.0 = x;
        }
        if y.is_finite() {
            self.offset.1 = y;
        }
        self.clamp();
        self.store();
        before != self.offset
    }

    /// Moves the offset by (dx, dy) without stopping what is running
    /// (an anchor correction: content above the view changed size). A fling
    /// or smooth scroll moves with it. `true` if it changed.
    pub fn shift_by(&mut self, dx: f32, dy: f32) -> bool {
        for (i, d) in [dx, dy].into_iter().enumerate() {
            if !d.is_finite() {
                continue;
            }
            // The solvers are relative to their origin: moving the origin
            // moves position and target alike.
            match &mut self.am_mut(i).animation {
                Animation::Idle => {}
                Animation::Fling(_, origin) | Animation::Spring(_, origin) => {
                    *origin += f64::from(d);
                }
            }
        }
        let (x, y) = self.offset;
        let step = |d: f32| if d.is_finite() { f64::from(d) } else { 0.0 };
        self.jump(x + step(dx), y + step(dy))
    }

    /// Adds (dx, dy) to the offset. `true` if it changed.
    pub fn scroll_by(&mut self, dx: f32, dy: f32) -> bool {
        let (x, y) = self.offset;
        self.scroll_to_precise(x + f64::from(dx), y + f64::from(dy))
    }

    fn smooth_spring(&self, position: f32, target: f32, velocity: f32) -> SpringSolver {
        let (stiffness, damping) = SpringPreset::DefaultSpatial.params_for(self.scheme);
        SpringSolver {
            position,
            target,
            velocity,
            stiffness,
            // A scroll never overshoots where it was sent.
            damping_ratio: damping.max(1.0),
            mass: 1.0,
            rest_threshold: SCROLL_REST_DP,
        }
    }

    /// Starts springs toward (x, y), clamped, keeping each axis's speed.
    fn animate_to(&mut self, x: f64, y: f64) -> bool {
        let max = self.max_precise();
        let mut started = false;
        for (i, target) in [x, y].into_iter().enumerate() {
            if !self.enabled(i) || !target.is_finite() {
                continue;
            }
            let target = target.clamp(0.0, get(max, i));
            let from = get(self.offset, i);
            let velocity = match self.am_mut(i).animation {
                Animation::Spring(s, _) => s.velocity,
                Animation::Fling(f, _) => f.velocity,
                Animation::Idle => 0.0,
            };
            if (target - from).abs() < f64::from(SCROLL_REST_DP) && velocity.abs() < SCROLL_REST_DP
            {
                self.am_mut(i).animation = Animation::Idle;
                set(&mut self.offset, i, target);
                continue;
            }
            // Relative to the target, which is then reached exactly.
            self.am_mut(i).animation = Animation::Spring(
                self.smooth_spring((from - target) as f32, 0.0, velocity),
                target,
            );
            started = true;
        }
        self.wheel_run = None;
        self.store();
        started
    }

    /// Goes to (x, y) like CSSOM `scrollTo({behavior})`: clamped and,
    /// with [`SnapStrictness::Mandatory`], moved to the nearest snap point.
    /// `true` if it moved or started moving.
    pub fn scroll_to_with(
        &mut self,
        x: f32,
        y: f32,
        behavior: ScrollBehavior,
        snap: &dyn SnapSource,
    ) -> bool {
        self.scroll_to_with_precise(f64::from(x), f64::from(y), behavior, snap)
    }

    /// [`scroll_to_with`](Self::scroll_to_with) with the offset in
    /// `f64`.
    pub fn scroll_to_with_precise(
        &mut self,
        x: f64,
        y: f64,
        behavior: ScrollBehavior,
        snap: &dyn SnapSource,
    ) -> bool {
        let mut target = [x, y];
        for (i, axis) in AXES.into_iter().enumerate() {
            let Some(t) = target.get_mut(i) else { continue };
            if !t.is_finite() {
                *t = get(self.offset, i);
            }
            if self.snap.on(axis) == Some(SnapStrictness::Mandatory) {
                if let Some(s) = self.snap_offset(i, *t, *t, false, snap) {
                    *t = s;
                }
            }
        }
        let [x, y] = target;
        if behavior == ScrollBehavior::Instant || self.reduced_motion {
            return self.scroll_to_precise(x, y);
        }
        self.animate_to(x, y)
    }

    /// CSSOM `scrollIntoView`: places `rect` (content coordinates)
    /// on each axis by `inline` (horizontal) and `block` (vertical).
    pub fn scroll_into_view(
        &mut self,
        rect: LayoutRect,
        inline: ScrollAlign,
        block: ScrollAlign,
        behavior: ScrollBehavior,
        snap: &dyn SnapSource,
    ) -> bool {
        self.place_into_view(
            Some((f64::from(rect.x), rect.width, inline)),
            (f64::from(rect.y), rect.height, block),
            behavior,
            snap,
        )
    }

    /// [`scroll_into_view`](Self::scroll_into_view) on the vertical
    /// axis for a span that starts at `start` (content coordinates, `f64`)
    /// and is `len` long; the horizontal offset stays. A virtual list uses it
    /// to show a row far down a content longer than 2^24 dp.
    pub fn scroll_span_into_view(
        &mut self,
        start: f64,
        len: f32,
        block: ScrollAlign,
        behavior: ScrollBehavior,
        snap: &dyn SnapSource,
    ) -> bool {
        self.place_into_view(None, (start, len, block), behavior, snap)
    }

    /// Places the spans (start, length, alignment) of each axis; `None` on
    /// the horizontal axis keeps its offset.
    fn place_into_view(
        &mut self,
        inline: Option<(f64, f32, ScrollAlign)>,
        block: (f64, f32, ScrollAlign),
        behavior: ScrollBehavior,
        snap: &dyn SnapSource,
    ) -> bool {
        let place = |(start, len, align): (f64, f32, ScrollAlign), offset: f64, view: f32| {
            let (len, view) = (f64::from(len), f64::from(view));
            match align {
                ScrollAlign::Nearest => {
                    if start < offset || len > view {
                        start
                    } else if start + len > offset + view {
                        start + len - view
                    } else {
                        offset
                    }
                }
                ScrollAlign::Start => start,
                ScrollAlign::Center => start + (len - view) * 0.5,
                ScrollAlign::End => start + len - view,
            }
        };
        let x = match inline {
            Some(span) if self.horizontal => place(span, self.offset.0, self.viewport.0),
            _ => self.offset.0,
        };
        let y = place(block, self.offset.1, self.viewport.1);
        let (cx, cy) = self.offset;
        let still = f64::from(f32::EPSILON);
        if (x - cx).abs() < still && (y - cy).abs() < still {
            return false;
        }
        if behavior == ScrollBehavior::Instant || self.reduced_motion {
            // Showing the target wins over snapping.
            return self.scroll_to_precise(x, y);
        }
        self.scroll_to_with_precise(x, y, behavior, snap)
    }

    /// Smallest scroll that shows `rect` (in content coordinates) entirely;
    /// if larger than the viewport, aligns the start. `true` if it changed.
    pub fn reveal(&mut self, rect: LayoutRect) -> bool {
        self.scroll_into_view(
            rect,
            ScrollAlign::Nearest,
            ScrollAlign::Nearest,
            ScrollBehavior::Instant,
            &NoSnap,
        )
    }

    /// [`reveal`](Self::reveal) with a behavior (focus moves).
    pub fn reveal_with(&mut self, rect: LayoutRect, behavior: ScrollBehavior) -> bool {
        self.scroll_into_view(
            rect,
            ScrollAlign::Nearest,
            ScrollAlign::Nearest,
            behavior,
            &NoSnap,
        )
    }

    /// Paint offset of the children (`child_paint_offset`): the offset plus
    /// any overscroll stretch.
    pub fn paint_offset(&self) -> (f32, f32) {
        let (x, y) = self.visual_offset_precise();
        (-x as f32, -y as f32)
    }

    /// Arrows (line), PageUp/PageDown (80% of the viewport), Home/End. With only the
    /// horizontal axis, Home/End and the pages move along it. `true` if it scrolled.
    pub fn handle_key(&mut self, key: KeyCode) -> bool {
        self.handle_key_with(key, &NoSnap)
    }

    /// [`handle_key`](Self::handle_key) with snap points: a line or
    /// page goes to the next snap point in its direction. A line or page that
    /// asks for more than is left bounces at the edge (with overscroll).
    pub fn handle_key_with(&mut self, key: KeyCode, snap: &dyn SnapSource) -> bool {
        let (x, y) = self.offset;
        let (mx, my) = self.max_precise();
        let horizontal_only = self.horizontal && self.vertical_disabled;
        let page_y = f64::from(self.viewport.1 * SCROLL_PAGE_FRACTION);
        let page_x = f64::from(self.viewport.0 * SCROLL_PAGE_FRACTION);
        let line = f64::from(SCROLL_LINE_DP);
        // (target x, target y, a relative step that may snap and bounce)
        let (tx, ty, step) = match key {
            KeyCode::ArrowUp => (x, y - line, true),
            KeyCode::ArrowDown => (x, y + line, true),
            KeyCode::ArrowLeft if self.horizontal => (x - line, y, true),
            KeyCode::ArrowRight if self.horizontal => (x + line, y, true),
            KeyCode::PageUp if horizontal_only => (x - page_x, y, true),
            KeyCode::PageDown if horizontal_only => (x + page_x, y, true),
            KeyCode::PageUp => (x, y - page_y, true),
            KeyCode::PageDown => (x, y + page_y, true),
            KeyCode::Home if horizontal_only => (0.0, y, false),
            KeyCode::End if horizontal_only => (mx, y, false),
            KeyCode::Home => (x, 0.0, false),
            KeyCode::End => (x, my, false),
            _ => return false,
        };
        let mut target = [tx, ty];
        let mut bounced = false;
        if step {
            for (i, slot) in target.iter_mut().enumerate() {
                let (from, want) = (get(self.offset, i), *slot);
                if want == from {
                    continue;
                }
                if let Some(s) = self.snap_offset(i, from, want, true, snap) {
                    *slot = s;
                }
                let past = (want - want.clamp(0.0, get((mx, my), i))) as f32;
                if past != 0.0 && self.stretch_allowed(i) && self.am_mut(i).stretch == 0.0 {
                    let speed = (past.abs() * KEY_BOUNCE_GAIN).min(KEY_BOUNCE_MAX_VELOCITY);
                    self.am_mut(i).stretch_velocity = speed * past.signum();
                    bounced = true;
                }
            }
        }
        let moved = self.scroll_to_precise(target[0], target[1]);
        moved || bounced
    }

    /// Wheel: `delta_y` scrolls vertically; with Shift (or only the horizontal axis
    /// enabled) it scrolls horizontally; `delta_x` scrolls horizontally. `true` if it
    /// scrolled (or stretched, with overscroll).
    ///
    /// A touch pan arrives as wheel deltas while
    /// [`crate::js::events::scroll_gesture_active`]; the stretch is then held
    /// until [`end_gesture`](Self::end_gesture). Otherwise it is released
    /// [`WHEEL_IDLE_SECONDS`] after the last event.
    pub fn handle_wheel(&mut self, delta_x: f32, delta_y: f32, shift: bool) -> bool {
        self.wheel_by(delta_x, delta_y, shift)
    }

    /// [`handle_wheel`](Self::handle_wheel) for a scroll area that passed
    /// the hit-test rule ([`WheelClaim`]): the one way a widget with
    /// children scrolls with the wheel.
    pub fn take_wheel(&mut self, claim: WheelClaim) -> bool {
        self.wheel_by(claim.delta_x, claim.delta_y, claim.shift)
    }

    fn wheel_by(&mut self, delta_x: f32, delta_y: f32, shift: bool) -> bool {
        let dx = if delta_x.is_finite() { delta_x } else { 0.0 };
        let dy = if delta_y.is_finite() { delta_y } else { 0.0 };
        let sideways = self.horizontal && (shift || self.vertical_disabled);
        let content = if sideways {
            [-(dx + dy), 0.0]
        } else if self.horizontal {
            [-dx, -dy]
        } else {
            [0.0, -dy]
        };
        self.drag_by(content)
    }

    /// Moves the content by `delta` (content direction: positive scrolls
    /// toward the end), undoing a stretch first and stretching past an edge.
    fn drag_by(&mut self, delta: [f32; 2]) -> bool {
        let pass = chain::pass();
        let gesture = crate::js::events::scroll_gesture_active();
        let before = self.offset;
        let max = self.max_precise();
        let mut stretched = false;
        for (i, d) in delta.into_iter().enumerate() {
            if d == 0.0 || !self.enabled(i) {
                continue;
            }
            let dim = get(self.viewport, i);
            let mut rest = d;
            // 1. Pushing back against a stretch shrinks it first.
            let s = self.am_mut(i).stretch;
            if s != 0.0 && rest.signum() != s.signum() {
                let left = rubber_band_inverse(s.abs(), dim) - rest.abs();
                if left > 0.0 {
                    self.am_mut(i).stretch = s.signum() * rubber_band(left, dim);
                    rest = 0.0;
                } else {
                    self.am_mut(i).stretch = 0.0;
                    rest = rest.signum() * -left;
                }
                self.am_mut(i).stretch_velocity = 0.0;
                stretched = true;
            }
            if rest == 0.0 {
                continue;
            }
            // 2. Real scrolling (not in the stretch pass: nobody could).
            if pass != chain::Pass::Stretch {
                let want = get(self.offset, i) + f64::from(rest);
                let to = want.clamp(0.0, get(max, i));
                self.am_mut(i).animation = Animation::Idle;
                set(&mut self.offset, i, to);
                // What is left past the edge (exactly 0 inside the range).
                rest = (want - to) as f32;
            }
            // 3. What is left past the edge stretches.
            if rest != 0.0
                && pass != chain::Pass::ScrollOnly
                && (self.stretch_allowed(i) || self.pulls(i, rest))
            {
                let s = self.am_mut(i).stretch;
                let raw = if s == 0.0 || s.signum() == rest.signum() {
                    rubber_band_inverse(s.abs(), dim)
                } else {
                    0.0
                };
                self.am_mut(i).stretch = rest.signum() * rubber_band(raw + rest.abs(), dim);
                self.am_mut(i).stretch_velocity = 0.0;
                stretched = true;
            }
        }
        let moved = before != self.offset;
        if !(moved || stretched) {
            return false;
        }
        self.last_move = chain::bump();
        if gesture {
            self.hold = Hold::Gesture;
            self.gesture_moved = true;
            self.wheel_run = None;
        } else {
            self.hold = if stretched || self.hold != Hold::Released {
                Hold::Wheel(WHEEL_IDLE_SECONDS)
            } else {
                Hold::Released
            };
            let from = self.wheel_run.map_or(before, |r| r.from);
            self.wheel_run = (self.snap != SnapType::None).then_some(WheelRun { from, idle: 0.0 });
        }
        self.store();
        true
    }

    /// A touch or trackpad gesture ended with the finger moving at
    /// (`velocity_x`, `velocity_y`) dp/s (same signs as wheel deltas: a
    /// finger moving down is positive). The stretch springs back; the
    /// controller that moved last in the gesture flings (or snaps) with that
    /// speed. Returns whether this controller took part in the gesture.
    pub fn end_gesture(&mut self, velocity_x: f32, velocity_y: f32, snap: &dyn SnapSource) -> bool {
        let took_part = std::mem::take(&mut self.gesture_moved);
        if self.hold == Hold::Gesture {
            self.hold = Hold::Released;
        }
        if !took_part {
            return false;
        }
        let pull = -self.motion[1].stretch;
        if let Some(state) = self.state.as_ref().filter(|_| pull > 0.0) {
            if state.0.pull.accepted.get() {
                state.0.pull.released.set(Some(pull));
                state.notify();
            }
        }
        let owner = self.last_move == chain::sequence();
        let speeds = [
            -physics::clamp_speed(velocity_x, FLING_MAX_VELOCITY),
            -physics::clamp_speed(velocity_y, FLING_MAX_VELOCITY),
        ];
        let mut target = [None, None];
        for (i, v) in speeds.into_iter().enumerate() {
            if !self.enabled(i) {
                continue;
            }
            let v = if owner { v } else { 0.0 };
            if self.am_mut(i).stretch != 0.0 {
                // Released while stretched: the spring takes the finger's speed.
                self.am_mut(i).stretch_velocity = v;
                continue;
            }
            let from = get(self.offset, i);
            // Relative to where it starts (see `Animation::Fling`).
            let fling = DecaySolver::new(0.0, v)
                .with_friction(FLING_FRICTION)
                .with_velocity_threshold(FLING_STOP_VELOCITY);
            let fast = v.abs() >= FLING_MIN_VELOCITY;
            let rest = if fast {
                (from + f64::from(fling.target())).clamp(0.0, get(self.max_precise(), i))
            } else {
                from
            };
            if let Some(s) = self.snap_offset(i, from, rest, fast, snap) {
                if let Some(slot) = target.get_mut(i) {
                    *slot = Some((s, v));
                }
            } else if fast {
                self.am_mut(i).animation = Animation::Fling(fling, from);
            }
        }
        for (i, t) in target.into_iter().enumerate() {
            let Some((s, v)) = t else { continue };
            if self.reduced_motion {
                set(&mut self.offset, i, s);
                self.am_mut(i).animation = Animation::Idle;
            } else {
                let from = get(self.offset, i);
                self.am_mut(i).animation =
                    Animation::Spring(self.smooth_spring((from - s) as f32, 0.0, v), s);
            }
        }
        self.store();
        true
    }

    /// Snap offset on axis `i` for a scroll from `from` meant to rest at
    /// `intended`; `directional` keeps it from going backwards.
    fn snap_offset(
        &self,
        i: usize,
        from: f64,
        intended: f64,
        directional: bool,
        snap: &dyn SnapSource,
    ) -> Option<f64> {
        let axis = *AXES.get(i)?;
        let strictness = self.snap.on(axis)?;
        if !self.enabled(i) {
            return None;
        }
        let max = get(self.max_precise(), i);
        let (before, after) = snap.around_precise(axis, intended);
        let nearest = match (before, after) {
            (Some(a), Some(b)) => {
                if (intended - a).abs() <= (b - intended).abs() {
                    a
                } else {
                    b
                }
            }
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => return None,
        };
        let mut target = nearest.clamp(0.0, max);
        let direction = intended - from;
        if directional && direction.abs() > 0.5 && (target - from) * direction.signum() <= 0.5 {
            // The nearest point lies behind the motion: the next one ahead.
            let ahead = if direction > 0.0 {
                snap.around_precise(axis, from + 0.5).1
            } else {
                snap.around_precise(axis, from - 0.5).0
            };
            if let Some(a) = ahead {
                target = a.clamp(0.0, max);
            }
        }
        if strictness == SnapStrictness::Proximity
            && (target - intended).abs()
                > f64::from(SNAP_PROXIMITY_FRACTION * get(self.viewport, i))
        {
            return None;
        }
        Some(target)
    }

    /// Snaps at once to the nearest snap point (after a layout
    /// change, CSS re-snapping). `true` if it moved.
    pub fn resnap(&mut self, snap: &dyn SnapSource) -> bool {
        if self.snap == SnapType::None || self.is_animating() {
            return false;
        }
        let mut target = [self.offset.0, self.offset.1];
        for (i, t) in target.iter_mut().enumerate() {
            if AXES.get(i).and_then(|a| self.snap.on(*a)) == Some(SnapStrictness::Mandatory) {
                if let Some(s) = self.snap_offset(i, *t, *t, false, snap) {
                    *t = s;
                }
            }
        }
        self.jump(target[0], target[1])
    }

    /// Advances flings, smooth scrolls, snaps and the overscroll
    /// spring by `dt` seconds. Returns whether anything is still moving (the
    /// widget's `tick` returns it, so no frame runs at rest).
    pub fn tick(&mut self, dt: f32, snap: &dyn SnapSource) -> bool {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.1)
        } else {
            0.0
        };
        let before = (self.offset, self.motion[1].stretch);
        // The gesture or the wheel run ends.
        match self.hold {
            Hold::Gesture if !crate::js::events::scroll_gesture_active() => {
                self.hold = Hold::Released;
                self.gesture_moved = false;
            }
            Hold::Wheel(left) => {
                let left = left - dt;
                self.hold = if left <= 0.0 {
                    Hold::Released
                } else {
                    Hold::Wheel(left)
                };
            }
            _ => {}
        }
        if let Some(mut run) = self.wheel_run {
            run.idle += dt;
            if run.idle >= WHEEL_IDLE_SECONDS {
                self.wheel_run = None;
                let mut target = [None, None];
                for (i, t) in target.iter_mut().enumerate() {
                    let (from, now) = (get(run.from, i), get(self.offset, i));
                    *t = self.snap_offset(i, from, now, true, snap);
                }
                let [tx, ty] = target;
                if tx.is_some() || ty.is_some() {
                    let (x, y) = (tx.unwrap_or(self.offset.0), ty.unwrap_or(self.offset.1));
                    if self.reduced_motion {
                        self.jump(x, y);
                    } else {
                        self.animate_to(x, y);
                    }
                }
            } else {
                self.wheel_run = Some(run);
            }
        }
        let max = self.max_precise();
        for i in 0..2 {
            let limit = get(max, i);
            match self.am_mut(i).animation {
                Animation::Idle => {}
                Animation::Fling(mut fling, origin) => {
                    let active = fling.step(dt);
                    let position = origin + f64::from(fling.position);
                    if position < 0.0 || position > limit {
                        // The fling hits the edge: its speed goes into the stretch.
                        set(&mut self.offset, i, position.clamp(0.0, limit));
                        self.am_mut(i).animation = Animation::Idle;
                        if self.stretch_allowed(i) {
                            self.am_mut(i).stretch_velocity =
                                physics::clamp_speed(fling.velocity, FLING_MAX_VELOCITY);
                        }
                    } else {
                        set(&mut self.offset, i, position);
                        self.am_mut(i).animation = if active {
                            Animation::Fling(fling, origin)
                        } else {
                            Animation::Idle
                        };
                    }
                }
                Animation::Spring(mut spring, mut origin) => {
                    let target = origin + f64::from(spring.target);
                    let clamped = target.clamp(0.0, limit);
                    if clamped != target {
                        // The content shrank under the target: the spring
                        // goes on from the same place toward the new end.
                        spring.position = (origin + f64::from(spring.position) - clamped) as f32;
                        spring.target = 0.0;
                        origin = clamped;
                    }
                    let active = spring.step(dt);
                    let position = origin + f64::from(spring.position);
                    set(&mut self.offset, i, position.clamp(0.0, limit));
                    self.am_mut(i).animation = if active {
                        Animation::Spring(spring, origin)
                    } else {
                        set(&mut self.offset, i, origin + f64::from(spring.target));
                        Animation::Idle
                    };
                }
            }
            let released = self.hold == Hold::Released;
            let rest = self.stretch_rest(i);
            let reduced = self.reduced_motion;
            let m = self.am_mut(i);
            if released && (m.stretch != rest || m.stretch_velocity != 0.0) {
                let mut spring = physics::overscroll_spring(m.stretch - rest, m.stretch_velocity);
                if !reduced && spring.step(dt) {
                    m.stretch = rest + spring.position;
                    m.stretch_velocity = spring.velocity;
                } else {
                    m.stretch = rest;
                    m.stretch_velocity = 0.0;
                }
            }
        }
        if before != (self.offset, self.motion[1].stretch) {
            self.store();
        }
        self.is_animating()
    }

    /// Scrollbar of `axis` inside `track` (the viewport on screen): 4 dp
    /// thick at 2 dp from the edge, proportional length (minimum 24 dp).
    /// `None` when the axis does not scroll.
    pub fn thumb(&self, axis: ScrollAxis, track: LayoutRect) -> Option<LayoutRect> {
        self.thumb_styled(axis, track, &ScrollbarStyle::default())
    }

    /// [`thumb`](Self::thumb) with a [`ScrollbarStyle`]'s thickness,
    /// margin and minimum length. While stretched past an edge the thumb
    /// shortens against that edge, like iOS.
    pub fn thumb_styled(
        &self,
        axis: ScrollAxis,
        track: LayoutRect,
        style: &ScrollbarStyle,
    ) -> Option<LayoutRect> {
        let (mx, my) = self.max_precise();
        let i = index(axis);
        let (max, offset, len) = match axis {
            ScrollAxis::Vertical => (my, self.offset.1, track.height),
            ScrollAxis::Horizontal => (mx, self.offset.0, track.width),
        };
        if max <= 0.0 || len <= 0.0 {
            return None;
        }
        // The fraction scrolled, in `f64` (exact on a very long content).
        let fraction = (offset / max) as f32;
        let max = max as f32;
        let thickness = finite(style.thickness);
        let margin = finite(style.margin);
        let size = (len * len / (len + max))
            .max(finite(style.min_length))
            .min(len);
        let stretch = if i == 0 {
            self.motion[0].stretch
        } else {
            self.motion[1].stretch
        };
        let (size, pos) = if stretch == 0.0 {
            (size, (len - size) * fraction)
        } else {
            let squeezed = (size - stretch.abs()).max(thickness * 2.0).min(size);
            let pos = if stretch < 0.0 { 0.0 } else { len - squeezed };
            (squeezed, pos)
        };
        Some(match axis {
            ScrollAxis::Vertical => LayoutRect::new(
                track.x + track.width - margin - thickness,
                track.y + pos,
                thickness,
                size,
            ),
            ScrollAxis::Horizontal => LayoutRect::new(
                track.x + pos,
                track.y + track.height - margin - thickness,
                size,
                thickness,
            ),
        })
    }

    /// How far the thumb of `axis` can travel along `track` (for
    /// dragging it); `None` when it cannot move.
    pub fn thumb_travel(
        &self,
        axis: ScrollAxis,
        track: LayoutRect,
        style: &ScrollbarStyle,
    ) -> Option<f32> {
        let thumb = self.thumb_styled(axis, track, style)?;
        let travel = match axis {
            ScrollAxis::Vertical => track.height - thumb.height,
            ScrollAxis::Horizontal => track.width - thumb.width,
        };
        (travel > 0.0).then_some(travel)
    }
}

#[cfg(test)]
mod tests;
