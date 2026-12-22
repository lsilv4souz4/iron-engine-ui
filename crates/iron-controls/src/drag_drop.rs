//! # `Md3DragSource` and `Md3DropTarget`: drag and drop for any content
//!
//! Two transparent wrappers over the drag session of the core
//! ([`iron_engine_core::core::drag_drop`]). The source hands a typed payload
//! over when its content is dragged (or picked up with the keyboard); the
//! target says which payload types it takes and receives the value on a
//! drop. They work between any two places of a window and, on desktop hosts
//! that support it, between the windows of the app.
//!
//! ```
//! use iron_controls::drag_drop::{Md3DragSource, Md3DropTarget};
//! use iron_controls::text::Md3Text;
//! use iron_engine_core::core::drag_drop::DragData;
//! use iron_engine_core::core::graph::Signal;
//!
//! #[derive(Clone)]
//! struct Track(u32);
//!
//! let dropped = Signal::new(0_u32);
//! let source = Md3DragSource::new(Md3Text::new("Track 7"))
//!     .with_data(|| DragData::new(Track(7)).with_label("Track 7"));
//! let target = Md3DropTarget::new(Md3Text::new("Playlist"))
//!     .with_label("Playlist")
//!     .with_on_drop(move |track: &Track, _info| dropped.set(track.0));
//! # let _ = (source, target);
//! ```
//!
//! Files dragged in from the operating system reach the same target through
//! the same session (one with no source widget): a target that takes
//! [`FileDropBatch`]
//! is asked while they hover and receives the files of one gesture in its
//! `with_on_drop`.
//!
//! **Keyboard.** A focused source picks its payload up with Space or Enter;
//! Tab, Shift+Tab and the arrow keys then walk the targets that take it,
//! Enter or Space drop and Escape cancels. Each step is announced.

use std::any::{Any, TypeId};
use std::rc::Rc;

use crate::prelude::*;
use crate::widget_kit::expressive_support::is_activation_key;
use crate::widget_kit::interaction_events::{HoldPoll, HoldTimer, HoldTiming};
use iron_engine_core::core::accessibility::{
    announce, AccessibilityRole, AccessibleLive, AccessibleNode,
};
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::drag_drop::{
    accept_drag, drag_active, drag_data, drag_effects, drag_mode, drag_source, drag_target,
    drag_threshold_dp, release_unrouted_drag, start_drag, start_keyboard_drag, DragData,
    DragEffect, DragEffects, DragMode, DragPreview, DragStart,
};
use iron_engine_core::core::file_drop::{ExtensionFilter, FileDropBatch};
use iron_engine_core::core::graph::{Owner, Signal};
use iron_engine_core::core::prop::{HostWake, Prop};
use iron_engine_core::core::widget::{subtree_owns, FlexContainer};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::js::events::{pointer_is_touch, DomEvent, DomEventKind};
use iron_engine_core::layout::{LayoutEngine, NodeId};
use iron_engine_core::locale::{fill, UiStrings};
use md3_design::app_style::{InteractionState, StyleOverride, StyleSlot};

/// Opacity of the tint over a source while its payload is away.
const GHOST_FADE: f32 = 0.5;
/// Opacity of the tint over the target a drag is on.
const TARGET_FADE: f32 = 0.2;

/// What a target's callbacks learn about the drag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropInfo {
    /// Where the payload is, in window logical pixels (by keyboard, the
    /// middle of the target).
    pub position: LogicalPoint,
    /// The effect the target accepted.
    pub effect: DragEffect,
    /// The widget that started the drag; `None` for files dragged in from
    /// the operating system.
    pub source: Option<WidgetId>,
    /// The drag is driven by the keyboard.
    pub keyboard: bool,
}

