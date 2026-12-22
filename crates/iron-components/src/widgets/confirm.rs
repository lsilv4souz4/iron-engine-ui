//! # Anchored confirmation and dialog service
//!
//! - [`Md3ConfirmPopup`]: short confirmation attached to a trigger, built on
//!   [`Md3Popover`]: message, accept/reject buttons and severity (a destructive
//!   action uses the error colors). The result is emitted once per opening
//!   in `with_on_result` (`Dismissed` when it closes without a choice).
//! - [`DialogService`]: `confirm(ConfirmRequest) -> Reply<ConfirmResult>`
//!   callable from any thread. The request travels through the main conductor
//!   (`MainHandle::post`) to the window's [`Md3DialogHost`], which opens one
//!   [`Md3Modal`] per request. Dialogs stack (the newest on top,
//!   with focus held by F3's `FocusTrap`) and close in the reverse order of
//!   opening. Enter confirms (except on the reject button, which rejects), Escape
//!   closes with `Dismissed`; the message is announced (`announce`). Each
//!   `Reply` resolves exactly once.
//!
//! ```no_run
//! # use iron_components::widgets::{ConfirmRequest, ConfirmResult, DialogService};
//! # async fn excluir(service: DialogService) {
//! let reply = service.confirm(
//!     ConfirmRequest::new("Delete file?", "This action cannot be undone.")
//!         .with_accept_label("Delete")
//!         .destructive(),
//! );
//! if reply.await == Ok(ConfirmResult::Accepted) {
//!     // delete
//! }
//! # }
//! ```

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use iron_engine_core::core::accessibility::{announce, AccessibleLive, AccessibleNode};
use iron_engine_core::core::anchored::Anchored;
use iron_engine_core::core::conductor::{current_main_handle, MainContext, MainHandle, Reply};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::interaction::{request_focus_after_layout, WidgetHitBox};
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    find_widget, tick_child, EventResponse, FlexContainer, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::core::{
    graph::{Owner, Signal},
    reactive::WidgetWakeBinding,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::JustifyContent;
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_runtime::conductor::ReplySender;

use super::actions::{ButtonVariant, Md3Button};
use super::modal::{Md3Modal, ModalController};
use super::popover::{Md3Popover, PopoverController, PopoverTrigger};
use super::text::Md3Text;

/// Severity of the confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConfirmSeverity {
    #[default]
    /// Informational severity.
    Info,
    /// Announced urgently (`Assertive`).
    Warning,
    /// Accepting is destructive: button in the error colors, urgent announcement.
    Destructive,
}

impl ConfirmSeverity {
    fn live(self) -> AccessibleLive {
        match self {
            Self::Info => AccessibleLive::Polite,
            Self::Warning | Self::Destructive => AccessibleLive::Assertive,
        }
    }
}

/// Callback that receives the answer of a confirmation.
type ResultCallback = Rc<dyn Fn(ConfirmResult)>;

/// Answer to a confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmResult {
    /// Confirmed by the user.
    Accepted,
    /// Rejected by the user.
    Rejected,
    /// Closed without a choice (Escape, outside click, programmatically, or no
    /// host to show it).
    Dismissed,
}

/// What to confirm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmRequest {
    /// Dialog title.
    pub title: String,
    /// Message shown in the dialog.
    pub message: String,
    /// Label of the confirm button.
    pub accept_label: String,
    /// Label of the reject button.
    pub reject_label: String,
    /// Severity of the dialog.
    pub severity: ConfirmSeverity,
}

