//! # Anchored popover
//!
//! `Md3Popover` attaches arbitrary content (a widget with focusable children)
//! to a trigger. It is the first real consumer of F2: placement is that of
//! [`Anchored`], the hit boxes follow the layers of [`PopupHost`]
//! (`POPUP_DISMISS_Z` for "light dismiss" and `POPUP_Z` for the popup) and
//! focus return uses the [`FocusRestore`] from F3.
//!
//! - Trigger by click, hover or manual ([`PopoverTrigger`]); a
//!   [`PopoverController`] opens and closes it from outside.
//! - Material 3 surface: `surface_container`, level 2 elevation, medium
//!   corner of the shape scale; optional arrow pointing at the trigger.
//! - Enter and exit by spring (opacity and scale from the trigger side).
//! - Click outside and Escape close it. On opening (by click, keyboard or
//!   controller) focus enters the first focusable widget of the content (or the
//!   surface itself); on closing with focus inside, it returns to the trigger
//!   (`request_focus_after_layout`).
//! - Semantics: the surface is `Dialog` (non-modal) when it is interactive and
//!   `Tooltip` when it is passive (hover with unfocusable content); the trigger
//!   publishes `has_popup = Dialog`, `expanded` and `controls`.
//! - At rest, open and still, `tick()` returns `false`.
//!
//! The popover is a transparent wrapper around the trigger (same id, same
//! layout node), like the [`PopupHost`]; the content lives in its own layout
//! ([`SubtreeLayout`]) painted on the overlay layer.
//!
//! [`PopupHost`]: super::popup_host::PopupHost

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibleHasPopup, AccessibleNode,
};
use iron_engine_core::core::anchored::{
    AnchorAlign, AnchorSide, Anchored, PhysicalSide, Placement,
};
use iron_engine_core::core::animation::InteractiveTransition;
use iron_engine_core::core::interaction::{request_focus_after_layout, WidgetHitBox};
use iron_engine_core::core::keyboard::{FocusRestore, KeyCode};
use iron_engine_core::core::metrics::UiMetrics;
use iron_engine_core::core::subtree::SubtreeLayout;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    find_widget, walk_semantic, EventResponse, FlexContainer, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::core::{graph::Signal, reactive::WidgetWakeBinding};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::AlignItems;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::Affine2;
use md3_design::motion::SpringPreset;

use super::popup_host::{POPUP_DISMISS_Z, POPUP_Z};

/// Distance in dp between the arrow and the surface (the arrow occupies this
/// space) in the built-in look; the popover itself uses the theme's `popover`
/// group.
pub const POPOVER_ARROW_DP: f32 = 6.0;
/// Minimum margin in dp between the popover and the window edge (the rule
/// every anchored popup keeps).
const VIEWPORT_MARGIN: f32 = Anchored::VIEWPORT_MARGIN;
/// Initial scale of the entrance (the popover grows to 1).
const ENTER_SCALE: f32 = 0.92;

/// How the popover opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopoverTrigger {
    /// Click, Enter or Space on the trigger toggle it (default).
    #[default]
    Click,
    /// Pointer over the trigger (or focus on it) opens it; leaving both closes it.
    Hover,
    /// Only the [`PopoverController`] opens and closes it.
    Manual,
}

/// Opens and closes a [`Md3Popover`] from outside (also reflects its state).
///
/// Clones share the state. The state lives as long as a clone does,
/// wherever the controller was made: one made by a widget built with no
/// owner current (during a layout, in an event) used to stay forever.
#[derive(Debug, Clone)]
pub struct PopoverController {
    open: Signal<bool>,
    /// Frees `open` with the last clone.
    _owner: Rc<iron_engine_core::core::graph::Owner>,
}

impl Default for PopoverController {
    fn default() -> Self {
        let owner = iron_engine_core::core::graph::Owner::new();
        let open = owner.run(|| Signal::new(false));
        Self {
            open,
            _owner: Rc::new(owner),
        }
    }
}

impl PopoverController {
    /// Creates a closed controller.
    pub fn new() -> Self {
        Self::default()
    }
    /// Opens the popover.
    pub fn open(&self) {
        self.open.set_if_changed(true);
    }
    /// Closes the popover.
    pub fn close(&self) {
        self.open.set_if_changed(false);
    }
    /// Toggles between open and closed.
    pub fn toggle(&self) {
        self.open.set(!self.open.get());
    }
    /// Whether the popover is open.
    pub fn is_open(&self) -> bool {
        self.open.get()
    }
}

/// What the surface exposes, shared between the popover and its surface.
#[derive(Debug, Default)]
struct SurfaceFlags {
    passive: Cell<bool>,
    /// The content has no focusable widget: the surface itself takes focus.
    self_focus: Cell<bool>,
    label: RefCell<Option<String>>,
}

/// Root of the popover content: padding, role and (when nothing inside takes
/// focus) the focus stop. Paints nothing (the popover paints the surface).
#[derive(Debug)]
struct PopoverSurface {
    id: WidgetId,
    children: Vec<Box<dyn Widget>>,
    flags: Rc<SurfaceFlags>,
    padding: f32,
}

