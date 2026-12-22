//! # `Md3Interaction`: the interaction events of anything
//!
//! A transparent wrapper that reports hover, focus and press of its whole
//! subtree with the same builders the components have (`with_on_hover`,
//! `with_on_focus_change`, `with_on_press_change`, `with_on_long_press`,
//! `with_on_double_click`, `with_repeat`), and that can build its content
//! from the interaction state ([`Md3Interaction::build`]).
//!
//! ```
//! use iron_controls::interaction::Md3Interaction;
//! use iron_controls::text::Md3Text;
//! use iron_engine_core::core::prop::Prop;
//!
//! // Content that follows the state: the builder runs once and the label
//! // reads the signals.
//! let card = Md3Interaction::build(|state| {
//!     Md3Text::new(Prop::derived(move || {
//!         if state.pressed.get() {
//!             "Pressed"
//!         } else if state.hovered.get() {
//!             "Hovered"
//!         } else {
//!             "At rest"
//!         }
//!         .to_owned()
//!     }))
//! })
//! .with_on_long_press(|| println!("held"));
//! # let _ = card;
//! ```

use std::rc::Rc;

use crate::prelude::*;
use crate::widget_kit::expressive_support::is_activation_key;
use crate::widget_kit::interaction_events::{
    InteractionEvents, InteractionSignals, InteractionSnapshot,
};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::graph::Owner;
use iron_engine_core::core::prop::{Bind, HostWake, Prop};
use iron_engine_core::core::widget::{subtree_owns, FlexContainer};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::{LayoutEngine, NodeId};

/// Reports the interaction of its content, without taking anything away
/// from it: the content keeps its own events, focus and paint.
///
/// - **Hover** is `true` while the pointer is over the wrapper or anything
///   inside it; moving between two widgets inside is no change.
/// - **Focus** is `true` while the wrapper or anything inside it has the
///   keyboard focus (moving the focus inside is no change).
/// - **Press** is `true` from a press anywhere inside until its release.
/// - A **click** anywhere inside runs [`with_on_click`](Self::with_on_click),
///   also when a widget inside handled it.
///
/// A hover or a focus that ends is reported on the next frame, once it is
/// known that the pointer or the focus did not just move to another widget
/// inside.
///
/// The wrapper is not focusable by itself: ask with
/// [`with_focusable`](Self::with_focusable), and Enter or Space then run the
/// click callback.
///
/// For content that changes its structure with the state, put a
/// `DynamicView` keyed by the signals inside [`build`](Self::build); values
/// (a label, a color, a `Prop<bool>`) read the signals directly.
pub struct Md3Interaction {
    container: FlexContainer,
    events: InteractionEvents,
    /// The state seen through the events of the subtree.
    state: InteractionSnapshot,
    /// The pointer left a widget of the subtree; the hover ends on the next
    /// tick unless it entered another one.
    leaving: bool,
    /// A widget of the subtree lost the focus; the focus ends on the next
    /// tick unless another one took it.
    blurring: bool,
    on_click: Option<Rc<dyn Fn()>>,
    focusable: bool,
    /// The wrapper itself (not something inside it) has the keyboard focus.
    own_focus: bool,
    /// Accessible name of the wrapper's own node.
    label: Option<String>,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<Bind<String>>,
    disabled: bool,
    /// Owns the signals made by [`build`](Self::build): they die with the
    /// wrapper.
    owner: Option<Owner>,
    retained: Retained,
}

impl std::fmt::Debug for Md3Interaction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Interaction")
            .field("container", &self.container)
            .field("events", &self.events)
            .field("state", &self.state)
            .field("focusable", &self.focusable)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Md3Interaction {
    crate::interaction_event_builders!(field events, repeat);

    /// Wraps `content`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(content: impl Widget + 'static) -> Self {
        Self {
            container: FlexContainer::col().with_child(content),
            events: InteractionEvents::NONE,
            state: InteractionSnapshot::default(),
            leaving: false,
            blurring: false,
            on_click: None,
            focusable: false,
            own_focus: false,
            label: None,
            label_bind: None,
            disabled: false,
            owner: None,
            retained: Retained::new(),
        }
    }

    /// Content built from the interaction state. `content` runs once, here,
    /// and returns a widget that reads the signals reactively: a label from
    /// `Prop::derived`, a color from a `Computed`, a `Prop<bool>`.
    ///
    /// The signals, and whatever reactive node `content` creates, belong to
    /// the wrapper and are disposed with it.
    pub fn build<W: Widget + 'static>(content: impl FnOnce(InteractionSignals) -> W) -> Self {
        let owner = Owner::new();
        let signals = InteractionSignals::new_in(&owner);
        let mut this = Self::new(owner.run(|| content(signals)));
        this.events.set_signals(signals);
        this.owner = Some(owner);
        this
    }

    /// Fixes the widget id, so a rebuilt tree keeps focus and capture.
    #[must_use]
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.container = self.container.with_id(id);
        self
    }

    /// Called on a click anywhere inside the wrapper and, when the wrapper
    /// is focusable and focused, on Enter or Space. With
    /// [`with_repeat`](Self::with_repeat) it runs again while held.
    #[must_use]
    pub fn with_on_click(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_click = Some(Rc::new(callback));
        self
    }

    /// Lets the wrapper itself take the keyboard focus (default: no).
    #[must_use]
    pub fn with_focusable(mut self, focusable: bool) -> Self {
        self.focusable = focusable;
        self
    }

    /// Accessible name of the wrapper: a fixed text or a signal it follows.
    /// A wrapper that is focusable or has a label reports a node of its own
    /// to assistive technology: a button when it has a click callback, a
    /// group otherwise.
    #[must_use]
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = Some(label);
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::TICK));
        self
    }

    /// The accessible name given with [`with_label`](Self::with_label).
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// A disabled wrapper reports nothing and is not focusable; its content
    /// is not disabled by it.
    #[must_use]
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Disables or enables the reporting.
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            // The tick tells the callbacks the state ended.
            self.retained.mark(Dirty::TICK);
        }
    }

    /// Whether the reporting is disabled.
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

    /// Hovered, pressed and focused as the wrapper sees them now.
    pub fn state(&self) -> InteractionSnapshot {
        if self.disabled {
            InteractionSnapshot::default()
        } else {
            self.state
        }
    }

    fn click(&self) {
        if let (Some(callback), false) = (&self.on_click, self.disabled) {
            callback();
        }
    }

    /// Follows the state through an event of the subtree. `true` when an
    /// end of hover or focus now waits for the tick.
    fn follow(&mut self, event: &DomEvent) -> bool {
        let waiting = self.leaving || self.blurring;
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                self.state.hovered = true;
                self.leaving = false;
            }
            DomEventKind::PointerLeave => self.leaving = self.state.hovered,
            DomEventKind::PointerCancel => {
                self.state.pressed = false;
                self.leaving = self.state.hovered;
            }
            DomEventKind::PointerDown { button: 0, .. } => self.state.pressed = true,
            DomEventKind::PointerUp { .. } => self.state.pressed = false,
            DomEventKind::Focus => {
                self.state.focused = true;
                self.blurring = false;
            }
            DomEventKind::Blur => {
                self.state.pressed = false;
                self.blurring = self.state.focused;
            }
            _ => {}
        }
        !waiting && (self.leaving || self.blurring)
    }

    /// Ends the hover and the focus that did not come back since the last
    /// event, and tells the callbacks.
    fn settle(&mut self) {
        if std::mem::take(&mut self.leaving) {
            self.state.hovered = false;
        }
        if std::mem::take(&mut self.blurring) {
            self.state.focused = false;
        }
        self.events.sync(self.state());
    }
}