impl ConfirmRequest {
    /// Default labels "Confirmar" and "Cancelar", severity `Info`.
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            accept_label: UiStrings::of(Locale::default()).confirm.into(),
            reject_label: UiStrings::of(Locale::default()).cancel.into(),
            severity: ConfirmSeverity::Info,
        }
    }
    /// Sets the label of the confirm button.
    pub fn with_accept_label(mut self, label: impl Into<String>) -> Self {
        self.accept_label = label.into();
        self
    }
    /// Sets the label of the reject button.
    pub fn with_reject_label(mut self, label: impl Into<String>) -> Self {
        self.reject_label = label.into();
        self
    }
    /// Sets the severity of the dialog.
    pub fn with_severity(mut self, severity: ConfirmSeverity) -> Self {
        self.severity = severity;
        self
    }
    /// Shortcut for `with_severity(ConfirmSeverity::Destructive)`.
    pub fn destructive(self) -> Self {
        self.with_severity(ConfirmSeverity::Destructive)
    }
    fn announcement(&self) -> String {
        if self.title.is_empty() {
            self.message.clone()
        } else {
            format!("{}. {}", self.title, self.message)
        }
    }
}

// ------------------------------------------------------------------- body

/// Message and actions of a confirmation. Enter anywhere but on the reject
/// button accepts.
struct ConfirmBody {
    id: WidgetId,
    children: Vec<Box<dyn Widget>>,
    reject: WidgetId,
    choose: Rc<dyn Fn(ConfirmResult)>,
    accept: WidgetId,
    /// Labels of the request; `None` = default-locale text, swapped by the locale
    /// in layout.
    accept_custom: Option<String>,
    reject_custom: Option<String>,
    /// Table of the labels already applied (zero work while the locale does not change).
    labels_for: Option<&'static UiStrings>,
    /// Retained layout (the column is the only child).
    retained: RetainedContainer,
}

/// `None` when the label is exactly the default-locale text (`default_of`).
fn custom_label(label: &str, default_of: fn(&UiStrings) -> &'static str) -> Option<String> {
    if label == default_of(UiStrings::of(Locale::default())) {
        None
    } else {
        Some(label.to_owned())
    }
}

/// Swaps the label of button `id` in the tree (only writes if it changed, on the button).
fn set_button_label(children: &mut [Box<dyn Widget>], id: WidgetId, label: &str) -> bool {
    for child in children.iter_mut() {
        if child.id() == id {
            if let Some(button) = child.as_any_mut().downcast_mut::<Md3Button>() {
                button.set_label(label);
            }
            return true;
        }
        if set_button_label(child.children_mut(), id, label) {
            return true;
        }
    }
    false
}

impl std::fmt::Debug for ConfirmBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfirmBody")
            .field("id", &self.id)
            .field("reject", &self.reject)
            .finish()
    }
}

/// Builds the body; returns it with the accept button's id.
fn confirm_body(
    request: &ConfirmRequest,
    with_title: bool,
    choose: Rc<dyn Fn(ConfirmResult)>,
) -> (ConfirmBody, WidgetId) {
    let accept_choose = choose.clone();
    let reject_choose = choose.clone();
    let accept = Md3Button::new(request.accept_label.clone(), ButtonVariant::Filled)
        .with_destructive(request.severity == ConfirmSeverity::Destructive)
        .with_on_click(move || accept_choose(ConfirmResult::Accepted));
    let reject = Md3Button::new(request.reject_label.clone(), ButtonVariant::Text)
        .with_on_click(move || reject_choose(ConfirmResult::Rejected));
    let (accept_id, reject_id) = (accept.id, reject.id);
    let mut actions = FlexContainer::new(
        FlexDivStyle::row()
            .with_gap(8.0)
            .with_justify_content(JustifyContent::FlexEnd),
    );
    actions.add_child(reject);
    actions.add_child(accept);
    let mut column = FlexContainer::new(FlexDivStyle::col().with_gap(16.0));
    if with_title && !request.title.is_empty() {
        column.add_child(Md3Text::new(request.title.clone()).with_role(TypeRole::HeadlineSmall));
    }
    column.add_child(Md3Text::new(request.message.clone()).with_role(TypeRole::BodyMedium));
    column.add_child(actions);
    (
        ConfirmBody {
            id: WidgetId::next(),
            children: vec![Box::new(column)],
            reject: reject_id,
            choose,
            accept: accept_id,
            accept_custom: custom_label(&request.accept_label, |s| s.confirm),
            reject_custom: custom_label(&request.reject_label, |s| s.cancel),
            labels_for: None,
            retained: RetainedContainer::new(),
        },
        accept_id,
    )
}