impl Widget for PopoverSurface {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let style = FlexDivStyle::col().with_padding_all(self.padding);
        let kids: Vec<iron_engine_core::layout::NodeId> = self
            .children
            .iter_mut()
            .map(|child| child.laid_out(engine, ctx))
            .collect();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &kids);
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
    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }
    fn is_focusable(&self) -> bool {
        !self.flags.passive.get() && self.flags.self_focus.get()
    }
    fn handle_event(&mut self, event: &DomEvent, _: LayoutRect) -> EventResponse {
        // A press on the surface's own padding stays in the popover.
        match event.kind {
            DomEventKind::PointerDown { .. }
            | DomEventKind::PointerUp { .. }
            | DomEventKind::Click => EventResponse::Consumed,
            _ => EventResponse::Ignored,
        }
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let role = if self.flags.passive.get() {
            AccessibilityRole::Tooltip
        } else {
            AccessibilityRole::Dialog
        };
        let mut node = AccessibleNode::new(self.id, role, rect).with_focusable(self.is_focusable());
        if let Some(label) = self.flags.label.borrow().clone() {
            node = node.with_label(label);
        }
        Some(node)
    }
}

/// Builds the arrow path (viewBox 24, drawn in a 12 dp box) pointing to `to`.
fn arrow_path(to: PhysicalSide) -> Arc<str> {
    Arc::from(match to {
        PhysicalSide::Top => "M0 24L12 12L24 24Z",
        PhysicalSide::Bottom => "M0 0L12 12L24 0Z",
        PhysicalSide::Left => "M24 0L12 12L24 24Z",
        PhysicalSide::Right => "M0 0L12 12L0 24Z",
    })
}

type Callback = Rc<dyn Fn()>;

/// Popover anchored to a trigger `A` (see the module).
pub struct Md3Popover<A> {
    anchor: A,
    /// Row that lets the surface keep its natural width (subtree root).
    frame: Box<dyn Widget>,
    frame_id: WidgetId,
    /// Explicit changes over the theme's `Popover` slot.
    style: crate::widget_kit::style::StyleOverride,
    surface_id: WidgetId,
    flags: Rc<SurfaceFlags>,
    layout: SubtreeLayout,
    controller: PopoverController,
    wake_binding: WidgetWakeBinding,
    rule: Anchored,
    trigger: PopoverTrigger,
    arrow: bool,
    /// Sizes of the theme in the last layout.
    metrics: UiMetrics,
    max_width: iron_engine_core::css::MaxWidth,
    reveal: InteractiveTransition,
    /// Text direction.
    rtl: bool,
    /// Natural (measured) size of the surface.
    size: Cell<(f32, f32)>,
    /// Room the content was laid out in.
    room: Cell<(f32, f32)>,
    viewport: Cell<LayoutRect>,
    anchor_rect: Cell<LayoutRect>,
    was_open: bool,
    anchor_focused: bool,
    content_focused: bool,
    restore: FocusRestore,
    on_open: Option<Callback>,
    on_close: Option<Callback>,
    arrows: [Arc<str>; 4],
    /// The open state lives in this popover's own controller (not
    /// one the app keeps): it is carried across the app's rebuild.
    own_controller: bool,
    carry: crate::widget_kit::popup_carry::OpenCarry,
    /// The popover was laid out (closed) since it was built, so a
    /// closed popover answers for its retained layout with the trigger's.
    laid: bool,
    /// Marks the trigger (whose marks the popover shares) whenever
    /// the controller opens or closes it, from inside or from the app.
    controller_watch: Option<iron_engine_core::core::graph::DisposableSubscription>,
    /// The accessible name's source when it is a signal or a
    /// computed value.
    label_bind: Option<iron_engine_core::core::prop::Bind<String>>,
    /// Opening moves the focus into the content (`None`: yes, except for
    /// the hover trigger).
    focus_on_open: Option<bool>,
}

impl<A: std::fmt::Debug> std::fmt::Debug for Md3Popover<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Popover")
            .field("anchor", &self.anchor)
            .field("open", &self.controller.is_open())
            .field("trigger", &self.trigger)
            .field("rule", &self.rule)
            .finish()
    }
}

impl<A: Widget> Md3Popover<A> {
    /// `anchor_child` is the trigger; `content` is the popover body.
    /// ```
    /// use iron_controls::actions::{ButtonVariant, Md3Button};
    /// use iron_controls::popover::Md3Popover;
    /// use iron_controls::text::Md3Text;
    ///
    /// let popover = Md3Popover::new(
    ///     Md3Button::new("Details", ButtonVariant::Tonal),
    ///     Md3Text::new("Popover content"),
    /// );
    /// # let _ = popover;
    /// ```
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(anchor_child: A, content: impl Widget + 'static) -> Self {
        Self::from_boxed(anchor_child, Box::new(content))
    }

