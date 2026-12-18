//! Drag and drop with typed data, between widgets and between windows.
//!
//! One drag session exists per UI thread, so it can cross the windows of the
//! process. A **source** starts it with [`start_drag`] (pointer) or
//! [`start_keyboard_drag`] (keyboard), handing over a [`DragData`]: any value
//! behind an `Rc<dyn Any>`, read back by type with [`DragData::get`]. The
//! [`InteractionManager`](crate::core::interaction::InteractionManager) then
//! routes the session: while it is active the widget under the pointer (and
//! its ancestors) is asked with [`DomEventKind::DragOver`], and a **target**
//! that takes the payload answers with [`accept_drag`].
//!
//! ## Protocol of a target
//!
//! | Event | Meaning | What the target does |
//! | --- | --- | --- |
//! | `DragOver` | The drag is over the widget or one of its descendants (asked on every move). | Reads [`drag_data`], calls [`accept_drag`] (or [`accept_drag_with`] and a [`DropHint`]) when it takes the payload and returns `Handled`. It shows nothing yet unless [`drag_target`] is already itself. |
//! | `DragEnter` | The session chose this widget (the innermost that accepted). | Shows its highlight. |
//! | `DragLeave` | Another target took over, the pointer left or the drag was cancelled. | Clears the highlight. |
//! | `Drop` | The payload was released on this widget. | Reads [`drag_data`] and the accepted effect ([`drag_effect`]), acts and returns a response other than `Ignored`. |
//!
//! A target that takes the payload in one part of itself only (a docking
//! zone, the gap between two rows) answers with [`accept_drag_with`] and a
//! [`DropHint`]: the session paints that area in the target's window, under
//! the preview, so the target draws nothing for it.
//!
//! The source receives [`DomEventKind::DragEnd`] with the outcome: whether a
//! target took the drop, whether the drag was cancelled, where the payload
//! was released and whether that was outside every window of the app (a
//! panel torn off into a window of its own). The payload is reached through
//! the session, never copied into an event, so a widget that ignores these
//! events pays nothing.
//!
//! ## Sessions without a source
//!
//! Files dragged in from the operating system, or a window dragged by its
//! handle, have no source widget. The host opens such a session with
//! [`start_host_drag`], routes it over its windows with the same
//! [`InteractionManager`](crate::core::interaction::InteractionManager)
//! calls (`drag_over`, `drag_exit`, `drag_drop_at`) and closes it with
//! [`end_host_drag`]. Targets see the same `DragOver` and `Drop`; nobody
//! hears `DragEnd`.
//!
//! Such a session cannot outlive its gesture. While the operating system
//! drags something over the app, no window of the app sees a pointer
//! button, so a button that reaches an
//! [`InteractionManager`](crate::core::interaction::InteractionManager)
//! means the host lost the end of the gesture. A press cancels the session
//! at once. A release marks it **stale** ([`host_drag_stale`]): anything the
//! host does with it afterwards (routing it over a window,
//! [`renew_host_drag`], replacing its payload) clears the mark; otherwise
//! the host cancels it at its next idle point, the next button cancels it,
//! and the next [`start_drag`] replaces it. A host that lost the end of a
//! drag never blocks the drags of the app.
//!
//! ## Cancel
//!
//! A drag ends cancelled on Escape, on a cancelled pointer, and when the
//! window that drives it loses the focus or is hidden
//! ([`InteractionManager::window_deactivated`](crate::core::interaction::InteractionManager::window_deactivated)),
//! whatever started it.
//!
//! ## Keyboard
//!
//! A focused source picks its payload up with [`start_keyboard_drag`]. The
//! manager then takes the keys: Tab, Shift+Tab and the arrows walk the
//! targets that accept the payload (in tree order), Enter or Space drops on
//! the current one and Escape cancels.
//!
//! ## Observing
//!
//! [`drag_session`] gives the state as signals (active, source, target,
//! accepted effect, label) for any interface that reacts to a drag;
//! [`drag_snapshot`] is the same state as plain data for telemetry and
//! automation.
//!
//! [`DomEventKind::DragOver`]: crate::js::events::DomEventKind::DragOver
//! [`DomEventKind::DragEnd`]: crate::js::events::DomEventKind::DragEnd

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::core::coords::LogicalPoint;
use crate::core::feedback::{request_feedback, FeedbackKind};
use crate::core::graph::Signal;
use crate::core::theme::ThemeManager;
use crate::core::widget::{TextDrawCommand, WidgetId};
use crate::layout::engine::LayoutRect;
use crate::scene::instance::GpuPrimitiveInstance;

/// What a drop does with the payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DragEffect {
    /// The payload leaves the source and lands on the target.
    Move,
    /// The target gets a copy; the source keeps its own.
    Copy,
    /// The target gets a reference to the payload.
    Link,
}

/// The set of [`DragEffect`]s a source allows.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct DragEffects(u8);

impl DragEffects {
    /// No effect: nothing can be dropped.
    pub const NONE: Self = Self(0);
    /// Only [`DragEffect::Move`].
    pub const MOVE: Self = Self(1);
    /// Only [`DragEffect::Copy`].
    pub const COPY: Self = Self(2);
    /// Only [`DragEffect::Link`].
    pub const LINK: Self = Self(4);
    /// Move, copy and link.
    pub const ALL: Self = Self(7);

    const fn bit(effect: DragEffect) -> u8 {
        match effect {
            DragEffect::Move => 1,
            DragEffect::Copy => 2,
            DragEffect::Link => 4,
        }
    }

    /// Whether `effect` is allowed.
    pub const fn contains(self, effect: DragEffect) -> bool {
        self.0 & Self::bit(effect) != 0
    }

    /// This set plus `effect`.
    #[must_use]
    pub const fn with(self, effect: DragEffect) -> Self {
        Self(self.0 | Self::bit(effect))
    }

