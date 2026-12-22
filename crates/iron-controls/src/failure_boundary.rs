//! `Md3FailureBoundary`: contains the failure of one panel.
//!
//! The boundary wraps a child and behaves as if it were the child while it is
//! healthy: the child stays in the tree (focus, accessibility, retained layout,
//! ticks, overlays, shortcuts and the rest keep working), and every call that
//! reaches it runs under [`iron_engine_runtime::guardian::guard`]. When the child panics:
//!
//! 1. the guardian runs every cleanup the child still held (components register
//!    leases with their own [`WidgetId`] as the owner, so `OwnerId(child.id().0)`
//!    is the owner the boundary guards);
//! 2. the child is dropped and a [`CloseNotice`] with [`CloseReason::Failure`]
//!    is announced, its source being the child's id (already gone from the
//!    tree);
//! 3. the boundary shows an error card ("This panel failed", the label and, if
//!    a reload factory exists, a Reload button).
//!
//! Nothing runs while idle: the failed card is an ordinary retained alert and
//! the boundary asks for frames only on the pass that swaps the child.
//!
//! Layout: the boundary is a transparent wrapper in the style of
//! `Md3Deferred` (in `iron-components`): an internal column container (the
//! boundary's own id) holds the child, so the child is laid out as the only
//! flex item of a column.
//!
//! The failure is visible through [`Md3FailureBoundary::failed`] once the pass
//! that detected it has finished (the next `tick`, `prepare_layout` or
//! `layout`).

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_core::core::accessibility::AccessibleNode;
use iron_engine_core::core::close::{announce_close, CloseNotice, ClosePropagation, CloseReason};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags};
use iron_engine_core::core::interaction::{KeyboardFocusScope, WidgetHitBox};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    EventResponse, FlexContainer, FocusRing, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::UiStrings;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_runtime::guardian::{guard, Failure, OwnerId};

use super::actions::{ButtonVariant, Md3Button};
use super::inline_alert::{Md3InlineAlert, Severity};

type Reload = Rc<dyn Fn() -> Box<dyn Widget>>;

/// State shared by the boundary, the guarded child and the Reload button.
struct Shared {
    label: RefCell<String>,
    /// The label's source when it is a signal or a computed value.
    label_bind: RefCell<Option<iron_engine_core::core::prop::Bind<String>>>,
    failure: RefCell<Option<Failure>>,
    reload: Cell<bool>,
    flags: DirtyFlags,
    wake: RefCell<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Shared {
    /// Makes the next frame run the boundary's pass: layout, paint and tick.
    fn poke(&self) {
        self.flags
            .mark(Dirty::LAYOUT.union(Dirty::PAINT).union(Dirty::TICK));
        let wake = self.wake.borrow().clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

/// The child under guard. Shares the child's id and layout node, so every
/// walker sees the child itself.
struct Guarded {
    id: WidgetId,
    owner: OwnerId,
    inner: Option<Box<dyn Widget>>,
    dead: Cell<bool>,
    shared: Rc<Shared>,
}

impl std::fmt::Debug for Guarded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Guarded")
            .field("id", &self.id)
            .field("dead", &self.dead.get())
            .finish_non_exhaustive()
    }
}

impl Guarded {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(inner: Box<dyn Widget>, shared: Rc<Shared>) -> Self {
        let id = inner.id();
        Self {
            id,
            owner: OwnerId(id.0),
            inner: Some(inner),
            dead: Cell::new(false),
            shared,
        }
    }

    fn fail(&self, failure: Failure) {
        self.dead.set(true);
        let mut slot = self.shared.failure.borrow_mut();
        if slot.is_none() {
            *slot = Some(failure);
        }
        drop(slot);
        self.shared.poke();
    }

    fn alive(&self) -> Option<&dyn Widget> {
        if self.dead.get() {
            None
        } else {
            self.inner.as_deref()
        }
    }

    fn run_ref<R>(&self, neutral: R, f: impl FnOnce(&dyn Widget) -> R) -> R {
        let Some(inner) = self.alive() else {
            return neutral;
        };
        let label = self.shared.label.borrow().clone();
        match guard(self.owner, &label, || f(inner)) {
            Ok(value) => value,
            Err(failure) => {
                self.fail(failure);
                neutral
            }
        }
    }