impl Widget for ConfirmBody {
    iron_engine_core::retained_container!(retained, children);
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
        let strings = ctx.strings();
        if !self
            .labels_for
            .is_some_and(|last| std::ptr::eq(last, strings))
        {
            self.labels_for = Some(strings);
            let accept = self
                .accept_custom
                .clone()
                .unwrap_or_else(|| strings.confirm.to_owned());
            let reject = self
                .reject_custom
                .clone()
                .unwrap_or_else(|| strings.cancel.to_owned());
            set_button_label(&mut self.children, self.accept, &accept);
            set_button_label(&mut self.children, self.reject, &reject);
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
        let style = FlexDivStyle::col();
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let kids: Vec<iron_engine_core::layout::NodeId> = self
            .children
            .iter_mut()
            .map(|child| child.laid_out(engine, ctx))
            .collect();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &kids);
        self.retained.record(engine, start, node, ctx, &style, key)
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
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if KeyCode::from_event(event) == Some(KeyCode::Enter)
            && target != self.reject
            && (target == self.id || find_widget(self, target).is_some())
        {
            (self.choose)(ConfirmResult::Accepted);
            return EventResponse::Consumed;
        }
        if target == self.id {
            return self.handle_event(event, rect);
        }
        for child in &mut self.children {
            let response = child.dispatch_event_to_target(target, event, rect);
            if response != EventResponse::Ignored {
                return response;
            }
        }
        EventResponse::Ignored
    }
}

// ---------------------------------------------------------- confirm popup

/// Per-opening state of an [`Md3ConfirmPopup`].
#[derive(Default)]
struct PopupState {
    resolved: Cell<bool>,
    on_result: RefCell<Option<ResultCallback>>,
    controller: RefCell<PopoverController>,
}

impl PopupState {
    fn resolve(&self, result: ConfirmResult) {
        if self.resolved.replace(true) {
            return;
        }
        let callback = self.on_result.borrow().clone();
        if let Some(callback) = callback {
            callback(result);
        }
    }
}

/// Confirmation anchored to a trigger (see the module).
pub struct Md3ConfirmPopup<A> {
    popover: Md3Popover<A>,
    state: Rc<PopupState>,
    accept: WidgetId,
}

impl<A: std::fmt::Debug> std::fmt::Debug for Md3ConfirmPopup<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ConfirmPopup")
            .field("popover", &self.popover)
            .finish()
    }
}

impl<A: Widget> Md3ConfirmPopup<A> {
    /// Clicking the trigger opens it; focus enters the first button (reject).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(anchor: A, request: ConfirmRequest) -> Self {
        let state = Rc::new(PopupState::default());
        let chooser = state.clone();
        let choose: Rc<dyn Fn(ConfirmResult)> = Rc::new(move |result| {
            chooser.resolve(result);
            chooser.controller.borrow().close();
        });
        let (body, accept) = confirm_body(&request, true, choose);
        let (on_open, on_close) = (state.clone(), state.clone());
        let popover = Md3Popover::new(anchor, body)
            .with_label(if request.title.is_empty() {
                request.message.clone()
            } else {
                request.title.clone()
            })
            .with_max_width(320.0)
            .with_on_open(move || {
                on_open.resolved.set(false);
                announce(request.announcement(), request.severity.live());
            })
            .with_on_close(move || on_close.resolve(ConfirmResult::Dismissed));
        let controller = popover.controller().clone();
        *state.controller.borrow_mut() = controller;
        // Closed until opened: nothing to resolve yet.
        state.resolved.set(true);
        Self {
            popover,
            state,
            accept,
        }
    }

    /// Called once per opening with the choice (or `Dismissed`).
    pub fn with_on_result(self, callback: impl Fn(ConfirmResult) + 'static) -> Self {
        *self.state.on_result.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// Associates a popover controller with the dialog.
    pub fn with_controller(mut self, controller: PopoverController) -> Self {
        *self.state.controller.borrow_mut() = controller.clone();
        self.popover = self.popover.with_controller(controller);
        self
    }

    /// Sets the dialog's positioning rule.
    pub fn with_placement(mut self, rule: Anchored) -> Self {
        self.popover = self.popover.with_placement(rule);
        self
    }

    /// Sets the trigger that opens the dialog.
    pub fn with_trigger(mut self, trigger: PopoverTrigger) -> Self {
        self.popover = self.popover.with_trigger(trigger);
        self
    }

    /// Sets whether the dialog shows the arrow.
    pub fn with_arrow(mut self, arrow: bool) -> Self {
        self.popover = self.popover.with_arrow(arrow);
        self
    }

    /// Popover that hosts the dialog.
    pub fn popover(&self) -> &Md3Popover<A> {
        &self.popover
    }

    /// Id of the accept button.
    pub fn accept_id(&self) -> WidgetId {
        self.accept
    }
}