    /// Same as `new`, but takes the content already in a `Box`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_boxed(anchor_child: A, content: Box<dyn Widget>) -> Self {
        Self::from_boxed_fixed(anchor_child, content, None)
    }

    /// Like `from_boxed`, with the surface ids derived from `fixed`
    /// (a widget rebuilt by its app keeps the same pieces).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_boxed_fixed(
        anchor_child: A,
        content: Box<dyn Widget>,
        fixed: Option<WidgetId>,
    ) -> Self {
        let id = |key: &str| fixed.map_or_else(WidgetId::next, |p| WidgetId::from_key((p.0, key)));
        let flags = Rc::new(SurfaceFlags::default());
        let surface = PopoverSurface {
            id: id("popover-surface"),
            children: vec![content],
            flags: flags.clone(),
            padding: 12.0,
        };
        let surface_id = surface.id;
        let frame = FlexContainer::new(
            FlexDivStyle::row()
                .with_align_items(AlignItems::FlexStart)
                .with_width(iron_engine_core::css::values::CssValue::Percent(100.0))
                .with_height(iron_engine_core::css::values::CssValue::Percent(100.0)),
        )
        .with_id(id("popover-frame"))
        .with_child(surface);
        let frame_id = frame.id();
        Self {
            anchor: anchor_child,
            frame: Box::new(frame),
            frame_id,
            style: crate::widget_kit::style::StyleOverride::NONE,
            surface_id,
            flags,
            layout: SubtreeLayout::default(),
            controller: PopoverController::new(),
            wake_binding: WidgetWakeBinding::default(),
            rule: Anchored::MENU,
            trigger: PopoverTrigger::Click,
            arrow: false,
            metrics: UiMetrics::default(),
            max_width: iron_engine_core::css::MaxWidth::dp(360.0),
            reveal: InteractiveTransition::new(0.0, SpringPreset::FastSpatial),
            size: Cell::new((0.0, 0.0)),
            rtl: false,
            room: Cell::new((0.0, 0.0)),
            viewport: Cell::new(LayoutRect::default()),
            anchor_rect: Cell::new(LayoutRect::default()),
            was_open: false,
            anchor_focused: false,
            content_focused: false,
            restore: FocusRestore::new(),
            on_open: None,
            on_close: None,
            arrows: [
                arrow_path(PhysicalSide::Top),
                arrow_path(PhysicalSide::Bottom),
                arrow_path(PhysicalSide::Left),
                arrow_path(PhysicalSide::Right),
            ],
            own_controller: true,
            carry: crate::widget_kit::popup_carry::OpenCarry::new("popover"),
            laid: false,
            controller_watch: None,
            label_bind: None,
            focus_on_open: None,
        }
        .watching_controller()
    }

    /// (re)subscribes to the controller: opening or closing marks the
    /// trigger's layout and paint, so the containers above, which remember a
    /// clean or idle subtree until something is marked, ask again.
    fn watching_controller(mut self) -> Self {
        self.controller_watch = self.anchor.dirty_flags().cloned().map(|flags| {
            self.controller.open.subscribe_disposable(move || {
                flags.mark(
                    iron_engine_core::core::dirty::Dirty::LAYOUT
                        | iron_engine_core::core::dirty::Dirty::PAINT,
                );
            })
        });
        self
    }

    crate::style_override_builders!(method mark_trigger);

    /// Marks the trigger, whose marks the popover shares.
    fn mark_trigger(&self, dirty: iron_engine_core::core::dirty::Dirty) {
        if let Some(flags) = self.anchor.dirty_flags() {
            flags.mark(dirty);
        }
    }

    /// Placement rule (`Anchored::MENU` by default; any preset or
    /// custom rule).
    pub fn with_placement(mut self, rule: Anchored) -> Self {
        self.rule = rule;
        self
    }

    /// Side and alignment over the current rule (offset, flipping and
    /// limits remain those of the rule).
    pub fn with_side(mut self, side: AnchorSide, align: AnchorAlign) -> Self {
        self.rule = self.rule.with_side(side).with_align(align);
        self
    }

    /// Sets how the popover opens (click, hover or manual).
    pub fn with_trigger(mut self, trigger: PopoverTrigger) -> Self {
        self.trigger = trigger;
        self
    }

    /// Whether opening moves the focus into the content (its first
    /// focusable widget, or the surface). The default is yes for the click
    /// and manual triggers and no for the hover trigger. A popover that
    /// opens on its own, such as a rich tooltip with actions, says no: the
    /// focus stays on the trigger and Tab moves into the content.
    pub fn with_focus_on_open(mut self, focus: bool) -> Self {
        self.focus_on_open = Some(focus);
        self
    }

    /// 6 dp arrow pointing at the trigger.
    pub fn with_arrow(mut self, arrow: bool) -> Self {
        self.arrow = arrow;
        self
    }

    /// Uses `controller` to open and close the popover from outside. The
    /// app then decides whether it is open after a rebuild.
    pub fn with_controller(mut self, controller: PopoverController) -> Self {
        self.controller = controller;
        self.own_controller = false;
        self.watching_controller()
    }

    /// The controller given earlier belongs to the wrapping widget,
    /// not to the app (see `with_own_controller`).
    pub fn mark_own_controller(&mut self) {
        self.own_controller = true;
    }

    /// A controller of the widget that wraps the popover (a date
    /// field), not of the app: the open state is still carried across a
    /// rebuild.
    pub fn with_own_controller(mut self, controller: PopoverController) -> Self {
        self.controller = controller;
        self.watching_controller()
    }

    /// Accessible name of the surface: a fixed text or a signal the popover
    /// follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(
        mut self,
        label: impl Into<iron_engine_core::core::prop::Prop<String>>,
    ) -> Self {
        let (label, bind) = label.into().into_parts();
        self.set_label(label);
        // The popover shares the trigger's marks: a new name marks it.
        let flags = self.anchor.dirty_flags().cloned();
        self.label_bind = bind.map(|b| match flags {
            Some(flags) => b.marking(flags, iron_engine_core::core::dirty::Dirty::PAINT),
            None => b,
        });
        self
    }

    /// Changes the accessible name of the surface (a new locale).
    pub fn set_label(&self, label: impl Into<String>) {
        *self.flags.label.borrow_mut() = Some(label.into());
    }

    /// An instance built by a rebuild while its controller is open
    /// takes the open popover over as it is: no entrance animation, no
    /// `on_open`, the focus left where it was (and returned to the trigger
    /// on closing, when it is inside).
    pub fn adopt_open(mut self) -> Self {
        if self.controller.is_open() {
            self.take_over_open();
        }
        self
    }

    fn take_over_open(&mut self) {
        self.was_open = true;
        self.reveal.set_target(1.0);
        self.reveal.finish();
        self.update_flags();
        self.restore = FocusRestore::new();
        self.restore.save(Some(self.anchor.id()));
        self.content_focused = iron_engine_core::core::interaction::focused_widget_hint()
            .is_some_and(|id| self.owns(id));
    }

    /// Notes the open state of an own controller for a rebuild before
    /// the next layout.
    fn note_open(&mut self) {
        if self.own_controller {
            let (id, open) = (self.anchor.id(), self.controller.is_open());
            let anchor = &self.anchor;
            self.carry.note(id, open, || accessible_label(anchor));
        }
    }

    with_max_width_builder!(
        /// The widest the surface gets, in dp. The default is 360; `None`
        /// leaves only the limit of the window.
        field max_width
    );

    /// Sets the callback invoked on opening.
    pub fn with_on_open(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_open = Some(Rc::new(callback));
        self
    }

    /// Sets the callback invoked on closing.
    pub fn with_on_close(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_close = Some(Rc::new(callback));
        self
    }

    /// Turns the enter and exit animation on or off.
    pub fn with_animated_reveal(mut self, enabled: bool) -> Self {
        self.reveal.set_enabled(enabled);
        self
    }

    /// Controller that opens and closes this popover.
    pub fn controller(&self) -> &PopoverController {
        &self.controller
    }

    /// Reference to the trigger.
    pub fn anchor(&self) -> &A {
        &self.anchor
    }

    /// Mutable reference to the trigger.
    pub fn anchor_mut(&mut self) -> &mut A {
        &mut self.anchor
    }

    /// Gives the popover up and keeps the trigger as it is: a widget that
    /// wraps a popover builds a new one (another content, other ids) around
    /// the same trigger without losing what was set on it.
    pub fn into_anchor(self) -> A {
        self.anchor
    }

    /// Whether the popover is open (not counting the animated exit).
    pub fn is_open(&self) -> bool {
        self.controller.is_open()
    }

    /// Opens the popover through the controller.
    pub fn open(&self) {
        self.controller.open();
    }

    /// Closes the popover through the controller.
    pub fn close(&self) {
        self.controller.close();
    }

    /// Open or still exiting by spring.
    pub fn visible(&self) -> bool {
        self.controller.is_open() || self.reveal.value() > 0.0
    }

    /// Progress of the entrance (0..=1).
    pub fn reveal_value(&self) -> f32 {
        self.reveal.value()
    }

    /// Id of the surface node (target of `controls`).
    pub fn surface_id(&self) -> WidgetId {
        self.surface_id
    }

    /// Passive: hover with unfocusable content (`Tooltip` role).
    pub fn is_passive(&self) -> bool {
        self.flags.passive.get()
    }

    /// Focus that the popover returned (or will return) on closing.
    pub fn saved_focus(&self) -> Option<WidgetId> {
        self.restore.saved()
    }

    /// Placement of the surface for the trigger in the last viewport.
    pub fn placement(&self) -> Placement {
        self.place(self.anchor_rect.get(), self.viewport.get())
    }

    /// Height of the arrow in dp: 0 when the popover has none or the theme's
    /// arrow is empty.
    fn arrow_dp(&self) -> f32 {
        let arrow = self.metrics.components().popover.arrow;
        if self.arrow && arrow.is_finite() && arrow > 0.0 {
            arrow
        } else {
            0.0
        }
    }

    fn effective_rule(&self) -> Anchored {
        let arrow = self.arrow_dp();
        if arrow > 0.0 {
            self.rule.with_offset(self.rule.offset + arrow)
        } else {
            self.rule
        }
    }

    fn place(&self, anchor: LayoutRect, viewport: LayoutRect) -> Placement {
        // `resolve` keeps the window margin itself.
        let mut placement =
            self.effective_rule()
                .resolve(anchor, self.size.get(), viewport, self.rtl);
        placement.rect.height = placement.rect.height.min(placement.max_height.max(0.0));
        placement
    }

    fn first_focusable(&self) -> WidgetId {
        let mut found = None;
        walk_semantic(self.frame.as_ref(), &mut |w| {
            if found.is_none() && w.id() != self.surface_id && w.is_focusable() {
                found = Some(w.id());
            }
        });
        found.unwrap_or(self.surface_id)
    }

    fn update_flags(&self) {
        let mut focusable = false;
        walk_semantic(self.frame.as_ref(), &mut |w| {
            if w.id() != self.surface_id && w.is_focusable() {
                focusable = true;
            }
        });
        self.flags.self_focus.set(!focusable);
        self.flags
            .passive
            .set(self.trigger == PopoverTrigger::Hover && !focusable);
    }

    fn owns(&self, id: WidgetId) -> bool {
        find_widget(self.frame.as_ref(), id).is_some()
    }

    fn inside_popup(&self, x: f32, y: f32) -> bool {
        self.controller.is_open()
            && self
                .place(self.anchor_rect.get(), self.viewport.get())
                .rect
                .contains_point(x, y)
    }

    /// Opening and closing side effects (callbacks, focus), once per change.
    fn on_transition(&mut self, open: bool) {
        if open {
            self.update_flags();
            self.restore = FocusRestore::new();
            self.restore.save(Some(self.anchor.id()));
            let focus = self
                .focus_on_open
                .unwrap_or(self.trigger != PopoverTrigger::Hover);
            if focus && !self.flags.passive.get() {
                request_focus_after_layout(self.first_focusable());
            }
            if let Some(callback) = self.on_open.clone() {
                callback();
            }
        } else {
            if self.content_focused {
                if let Some(id) = self.restore.take(|_| true) {
                    request_focus_after_layout(id);
                }
            }
            self.restore = FocusRestore::new();
            if let Some(callback) = self.on_close.clone() {
                callback();
            }
        }
    }

    /// Events aimed at the trigger (and at the light-dismiss box, which has
    /// the trigger's id).
    fn trigger_event(&mut self, event: &DomEvent, rect: LayoutRect) -> Option<EventResponse> {
        let open = self.controller.is_open();
        let anchor = if open && self.viewport.get().width > 0.0 {
            self.anchor_rect.get()
        } else {
            rect
        };
        let on_anchor = anchor.contains_point(event.client_x, event.client_y);
        match event.kind {
            DomEventKind::Focus => {
                self.anchor_focused = true;
                if self.trigger == PopoverTrigger::Hover {
                    self.controller.open();
                }
            }
            DomEventKind::Blur => {
                self.anchor_focused = false;
                if self.trigger == PopoverTrigger::Hover && self.flags.passive.get() {
                    self.controller.close();
                }
            }
            _ => {}
        }
        if let Some(key) = KeyCode::from_event(event) {
            match key {
                KeyCode::Escape if open => {
                    self.controller.close();
                    return Some(EventResponse::Consumed);
                }
                KeyCode::Enter | KeyCode::Space if self.trigger == PopoverTrigger::Click => {
                    // A held Enter or Space toggles once.
                    if crate::widget_kit::expressive_support::is_activation_key(event) {
                        self.controller.toggle();
                    }
                    return Some(EventResponse::Consumed);
                }
                _ => {}
            }
        }
        match event.kind {
            _ if open
                && !self.inside_popup(event.client_x, event.client_y)
                && crate::widget_kit::overlay_core::light_dismiss(
                    event,
                    crate::widget_kit::overlay_core::DismissOn::PressOrClick,
                    &[anchor],
                ) =>
            {
                // Light dismiss.
                self.controller.close();
                return Some(EventResponse::Consumed);
            }
            DomEventKind::Click if self.trigger == PopoverTrigger::Click && on_anchor => {
                self.controller.toggle();
            }
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. }
                if self.trigger == PopoverTrigger::Hover && on_anchor =>
            {
                self.controller.open();
            }
            DomEventKind::PointerLeave
                if self.trigger == PopoverTrigger::Hover
                    && !self.inside_popup(event.client_x, event.client_y)
                    && !self.content_focused =>
            {
                self.controller.close();
            }
            _ => {}
        }
        None
    }

    fn surface_rect_for(&self, placement: &Placement) -> LayoutRect {
        placement.rect
    }

    fn content_paint(
        &self,
        anchor: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        refresh: bool,
    ) -> Option<Rc<iron_engine_core::core::subtree::SubtreePaint>> {
        let placement = self.place(anchor, clip);
        let (w, h) = self.room.get();
        let origin = LayoutRect::new(placement.rect.x, placement.rect.y, w, h);
        self.layout.paint(
            self.frame.as_ref(),
            origin,
            placement.rect.intersect(clip),
            theme,
            refresh,
        )
    }

    fn arrow_command(
        &self,
        placement: &Placement,
        theme: &ThemeManager,
        clip: LayoutRect,
    ) -> Option<TextDrawCommand> {
        let arrow = self.arrow_dp();
        if arrow <= 0.0 {
            return None;
        }
        let anchor = self.anchor_rect.get();
        let r = self.surface_rect_for(placement);
        let radius = crate::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::Popover,
            &self.style,
            r.height,
        )
        .radii
        .top_left;
        let box_dp = 2.0 * arrow;
        let cx = (anchor.x + anchor.width * 0.5).clamp(
            r.x + radius + arrow,
            (r.x + r.width - radius - arrow).max(r.x + radius + arrow),
        );
        let cy = (anchor.y + anchor.height * 0.5).clamp(
            r.y + radius + arrow,
            (r.y + r.height - radius - arrow).max(r.y + radius + arrow),
        );
        // The arrow points back to the trigger, from the surface's edge.
        let (index, x, y) = match placement.side {
            PhysicalSide::Bottom => (0, cx - arrow, r.y - box_dp),
            PhysicalSide::Top => (1, cx - arrow, r.y + r.height),
            PhysicalSide::Right => (2, r.x - box_dp, cy - arrow),
            PhysicalSide::Left => (3, r.x + r.width, cy - arrow),
        };
        Some(TextDrawCommand::vector_path(
            self.arrows.get(index)?.clone(),
            x,
            y,
            box_dp as u32,
            crate::widget_kit::style::resolve(
                theme,
                md3_design::app_style::StyleSlot::Popover,
                &self.style,
                0.0,
            )
            .fill
            .to_linear_f32_rgba(),
            clip.to_array(),
        ))
    }

    fn reveal_matrix(&self, placement: &Placement) -> Affine2 {
        let r = placement.rect;
        let scale = ENTER_SCALE + (1.0 - ENTER_SCALE) * self.reveal.value();
        let (px, py) = match placement.side {
            PhysicalSide::Bottom => (r.x + r.width * 0.5, r.y),
            PhysicalSide::Top => (r.x + r.width * 0.5, r.y + r.height),
            PhysicalSide::Right => (r.x, r.y + r.height * 0.5),
            PhysicalSide::Left => (r.x + r.width, r.y + r.height * 0.5),
        };
        Affine2::scale(scale, scale).around(px, py)
    }
}