    fn run_mut<R>(&mut self, neutral: R, f: impl FnOnce(&mut dyn Widget) -> R) -> R {
        if self.dead.get() {
            return neutral;
        }
        let Some(inner) = self.inner.as_deref_mut() else {
            return neutral;
        };
        let label = self.shared.label.borrow().clone();
        match guard(self.owner, &label, || f(inner)) {
            Ok(value) => value,
            Err(failure) => {
                self.fail(failure);
                neutral
            }
        }
    }
}

impl Widget for Guarded {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        self.alive().and_then(|w| w.dirty_flags())
    }
    fn mark_dirty(&self, kinds: Dirty) {
        self.run_ref((), |w| w.mark_dirty(kinds));
    }
    fn retained_layout(&self) -> bool {
        self.run_ref(false, |w| w.retained_layout())
    }
    fn layout_clean(&self) -> bool {
        self.run_ref(false, |w| w.layout_clean())
    }
    fn paints_self(&self) -> bool {
        self.run_ref(true, |w| w.paints_self())
    }
    fn retains_paint(&self) -> bool {
        self.run_ref(true, |w| w.retains_paint())
    }
    fn paint_subtree_cacheable(&self) -> bool {
        self.run_ref(false, |w| w.paint_subtree_cacheable())
    }
    fn tick_idle(&self) -> bool {
        self.run_ref(false, |w| w.tick_idle())
    }
    fn requires_ordered_paint(&self) -> bool {
        self.run_ref(false, |w| w.requires_ordered_paint())
    }
    fn visit_semantic_children<'a>(
        &'a self,
        visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
        if let Some(inner) = self.alive() {
            inner.visit_semantic_children(visit);
        }
    }
    fn child_paint_offset(&self) -> (f32, f32) {
        self.run_ref((0.0, 0.0), |w| w.child_paint_offset())
    }
    fn paint_transform(&self, rect: LayoutRect) -> iron_engine_core::scene::Affine2 {
        self.run_ref(iron_engine_core::scene::Affine2::IDENTITY, |w| {
            w.paint_transform(rect)
        })
    }
    fn paint_projection(&self, rect: LayoutRect) -> Option<iron_engine_core::scene::Projective2> {
        self.run_ref(None, |w| w.paint_projection(rect))
    }
    fn paint_opacity(&self) -> f32 {
        self.run_ref(1.0, |w| w.paint_opacity())
    }
    // A plain accessor: not run under the failure guard (it cannot borrow
    // through it), like the box queries.
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.alive().and_then(|w| w.paint_effects())
    }
    #[allow(clippy::too_many_arguments)]
    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::PaintCommand>,
    ) {
        self.run_ref((), |w| {
            w.ordered_paint(rect, clip, theme, primitives, text, overlay, out)
        });
    }
    fn visit_children<'a>(&'a self, visit: &mut dyn FnMut(&'a dyn Widget)) {
        if let Some(inner) = self.alive() {
            inner.visit_children(visit);
        }
    }
    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        if self.dead.get() {
            return;
        }
        if let Some(inner) = self.inner.as_deref_mut() {
            inner.visit_children_mut(visit);
        }
    }
    fn on_descendant_closed(&mut self, notice: &CloseNotice) -> ClosePropagation {
        self.run_mut(ClosePropagation::Continue, |w| {
            w.on_descendant_closed(notice)
        })
    }
    fn is_close_boundary(&self) -> bool {
        self.run_ref(false, |w| w.is_close_boundary())
    }
    fn last_paint_transform(&self) -> Option<iron_engine_core::scene::Affine2> {
        self.run_ref(None, |w| w.last_paint_transform())
    }
    fn has_open_popup(&self) -> bool {
        self.run_ref(false, |w| w.has_open_popup())
    }
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        self.run_mut(false, |w| w.prepare_layout(boxes))
    }
    fn set_wakeup_notifier(&mut self, wakeup: Arc<dyn Fn() + Send + Sync>) {
        *self.shared.wake.borrow_mut() = Some(wakeup.clone());
        self.run_mut((), |w| w.set_wakeup_notifier(wakeup));
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let node = self.run_mut(None, |w| Some(w.laid_out(engine, ctx)));
        node.unwrap_or_else(|| engine.fallback_leaf_node())
    }
    // A theme scope wrapped here keeps its theme.
    fn scoped_theme(&self, inherited: &ThemeManager) -> Option<std::rc::Rc<ThemeManager>> {
        self.run_ref(None, |w| w.scoped_theme(inherited))
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.run_ref((), |w| w.render(rect, clip, theme, instances));
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        self.run_ref((), |w| w.render_text(rect, clip, theme, text_commands));
    }
    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        self.run_ref(None, |w| w.ime_caret_area(rect))
    }
    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        self.run_ref(None, |w| w.text_input_traits())
    }
    fn passes_unhandled_keys(&self) -> bool {
        self.run_ref(false, |w| w.passes_unhandled_keys())
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.run_mut(EventResponse::Ignored, |w| w.handle_event(event, rect))
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        match self.alive() {
            Some(inner) => inner.children(),
            None => &[],
        }
    }
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        match self.alive() {
            Some(inner) => inner.semantic_children(),
            None => Vec::new(),
        }
    }
    fn keyboard_focus_scope(&self) -> Option<KeyboardFocusScope> {
        self.run_ref(None, |w| w.keyboard_focus_scope())
    }
    fn dismiss_active_modal(&mut self) -> bool {
        self.run_mut(false, |w| w.dismiss_active_modal())
    }
    fn predictive_back(&mut self, progress: Option<f32>) -> bool {
        self.run_mut(false, |w| w.predictive_back(progress))
    }
    fn request_keyboard_reveal(&mut self, target: WidgetId) -> bool {
        self.run_mut(false, |w| w.request_keyboard_reveal(target))
    }
    fn collect_scroll_focus_candidates(
        &self,
        hits: &[WidgetHitBox],
        boxes: &LayoutBoxes,
        out: &mut Vec<WidgetId>,
    ) {
        self.run_ref((), |w| w.collect_scroll_focus_candidates(hits, boxes, out));
    }
    fn collect_layout_diagnostics(
        &self,
        out: &mut Vec<(
            WidgetId,
            iron_engine_core::layout::engine::LayoutStabilization,
        )>,
    ) {
        self.run_ref((), |w| w.collect_layout_diagnostics(out));
    }
    fn handle_global_shortcut(&mut self, event: &DomEvent, boxes: &LayoutBoxes) -> EventResponse {
        self.run_mut(EventResponse::Ignored, |w| {
            w.handle_global_shortcut(event, boxes)
        })
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        if self.dead.get() {
            return &mut [];
        }
        match self.inner.as_deref_mut() {
            Some(inner) => inner.children_mut(),
            None => &mut [],
        }
    }
    fn is_hit_testable(&self) -> bool {
        self.run_ref(false, |w| w.is_hit_testable())
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> FocusRing {
        self.run_ref(
            FocusRing::role(
                theme,
                rect,
                md3_design::tokens::CornerRole::ExtraSmall,
                md3_design::shape::CornerSides::All,
            ),
            |w| w.focus_ring(rect, theme),
        )
    }
    fn is_focusable(&self) -> bool {
        self.run_ref(false, |w| w.is_focusable())
    }
    fn wants_tab(&self) -> bool {
        self.run_ref(false, |w| w.wants_tab())
    }
    fn visit_focus_parts(&self, visit: &mut dyn FnMut(WidgetId)) {
        self.run_ref((), |w| w.visit_focus_parts(visit));
    }
    fn z_layer(&self) -> u32 {
        self.run_ref(0, |w| w.z_layer())
    }
    fn overlay_is_modal(&self) -> bool {
        self.run_ref(false, |w| w.overlay_is_modal())
    }
    fn modal_stamp(&self) -> u64 {
        self.run_ref(0, |w| w.modal_stamp())
    }
    fn top_modal_stamp(&self) -> u64 {
        self.run_ref(0, |w| w.top_modal_stamp())
    }
    fn overlay_uses_window_viewport(&self) -> bool {
        self.run_ref(false, |w| w.overlay_uses_window_viewport())
    }
    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.run_ref((), |w| w.render_overlay(rect, clip, theme, instances));
    }
    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        self.run_ref((), |w| {
            w.render_overlay_text(rect, clip, theme, text_commands)
        });
    }
    fn is_stacking_context(&self) -> bool {
        self.run_ref(false, |w| w.is_stacking_context())
    }
    fn render_raised(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.run_ref((), |w| w.render_raised(rect, clip, theme, instances));
    }
    fn render_raised_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        self.run_ref((), |w| {
            w.render_raised_text(rect, clip, theme, text_commands)
        });
    }
    fn on_child_event_handled(&mut self, rect: LayoutRect) {
        self.run_mut((), |w| w.on_child_event_handled(rect));
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        self.run_ref(None, |w| w.accessibility_node(rect))
    }
    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        self.run_ref(Vec::new(), |w| w.virtual_accessibility_nodes(rect))
    }
    fn accessible_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        self.run_ref(None, |w| w.accessible_node(rect))
    }
    fn update_layout_boxes(&mut self, box_map: &LayoutBoxes) {
        self.run_mut((), |w| w.update_layout_boxes(box_map));
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.run_ref(None, |w| w.active_capture_widget())
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.run_mut((), |w| w.set_reduced_motion(reduced));
    }
    fn tick(&mut self, dt: f32) -> bool {
        self.run_mut(false, |w| w.tick(dt))
    }
    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hit_boxes: &mut Vec<WidgetHitBox>,
        box_map: &mut LayoutBoxes,
    ) {
        self.run_ref((), |w| {
            w.collect_overlay_hit_boxes(rect, clip, hit_boxes, box_map)
        });
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        self.run_mut(EventResponse::Ignored, |w| {
            w.dispatch_event_to_target(target, event, rect)
        })
    }
}