impl<A: Widget + 'static> Widget for Md3ConfirmPopup<A> {
    fn id(&self) -> WidgetId {
        self.popover.id()
    }
    // The popup is the popover's node (same id, layout node and
    // paint), so it answers for the retained contract with the popover's
    // marks. Its own state (resolved, callbacks) is never painted.
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        self.popover.dirty_flags()
    }
    fn retained_layout(&self) -> bool {
        self.popover.retained_layout()
    }
    fn layout_clean(&self) -> bool {
        self.popover.layout_clean()
    }
    fn tick_idle(&self) -> bool {
        self.popover.tick_idle()
    }
    fn paints_self(&self) -> bool {
        self.popover.paints_self()
    }
    fn retains_paint(&self) -> bool {
        self.popover.retains_paint()
    }
    fn paint_subtree_cacheable(&self) -> bool {
        self.popover.paint_subtree_cacheable()
    }
    fn renders_out_of_sight(&self) -> bool {
        self.popover.renders_out_of_sight()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.popover.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.popover.cursor_at(point, rect)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.popover.render(rect, clip, theme, out);
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        self.popover.render_text(rect, clip, theme, out);
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.popover.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.popover.children_mut()
    }
    fn child_paint_offset(&self) -> (f32, f32) {
        self.popover.child_paint_offset()
    }
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        self.popover.semantic_children()
    }
    fn visit_semantic_children<'a>(
        &'a self,
        visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
        self.popover.visit_semantic_children(visit);
    }
    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        self.popover.visit_children_mut(visit);
    }
    fn is_hit_testable(&self) -> bool {
        self.popover.is_hit_testable()
    }
    fn is_focusable(&self) -> bool {
        self.popover.is_focusable()
    }
    fn z_layer(&self) -> u32 {
        self.popover.z_layer()
    }
    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        self.popover.ime_caret_area(rect)
    }
    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        self.popover.text_input_traits()
    }
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        self.popover.prepare_layout(boxes)
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        self.popover.update_layout_boxes(boxes);
    }
    fn set_wakeup_notifier(&mut self, wakeup: Arc<dyn Fn() + Send + Sync>) {
        self.popover.set_wakeup_notifier(wakeup);
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.popover.laid_out(engine, ctx)
    }
    fn requires_ordered_paint(&self) -> bool {
        self.popover.requires_ordered_paint()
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
        self.popover
            .ordered_paint(rect, clip, theme, primitives, text, overlay, out);
    }
    fn has_open_popup(&self) -> bool {
        self.popover.has_open_popup()
    }
    fn overlay_uses_window_viewport(&self) -> bool {
        self.popover.overlay_uses_window_viewport()
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.popover.set_reduced_motion(reduced);
    }
    fn tick(&mut self, dt: f32) -> bool {
        iron_engine_core::core::widget::tick_child(&mut self.popover, dt)
    }
    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.popover.render_overlay(rect, clip, theme, out);
    }
    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        self.popover.render_overlay_text(rect, clip, theme, out);
    }
    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        boxes: &mut LayoutBoxes,
    ) {
        self.popover
            .collect_overlay_hit_boxes(rect, clip, hits, boxes);
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.popover.handle_event(event, rect)
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        self.popover.dispatch_event_to_target(target, event, rect)
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        self.popover.accessibility_node(rect)
    }
    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        self.popover.virtual_accessibility_nodes(rect)
    }
    fn collect_layout_diagnostics(
        &self,
        out: &mut Vec<(
            WidgetId,
            iron_engine_core::layout::engine::LayoutStabilization,
        )>,
    ) {
        self.popover.collect_layout_diagnostics(out);
    }
}