/// Makes its content a drag source: a press that travels the system's drag
/// distance (or, on a touch screen, a long press) starts a drag of the
/// payload [`with_data`](Self::with_data) builds; with the keyboard, Space
/// or Enter on the focused source picks it up.
///
/// The content keeps its own events: a click inside still clicks. The
/// release of a press during which a drag began is not a click, whether the
/// pointer travelled or a finger rested and lifted in place. While the
/// payload is away the source is tinted with the theme's
/// `StyleSlot::DragGhost`, and the session paints the preview that follows
/// the pointer ([`with_preview`](Self::with_preview)).
pub struct Md3DragSource {
    container: FlexContainer,
    data: Option<Rc<dyn Fn() -> DragData>>,
    effects: DragEffects,
    preview: DragPreview,
    on_drag_start: Option<Rc<dyn Fn()>>,
    on_drag_end: Option<Rc<dyn Fn(bool)>>,
    label: Prop<String>,
    keyboard: bool,
    disabled: bool,
    /// Where the press that may become a drag happened.
    press: Option<LogicalPoint>,
    /// That press came from a finger: a long press starts the drag.
    touch: bool,
    hold: HoldTimer,
    wake: Option<HostWake>,
    dragging: bool,
    /// A pointer drag began during the press in progress: the click the
    /// release of that press produces is not the content's. Cleared by the
    /// next press.
    press_dragged: bool,
    /// The drag in progress was picked up with the keyboard.
    by_keyboard: bool,
    /// The label of the payload being dragged (for the announcements).
    dragged_label: String,
    strings: &'static UiStrings,
    retained: Retained,
}

impl std::fmt::Debug for Md3DragSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DragSource")
            .field("container", &self.container)
            .field("effects", &self.effects)
            .field("preview", &self.preview)
            .field("keyboard", &self.keyboard)
            .field("disabled", &self.disabled)
            .field("dragging", &self.dragging)
            .finish_non_exhaustive()
    }
}