/// Contains the failure of one child panel; see the module documentation.
pub struct Md3FailureBoundary {
    content: FlexContainer,
    shared: Rc<Shared>,
    reload: Option<Reload>,
    /// Id of the current (or last) child.
    child_id: WidgetId,
    failed: Option<Failure>,
    /// Strings the shown card was built with.
    card_strings: Option<&'static UiStrings>,
}

impl std::fmt::Debug for Md3FailureBoundary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3FailureBoundary")
            .field("child_id", &self.child_id)
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

impl Md3FailureBoundary {
    /// Wraps `child`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(child: impl Widget + 'static) -> Self {
        Self::boxed(Box::new(child))
    }

    /// Wraps an already boxed `child`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn boxed(child: Box<dyn Widget>) -> Self {
        let mut content = FlexContainer::col();
        let flags = content.dirty_flags().cloned().unwrap_or_default();
        let shared = Rc::new(Shared {
            label: RefCell::new(String::new()),
            label_bind: RefCell::new(None),
            failure: RefCell::new(None),
            reload: Cell::new(false),
            flags,
            wake: RefCell::new(None),
        });
        let child_id = child.id();
        content.add_child(Guarded::new(child, shared.clone()));
        Self {
            content,
            shared,
            reload: None,
            child_id,
            failed: None,
            card_strings: None,
        }
    }

    /// Name of the panel: shown in the failed card and used as the guardian
    /// label. A fixed text or a signal the boundary follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(self, label: impl Into<iron_engine_core::core::prop::Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        *self.shared.label.borrow_mut() = label;
        *self.shared.label_bind.borrow_mut() =
            bind.map(|b| b.marking(self.shared.flags.clone(), Dirty::TICK));
        self
    }

    /// Factory the Reload button uses to build a new child. Without it the
    /// failed card has no button.
    pub fn with_reload(mut self, factory: impl Fn() -> Box<dyn Widget> + 'static) -> Self {
        self.reload = Some(Rc::new(factory));
        self
    }

    /// The failure that replaced the child, if any (visible once the pass that
    /// detected it has finished).
    pub fn failed(&self) -> Option<&Failure> {
        self.failed.as_ref()
    }

    /// The healthy child; `None` while the failed card is shown.
    pub fn child(&self) -> Option<&dyn Widget> {
        let guarded = self
            .content
            .children
            .first()?
            .as_any()
            .downcast_ref::<Guarded>()?;
        guarded.alive()
    }

    /// Takes the pending failure out of the child, or builds the reloaded child.
    fn settle(&mut self) -> bool {
        let mut changed = false;
        let pending = self.shared.failure.borrow_mut().take();
        if let Some(failure) = pending {
            let old: Vec<Box<dyn Widget>> = std::mem::take(&mut self.content.children);
            let label = self.shared.label.borrow().clone();
            // Dropping may panic too: the guard contains it.
            let _ = guard(OwnerId(self.child_id.0), &label, move || drop(old));
            // From the boundary itself: the failed child is gone from the tree,
            // the boundary is where its ancestors can still find it.
            announce_close(
                CloseNotice::new(Widget::id(&*self), CloseReason::Failure).with_key(label.clone()),
            );
            self.failed = Some(failure);
            self.card_strings = None;
            changed = true;
            self.content.mark_dirty(Dirty::LAYOUT.union(Dirty::PAINT));
        }
        if self.shared.reload.replace(false) && self.failed.is_some() {
            self.reload_child();
            changed = true;
        }
        changed
    }

    fn reload_child(&mut self) {
        let Some(factory) = self.reload.clone() else {
            return;
        };
        let label = self.shared.label.borrow().clone();
        match guard(OwnerId(self.child_id.0), &label, || factory()) {
            Ok(child) => {
                self.child_id = child.id();
                self.content.children.clear();
                let shared = self.shared.clone();
                self.content.add_child(Guarded::new(child, shared));
                self.failed = None;
                self.card_strings = None;
                self.content.mark_dirty(Dirty::ALL);
            }
            Err(failure) => {
                // The factory failed: stay on the card with the new failure.
                self.failed = Some(failure);
                self.content.mark_dirty(Dirty::LAYOUT.union(Dirty::PAINT));
            }
        }
    }

    /// Builds the failed card when it is not shown yet (or the locale changed).
    fn ensure_card(&mut self, strings: &'static UiStrings) {
        let Some(failure) = &self.failed else {
            return;
        };
        if self
            .card_strings
            .is_some_and(|built| std::ptr::eq(built, strings))
        {
            return;
        }
        let label = self.shared.label.borrow().clone();
        let text = if label.is_empty() {
            failure.message.clone()
        } else {
            label
        };
        let mut alert =
            Md3InlineAlert::new(Severity::Error, text).with_title(strings.failure_title);
        if self.reload.is_some() {
            let shared = self.shared.clone();
            let button = Md3Button::new(strings.reload.to_string(), ButtonVariant::Text)
                .with_on_click(move || {
                    shared.reload.set(true);
                    shared.poke();
                });
            alert = alert.with_actions(vec![Box::new(button)]);
        }
        self.content.children.clear();
        self.content.add_child(alert);
        self.card_strings = Some(strings);
    }
}