// --------------------------------------------------------- dialog service

/// A request waiting for the host (UI thread).
struct Pending {
    request: ConfirmRequest,
    reply: ReplySender<ConfirmResult>,
}

struct HostSlot {
    queue: Weak<RefCell<VecDeque<Pending>>>,
    revision: Signal<u64>,
    /// The host's marks: a delivered request asks for its `tick`,
    /// even under a container that remembers an idle subtree.
    flags: iron_engine_core::core::dirty::DirtyFlags,
}

iron_thread_store::thread_store! {
    static HOSTS: RefCell<HashMap<u64, HostSlot>> = RefCell::new(HashMap::new());
}
static NEXT_SERVICE: AtomicU64 = AtomicU64::new(1);

/// UI thread: hands the request to the host registered for `key`.
fn deliver(key: u64, request: ConfirmRequest, reply: ReplySender<ConfirmResult>) {
    let slot = HOSTS.with(|hosts| {
        hosts
            .borrow()
            .get(&key)
            .and_then(|slot| Some((slot.queue.upgrade()?, slot.revision, slot.flags.clone())))
    });
    match slot {
        Some((queue, revision, flags)) => {
            queue.borrow_mut().push_back(Pending { request, reply });
            flags.mark(Dirty::TICK);
            revision.set(revision.get().wrapping_add(1));
        }
        // No window shows dialogs: the answer is "closed without a choice".
        None => reply.send(ConfirmResult::Dismissed),
    }
}

/// Dialog service (`Clone + Send + Sync`): requests confirmations from the window's
/// [`Md3DialogHost`] through the main conductor.
#[derive(Debug, Clone)]
pub struct DialogService {
    handle: MainHandle,
    key: u64,
}

impl DialogService {
    /// Creates the dialog service over the main handle.
    pub fn new(handle: MainHandle) -> Self {
        Self {
            handle,
            key: NEXT_SERVICE.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// Service over the host of the current thread (`None` outside a host).
    pub fn current() -> Option<Self> {
        current_main_handle().map(Self::new)
    }

    /// Opens a confirmation dialog and returns the answer (blocking with
    /// `recv_timeout` on a worker thread, or `.await`). The request is
    /// posted to the conductor and opened on the next `drain`. It resolves
    /// exactly once: with the user's choice, `Dismissed` without a
    /// choice (or without a host), or `ReplyError::Dropped` if the conductor
    /// rejects the request (mailbox full or stopped).
    pub fn confirm(&self, request: ConfirmRequest) -> Reply<ConfirmResult> {
        let (tx, rx) = Reply::channel();
        let key = self.key;
        let _ = self.handle.post(move |ctx: &mut dyn MainContext| {
            deliver(key, request, tx);
            ctx.request_redraw();
        });
        rx
    }
}

/// One open dialog of the stack.
struct Entry {
    controller: ModalController,
    reply: Option<ReplySender<ConfirmResult>>,
    outcome: Rc<Cell<Option<ConfirmResult>>>,
    /// Accept button: gets the focus back when the dialog above it closes.
    accept: WidgetId,
}

/// Host of the dialogs of a [`DialogService`]: wraps the window's page and
/// stacks one [`Md3Modal`] per request (see the module).
pub struct Md3DialogHost {
    id: WidgetId,
    root: Box<dyn Widget>,
    stack: Vec<Entry>,
    queue: Rc<RefCell<VecDeque<Pending>>>,
    revision: Signal<u64>,
    wake_binding: WidgetWakeBinding,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    reduced: Option<bool>,
    key: u64,
    size: (f32, f32),
    /// Owns the revision signal: freed with the host.
    _owner: Owner,
    /// Retained layout; `root` is the only child and is replaced by each dialog.
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3DialogHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DialogHost")
            .field("id", &self.id)
            .field("open", &self.stack.len())
            .finish()
    }
}

impl Md3DialogHost {
    /// `base` is the page; the requests from `service` open on top of it.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(base: impl Widget + 'static, service: &DialogService) -> Self {
        let queue = Rc::new(RefCell::new(VecDeque::new()));
        let owner = Owner::new();
        let revision = Signal::new_in(&owner, 0_u64);
        let retained = RetainedContainer::new();
        HOSTS.with(|hosts| {
            hosts.borrow_mut().insert(
                service.key,
                HostSlot {
                    queue: Rc::downgrade(&queue),
                    revision,
                    flags: retained.flags().clone(),
                },
            );
        });
        Self {
            id: WidgetId::next(),
            root: Box::new(base),
            stack: Vec::new(),
            queue,
            revision,
            wake_binding: WidgetWakeBinding::default(),
            wake: None,
            reduced: None,
            key: service.key,
            size: (420.0, 240.0),
            _owner: owner,
            retained,
        }
    }