impl Md3DragSource {
    /// Wraps `content`. Without [`with_data`](Self::with_data) nothing can
    /// be dragged.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(content: impl Widget + 'static) -> Self {
        Self {
            container: FlexContainer::col().with_child(content),
            data: None,
            effects: DragEffects::MOVE,
            preview: DragPreview::Chip,
            on_drag_start: None,
            on_drag_end: None,
            label: Prop::from(String::new()),
            keyboard: true,
            disabled: false,
            press: None,
            touch: false,
            hold: HoldTimer::new(),
            wake: None,
            dragging: false,
            press_dragged: false,
            by_keyboard: false,
            dragged_label: String::new(),
            strings: UiStrings::of(iron_engine_core::locale::Locale::default()),
            retained: Retained::new(),
        }
    }

    /// Fixes the widget id, so a rebuilt tree keeps focus and capture.
    #[must_use]
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.container = self.container.with_id(id);
        self
    }

    /// The payload, built when a drag starts. Give it a label
    /// ([`DragData::with_label`]): the preview chip shows it and the
    /// keyboard path announces it.
    #[must_use]
    pub fn with_data(mut self, data: impl Fn() -> DragData + 'static) -> Self {
        self.data = Some(Rc::new(data));
        self
    }

    /// The effects the source allows (default: move).
    #[must_use]
    pub fn with_effects(mut self, effects: impl Into<DragEffects>) -> Self {
        self.effects = effects.into();
        self
    }

    /// What follows the pointer (default: a chip with the payload's label).
    #[must_use]
    pub fn with_preview(mut self, preview: DragPreview) -> Self {
        self.preview = preview;
        self
    }

    /// Called when a drag of this source starts.
    #[must_use]
    pub fn with_on_drag_start(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_drag_start = Some(Rc::new(callback));
        self
    }

    /// Called when a drag of this source ends, with whether a target took
    /// the payload. A source that allows a move removes its item here.
    #[must_use]
    pub fn with_on_drag_end(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_drag_end = Some(Rc::new(callback));
        self
    }

    /// The accessible name of the source (what a screen reader says when
    /// the focus lands on it).
    #[must_use]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        self.label = label.into();
        self
    }

    /// Whether the source takes the keyboard focus and is picked up with
    /// Space or Enter (default: yes). Turn it off only when the same
    /// payload can be moved another way.
    #[must_use]
    pub fn with_keyboard(mut self, keyboard: bool) -> Self {
        self.keyboard = keyboard;
        self
    }

    /// A disabled source starts no drag and is not focusable; its content
    /// is not disabled by it.
    #[must_use]
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Disables or enables the source.
    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
        if disabled {
            self.press = None;
            self.hold.cancel();
        }
    }

    /// Whether the source is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Sets the layout style of the wrapper's box (a column by default).
    #[must_use]
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.container.style = style;
        self.container.mark_dirty(Dirty::LAYOUT);
        self
    }

    /// Whether a drag of this source is in progress.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    fn can_drag(&self) -> bool {
        !self.disabled && self.data.is_some() && !self.dragging
    }

    fn start(&self) -> Option<DragStart> {
        let data = self.data.as_ref()?();
        Some(
            DragStart::new(data)
                .with_effects(self.effects)
                .with_preview(self.preview.clone()),
        )
    }

    /// Starts the drag with the pointer (`keyboard` false) or the keyboard.
    fn begin(&mut self, at: LogicalPoint, keyboard: bool) -> bool {
        let Some(start) = self.start() else {
            return false;
        };
        let label = start.data.label().to_owned();
        let id = self.container.id();
        let started = if keyboard {
            start_keyboard_drag(id, at, start)
        } else {
            start_drag(id, at, start)
        };
        if !started {
            return false;
        }
        self.dragging = true;
        self.by_keyboard = keyboard;
        self.press_dragged = !keyboard;
        self.dragged_label = if label.is_empty() {
            self.strings.drag_item.to_owned()
        } else {
            label
        };
        self.press = None;
        self.hold.cancel();
        self.retained.mark(Dirty::PAINT);
        if keyboard {
            announce(
                fill(
                    self.strings.drag_picked_up_template,
                    &[self.dragged_label.as_str()],
                ),
                AccessibleLive::Polite,
            );
        }
        if let Some(callback) = self.on_drag_start.clone() {
            callback();
        }
        true
    }

    /// The drag ended; `dropped` says whether a target took the payload.
    fn finish(&mut self, dropped: bool) {
        if !std::mem::take(&mut self.dragging) {
            return;
        }
        self.retained.mark(Dirty::PAINT);
        if std::mem::take(&mut self.by_keyboard) {
            let template = if dropped {
                self.strings.drag_dropped_template
            } else {
                self.strings.drag_cancelled_template
            };
            announce(
                fill(template, &[self.dragged_label.as_str()]),
                AccessibleLive::Polite,
            );
        }
        if let Some(callback) = self.on_drag_end.clone() {
            callback(dropped);
        }
    }

    /// Call before the content sees an event of the subtree: `true` when it
    /// must not see it. That is the click (and double click) of the press
    /// during which a drag began, as the release that follows a long press
    /// is not a click: a finger that picks the payload up and lifts without
    /// moving has dragged, not tapped. A new press ends it.
    fn swallows(&mut self, event: &DomEvent) -> bool {
        match event.kind {
            DomEventKind::PointerDown { .. } => {
                self.press_dragged = false;
                false
            }
            DomEventKind::Click | DomEventKind::DoubleClick => self.press_dragged,
            _ => false,
        }
    }

    /// Follows an event of the subtree. `Some` when the source took it.
    fn follow(&mut self, event: &DomEvent, own: bool, rect: LayoutRect) -> Option<EventResponse> {
        match event.kind {
            DomEventKind::PointerDown { x, y, button: 0 } if self.can_drag() => {
                self.press = Some(LogicalPoint::new(x, y));
                self.touch = pointer_is_touch();
                if self.touch {
                    // A finger scrolls by moving; it drags after resting.
                    self.hold
                        .arm(HoldTiming::DEFAULT.long_press, self.wake.as_ref());
                    self.retained.mark(Dirty::TICK);
                }
                // The press is kept, so the moves reach the source after
                // the pointer leaves it.
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerMove { x, y } => {
                if self.dragging {
                    return Some(EventResponse::Consumed);
                }
                let origin = self.press?;
                let at = LogicalPoint::new(x, y);
                let travel = origin.distance_to(at);
                if self.touch {
                    if travel >= HoldTiming::DEFAULT.touch_slop {
                        self.press = None;
                        self.hold.cancel();
                    }
                    return None;
                }
                if travel >= drag_threshold_dp() && !drag_active() && self.begin(at, false) {
                    return Some(EventResponse::Consumed);
                }
                None
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel => {
                self.press = None;
                self.hold.cancel();
                // Driven without an interaction manager, nobody else ends
                // the session.
                if self.dragging && release_unrouted_drag(self.container.id()) {
                    self.finish(false);
                    return Some(EventResponse::Handled);
                }
                None
            }
            DomEventKind::DragEnd { dropped, .. } if own => {
                self.finish(dropped);
                Some(EventResponse::Handled)
            }
            DomEventKind::KeyDown { .. }
                if own && self.keyboard && self.can_drag() && is_activation_key(event) =>
            {
                if drag_active() {
                    return Some(EventResponse::Consumed);
                }
                let at = LogicalPoint::new(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
                self.begin(at, true);
                Some(EventResponse::Consumed)
            }
            _ => None,
        }
    }
}

impl Widget for Md3DragSource {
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
            !self.retained.flags().needs_tick()
                && !self.hold.is_pending()
                && self.container.tick_idle()
        }
        fn set_wakeup_notifier(&mut self, wake: HostWake) {
            self.wake = Some(wake.clone());
            self.container.set_wakeup_notifier(wake);
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            self.strings = ctx.strings();
            let node = self.container.laid_out(engine, ctx);
            self.retained.flags().clear(Dirty::LAYOUT);
            node
        }
        /// A press anywhere on the source starts the drag, also over
        /// content that takes no pointer itself (a text, an image).
        fn is_hit_testable(&self) -> bool {
            (!self.disabled && self.data.is_some()) || self.container.is_hit_testable()
        }
        fn is_focusable(&self) -> bool {
            self.keyboard && !self.disabled && self.data.is_some()
        }
        fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
            if !self.is_focusable() {
                return self.container.accessibility_node(rect);
            }
            Some(
                AccessibleNode::new(self.container.id(), AccessibilityRole::Group, rect)
                    .with_label(self.label.get())
                    .with_description(Some(self.strings.drag_source_hint.to_owned()))
                    .with_focusable(true),
            )
        }
        fn tick(&mut self, dt: f32) -> bool {
            let mut waiting = false;
            match self.hold.poll() {
                HoldPoll::Due => {
                    if let (Some(at), true) = (self.press, self.touch) {
                        if !drag_active() {
                            self.begin(at, false);
                        }
                    }
                }
                HoldPoll::Waiting { needs_tick } => waiting = needs_tick,
                HoldPoll::Idle => {}
            }
            self.container.tick(dt) || waiting
        }
        fn render_overlay(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            self.container.render_overlay(rect, clip, theme, out);
            if self.dragging {
                let look = theme.slot_with(StyleSlot::DragGhost, rect.height, &StyleOverride::NONE);
                out.push(crate::widget_kit::style::paint_surface(
                    theme, &look, rect, clip, GHOST_FADE,
                ));
            }
        }
        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            if self.swallows(event) {
                return EventResponse::Consumed;
            }
            match self.follow(event, true, rect) {
                Some(response) => response,
                None => self.container.handle_event(event, rect),
            }
        }
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            rect: LayoutRect,
        ) -> EventResponse {
            let own = target == self.container.id();
            if !own && !subtree_owns(self.container.id(), self.container.children(), target) {
                return self.container.dispatch_event_to_target(target, event, rect);
            }
            if self.swallows(event) {
                return EventResponse::Consumed;
            }
            let response = self.container.dispatch_event_to_target(target, event, rect);
            match self.follow(event, own, rect) {
                Some(taken) => response.merge(taken),
                None => response,
            }
        }
    }
}