    /// Whether no effect is allowed.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The first allowed effect, in the order move, copy, link.
    pub const fn preferred(self) -> Option<DragEffect> {
        if self.contains(DragEffect::Move) {
            Some(DragEffect::Move)
        } else if self.contains(DragEffect::Copy) {
            Some(DragEffect::Copy)
        } else if self.contains(DragEffect::Link) {
            Some(DragEffect::Link)
        } else {
            None
        }
    }
}

impl From<DragEffect> for DragEffects {
    fn from(effect: DragEffect) -> Self {
        Self::NONE.with(effect)
    }
}

impl std::ops::BitOr for DragEffects {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl std::ops::BitOr<DragEffect> for DragEffect {
    type Output = DragEffects;
    fn bitor(self, other: DragEffect) -> DragEffects {
        DragEffects::from(self).with(other)
    }
}

impl std::fmt::Debug for DragEffects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut set = f.debug_set();
        for effect in [DragEffect::Move, DragEffect::Copy, DragEffect::Link] {
            if self.contains(effect) {
                set.entry(&effect);
            }
        }
        set.finish()
    }
}

/// The payload of a drag: one value of any type, shared, with the text that
/// names it for the preview chip and for assistive technology.
///
/// ```
/// use iron_engine_core::core::drag_drop::DragData;
///
/// #[derive(Debug, PartialEq)]
/// struct Track(u32);
///
/// let data = DragData::new(Track(7)).with_label("Track 7");
/// assert!(data.is::<Track>());
/// assert_eq!(data.get::<Track>(), Some(&Track(7)));
/// assert_eq!(data.get::<String>(), None);
/// assert_eq!(data.label(), "Track 7");
/// ```
#[derive(Clone)]
pub struct DragData {
    value: Rc<dyn Any>,
    type_id: TypeId,
    type_name: &'static str,
    label: String,
}

impl DragData {
    /// A payload holding `value`.
    pub fn new<T: Any>(value: T) -> Self {
        Self::from_rc(Rc::new(value))
    }

    /// A payload sharing a value the source already keeps in an `Rc`.
    pub fn from_rc<T: Any>(value: Rc<T>) -> Self {
        Self {
            value,
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
            label: String::new(),
        }
    }

    /// The text that names the payload: shown on the preview chip and
    /// announced by the keyboard path.
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// The value, when it is a `T`.
    pub fn get<T: Any>(&self) -> Option<&T> {
        self.value.downcast_ref::<T>()
    }

    /// Whether the value is a `T`.
    pub fn is<T: Any>(&self) -> bool {
        self.type_id == TypeId::of::<T>()
    }

    /// The type of the value.
    pub fn type_id(&self) -> TypeId {
        self.type_id
    }

    /// The Rust name of the value's type (for logs and telemetry).
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    /// The text that names the payload.
    pub fn label(&self) -> &str {
        &self.label
    }
}

impl std::fmt::Debug for DragData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DragData")
            .field("type", &self.type_name)
            .field("label", &self.label)
            .finish()
    }
}

/// What a custom preview painter receives.
pub struct DragPreviewFrame<'a> {
    /// The pointer (or, by keyboard, the middle of the current target), in
    /// the logical coordinates of the window being painted.
    pub position: LogicalPoint,
    /// The window, in logical pixels.
    pub viewport: LayoutRect,
    /// The theme of the window.
    pub theme: &'a ThemeManager,
    /// The payload.
    pub data: &'a DragData,
    /// The effect the current target accepted, if any.
    pub effect: Option<DragEffect>,
}

impl std::fmt::Debug for DragPreviewFrame<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DragPreviewFrame")
            .field("position", &self.position)
            .field("viewport", &self.viewport)
            .field("data", &self.data)
            .field("effect", &self.effect)
            .finish_non_exhaustive()
    }
}

/// Paints a custom drag preview into the overlay layer.
pub type DragPreviewPainter =
    Rc<dyn Fn(&DragPreviewFrame<'_>, &mut Vec<GpuPrimitiveInstance>, &mut Vec<TextDrawCommand>)>;

/// What follows the pointer while the drag lasts. The session paints it once,
/// in the overlay layer of the window under the pointer, so it is never
/// clipped by the source.
#[derive(Clone, Default)]
pub enum DragPreview {
    /// A chip with the payload's label, in the theme's
    /// `StyleSlot::DragChip` (the default).
    #[default]
    Chip,
    /// The source paints its own ghost in its window; the chip shows only in
    /// the other windows the drag crosses.
    SourcePainted,
    /// A painter of the source's choice.
    Custom(DragPreviewPainter),
    /// Nothing follows the pointer: the operating system draws its own
    /// image (files dragged in from another app). A target's [`DropHint`]
    /// is still painted.
    Hidden,
}

impl std::fmt::Debug for DragPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Chip => "Chip",
            Self::SourcePainted => "SourcePainted",
            Self::Custom(_) => "Custom",
            Self::Hidden => "Hidden",
        })
    }
}

/// The area a target highlights while it is the chosen one: published with
/// [`accept_drag_with`] and painted by the session in the target's window
/// (the theme's `StyleSlot::DragPreview`, a faded tint with an opaque
/// outline), under the preview. A docking zone, an insertion gap or a cell
/// is drawn this way, so the target paints nothing for its highlight.
///
/// ```
/// use iron_engine_core::core::drag_drop::DropHint;
/// use iron_engine_core::layout::engine::LayoutRect;
///
/// let zone = LayoutRect::new(0.0, 0.0, 200.0, 300.0);
/// assert_eq!(DropHint::area(zone).rect(), zone);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropHint {
    rect: LayoutRect,
}

impl DropHint {
    /// A hint over `rect`, in the logical coordinates of the target's window.
    pub const fn area(rect: LayoutRect) -> Self {
        Self { rect }
    }

    /// The highlighted area, in the logical coordinates of the target's window.
    pub const fn rect(self) -> LayoutRect {
        self.rect
    }
}