impl Widget for Md3FailureBoundary {
    fn id(&self) -> WidgetId {
        self.content.id()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.content.cursor_at(point, rect)
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        self.content.dirty_flags()
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.settle();
        self.ensure_card(ctx.strings());
        self.content.laid_out(engine, ctx)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.content.render(rect, clip, theme, out);
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        self.content.children()
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.content.children_mut()
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        iron_engine_core::core::prop::Bind::wake(self.shared.label_bind.borrow().as_ref(), &wake);
        *self.shared.wake.borrow_mut() = Some(wake.clone());
        self.content.set_wakeup_notifier(wake);
    }

    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let changed = self.settle();
        self.content.prepare_layout(boxes) | changed
    }

    fn tick(&mut self, dt: f32) -> bool {
        let changed = self
            .shared
            .label_bind
            .borrow()
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take);
        if let Some(label) = changed {
            if *self.shared.label.borrow() != label {
                *self.shared.label.borrow_mut() = label;
                // The card shows the label; rebuild it with the new one.
                if self.failed.is_some() {
                    self.card_strings = None;
                    self.content.mark_dirty(Dirty::LAYOUT.union(Dirty::PAINT));
                }
            }
        }
        self.settle();
        self.content.tick(dt)
    }

    fn tick_idle(&self) -> bool {
        self.shared.failure.borrow().is_none()
            && !self.shared.reload.get()
            && !self
                .shared
                .label_bind
                .borrow()
                .as_ref()
                .is_some_and(iron_engine_core::core::prop::Bind::has_pending)
            && self.content.tick_idle()
    }

    fn retained_layout(&self) -> bool {
        self.content.retained_layout()
    }

    fn layout_clean(&self) -> bool {
        self.shared.failure.borrow().is_none() && self.content.layout_clean()
    }

    fn paints_self(&self) -> bool {
        self.content.paints_self()
    }

    fn retains_paint(&self) -> bool {
        self.content.retains_paint()
    }

    fn paint_subtree_cacheable(&self) -> bool {
        self.content.paint_subtree_cacheable()
    }

    fn is_hit_testable(&self) -> bool {
        self.content.is_hit_testable()
    }
}