type AcceptFn = Rc<dyn Fn(&DragData) -> bool>;
type DropFn = Rc<dyn Fn(&DragData, DropInfo)>;

/// One payload type a target takes.
#[derive(Clone)]
struct Accepted {
    type_id: TypeId,
    when: Option<AcceptFn>,
    on_over: Option<DropFn>,
    on_drop: Option<DropFn>,
}

/// Makes its content a drop target for the payload types it names
/// ([`accepting`](Self::accepting), [`with_on_drop`](Self::with_on_drop)).
/// Any other payload passes over it as if it were not there, so targets can
/// be nested: the innermost one that takes the payload gets it.
///
/// The box of a target that takes something is part of the pointer's hit
/// test, so a payload can be dropped anywhere on it.
///
/// While a payload it takes is over it, the target shows the theme's
/// `StyleSlot::DragPreview` (its `Dragged` state patch included; see
/// [`with_style`](Self::with_style)) and reports it through
/// [`with_on_hover`](Self::with_on_hover) and the signal of
/// [`build`](Self::build).
pub struct Md3DropTarget {
    container: FlexContainer,
    accepted: Vec<Accepted>,
    effect: Option<DragEffect>,
    on_hover: Option<Rc<dyn Fn(bool)>>,
    over_signal: Option<Signal<bool>>,
    label: Prop<String>,
    highlight: bool,
    style: StyleOverride,
    disabled: bool,
    /// A payload this target takes is over it.
    over: bool,
    /// The extensions of the operating system's files it takes.
    file_filter: ExtensionFilter,
    strings: &'static UiStrings,
    /// Owns the signal made by [`build`](Self::build).
    owner: Option<Owner>,
    retained: Retained,
}