    with_id_builder!();

    /// Size of each dialog in dp (default 420 × 240).
    pub fn with_dialog_size(mut self, width: f32, height: f32) -> Self {
        if width.is_finite() && height.is_finite() {
            self.size = (width.max(160.0), height.max(120.0));
            self.retained.mark(Dirty::PAINT);
        }
        self
    }

    /// Open dialogs (closed ones that are still leaving do not count).
    pub fn open_count(&self) -> usize {
        self.stack
            .iter()
            .filter(|entry| entry.controller.is_open())
            .count()
    }

    /// Dialogs in the stack, including those still leaving through the animation.
    pub fn stack_len(&self) -> usize {
        self.stack.len()
    }

    /// Delivered requests not yet opened (they open on the next `tick`).
    pub fn pending(&self) -> usize {
        self.queue.borrow().len()
    }

    /// Closes the top dialog without a choice (`Dismissed`).
    pub fn dismiss_top(&mut self) -> bool {
        let Some(entry) = self.stack.iter().rev().find(|e| e.controller.is_open()) else {
            return false;
        };
        entry.controller.close();
        self.resolve_closed();
        true
    }

    fn open_pending(&mut self) -> bool {
        let mut opened = false;
        loop {
            let Some(pending) = self.queue.borrow_mut().pop_front() else {
                break;
            };
            self.push(pending);
            opened = true;
        }
        opened
    }

    fn push(&mut self, pending: Pending) {
        let Pending { request, reply } = pending;
        let controller = ModalController::new();
        controller.open();
        let outcome = Rc::new(Cell::new(None));
        let (chosen, closer) = (outcome.clone(), controller.clone());
        let choose: Rc<dyn Fn(ConfirmResult)> = Rc::new(move |result| {
            if chosen.get().is_none() && closer.is_open() {
                chosen.set(Some(result));
                closer.close();
            }
        });
        let (body, accept) = confirm_body(&request, true, choose);
        let base = std::mem::replace(
            &mut self.root,
            Box::new(FlexContainer::new(FlexDivStyle::col())),
        );
        let mut modal = Md3Modal::with_base_box(base, body, controller.clone())
            .with_title(if request.title.is_empty() {
                request.message.clone()
            } else {
                request.title.clone()
            })
            .with_size(self.size.0, self.size.1);
        // With a title, the message is the dialog's supporting text
        // (without one, the message is already the name).
        if !request.title.is_empty() {
            modal = modal.with_description(request.message.clone());
        }
        if let Some(wake) = &self.wake {
            modal.set_wakeup_notifier(wake.clone());
        }
        if let Some(reduced) = self.reduced {
            modal.set_reduced_motion(reduced);
        }
        self.root = Box::new(modal);
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        self.stack.push(Entry {
            controller,
            reply: Some(reply),
            outcome,
            accept,
        });
        announce(request.announcement(), request.severity.live());
        request_focus_after_layout(accept);
    }