// The wrapper is its container's node; everything not written here is
// forwarded to it (`delegate_widget!`).
impl Widget for Md3Interaction {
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
                && self.events.is_idle()
                && self.container.tick_idle()
        }
        /// It paints nothing of its own (`render` is empty).
        fn retains_paint(&self) -> bool {
            true
        }
        fn paints_self(&self) -> bool {
            false
        }
        /// It only wraps its content, so a clean row that holds one is
        /// still copied whole.
        fn paint_subtree_cacheable(&self) -> bool {
            self.container.paint_subtree_cacheable()
        }
        fn set_wakeup_notifier(&mut self, wake: HostWake) {
            self.events.set_wake(&wake);
            Bind::wake(self.label_bind.as_ref(), &wake);
            self.container.set_wakeup_notifier(wake);
        }
        /// A wrapper that takes the focus or has a name is a node of its
        /// own: a button when a click does something, a group otherwise.
        /// Any other wrapper stays transparent.
        fn accessibility_node(
            &self,
            rect: LayoutRect,
        ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
            use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
            if !self.focusable && self.label.is_none() {
                return self.container.accessibility_node(rect);
            }
            let role = if self.on_click.is_some() {
                AccessibilityRole::Button
            } else {
                AccessibilityRole::Group
            };
            let focusable = self.focusable && !self.disabled;
            let mut node = AccessibleNode::new(self.container.id(), role, rect)
                .with_focusable(focusable)
                .with_focused(focusable && self.own_focus)
                .with_disabled(self.disabled);
            if let Some(label) = &self.label {
                node = node.with_label(label.clone());
            }
            Some(node)
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            let node = self.container.laid_out(engine, ctx);
            self.retained.flags().clear(Dirty::LAYOUT);
            node
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &ThemeManager,
            _: &mut Vec<GpuPrimitiveInstance>,
        ) {
        }
        fn is_focusable(&self) -> bool {
            self.focusable && !self.disabled
        }
        fn tick(&mut self, dt: f32) -> bool {
            if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
                self.label = Some(label);
            }
            self.settle();
            let hold = self.events.tick(self.disabled);
            if hold.repeat {
                self.click();
            }
            self.container.tick(dt) || hold.waiting
        }
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            rect: LayoutRect,
        ) -> EventResponse {
            let own = target == self.container.id();
            if !own && !subtree_owns(self.container.id(), self.container.children(), target) {
                // An event of another part of the tree, walking past.
                return self.container.dispatch_event_to_target(target, event, rect);
            }
            if self.events.intercepts(event) {
                return EventResponse::Consumed;
            }
            let mut response = self.container.dispatch_event_to_target(target, event, rect);
            if own {
                match event.kind {
                    DomEventKind::Focus => self.own_focus = true,
                    DomEventKind::Blur => self.own_focus = false,
                    _ => {}
                }
            }
            if self.follow(event) {
                // The end of the hover or of the focus is settled by the tick.
                self.retained.mark(Dirty::TICK);
                response = response.merge(EventResponse::Handled);
            }
            if !self.disabled {
                let key = own && self.focusable && is_activation_key(event);
                if key || matches!(event.kind, DomEventKind::Click) {
                    // A control inside that took the click announced it itself.
                    if self.on_click.is_some() && (key || response != EventResponse::Consumed) {
                        crate::widget_kit::feedback::tap();
                    }
                    self.click();
                }
                if key {
                    response = EventResponse::Consumed;
                }
            }
            let again = self.events.observe(
                event,
                self.state,
                self.disabled,
                Some(self.retained.flags()));
            // The repeat of a held key activates only the wrapper's own click.
            if again && own && self.focusable {
                self.click();
            }
            response
        }
    }
}