impl std::fmt::Debug for Md3DropTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DropTarget")
            .field("container", &self.container)
            .field("types", &self.accepted.len())
            .field("effect", &self.effect)
            .field("disabled", &self.disabled)
            .field("over", &self.over)
            .finish_non_exhaustive()
    }
}

impl Md3DropTarget {
    /// Wraps `content`. It takes nothing until a payload type is named.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(content: impl Widget + 'static) -> Self {
        Self {
            container: FlexContainer::col().with_child(content),
            accepted: Vec::new(),
            effect: None,
            on_hover: None,
            over_signal: None,
            label: Prop::from(String::new()),
            highlight: true,
            style: StyleOverride::NONE,
            disabled: false,
            over: false,
            file_filter: ExtensionFilter::any(),
            strings: UiStrings::of(iron_engine_core::locale::Locale::default()),
            owner: None,
            retained: Retained::new(),
        }
    }

    /// Content built from the target's state: the signal is `true` while a
    /// payload the target takes is over it. `content` runs once, here; the
    /// signal belongs to the wrapper and is disposed with it.
    pub fn build<W: Widget + 'static>(content: impl FnOnce(Signal<bool>) -> W) -> Self {
        let owner = Owner::new();
        let over = Signal::new_in(&owner, false);
        let mut this = Self::new(owner.run(|| content(over)));
        this.over_signal = Some(over);
        this.owner = Some(owner);
        this
    }

    /// Fixes the widget id.
    #[must_use]
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.container = self.container.with_id(id);
        self
    }

    /// Changes the entry of the payload type `T`, creating it first.
    fn entry<T: Any>(&mut self, change: impl FnOnce(&mut Accepted)) {
        let type_id = TypeId::of::<T>();
        if !self.accepted.iter().any(|a| a.type_id == type_id) {
            self.accepted.push(Accepted {
                type_id,
                when: None,
                on_over: None,
                on_drop: None,
            });
        }
        if let Some(entry) = self.accepted.iter_mut().find(|a| a.type_id == type_id) {
            change(entry);
        }
    }

    /// Takes payloads of type `T`.
    #[must_use]
    pub fn accepting<T: Any>(mut self) -> Self {
        self.entry::<T>(|_| {});
        self
    }

    /// Takes a payload of type `T` only when `accept` says so (a folder
    /// that refuses itself, a list that is full).
    #[must_use]
    pub fn with_accept<T: Any>(mut self, accept: impl Fn(&T) -> bool + 'static) -> Self {
        let when: AcceptFn = Rc::new(move |data| data.get::<T>().is_some_and(&accept));
        self.entry::<T>(|entry| entry.when = Some(when));
        self
    }

    /// Takes payloads of type `T` and calls `callback` with the value when
    /// one is dropped here. For files dragged in from the operating system
    /// `T` is [`FileDropBatch`]: one call per gesture with all its files.
    #[must_use]
    pub fn with_on_drop<T: Any>(mut self, callback: impl Fn(&T, DropInfo) + 'static) -> Self {
        let on_drop: DropFn = Rc::new(move |data, info| {
            if let Some(value) = data.get::<T>() {
                callback(value, info);
            }
        });
        self.entry::<T>(|entry| entry.on_drop = Some(on_drop));
        self
    }

    /// Takes payloads of type `T` and calls `callback` on every move of one
    /// over the target (an insertion mark that follows the pointer).
    #[must_use]
    pub fn with_on_drag_over<T: Any>(mut self, callback: impl Fn(&T, DropInfo) + 'static) -> Self {
        let on_over: DropFn = Rc::new(move |data, info| {
            if let Some(value) = data.get::<T>() {
                callback(value, info);
            }
        });
        self.entry::<T>(|entry| entry.on_over = Some(on_over));
        self
    }

    /// Called with `true` when a payload the target takes comes over it and
    /// with `false` when it leaves or is dropped.
    #[must_use]
    pub fn with_on_hover(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_hover = Some(Rc::new(callback));
        self
    }

    /// The effect the target asks for (default: the first the source
    /// allows, or a copy while Ctrl is held). A source that does not allow
    /// it is not accepted.
    #[must_use]
    pub fn with_effect(mut self, effect: DragEffect) -> Self {
        self.effect = Some(effect);
        self
    }

    /// The accessible name of the target, announced when the keyboard walk
    /// lands on it.
    #[must_use]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        self.label = label.into();
        self
    }

    /// Shows (default) or hides the highlight over the target.
    #[must_use]
    pub fn with_highlight(mut self, highlight: bool) -> Self {
        self.highlight = highlight;
        self
    }

    /// Changes of this target's highlight over the theme's
    /// `StyleSlot::DragPreview`, resting fields and the `Dragged` state
    /// patch alike.
    #[must_use]
    pub fn with_style(mut self, style: StyleOverride) -> Self {
        self.style = style;
        self
    }

    /// The highlight changes of this target.
    pub fn style(&self) -> &StyleOverride {
        &self.style
    }

    /// Sets the highlight changes of this target.
    pub fn set_style(&mut self, style: StyleOverride) {
        self.style = style;
        self.retained.mark(Dirty::PAINT);
    }

    /// Of the files dragged in from the operating system, takes only these
    /// extensions (`["mp4", "mov"]`); the others go to
    /// [`FileDropBatch::rejected`].
    #[must_use]
    pub fn with_file_extensions<S: AsRef<str>>(
        mut self,
        extensions: impl IntoIterator<Item = S>,
    ) -> Self {
        self.file_filter = ExtensionFilter::of(extensions);
        self
    }

    /// A disabled target takes nothing.
    #[must_use]
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Disables or enables the target.
    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
        if disabled {
            self.set_over(false);
        }
    }

    /// Whether the target is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Sets the layout style of the wrapper's box (a column by default).
    #[must_use]
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.container.style = style;
        self.container.mark_dirty(Dirty::LAYOUT);
        self
    }

    /// Whether a payload the target takes is over it.
    pub fn is_over(&self) -> bool {
        self.over
    }

    fn set_over(&mut self, over: bool) -> bool {
        if self.over == over {
            return false;
        }
        self.over = over;
        self.retained.mark(Dirty::PAINT);
        if let Some(signal) = self.over_signal {
            signal.set_if_changed(over);
        }
        if let Some(callback) = self.on_hover.clone() {
            callback(over);
        }
        true
    }

    /// The payload in progress, when this target takes it, with the entry
    /// of its type and the effect to ask for.
    fn offer(&self, event: &DomEvent) -> Option<(DragData, Accepted, DragEffect)> {
        if self.disabled {
            return None;
        }
        let data = drag_data()?;
        let entry = self
            .accepted
            .iter()
            .find(|a| a.type_id == data.type_id())?
            .clone();
        if entry.when.as_ref().is_some_and(|when| !when(&data)) {
            return None;
        }
        // Files that hover are named where the platform names them: none
        // of them passing the extensions is a refusal.
        if data
            .get::<FileDropBatch>()
            .is_some_and(|batch| !batch.may_pass(&self.file_filter))
        {
            return None;
        }
        let allowed = drag_effects()?;
        let effect = match self.effect {
            Some(effect) => effect,
            None if event.modifiers.ctrl && allowed.contains(DragEffect::Copy) => DragEffect::Copy,
            None => allowed.preferred()?,
        };
        allowed.contains(effect).then_some((data, entry, effect))
    }

    fn info(event: &DomEvent, effect: DragEffect) -> DropInfo {
        DropInfo {
            position: LogicalPoint::new(event.client_x, event.client_y),
            effect,
            source: drag_source(),
            keyboard: drag_mode() == Some(DragMode::Keyboard),
        }
    }

    /// `DragOver`: answers the session; the callbacks run only for the
    /// target the session chose.
    fn asked(&mut self, event: &DomEvent) -> bool {
        let Some((data, entry, effect)) = self.offer(event) else {
            return false;
        };
        let id = self.container.id();
        if accept_drag(id, effect) && self.over && drag_target() == Some(id) {
            if let Some(callback) = entry.on_over {
                callback(&data, Self::info(event, effect));
            }
        }
        true
    }

    /// `DragEnter`, `DragLeave` and `Drop`, sent to the target itself.
    fn told(&mut self, event: &DomEvent) -> EventResponse {
        match event.kind {
            DomEventKind::DragEnter => {
                let Some((data, entry, effect)) = self.offer(event) else {
                    return EventResponse::Ignored;
                };
                self.set_over(true);
                let info = Self::info(event, effect);
                if info.keyboard {
                    let label = self.label.get();
                    let label = if label.is_empty() {
                        self.strings.drag_item
                    } else {
                        label.as_str()
                    };
                    announce(
                        fill(self.strings.drag_over_target_template, &[label]),
                        AccessibleLive::Polite,
                    );
                }
                if let Some(callback) = entry.on_over {
                    callback(&data, info);
                }
                EventResponse::Handled
            }
            DomEventKind::DragLeave => {
                self.set_over(false);
                EventResponse::Handled
            }
            DomEventKind::Drop => {
                let offer = self.offer(event);
                self.set_over(false);
                let Some((data, entry, effect)) = offer else {
                    return EventResponse::Ignored;
                };
                // The files of one gesture, sorted by this target's extensions.
                let data = match data.get::<FileDropBatch>() {
                    Some(batch) => {
                        DragData::new(batch.filtered(&self.file_filter)).with_label(data.label())
                    }
                    None => data,
                };
                if let Some(callback) = entry.on_drop {
                    callback(&data, Self::info(event, effect));
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
}

impl Widget for Md3DropTarget {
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
            !self.retained.flags().needs_tick() && self.container.tick_idle()
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            self.strings = ctx.strings();
            let node = self.container.laid_out(engine, ctx);
            self.retained.flags().clear(Dirty::LAYOUT);
            node
        }
        /// The whole box of the target takes the payload, also over content
        /// that takes no pointer itself.
        fn is_hit_testable(&self) -> bool {
            (!self.disabled && !self.accepted.is_empty()) || self.container.is_hit_testable()
        }
        fn render_overlay(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            self.container.render_overlay(rect, clip, theme, out);
            if !(self.over && self.highlight) {
                return;
            }
            let (look, _) = theme.slot_state(
                StyleSlot::DragPreview,
                rect.height,
                &self.style,
                InteractionState::REST.dragged(true),
            );
            let mut surface =
                crate::widget_kit::style::paint_surface(theme, &look, rect, clip, TARGET_FADE);
            // Only the tint is faded: the outline of the target stays opaque.
            if let Some((border, _)) = look.border {
                surface.border_color = border.to_linear_f32_rgba();
            }
            out.push(surface);
        }
        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            match event.kind {
                DomEventKind::DragOver => {
                    if self.asked(event) {
                        EventResponse::Handled
                    } else {
                        EventResponse::Ignored
                    }
                }
                DomEventKind::DragEnter | DomEventKind::DragLeave | DomEventKind::Drop => {
                    self.told(event)
                }
                _ => self.container.handle_event(event, rect),
            }
        }
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            rect: LayoutRect,
        ) -> EventResponse {
            let own = target == self.container.id();
            if !own && !subtree_owns(self.container.id(), self.container.children(), target) {
                return self.container.dispatch_event_to_target(target, event, rect);
            }
            if own
                && matches!(
                    event.kind,
                    DomEventKind::DragEnter | DomEventKind::DragLeave | DomEventKind::Drop
                )
            {
                return self.told(event);
            }
            // A target inside answers first: the innermost one wins.
            let response = self.container.dispatch_event_to_target(target, event, rect);
            let taken = matches!(event.kind, DomEventKind::DragOver) && self.asked(event);
            if taken {
                response.merge(EventResponse::Handled)
            } else {
                response
            }
        }
    }
}