    /// Sends the answer of every dialog that closed (once).
    fn resolve_closed(&mut self) {
        for entry in &mut self.stack {
            if entry.controller.is_open() {
                continue;
            }
            if let Some(reply) = entry.reply.take() {
                reply.send(entry.outcome.get().unwrap_or(ConfirmResult::Dismissed));
            }
        }
    }

    /// Unwraps the top dialogs that closed and finished leaving.
    fn pop_finished(&mut self) -> bool {
        let mut popped = false;
        while let Some(entry) = self.stack.last() {
            if entry.controller.is_open() || entry.reply.is_some() {
                break;
            }
            let Some(modal) = self.root.downcast_mut::<Md3Modal>() else {
                break;
            };
            if modal.is_visible() {
                break;
            }
            let base = modal.take_base();
            self.root = base;
            self.stack.pop();
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
            popped = true;
        }
        if popped {
            // The dialog now on top takes the focus back (its own trap only
            // remembers what was focused before *it* opened).
            if let Some(entry) = self.stack.last() {
                if entry.controller.is_open() {
                    request_focus_after_layout(entry.accept);
                }
            }
        }
        popped
    }
}

impl Drop for Md3DialogHost {
    fn drop(&mut self) {
        let key = self.key;
        let queue = Rc::downgrade(&self.queue);
        let _ = HOSTS.try_with(|hosts| {
            if let Ok(mut hosts) = hosts.try_borrow_mut() {
                if hosts
                    .get(&key)
                    .is_some_and(|slot| slot.queue.ptr_eq(&queue))
                {
                    hosts.remove(&key);
                }
            }
        });
        // Requests never shown resolve as dismissed.
        for pending in self.queue.borrow_mut().drain(..) {
            pending.reply.send(ConfirmResult::Dismissed);
        }
        for entry in &mut self.stack {
            if let Some(reply) = entry.reply.take() {
                reply.send(ConfirmResult::Dismissed);
            }
        }
    }
}

impl Widget for Md3DialogHost {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(std::slice::from_ref(&self.root))
    }
    /// Idle with nothing queued, every dialog of the stack still open
    /// (a closed one waits for `tick` to send its answer and unwrap it) and
    /// the tree idle. A delivered request and a closing dialog mark the host
    /// (`deliver`) or its modal (the modal's controller watch).
    fn tick_idle(&self) -> bool {
        self.queue.borrow().is_empty()
            && self.stack.iter().all(|entry| entry.controller.is_open())
            && self.retained.idle(std::slice::from_ref(&self.root))
    }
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
        if let Some(reduced) = engine.reduced_motion {
            self.reduced = Some(reduced);
        }
        let style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0));
        let key = RetainedContainer::children_key(std::slice::from_ref(&self.root));
        if self.retained.clean(std::slice::from_ref(&self.root)) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let child = self.root.laid_out(engine, ctx);
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &[child]);
        self.retained.record(engine, start, node, ctx, &style, key)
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
        std::slice::from_ref(&self.root)
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        std::slice::from_mut(&mut self.root)
    }
    fn set_wakeup_notifier(&mut self, wakeup: Arc<dyn Fn() + Send + Sync>) {
        self.wake_binding.bind(&self.revision, wakeup.clone());
        self.wake = Some(wakeup.clone());
        self.root.set_wakeup_notifier(wakeup);
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.reduced = Some(reduced);
        self.root.set_reduced_motion(reduced);
    }
    fn dismiss_active_modal(&mut self) -> bool {
        let dismissed = self.root.dismiss_active_modal();
        self.retained.mark(Dirty::PAINT);
        self.resolve_closed();
        dismissed
    }
    fn predictive_back(&mut self, progress: Option<f32>) -> bool {
        self.root.predictive_back(progress)
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        let response = if target == self.id {
            self.handle_event(event, rect)
        } else {
            self.root.dispatch_event_to_target(target, event, rect)
        };
        self.resolve_closed();
        response
    }
    fn tick(&mut self, dt: f32) -> bool {
        let opened = self.open_pending();
        let active = tick_child(self.root.as_mut(), dt);
        self.resolve_closed();
        let popped = self.pop_finished();
        opened | active | popped
    }
}