impl<A: Widget + 'static> Widget for Md3Popover<A> {
    iron_engine_core::delegate_widget! {
        anchor;
        fn retained_layout(&self) -> bool {
            self.anchor.retained_layout()
        }
        /// Closed (and done fading), the popover lays out nothing of its own: it
        /// is clean when the trigger is. Open, the content is laid out again on
        /// every pass.
        fn layout_clean(&self) -> bool {
            self.laid && !self.visible() && self.anchor.layout_clean()
        }
        /// Idle when closed, with no open or close waiting for its `tick` (the
        /// side effects of a transition run there) and the trigger idle.
        fn tick_idle(&self) -> bool {
            !self.visible() && !self.was_open && self.anchor.tick_idle()
        }
        fn semantic_children(&self) -> Vec<&dyn Widget> {
            let mut children = self.anchor.semantic_children();
            if self.controller.is_open() {
                children.push(self.frame.as_ref());
            }
            children
        }
        fn visit_semantic_children<'a>(
            &'a self,
            visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
        ) {
            for child in self.semantic_children() {
                if visit(child).is_break() {
                    return;
                }
            }
        }
        fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
            for child in self.anchor.children_mut() {
                visit(child.as_mut());
            }
            visit(self.frame.as_mut());
        }
        fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
            self.anchor.update_layout_boxes(boxes);
            if self.controller.is_open() {
                let placement = self.place(self.anchor_rect.get(), self.viewport.get());
                let (w, h) = self.room.get();
                let mut embedded = LayoutBoxes::default();
                self.layout.collect(
                    self.frame.as_ref(),
                    LayoutRect::new(placement.rect.x, placement.rect.y, w, h),
                    placement.rect,
                    &mut Vec::new(),
                    &mut embedded,
                );
                self.frame.update_layout_boxes(&embedded);
            }
        }
        fn set_wakeup_notifier(&mut self, wakeup: Arc<dyn Fn() + Send + Sync>) {
            iron_engine_core::core::prop::Bind::wake(self.label_bind.as_ref(), &wakeup);
            self.wake_binding.bind(&self.controller.open, wakeup.clone());
            self.anchor.set_wakeup_notifier(wakeup.clone());
            self.frame.set_wakeup_notifier(wakeup);
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> iron_engine_core::layout::NodeId {
            // The springs of the theme (and of a `ThemeScope`).
            self.reveal.set_motion(&ctx.motion);
            // Rebuilt by the app while open (own controller, same trigger
            // id): open again as it was, with no entrance animation.
            if self.own_controller {
                let (id, open) = (self.anchor.id(), self.controller.is_open());
                let anchor = &self.anchor;
                if self.carry.layout(id, open, || accessible_label(anchor)) && !open {
                    self.controller.open();
                    self.take_over_open();
                }
            }
            self.metrics = ctx.ui_metrics;
            self.layout.set_context(ctx);
            self.rtl = ctx.is_rtl();
            self.update_flags();
            if let Some(reduced) = engine.reduced_motion {
                self.reveal.set_reduced_motion(reduced);
                self.layout.set_reduced_motion(reduced);
            }
            // A closed popover is clean from here on (see `layout_clean`).
            self.laid = !self.visible();
            if self.visible() {
                let w = self
                    .max_width
                    .limit((ctx.viewport_width - 2.0 * VIEWPORT_MARGIN).max(1.0));
                let h = (ctx.viewport_height - 2.0 * VIEWPORT_MARGIN).max(1.0);
                self.layout.layout(&mut self.frame, w, h);
                self.room.set((w, h));
                let mut boxes = LayoutBoxes::default();
                self.layout.collect(
                    self.frame.as_ref(),
                    LayoutRect::new(0.0, 0.0, w, h),
                    LayoutRect::new(0.0, 0.0, w, h),
                    &mut Vec::new(),
                    &mut boxes,
                );
                if let Some(r) = boxes.get(&self.surface_id) {
                    self.size.set((r.width, r.height));
                }
            }
            self.anchor.laid_out(engine, ctx)
        }
        fn requires_ordered_paint(&self) -> bool {
            self.visible() || self.anchor.requires_ordered_paint()
        }
        fn ordered_paint(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            primitives: &[GpuPrimitiveInstance],
            text: &[TextDrawCommand],
            overlay: bool,
            out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
        ) {
            if overlay && self.visible() {
                if let Some(scene) = self.content_paint(rect, clip, theme, false) {
                    let own_p = primitives.len().saturating_sub(scene.primitives.len());
                    let own_t = text.len().saturating_sub(scene.text.len());
                    let mut commands = Vec::new();
                    iron_engine_core::scene::paint::append_paint(
                        &mut commands,
                        primitives.get(..own_p).unwrap_or_default(),
                        text.get(..own_t).unwrap_or_default(),
                    );
                    commands.extend(scene.commands.iter().cloned());
                    let placement = self.place(rect, clip);
                    out.push(iron_engine_core::scene::paint::PaintCommand::Transform {
                        matrix: self.reveal_matrix(&placement),
                        clip,
                        opacity: self.reveal.value(),
                        commands,
                    });
                    return;
                }
            }
            if !overlay {
                self.anchor
                    .ordered_paint(rect, clip, theme, primitives, text, overlay, out);
                return;
            }
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
        }
        /// Its own panel counts (it answered only for the anchor).
        fn has_open_popup(&self) -> bool {
            self.controller.is_open() || self.anchor.has_open_popup()
        }
        /// Back closes an open popover (or a modal inside it) before the
        /// sheet or dialog around it.
        fn dismiss_active_modal(&mut self) -> bool {
            if self.controller.is_open() && self.trigger != PopoverTrigger::Hover {
                if !self.frame.dismiss_active_modal() {
                    self.controller.close();
                }
                return true;
            }
            self.anchor.dismiss_active_modal()
        }
        /// The Back gesture over an open popover belongs to it (it closes
        /// on commit, without a preview), not to the sheet around it.
        fn predictive_back(&mut self, progress: Option<f32>) -> bool {
            if self.controller.is_open() && self.trigger != PopoverTrigger::Hover {
                let _ = self.frame.predictive_back(progress);
                return true;
            }
            self.anchor.predictive_back(progress)
        }
        fn overlay_uses_window_viewport(&self) -> bool {
            true
        }
        fn set_reduced_motion(&mut self, reduced: bool) {
            self.anchor.set_reduced_motion(reduced);
            self.reveal.set_reduced_motion(reduced);
            self.reveal
                .set_target(if self.controller.is_open() { 1.0 } else { 0.0 });
            self.layout.set_reduced_motion(reduced);
            self.frame.set_reduced_motion(reduced);
        }
        fn tick(&mut self, dt: f32) -> bool {
            if let Some(label) = self
                .label_bind
                .as_ref()
                .and_then(iron_engine_core::core::prop::Bind::take)
            {
                self.set_label(label);
            }
            self.note_open();
            let open = self.controller.is_open();
            let changed = open != self.was_open;
            if changed {
                self.was_open = open;
                self.on_transition(open);
            }
            self.reveal.set_target(if open { 1.0 } else { 0.0 });
            let moving = self.reveal.tick(dt);
            let content = open && iron_engine_core::core::widget::tick_child(self.frame.as_mut(), dt);
            self.anchor.tick(dt) | content | changed | moving
        }
        fn render_overlay(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            self.anchor.render_overlay(rect, clip, theme, out);
            self.viewport.set(clip);
            self.anchor_rect.set(rect);
            if !self.visible() {
                return;
            }
            let placement = self.place(rect, clip);
            let r = self.surface_rect_for(&placement);
            let slot = crate::widget_kit::style::resolve(theme, md3_design::app_style::StyleSlot::Popover, &self.style, r.height);
            out.push(crate::widget_kit::style::paint_surface(theme, &slot, r, clip, 1.0));
            if let Some(scene) = self.content_paint(rect, clip, theme, true) {
                out.extend(scene.primitives.iter().copied());
            }
        }
        fn render_overlay_text(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<TextDrawCommand>,
        ) {
            self.anchor.render_overlay_text(rect, clip, theme, out);
            if !self.visible() {
                return;
            }
            let placement = self.place(rect, clip);
            if let Some(arrow) = self.arrow_command(&placement, theme, clip) {
                out.push(arrow);
            }
            if let Some(scene) = self.content_paint(rect, clip, theme, false) {
                out.extend(scene.text.iter().cloned());
            }
        }
        fn collect_overlay_hit_boxes(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            hits: &mut Vec<WidgetHitBox>,
            boxes: &mut LayoutBoxes,
        ) {
            self.anchor
                .collect_overlay_hit_boxes(rect, clip, hits, boxes);
            self.viewport.set(clip);
            self.anchor_rect.set(rect);
            if !self.controller.is_open() {
                return;
            }
            let id = self.anchor.id();
            if !self.flags.passive.get() {
                hits.push(WidgetHitBox {
                    geometry: None,
                    id,
                    rect: clip,
                    clip,
                    z_layer: POPUP_DISMISS_Z,
                    is_focusable: true,
                });
            }
            let placement = self.place(rect, clip);
            let (w, h) = self.room.get();
            let start = hits.len();
            self.layout.collect(
                self.frame.as_ref(),
                LayoutRect::new(placement.rect.x, placement.rect.y, w, h),
                placement.rect.intersect(clip),
                hits,
                boxes,
            );
            // The frame row spans the whole room: it never takes the pointer.
            let frame_id = self.frame_id;
            let mut index = start;
            while let Some(hit) = hits.get_mut(index) {
                if hit.id == frame_id {
                    hits.remove(index);
                } else {
                    hit.z_layer = hit.z_layer.saturating_add(POPUP_Z);
                    index += 1;
                }
            }
            boxes.remove(&frame_id);
        }
        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            if let Some(response) = self.trigger_event(event, rect) {
                return response;
            }
            self.anchor.handle_event(event, rect)
        }
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            rect: LayoutRect,
        ) -> EventResponse {
            if self.owns(target) {
                match event.kind {
                    DomEventKind::Focus => self.content_focused = true,
                    DomEventKind::Blur => self.content_focused = false,
                    _ => {}
                }
                if !self.controller.is_open() {
                    return crate::widget_kit::overlay_core::route_closed_content(
                        self.frame.as_mut(),
                        target,
                        event,
                        rect,
                    );
                }
                let response = self.frame.dispatch_event_to_target(target, event, rect);
                if response != EventResponse::Ignored {
                    self.layout.invalidate();
                }
                if response == EventResponse::Ignored
                    && crate::widget_kit::overlay_core::is_escape(event)
                {
                    self.controller.close();
                    return EventResponse::Consumed;
                }
                if self.trigger == PopoverTrigger::Hover
                    && matches!(event.kind, DomEventKind::PointerLeave)
                    && !self.inside_popup(event.client_x, event.client_y)
                    && !self
                        .anchor_rect
                        .get()
                        .contains_point(event.client_x, event.client_y)
                    && !self.content_focused
                {
                    self.controller.close();
                }
                return response;
            }
            if target == self.anchor.id() {
                if let Some(response) = self.trigger_event(event, rect) {
                    return response;
                }
                return self.anchor.dispatch_event_to_target(target, event, rect);
            }
            self.anchor.dispatch_event_to_target(target, event, rect)
        }
        fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
            let node = self.anchor.accessibility_node(rect)?;
            if self.flags.passive.get() {
                return Some(node);
            }
            let mut node = node
                .with_has_popup(AccessibleHasPopup::Dialog)
                .with_expanded(self.controller.is_open());
            if self.controller.is_open() {
                node = node.with_controls(vec![self.surface_id]);
            }
            Some(node)
        }
        fn collect_layout_diagnostics(
            &self,
            out: &mut Vec<(WidgetId, iron_engine_core::layout::engine::LayoutStabilization)>,
        ) {
            self.anchor.collect_layout_diagnostics(out);
            if self.controller.is_open() {
                out.push((self.frame_id, self.layout.status()));
            }
        }
    }
}

/// The trigger's accessible name, for the rebuild warning.
fn accessible_label(anchor: &dyn Widget) -> String {
    anchor
        .accessibility_node(LayoutRect::default())
        .and_then(|n| n.label)
        .unwrap_or_default()
}