/// What a source hands over when a drag starts.
#[derive(Debug, Clone)]
pub struct DragStart {
    /// The payload.
    pub data: DragData,
    /// The effects the source allows (default: move).
    pub effects: DragEffects,
    /// What follows the pointer.
    pub preview: DragPreview,
}

impl DragStart {
    /// A drag of `data` that allows a move and shows the chip.
    pub fn new(data: DragData) -> Self {
        Self {
            data,
            effects: DragEffects::MOVE,
            preview: DragPreview::Chip,
        }
    }

    /// The effects the source allows.
    #[must_use]
    pub fn with_effects(mut self, effects: impl Into<DragEffects>) -> Self {
        self.effects = effects.into();
        self
    }

    /// What follows the pointer.
    #[must_use]
    pub fn with_preview(mut self, preview: DragPreview) -> Self {
        self.preview = preview;
        self
    }
}

/// How the session is driven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DragMode {
    /// A pressed pointer moves the payload.
    Pointer,
    /// Keys choose the target and drop.
    Keyboard,
}

/// The session as plain data ([`drag_snapshot`]).
#[derive(Debug, Clone, PartialEq)]
pub struct DragSnapshot {
    /// The widget that started the drag; `None` for a session the host
    /// drives ([`start_host_drag`]: files from the operating system, a
    /// window dragged by its handle).
    pub source: Option<WidgetId>,
    /// Pointer or keyboard.
    pub mode: DragMode,
    /// The pointer, in the logical coordinates of the window it is over (by
    /// keyboard, the middle of the current target).
    pub position: LogicalPoint,
    /// The effects the source allows.
    pub effects: DragEffects,
    /// The target that accepted the payload, if any.
    pub target: Option<WidgetId>,
    /// The effect that target accepted.
    pub effect: Option<DragEffect>,
    /// The area that target highlights, if it published one.
    pub hint: Option<DropHint>,
    /// The host drives the session ([`start_host_drag`]).
    pub hosted: bool,
    /// The host drives the session and a pointer button of the app was
    /// released since it last did anything with it: the gesture is over
    /// ([`host_drag_stale`]).
    pub stale: bool,
    /// The payload's label.
    pub label: String,
    /// The Rust type name of the payload.
    pub type_name: &'static str,
}

/// The session as signals ([`drag_session`]). Every signal holds its resting
/// value (`false`, `None`, empty) while no drag is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DragSignals {
    /// A drag is in progress.
    pub active: Signal<bool>,
    /// The widget that started it.
    pub source: Signal<Option<WidgetId>>,
    /// The target that accepted the payload.
    pub target: Signal<Option<WidgetId>>,
    /// The effect that target accepted.
    pub effect: Signal<Option<DragEffect>>,
    /// The payload's label.
    pub label: Signal<String>,
}

/// What a target is asked: one answer, or every widget that would accept.
enum Probe {
    /// No question is open.
    Idle,
    /// The first widget to accept wins (the innermost on the path).
    First(Option<(WidgetId, DragEffect, Option<DropHint>)>),
    /// Every widget that accepts is listed (the keyboard walk).
    Survey(Vec<(WidgetId, DragEffect)>),
}

struct Session {
    serial: u64,
    data: DragData,
    effects: DragEffects,
    preview: DragPreview,
    /// `None` for a session the host drives.
    source: Option<WidgetId>,
    mode: DragMode,
    position: LogicalPoint,
    target: Option<(WidgetId, DragEffect)>,
    /// The area the current target highlights.
    hint: Option<DropHint>,
    probe: Probe,
    /// An interaction manager is routing the session.
    owned: bool,
    /// The host drives the session ([`start_host_drag`]); no manager takes it.
    hosted: bool,
    /// Hosted, and a pointer button of the app came after the host's last
    /// word: the gesture that carried the session is over.
    stale: bool,
    /// A target took the drop.
    dropped: bool,
    /// Root of the tree the pointer is over (where the preview is painted).
    pointer_root: Option<WidgetId>,
}

iron_thread_store::thread_store! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static SIGNALS: Cell<Option<DragSignals>> = const { Cell::new(None) };
    static THRESHOLD: Cell<f32> = const { Cell::new(4.0) };
    static SERIAL: Cell<u64> = const { Cell::new(0) };
}

fn read<R>(f: impl FnOnce(&Session) -> R) -> Option<R> {
    if !drag_active() {
        return None;
    }
    SESSION.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref().map(f)))
}

fn write<R>(f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    if !drag_active() {
        return None;
    }
    SESSION.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

/// What [`sync_signals`] publishes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sync {
    /// The source, the target and its effect.
    Routing,
    /// Those and the payload's label (the session started, ended or took
    /// another payload): only then is the label copied.
    Payload,
}

/// Publishes the session to the signals, when something asked for them.
fn sync_signals(what: Sync) {
    let Some(signals) = SIGNALS.with(Cell::get) else {
        return;
    };
    let state = read(|s| (s.source, s.target));
    let active = state.is_some();
    let (source, target) = state.unwrap_or_default();
    signals.active.set_if_changed(active);
    signals.source.set_if_changed(source);
    signals.target.set_if_changed(target.map(|t| t.0));
    signals.effect.set_if_changed(target.map(|t| t.1));
    if what == Sync::Payload {
        signals
            .label
            .set_if_changed(read(|s| s.data.label.clone()).unwrap_or_default());
    }
}

/// The drag session of this thread as signals. They are created on the first
/// call and live as long as the thread; an interface that shows "drop here"
/// only while something is dragged reads `active`, a target that wants to
/// know whether it is the chosen one compares `target` with its id.
pub fn drag_session() -> DragSignals {
    if let Some(signals) = SIGNALS.with(Cell::get) {
        return signals;
    }
    let signals = DragSignals {
        active: Signal::new_unscoped(false),
        source: Signal::new_unscoped(None),
        target: Signal::new_unscoped(None),
        effect: Signal::new_unscoped(None),
        label: Signal::new_unscoped(String::new()),
    };
    SIGNALS.with(|s| s.set(Some(signals)));
    sync_signals(Sync::Payload);
    signals
}

/// Whether a drag is in progress on this thread. One thread-local read: the
/// input path asks it before doing any drag work.
pub fn drag_active() -> bool {
    ACTIVE.with(Cell::get)
}

/// Distance in dp a pressed pointer travels before the press is a drag: the
/// operating system's setting, published by the interaction manager on every
/// press. Sources compare their travel with it instead of a constant.
pub fn drag_threshold_dp() -> f32 {
    THRESHOLD.with(Cell::get)
}

pub(crate) fn set_drag_threshold_dp(threshold: f32) {
    THRESHOLD.with(|t| t.set(threshold));
}

fn begin(source: Option<WidgetId>, at: LogicalPoint, start: DragStart, mode: DragMode) -> bool {
    if start.effects.is_empty() {
        return false;
    }
    // A session an interaction manager routes ends only through it, and
    // one the host drives only through the host, unless its gesture is
    // over (stale): then the new one takes its place.
    if read(|s| s.owned || (s.hosted && !s.stale)).unwrap_or(false) {
        return false;
    }
    let hosted = source.is_none();
    let serial = SERIAL.with(|n| {
        let next = n.get().wrapping_add(1).max(1);
        n.set(next);
        next
    });
    let session = Session {
        serial,
        data: start.data,
        effects: start.effects,
        preview: start.preview,
        source,
        mode,
        position: at,
        target: None,
        hint: None,
        probe: Probe::Idle,
        owned: false,
        hosted,
        stale: false,
        dropped: false,
        pointer_root: None,
    };
    let replaced = SESSION.with(|s| {
        s.try_borrow_mut()
            .map(|mut slot| slot.replace(session))
            .ok()
    });
    let Some(replaced) = replaced else {
        return false;
    };
    // The payload it replaces is dropped outside the borrow.
    drop(replaced);
    ACTIVE.with(|a| a.set(true));
    // The operating system gives its own feedback for what it drags.
    if !hosted {
        request_feedback(FeedbackKind::DragStart);
    }
    sync_signals(Sync::Payload);
    true
}

/// Starts a pointer drag of `start.data` from `source`, with the pointer at
/// `at` (window logical pixels). Call it from the source's `PointerMove`
/// once the press travelled [`drag_threshold_dp`]. Returns `false` when a
/// drag is already in progress or no effect is allowed; a session the host
/// drives whose gesture is over ([`host_drag_stale`]) is not in progress:
/// it is replaced.
///
/// From here on the interaction manager routes the session; the source hears
/// the outcome as [`DragEnd`](crate::js::events::DomEventKind::DragEnd).
pub fn start_drag(source: WidgetId, at: LogicalPoint, start: DragStart) -> bool {
    begin(Some(source), at, start, DragMode::Pointer)
}

/// Starts a keyboard drag of `start.data` from the focused `source`; `at` is
/// where the preview rests until a target is chosen (the middle of the
/// source). Call it from the source's `KeyDown`. Returns `false` when a drag
/// is already in progress or no effect is allowed.
pub fn start_keyboard_drag(source: WidgetId, at: LogicalPoint, start: DragStart) -> bool {
    begin(Some(source), at, start, DragMode::Keyboard)
}

/// Starts a pointer drag that no widget started and no interaction manager
/// routes: files dragged in from the operating system, a window dragged by
/// its handle. `at` is the pointer in the logical coordinates of the window
/// it is over. Returns `false` when a drag is already in progress or no
/// effect is allowed.
///
/// The host drives it: it calls `InteractionManager::drag_over` on the
/// window under the pointer and `drag_exit` on the others, may replace the
/// payload as it learns more ([`set_host_drag_data`]), delivers the drop
/// with `drag_drop_at` and closes the session with [`end_host_drag`].
/// Targets answer it as any other drag; nobody hears `DragEnd`. A host also
/// ends it, cancelled, at its idle point once it is [`host_drag_stale`].
///
/// ```
/// use iron_engine_core::core::coords::LogicalPoint;
/// use iron_engine_core::core::drag_drop::{
///     drag_active, drag_snapshot, end_host_drag, start_host_drag, DragData, DragStart,
/// };
///
/// assert!(start_host_drag(LogicalPoint::new(5.0, 5.0), DragStart::new(DragData::new(1_u8))));
/// let snapshot = drag_snapshot().unwrap();
/// assert!(snapshot.hosted && snapshot.source.is_none());
/// assert!(end_host_drag());
/// assert!(!drag_active());
/// ```
pub fn start_host_drag(at: LogicalPoint, start: DragStart) -> bool {
    begin(None, at, start, DragMode::Pointer)
}

/// Replaces the payload of the session the host drives (the full list of
/// dropped files, once the operating system delivered it). The current
/// target keeps its place until the next `DragOver`. Returns `false`
/// without such a session. The session is the host's again: no longer
/// [`host_drag_stale`].
pub fn set_host_drag_data(data: DragData) -> bool {
    let replaced = write(|s| {
        if !s.hosted {
            return None;
        }
        s.stale = false;
        Some(std::mem::replace(&mut s.data, data))
    })
    .flatten();
    let changed = replaced.is_some();
    // The payload it replaces is dropped outside the borrow.
    drop(replaced);
    if changed {
        sync_signals(Sync::Payload);
    }
    changed
}

/// Ends the session the host drives ([`start_host_drag`]). The host first
/// lets the targets of its windows leave (`InteractionManager::drag_exit`)
/// or delivers the drop. Returns `false` when no such session is active; a
/// session a widget started is never ended here.
pub fn end_host_drag() -> bool {
    if read(|s| s.hosted) != Some(true) {
        return false;
    }
    end();
    true
}

/// Whether the session in progress is one the host drives.
pub fn drag_hosted() -> bool {
    read(|s| s.hosted).unwrap_or(false)
}

/// Whether the session the host drives outlived its gesture: a pointer
/// button of a window of the app was released since the host last routed
/// it or replaced its payload (no window sees the buttons while the
/// operating system drags over it). The host cancels such a session at
/// its idle point: every target leaves, then [`end_host_drag`].
pub fn host_drag_stale() -> bool {
    read(|s| s.hosted && s.stale).unwrap_or(false)
}

/// A pointer button of a window of the app was pressed or released while
/// the host drives the session. Returns whether it was already stale (no
/// word of the host since an earlier button): its gesture is long over.
pub(crate) fn mark_host_drag_stale() -> bool {
    write(|s| s.hosted && std::mem::replace(&mut s.stale, true)).unwrap_or(false)
}

/// The host still drives its session: it learnt where it is (or routed it
/// over a window, which `InteractionManager::drag_over` says for it). The
/// session is no longer [`host_drag_stale`]. Does nothing to a session a
/// widget started.
pub fn renew_host_drag() {
    write(|s| {
        if s.hosted {
            s.stale = false;
        }
    });
}

/// A source saw its own pointer release. When no interaction manager routes
/// the session (a widget driven directly, without a host), the session ends
/// here; otherwise the manager ends it after delivering the drop. Returns
/// whether the session ended.
pub fn release_unrouted_drag(source: WidgetId) -> bool {
    if read(|s| s.source == Some(source) && !s.owned) != Some(true) {
        return false;
    }
    end();
    true
}

/// The payload of the drag in progress.
pub fn drag_data() -> Option<DragData> {
    read(|s| s.data.clone())
}

/// The widget that started the drag in progress (`None` as well for a
/// session the host drives).
pub fn drag_source() -> Option<WidgetId> {
    read(|s| s.source).flatten()
}

/// The area the current target highlights ([`accept_drag_with`]), if any.
pub fn drag_hint() -> Option<DropHint> {
    read(|s| s.target.and(s.hint)).flatten()
}

/// The target that accepted the drag in progress, if any.
pub fn drag_target() -> Option<WidgetId> {
    read(|s| s.target.map(|t| t.0)).flatten()
}

/// The effect the current target accepted, if any.
pub fn drag_effect() -> Option<DragEffect> {
    read(|s| s.target.map(|t| t.1)).flatten()
}

/// The effects the source of the drag in progress allows.
pub fn drag_effects() -> Option<DragEffects> {
    read(|s| s.effects)
}

/// Pointer or keyboard, for the drag in progress.
pub fn drag_mode() -> Option<DragMode> {
    read(|s| s.mode)
}

/// Where the drag in progress is, in the logical coordinates of the window
/// it is over.
pub fn drag_position() -> Option<LogicalPoint> {
    read(|s| s.position)
}

/// The drag in progress as plain data (telemetry, automation, tests).
pub fn drag_snapshot() -> Option<DragSnapshot> {
    read(|s| DragSnapshot {
        source: s.source,
        mode: s.mode,
        position: s.position,
        effects: s.effects,
        target: s.target.map(|t| t.0),
        effect: s.target.map(|t| t.1),
        hint: s.target.and(s.hint),
        hosted: s.hosted,
        stale: s.hosted && s.stale,
        label: s.data.label.clone(),
        type_name: s.data.type_name,
    })
}

/// A target's answer to `DragOver`: `target` takes the payload with
/// `effect`. Returns `true` when this call made `target` the answer (it is
/// the innermost widget that accepted) or `target` already is the current
/// target; `false` when a widget inside it answered first, the source does
/// not allow `effect`, or no drag is in progress.
pub fn accept_drag(target: WidgetId, effect: DragEffect) -> bool {
    answer(target, effect, None)
}

/// [`accept_drag`] with the area the target highlights while it is the
/// chosen one: the session paints `hint` in the target's window, so a
/// target that takes the payload in one part of itself (a docking zone, an
/// insertion gap) draws nothing for its highlight. The hint follows every
/// answer: a target that moves it on each `DragOver` sees it move.
pub fn accept_drag_with(target: WidgetId, effect: DragEffect, hint: DropHint) -> bool {
    answer(target, effect, Some(hint))
}

fn answer(target: WidgetId, effect: DragEffect, hint: Option<DropHint>) -> bool {
    let accepted = write(|s| {
        if !s.effects.contains(effect) {
            return (false, false);
        }
        match &mut s.probe {
            Probe::First(answer @ None) => {
                *answer = Some((target, effect, hint));
                (true, false)
            }
            Probe::First(Some(_)) => (false, false),
            Probe::Survey(list) => {
                if !list.iter().any(|(id, _)| *id == target) {
                    list.push((target, effect));
                }
                (false, false)
            }
            Probe::Idle => match &mut s.target {
                Some((id, current)) if *id == target => {
                    let changed = *current != effect;
                    *current = effect;
                    s.hint = hint;
                    (true, changed)
                }
                _ => (false, false),
            },
        }
    });
    match accepted {
        Some((won, changed)) => {
            if changed {
                sync_signals(Sync::Routing);
            }
            won
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------
// The interaction manager's side.

/// Identity of the session in progress (never 0).
pub(crate) fn serial() -> Option<u64> {
    read(|s| s.serial)
}

/// Marks the session as routed by a manager; `None` when another already
/// routes it or the host drives it.
pub(crate) fn claim() -> Option<u64> {
    write(|s| {
        if s.owned || s.hosted {
            None
        } else {
            s.owned = true;
            Some(s.serial)
        }
    })
    .flatten()
}

/// Opens the question "who takes the payload at `at`?" in the tree `root`.
pub(crate) fn begin_probe(at: LogicalPoint, root: WidgetId) {
    write(|s| {
        s.position = at;
        s.pointer_root = Some(root);
        s.probe = Probe::First(None);
    });
}

/// Closes the question and returns the answer, with the hint it published.
pub(crate) fn take_probe() -> Option<(WidgetId, DragEffect, Option<DropHint>)> {
    write(|s| match std::mem::replace(&mut s.probe, Probe::Idle) {
        Probe::First(answer) => answer,
        _ => None,
    })
    .flatten()
}

/// Sets the area the current target highlights.
pub(crate) fn set_hint(hint: Option<DropHint>) {
    write(|s| s.hint = hint);
}

/// Opens the question "who would take the payload?" for the keyboard walk.
pub(crate) fn begin_survey() {
    write(|s| s.probe = Probe::Survey(Vec::new()));
}

/// Closes the keyboard question and returns every answer, in asking order.
pub(crate) fn take_survey() -> Vec<(WidgetId, DragEffect)> {
    write(|s| match std::mem::replace(&mut s.probe, Probe::Idle) {
        Probe::Survey(list) => list,
        _ => Vec::new(),
    })
    .unwrap_or_default()
}

/// The current target and its effect.
pub(crate) fn target() -> Option<(WidgetId, DragEffect)> {
    read(|s| s.target).flatten()
}

/// Sets the current target; publishes it to the signals. A target that
/// leaves takes its hint with it.
pub(crate) fn set_target(target: Option<(WidgetId, DragEffect)>) {
    let changed = write(|s| {
        if target.map(|t| t.0) != s.target.map(|t| t.0) {
            s.hint = None;
        }
        std::mem::replace(&mut s.target, target) != target
    });
    if changed == Some(true) {
        sync_signals(Sync::Routing);
    }
}

/// Moves the session (keyboard walk) to `at` in the tree `root`.
pub(crate) fn set_position(at: LogicalPoint, root: WidgetId) {
    write(|s| {
        s.position = at;
        s.pointer_root = Some(root);
    });
}

/// The pointer left the tree `root`. Returns whether the preview was there.
pub(crate) fn clear_pointer_root(root: WidgetId) -> bool {
    write(|s| {
        let was_here = s.pointer_root == Some(root);
        if was_here {
            s.pointer_root = None;
        }
        was_here
    })
    .unwrap_or(false)
}

/// A target took the drop.
pub(crate) fn mark_dropped() {
    write(|s| s.dropped = true);
}

/// Whether a target took the drop.
pub(crate) fn dropped() -> bool {
    read(|s| s.dropped).unwrap_or(false)
}

/// Ends the session.
pub(crate) fn end() {
    if !drag_active() {
        return;
    }
    ACTIVE.with(|a| a.set(false));
    // The payload is dropped outside the borrow: its `Drop` may run app code.
    let ended = SESSION.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.take()));
    drop(ended);
    sync_signals(Sync::Payload);
}

/// Paints the preview of the drag in progress for the window whose tree is
/// `root`, when the pointer is over it. `source_here` says whether the source
/// is in this tree (a [`DragPreview::SourcePainted`] source paints its own
/// ghost there).
pub(crate) fn paint_preview(
    root: WidgetId,
    source_here: bool,
    theme: &ThemeManager,
    viewport: LayoutRect,
    instances: &mut Vec<GpuPrimitiveInstance>,
    text: &mut Vec<TextDrawCommand>,
) {
    let Some((preview, data, position, effect, hint)) = read(|s| {
        (s.pointer_root == Some(root)).then(|| {
            (
                s.preview.clone(),
                s.data.clone(),
                s.position,
                s.target.map(|t| t.1),
                s.target.and(s.hint),
            )
        })
    })
    .flatten() else {
        return;
    };
    // The target is in the tree under the pointer: its hint is painted
    // here, under the preview.
    if let Some(hint) = hint {
        paint_hint(hint.rect(), viewport, theme, instances);
    }
    match preview {
        DragPreview::Hidden => {}
        DragPreview::SourcePainted if source_here => {}
        DragPreview::Custom(painter) => painter(
            &DragPreviewFrame {
                position,
                viewport,
                theme,
                data: &data,
                effect,
            },
            instances,
            text,
        ),
        DragPreview::Chip | DragPreview::SourcePainted => {
            paint_chip(data.label(), position, viewport, theme, instances, text);
        }
    }
}

/// Opacity of a [`DropHint`]'s tint (the slot fill at alpha 50/255).
const HINT_FADE: f32 = 50.0 / 255.0;

/// A target's [`DropHint`]: the theme's `StyleSlot::DragPreview`, its tint
/// faded and its outline opaque, kept inside `viewport`.
pub(crate) fn paint_hint(
    rect: LayoutRect,
    viewport: LayoutRect,
    theme: &ThemeManager,
    instances: &mut Vec<GpuPrimitiveInstance>,
) {
    use md3_design::app_style::{StyleOverride, StyleSlot};
    let clip = rect.intersect(viewport);
    if rect.is_empty() || clip.is_empty() {
        return;
    }
    let look = theme.slot_with(StyleSlot::DragPreview, rect.height, &StyleOverride::NONE);
    let mut hint = crate::scene::surface::paint_surface(theme, &look, rect, clip, HINT_FADE);
    // Only the tint is faded: the outline of the area stays opaque.
    if let Some((border, _)) = look.border {
        hint.border_color = border.to_linear_f32_rgba();
    }
    instances.push(hint);
}

/// Distance of the chip from the pointer, in dp.
const CHIP_OFFSET: f32 = 12.0;
/// Horizontal padding of the chip's label, in dp.
const CHIP_PADDING: f32 = 14.0;
/// Widest chip, in dp.
const CHIP_MAX_WIDTH: f32 = 280.0;
/// Opacity of the chip.
const CHIP_FADE: f32 = 0.92;

/// The default preview: a chip with `label` next to `position`, kept inside
/// `viewport`.
fn paint_chip(
    label: &str,
    position: LogicalPoint,
    viewport: LayoutRect,
    theme: &ThemeManager,
    instances: &mut Vec<GpuPrimitiveInstance>,
    text: &mut Vec<TextDrawCommand>,
) {
    use md3_design::app_style::{StyleOverride, StyleSlot};
    let metrics = theme.ui_metrics();
    let style = metrics.type_style(crate::core::metrics::TypeRole::LabelMedium);
    let height = metrics.row_height(metrics.components().control.chip_height, 20.0, 6.0);
    let label_width = if label.is_empty() {
        0.0
    } else {
        crate::text::layout::TextLayout::measure(label, &style)
    };
    let width = (label_width + 2.0 * CHIP_PADDING)
        .max(height)
        .min(CHIP_MAX_WIDTH)
        .min(viewport.width.max(0.0));
    let x = (position.x + CHIP_OFFSET)
        .min(viewport.x + viewport.width - width)
        .max(viewport.x);
    let y = (position.y + CHIP_OFFSET)
        .min(viewport.y + viewport.height - height)
        .max(viewport.y);
    let rect = LayoutRect::new(x, y, width, height);
    if rect.intersect(viewport).is_empty() {
        return;
    }
    let look = theme.slot_with(StyleSlot::DragChip, height, &StyleOverride::NONE);
    instances.push(crate::scene::surface::paint_surface(
        theme, &look, rect, viewport, CHIP_FADE,
    ));
    if label.is_empty() {
        return;
    }
    text.push(TextDrawCommand::styled(
        crate::text::layout::ellipsize_weighted(
            label,
            style.size,
            style.weight,
            (width - 2.0 * CHIP_PADDING).max(0.0),
        ),
        x + CHIP_PADDING,
        y + height * 0.5 + crate::text::layout::baseline_offset(style.size),
        &style,
        look.on_fill.to_linear_f32_rgba(),
        viewport.to_array(),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    struct Card(u32);

    #[test]
    fn payload_is_read_back_by_type() {
        let data = DragData::new(Card(3)).with_label("Card 3");
        assert!(data.is::<Card>());
        assert!(!data.is::<u32>());
        assert_eq!(data.get::<Card>(), Some(&Card(3)));
        assert_eq!(data.get::<u32>(), None);
        assert_eq!(data.label(), "Card 3");
        let shared = Rc::new(Card(9));
        let data = DragData::from_rc(shared.clone());
        assert_eq!(data.get::<Card>(), Some(&Card(9)));
        assert_eq!(Rc::strong_count(&shared), 2);
    }

    #[test]
    fn effects_are_a_set_with_a_preferred_order() {
        let effects = DragEffect::Copy | DragEffect::Link;
        assert!(effects.contains(DragEffect::Copy) && effects.contains(DragEffect::Link));
        assert!(!effects.contains(DragEffect::Move));
        assert_eq!(effects.preferred(), Some(DragEffect::Copy));
        assert_eq!(DragEffects::ALL.preferred(), Some(DragEffect::Move));
        assert_eq!(DragEffects::NONE.preferred(), None);
        assert!(DragEffects::NONE.is_empty());
    }

    #[test]
    fn nothing_is_active_or_accepted_without_a_session() {
        assert!(!drag_active());
        assert!(drag_data().is_none());
        assert!(drag_snapshot().is_none());
        assert!(!accept_drag(WidgetId(1), DragEffect::Move));
        end();
        assert!(!drag_active());
    }

    #[test]
    fn a_session_starts_answers_a_probe_and_ends() {
        let signals = drag_session();
        assert!(!signals.active.get());
        let source = WidgetId(10);
        assert!(start_drag(
            source,
            LogicalPoint::new(1.0, 2.0),
            DragStart::new(DragData::new(Card(1)).with_label("One"))
                .with_effects(DragEffect::Move | DragEffect::Copy),
        ));
        assert!(drag_active() && signals.active.get());
        assert_eq!(signals.source.get(), Some(source));
        assert_eq!(signals.label.get(), "One");
        assert_eq!(drag_mode(), Some(DragMode::Pointer));
        // Outside a question nobody becomes the target.
        assert!(!accept_drag(WidgetId(20), DragEffect::Move));
        begin_probe(LogicalPoint::new(5.0, 5.0), WidgetId(99));
        // An effect the source does not allow is refused.
        assert!(!accept_drag(WidgetId(20), DragEffect::Link));
        assert!(accept_drag(WidgetId(20), DragEffect::Copy));
        // The innermost answered first: the outer one loses.
        assert!(!accept_drag(WidgetId(21), DragEffect::Move));
        let answer = take_probe().map(|(id, effect, _)| (id, effect));
        assert_eq!(answer, Some((WidgetId(20), DragEffect::Copy)));
        set_target(answer);
        assert_eq!(signals.target.get(), Some(WidgetId(20)));
        assert_eq!(signals.effect.get(), Some(DragEffect::Copy));
        // The current target may change its effect.
        assert!(accept_drag(WidgetId(20), DragEffect::Move));
        assert_eq!(signals.effect.get(), Some(DragEffect::Move));
        assert_eq!(drag_position(), Some(LogicalPoint::new(5.0, 5.0)));
        end();
        assert!(!drag_active() && !signals.active.get());
        assert_eq!(signals.target.get(), None);
        assert_eq!(signals.label.get(), "");
    }

    #[test]
    fn a_routed_session_is_not_replaced_and_an_unrouted_one_ends_at_release() {
        let start = || DragStart::new(DragData::new(Card(1)));
        assert!(start_drag(WidgetId(1), LogicalPoint::default(), start()));
        // Nobody routes it: a new press replaces it, the source's release ends it.
        assert!(start_drag(WidgetId(2), LogicalPoint::default(), start()));
        assert!(!release_unrouted_drag(WidgetId(1)));
        assert!(release_unrouted_drag(WidgetId(2)));
        assert!(!drag_active());
        assert!(start_drag(WidgetId(1), LogicalPoint::default(), start()));
        assert!(claim().is_some());
        assert!(claim().is_none());
        assert!(!start_drag(WidgetId(2), LogicalPoint::default(), start()));
        assert!(!release_unrouted_drag(WidgetId(1)));
        end();
        assert!(!start_drag(
            WidgetId(2),
            LogicalPoint::default(),
            start().with_effects(DragEffects::NONE)
        ));
    }

    #[test]
    fn a_hint_follows_its_target_and_is_painted_in_its_window() {
        let zone = LayoutRect::new(10.0, 10.0, 80.0, 60.0);
        assert!(start_drag(
            WidgetId(1),
            LogicalPoint::default(),
            DragStart::new(DragData::new(Card(1))).with_preview(DragPreview::Hidden)
        ));
        begin_probe(LogicalPoint::new(20.0, 20.0), WidgetId(99));
        assert!(accept_drag_with(
            WidgetId(5),
            DragEffect::Move,
            DropHint::area(zone)
        ));
        let (id, effect, hint) = take_probe().unwrap_or((WidgetId(0), DragEffect::Link, None));
        assert_eq!(
            (id, effect, hint),
            (WidgetId(5), DragEffect::Move, Some(DropHint::area(zone)))
        );
        set_target(Some((id, effect)));
        set_hint(hint);
        assert_eq!(drag_hint(), Some(DropHint::area(zone)));
        assert_eq!(
            drag_snapshot().and_then(|s| s.hint),
            Some(DropHint::area(zone))
        );
        // The current target moves its hint with its next answer.
        let moved = LayoutRect::new(0.0, 0.0, 40.0, 40.0);
        assert!(accept_drag_with(
            WidgetId(5),
            DragEffect::Move,
            DropHint::area(moved)
        ));
        assert_eq!(drag_hint(), Some(DropHint::area(moved)));
        // Painted under the pointer's window only, with no chip (hidden preview).
        let theme = ThemeManager::default();
        let viewport = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
        let (mut here, mut text) = (Vec::new(), Vec::new());
        paint_preview(WidgetId(99), false, &theme, viewport, &mut here, &mut text);
        assert_eq!(here.len(), 1, "the hint, and no chip");
        assert!(text.is_empty());
        assert_eq!(here[0].bounds, moved.to_array());
        assert!(here[0].bg_color[3] < 0.3, "the tint is faded");
        let mut elsewhere = Vec::new();
        paint_preview(
            WidgetId(7),
            false,
            &theme,
            viewport,
            &mut elsewhere,
            &mut text,
        );
        assert!(elsewhere.is_empty());
        // A target that leaves takes its hint with it.
        set_target(None);
        assert_eq!(drag_hint(), None);
        end();
    }

    #[test]
    fn a_host_session_has_no_source_and_ends_only_through_the_host() {
        let files = || DragStart::new(DragData::new(Card(2)).with_label("a.mp4"));
        assert!(start_host_drag(LogicalPoint::new(3.0, 4.0), files()));
        assert!(drag_hosted());
        assert_eq!(drag_source(), None);
        let signals = drag_session();
        assert!(signals.active.get());
        assert_eq!(signals.source.get(), None);
        // No manager takes it, no widget replaces it or ends it.
        assert!(claim().is_none());
        assert!(!start_drag(WidgetId(1), LogicalPoint::default(), files()));
        assert!(!release_unrouted_drag(WidgetId(1)));
        // The host learns the full payload, then ends it.
        assert!(set_host_drag_data(
            DragData::new(Card(3)).with_label("b.mov")
        ));
        assert_eq!(
            drag_data().and_then(|d| d.get::<Card>().map(|c| c.0)),
            Some(3)
        );
        assert_eq!(signals.label.get(), "b.mov");
        assert!(end_host_drag());
        assert!(!drag_active() && !signals.active.get());
        // A widget's session is not the host's to replace or end.
        assert!(start_drag(WidgetId(1), LogicalPoint::default(), files()));
        assert!(!set_host_drag_data(DragData::new(Card(4))));
        assert!(!end_host_drag());
        assert!(drag_active());
        end();
    }

    #[test]
    fn a_stale_host_session_gives_way_to_a_drag_of_the_app() {
        let files = || DragStart::new(DragData::new(Card(2)).with_label("a.mp4"));
        assert!(start_host_drag(LogicalPoint::default(), files()));
        // A button of the app came, then the host spoke again: still its.
        assert!(!mark_host_drag_stale());
        assert!(host_drag_stale());
        assert_eq!(drag_snapshot().map(|s| s.stale), Some(true));
        renew_host_drag();
        assert!(!host_drag_stale());
        assert!(!start_drag(WidgetId(1), LogicalPoint::default(), files()));
        // A button and no word from the host: the next drag of the app
        // takes the place of the stale session instead of being refused.
        assert!(!mark_host_drag_stale());
        assert!(mark_host_drag_stale(), "the second button finds it stale");
        let signals = drag_session();
        assert!(start_drag(
            WidgetId(1),
            LogicalPoint::default(),
            DragStart::new(DragData::new(Card(5)).with_label("card"))
        ));
        assert!(!drag_hosted() && !host_drag_stale());
        assert_eq!(drag_source(), Some(WidgetId(1)));
        assert_eq!(signals.label.get(), "card");
        assert!(!end_host_drag(), "the host's session is gone");
        end();
        // Replacing the payload is the host's word too.
        assert!(start_host_drag(LogicalPoint::default(), files()));
        mark_host_drag_stale();
        assert!(set_host_drag_data(DragData::new(Card(3))));
        assert!(!host_drag_stale());
        assert!(end_host_drag());
    }

    #[test]
    fn the_keyboard_survey_lists_every_answer_once() {
        assert!(start_keyboard_drag(
            WidgetId(1),
            LogicalPoint::default(),
            DragStart::new(DragData::new(Card(1)))
        ));
        assert_eq!(drag_mode(), Some(DragMode::Keyboard));
        begin_survey();
        assert!(!accept_drag(WidgetId(5), DragEffect::Move));
        assert!(!accept_drag(WidgetId(6), DragEffect::Move));
        assert!(!accept_drag(WidgetId(5), DragEffect::Move));
        assert_eq!(
            take_survey(),
            vec![
                (WidgetId(5), DragEffect::Move),
                (WidgetId(6), DragEffect::Move)
            ]
        );
        end();
    }
}
