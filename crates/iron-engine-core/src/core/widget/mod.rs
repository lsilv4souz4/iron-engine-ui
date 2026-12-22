//! # Clean architecture of reactive components and widgets
//!
//! Defines the `Widget` trait, the lifecycle (layout, render, handle_event),
//! DOM event dispatch and reusable structural Flexbox containers.

use crate::layout::engine::LayoutBoxes;
use crate::layout::{NodeId, Point};

use crate::core::dirty::{Dirty, DirtyFlags};
use crate::core::interaction::WidgetHitBox;
use crate::core::theme::ThemeManager;
use crate::css::flexbox::FlexDivStyle;
use crate::css::values::CssContext;
use crate::js::events::DomEvent;
use crate::layout::engine::{LayoutEngine, LayoutRect};
use crate::scene::instance::GpuPrimitiveInstance;

pub(crate) mod child_slots;
mod container;
mod delegate;
pub(crate) mod moved_boxes;
#[cfg(feature = "inspector")]
pub mod paint_check;
mod subtree_boxes;
mod text;
mod theme_scope;
#[cfg(feature = "inspector")]
pub mod timing;
mod tree;
pub use container::FlexContainer;
pub use delegate::AsWidget;
pub use moved_boxes::{place_child, prepare_child};
pub use subtree_boxes::SubtreeBoxes;
pub use text::{DrawText, IntoText, TextDrawCommand, TextEffects};
pub(crate) use theme_scope::begin_layout_frame;
pub use theme_scope::{scoped_theme_of, ThemeScope};
use tree::any_semantic_child;
pub use tree::RaisedStack;
pub use tree::{
    begin_layout_run, dispatch_event_to_tree, find_focus_ring_of, find_focus_ring_scoped,
    find_mounted_widget, find_widget, floating_overlay_painted, layout_run, layout_widget_tree,
    layout_widget_tree_in, paint_culling, place_hit_boxes, render_widget_tree, set_paint_culling,
    subtree_owns, take_widget, take_widget_if, tick_child, walk_semantic, RenderOutput,
};
pub(crate) use tree::{
    child_clip, layout_root, render_widget_recursive, transform_geometry, PaintLink, RaisedScope,
};

pub use iron_semantics::id::{keep_widget_origins, keyed, widget_origins_kept, WidgetId};

iron_thread_store::thread_store! {
    static OBSCURED_FROM: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` while everything below window line `y` is covered by something
/// painted on top (a standard bottom sheet partly open). Scroll views that
/// reveal a control for the keyboard inside `f` stop it above `y`, so focus
/// never lands behind the cover. Nested calls keep the highest line.
pub fn with_obscured_from<R>(y: f32, f: impl FnOnce() -> R) -> R {
    let before = OBSCURED_FROM.with(|o| o.get());
    let line = before.map_or(y, |b| b.min(y));
    OBSCURED_FROM.with(|o| o.set(Some(line)));
    let out = f();
    OBSCURED_FROM.with(|o| o.set(before));
    out
}

/// The window line below which content is covered, inside
/// [`with_obscured_from`]; `None` elsewhere.
pub fn obscured_from() -> Option<f32> {
    OBSCURED_FROM.with(|o| o.get())
}

/// Response returned by a widget after processing an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventResponse {
    /// The event was handled and ends propagation (stop propagation).
    Consumed,
    /// The event was handled but lets other elements react.
    Handled,
    /// The event was ignored by the element.
    Ignored,
}

impl EventResponse {
    /// Combines responses from one native event and its synthesized events.
    /// A handled state change must survive an ignored pointer/focus event.
    pub fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Consumed, _) | (_, Self::Consumed) => Self::Consumed,
            (Self::Handled, _) | (_, Self::Handled) => Self::Handled,
            _ => Self::Ignored,
        }
    }
}

/// Generic widget introspection. Implemented automatically
/// for every `Widget + 'static`; lets upper layers (components,
/// hosts) locate concrete types without the base trait knowing about them.
pub trait WidgetAny {
    /// The widget itself as [`Any`](std::any::Any), for downcasting.
    fn as_any(&self) -> &dyn std::any::Any;
    /// Mutable version of [`WidgetAny::as_any`].
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
    /// Name of the concrete type (`std::any::type_name`), for telemetry and
    /// diagnostics. Only computed when requested; does not allocate.
    fn widget_type_name(&self) -> &'static str;
}

impl<T: Widget + 'static> WidgetAny for T {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn widget_type_name(&self) -> &'static str {
        std::any::type_name::<T>()
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        // Mutable type-erased access is how code changes a mounted widget
        // behind the framework's back, so it counts as a change of everything.
        self.mark_dirty(Dirty::ALL);
        self
    }
}

impl<'w> dyn Widget + 'w {
    /// Downcast to the concrete type `T`, if this widget is a `T`.
    /// Wrappers (such as `StateObserver<T>`) are not traversed; use
    /// [`Widget::visit_children`] to walk the tree.
    pub fn downcast_ref<T: Widget + 'static>(&self) -> Option<&T> {
        self.as_any().downcast_ref::<T>()
    }
    /// Mutable version of `downcast_ref`.
    pub fn downcast_mut<T: Widget + 'static>(&mut self) -> Option<&mut T> {
        if self.is::<T>() {
            self.as_any_mut().downcast_mut::<T>()
        } else {
            None
        }
    }
    /// `true` if this widget is exactly a `T`.
    pub fn is<T: Widget + 'static>(&self) -> bool {
        self.as_any().is::<T>()
    }
}

/// Central trait for all reusable components of iron_engine_ui.
pub trait Widget: std::fmt::Debug + WidgetAny {
    /// The widget's dirty marks, if it takes part in retained layout
    /// (see [`crate::core::dirty`]). `None` (default): the widget is redone on every
    /// pass, as before.
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        None
    }
    /// Marks this widget as changed. Cheap; does nothing for whatever does not
    /// have [`Widget::dirty_flags`].
    fn mark_dirty(&self, kinds: Dirty) {
        if let Some(flags) = self.dirty_flags() {
            flags.mark(kinds);
        }
    }
    /// Retained layout contract. `true` promises that the result of
    /// `layout` depends only on this widget's state, and that **every** change to that
    /// state after mounting goes through [`Widget::mark_dirty`] (or through a
    /// `Bind`/subscription that marks). Only then can a container skip the widget
    /// when it is clean. Default `false`.
    fn retained_layout(&self) -> bool {
        false
    }
    /// This widget and all its descendants can be skipped by layout:
    /// no [`Dirty::LAYOUT`] mark and all of them honor [`Widget::retained_layout`].
    /// Whatever implements `retained_layout` in a container must consult the children.
    fn layout_clean(&self) -> bool {
        false
    }
    /// This widget emits its own instances or text in `render`/
    /// `render_text`. A container that only arranges children returns `false`, and the
    /// scheduler does not mark it for repaint on every `tick`. Default `true`.
    fn paints_self(&self) -> bool {
        true
    }
    /// A widget with [`Widget::dirty_flags`] may have the previous
    /// frame's paint copied when it is not marked with [`Dirty::PAINT`] or
    /// [`Dirty::TEXT`]. Whatever uses the marks only for the `tick` scheduler
    /// (it has public fields that change the appearance without marking) returns `false`
    /// and is painted again every frame. Default `true`.
    fn retains_paint(&self) -> bool {
        true
    }
    /// `render` and `render_text` are called even when the widget's
    /// box is wholly outside its clip, where they draw nothing that shows.
    /// For a widget whose `render` does more than draw: it records whether it
    /// is on screen (`PaintVisibility::note`), draws far from its own box, or
    /// learns what its layout needs from the rect it is given (a height that
    /// depends on a width only known in `render`: never drawn, it keeps the
    /// wrong size and grows when a scroll brings it into view).
    /// Default `false`: a widget out of sight is not asked to draw.
    fn renders_out_of_sight(&self) -> bool {
        false
    }
    /// This container only arranges its children: it paints all of them on every
    /// pass (without clipping any), [`Widget::child_paint_offset`] is always
    /// zero and it draws no overlay layer. With this, when nothing in the
    /// subtree was marked, the previous frame's paint is copied whole
    /// without walking the children. Leaves (without children) do not need this.
    /// Default `false`.
    fn paint_subtree_cacheable(&self) -> bool {
        false
    }
    /// The `tick` of this widget and of all its descendants would have no effect:
    /// nobody was marked since the last `tick` that returned `false`. The
    /// scheduler ([`tick_child`]) skips the idle widget. `true` is only allowed for
    /// whatever has [`Widget::dirty_flags`] and marks **every** change that could
    /// start an animation or apply a reactive value. Default `false`.
    fn tick_idle(&self) -> bool {
        false
    }
    /// Where on the window this widget and everything below it are makes no
    /// difference to them. `true` promises, for all of them, that
    /// [`update_layout_boxes`](Self::update_layout_boxes) does nothing but
    /// pass the boxes down, that [`prepare_layout`](Self::prepare_layout)
    /// reads only sizes and distances between boxes, and that
    /// [`child_paint_offset`](Self::child_paint_offset) never changes. When a
    /// scroll only moves such a subtree, its boxes are moved and neither
    /// method is called ([`place_child`], [`prepare_child`]). A leaf that
    /// overrides none of the three may answer `true`; a container must ask
    /// its children. Default `false`: the widget gets its boxes on every
    /// layout.
    fn ignores_position(&self) -> bool {
        false
    }
    /// The marks of a widget that scrolls its children and tells through
    /// [`ScrollMarks::content_laid_out`](crate::core::dirty::ScrollMarks::content_laid_out)
    /// when they were laid out again. With it, a frame that only scrolled
    /// moves the boxes of the content instead of collecting them. Default
    /// `None`.
    fn scroll_marks(&self) -> Option<&crate::core::dirty::ScrollMarks> {
        None
    }
    /// Queried after dynamic children/layout settle. Custom ordered effects opt
    /// in here; ordinary trees retain the flat native fast path.
    fn requires_ordered_paint(&self) -> bool {
        self.paint_effects().is_some()
            || any_semantic_child(self, &mut |child| child.requires_ordered_paint())
    }
    /// Visit the semantic children in order, stopping on `Break`, without the
    /// `Vec` that `semantic_children` allocates. The default forwards
    /// `semantic_children`, so widgets that override only that stay correct;
    /// a widget whose semantic children are exactly `children()` may override
    /// this to iterate them directly.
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
    /// Paint-only offset added to the children's origin (scrolling). The
    /// layout does not change: touching it does not redo any node. It applies to the
    /// geometry, the paint, the hit boxes and the event dispatch of the descendants.
    fn child_paint_offset(&self) -> (f32, f32) {
        (0.0, 0.0)
    }
    /// Whether this widget clips its children (paint and hit-test) to
    /// its own rectangle. Default `true`. A widget that moves its children
    /// outside its box with [`Widget::child_paint_offset`] (a sticky header
    /// wrapper) returns `false`, and they keep the clip of its parent (CSS
    /// `overflow: visible`).
    fn clips_children(&self) -> bool {
        true
    }
    /// Paint-only affine transform about this widget's layout origin. Layout
    /// allocation remains stable; descendants and their overlays share the scope.
    fn paint_transform(&self, _rect: LayoutRect) -> crate::scene::Affine2 {
        crate::scene::Affine2::IDENTITY
    }
    /// Perspective this widget and its subtree are seen in, in the space of
    /// `rect` (see [`Tilt::projection`](crate::scene::Tilt::projection)),
    /// before [`Widget::paint_transform`]. `None` (default): none. The
    /// subtree is drawn flat and turned as one picture; pointer positions go
    /// through the inverse, and the widget that asks for it does the same to
    /// the events it hands down, as with `paint_transform`. It needs ordered
    /// paint ([`Widget::requires_ordered_paint`]).
    fn paint_projection(&self, _rect: LayoutRect) -> Option<crate::scene::Projective2> {
        None
    }
    /// Group opacity, applied after composing overlapping children/materials.
    fn paint_opacity(&self) -> f32 {
        1.0
    }
    /// Filters, blend mode, mask and opacity applied to this widget
    /// **and its subtree** as one isolated group (see
    /// [`crate::scene::BoxStyle`]). `None` (default): no group. A widget that
    /// returns `Some` is painted through the ordered executor (the default
    /// [`Widget::requires_ordered_paint`] already says so); the paint walk
    /// wraps its base paint, children included, in a
    /// [`crate::scene::PaintCommand::Effects`]. Overlays (menus, popups) are
    /// not part of the group. Transparent wrappers forward it.
    fn paint_effects(&self) -> Option<&std::sync::Arc<crate::scene::GroupEffects>> {
        None
    }
    /// Optional ordered replacement for a widget's own flattened paint. Embedded
    /// viewports override this to retain the order of their independent subtree.
    #[allow(clippy::too_many_arguments)]
    fn ordered_paint(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<crate::scene::PaintCommand>,
    ) {
        let _ = overlay;
        crate::scene::paint::append_paint(out, primitives, text);
    }
    /// Visits the live (semantic) children, in paint order. Generic walkers
    /// (component layers, hosts) use it to find specific widgets without this trait
    /// knowing about them. Defaults to [`Widget::visit_semantic_children`]
    /// (no allocation for containers); transparent wrappers that share their
    /// inner widget's id yield the inner widget itself.
    fn visit_children<'a>(&'a self, visit: &mut dyn FnMut(&'a dyn Widget)) {
        self.visit_semantic_children(&mut |child| {
            visit(child);
            std::ops::ControlFlow::Continue(())
        });
    }
    /// Visits every owned child mutably, including hidden or detached ones
    /// (modal content, MDI windows). Defaults to [`Widget::children_mut`].
    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        for child in self.children_mut() {
            visit(child.as_mut());
        }
    }
    /// A descendant closed (see [`crate::core::close`]). Called nearest
    /// ancestor first; return [`ClosePropagation::Stop`] to keep the notice
    /// from climbing further.
    ///
    /// [`ClosePropagation::Stop`]: crate::core::close::ClosePropagation::Stop
    fn on_descendant_closed(
        &mut self,
        _notice: &crate::core::close::CloseNotice,
    ) -> crate::core::close::ClosePropagation {
        crate::core::close::ClosePropagation::Continue
    }
    /// `true` for the widget where close notices stop climbing: the main
    /// dock. Default `false`.
    fn is_close_boundary(&self) -> bool {
        false
    }
    /// Paint-only transform applied at the last paint (see
    /// [`Widget::paint_transform`]), for spatial queries made outside the
    /// frame such as cross-window drop targets. `None` means identity.
    fn last_paint_transform(&self) -> Option<crate::scene::Affine2> {
        None
    }
    /// A menu, list or popup owned by this widget or by a descendant is open
    /// without being reported through [`Widget::keyboard_focus_scope`]. Hosts
    /// suspend external drag-and-drop gestures and hide native child pages
    /// while the root reports it.
    ///
    /// The default asks the semantic children, so every container
    /// passes it down ([`child_has_open_popup`]); a widget that owns a popup
    /// answers for it, and one that also has children ORs in the default.
    /// It walks the tree until it finds one: the hosts ask it per event or
    /// per painted frame with native pages, never at rest, as they already
    /// ask [`Widget::keyboard_focus_scope`], which walks the same way.
    fn has_open_popup(&self) -> bool {
        child_has_open_popup(self)
    }
    /// Resolve geometry-dependent configuration before paint. Return true only
    /// when another layout solve is needed. Never advance time or perform I/O.
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let mut changed = false;
        for child in self.children_mut() {
            changed |= prepare_child(child.as_mut(), boxes);
        }
        changed
    }
    /// Host wakeup for asynchronous library services. Dynamic children receive
    /// the notifier before each host tick; worker closures must not capture UI state.
    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        for child in self.children_mut() {
            child.set_wakeup_notifier(wakeup.clone());
        }
    }
    /// Returns the unique identifier of the component.
    fn id(&self) -> WidgetId;

    /// Builds and registers the Flexbox tree in the layout engine.
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId;

    /// [`layout`](Self::layout), as a parent calls it on a child: the same
    /// result, and with the `inspector` feature the time it takes is
    /// recorded for this component while a recording is on (see
    /// [`timing`]). Not meant to be overridden.
    fn laid_out(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        #[cfg(feature = "inspector")]
        {
            if timing::recording() {
                let who = (self.id(), self.widget_type_name());
                return timing::scope(timing::Phase::Layout, || who, || self.layout(engine, ctx));
            }
        }
        self.layout(engine, ctx)
    }

    /// Emits GPU SDF primitives (`GpuPrimitiveInstance`) for accelerated rendering.
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    );

    /// The theme this widget and its whole subtree paint with, given
    /// the `inherited` one. `None` (default): the inherited theme.
    ///
    /// [`ThemeScope`] answers its derived theme; the paint walk then hands
    /// it to `render`, `render_text`, `render_overlay*` and `ordered_paint`
    /// of the widget and every descendant, so menus and popovers opened from
    /// inside use it too. Implementations must be cheap and must not
    /// allocate at rest (cache the derived theme). Transparent wrappers that
    /// report another widget's children forward it.
    fn scoped_theme(&self, inherited: &ThemeManager) -> Option<std::rc::Rc<ThemeManager>> {
        let _ = inherited;
        None
    }

    /// Emits typographic text draw commands associated with the component, with clipping.
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        let _ = (rect, clip, theme, text_commands);
    }

    /// Caret rectangle in window logical coordinates while this widget edits
    /// text, given its layout `rect`. The host enables the input method only
    /// for such widgets and places the candidate window next to the caret
    ///. `None`: this widget does not take text input.
    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        let _ = rect;
        None
    }

    /// What this widget expects of the text typed into it while it edits
    /// text: which on-screen keyboard fits, what the system may fill in, what
    /// the Enter key does and whether the content is secret (see
    /// [`TextInputTraits`](crate::core::text_input::TextInputTraits)). The
    /// host reads it with [`ime_caret_area`](Self::ime_caret_area), for the
    /// focused widget only, and hands it to the platform. `None` (the
    /// default) reports nothing: the host assumes plain text, secret when the
    /// accessible node says the field is a password. Must be cheap and must
    /// not change state. Wrappers that stand for another widget (same id)
    /// forward it.
    fn text_input_traits(&self) -> Option<crate::core::text_input::TextInputTraits> {
        None
    }

    /// The pointer cursor this widget wants with the pointer at
    /// `point` (window logical coordinates), given its layout `rect`.
    /// `None` (the default) has no opinion: the parent decides, like CSS
    /// `cursor` inheritance ([`crate::core::cursor::resolve_cursor`]). Asked
    /// on pointer moves of the widget under the pointer and of its
    /// ancestors, so it must be cheap and must not change state. Wrappers
    /// that stand for another widget (same id) forward it.
    fn cursor_at(
        &self,
        point: crate::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<crate::core::cursor::CursorIcon> {
        let _ = (point, rect);
        None
    }

    /// While this widget owns the active focus scope, keys nothing in
    /// the tree took still reach the app's unhandled-key handler (a video
    /// preview in full screen: Space plays and pauses). Default: no, a scope
    /// (modal, menu) keeps them away from the app.
    fn passes_unhandled_keys(&self) -> bool {
        false
    }

    /// Handles pointer, keyboard or focus events received by the component.
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let _ = (event, rect);
        EventResponse::Ignored
    }

    /// Returns references to the immediate child components.
    fn children(&self) -> &[Box<dyn Widget>] {
        &[]
    }

    /// Returns mutable references to the immediate child components.
    /// Includes detached visual children in the semantic tree (MDI windows).
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        self.children().iter().map(|child| child.as_ref()).collect()
    }
    /// Modal focus scope defined by this widget; the child with the last opened
    /// modal wins, then the last child with a scope.
    fn keyboard_focus_scope(&self) -> Option<crate::core::interaction::KeyboardFocusScope> {
        // The child holding the last opened modal wins; otherwise the last
        // child with a scope, as with a reverse search.
        let mut scope = None;
        let mut best = 0;
        self.visit_semantic_children(&mut |child| {
            if let Some(found) = child.keyboard_focus_scope() {
                let stamp = child.top_modal_stamp();
                if stamp >= best {
                    scope = Some(found);
                    best = stamp;
                }
            }
            std::ops::ControlFlow::Continue(())
        });
        scope
    }
    /// Closes the active modal among the descendants; returns whether one was closed.
    fn dismiss_active_modal(&mut self) -> bool {
        // The last opened modal closes first; then the last child that has one.
        let children = self.children_mut();
        let top = children
            .iter()
            .enumerate()
            .map(|(i, c)| (c.top_modal_stamp(), i))
            .filter(|(stamp, _)| *stamp > 0)
            .max();
        if let Some(child) = top.and_then(|(_, i)| children.get_mut(i)) {
            if child.dismiss_active_modal() {
                return true;
            }
        }
        children
            .iter_mut()
            .rev()
            .any(|child| child.dismiss_active_modal())
    }
    /// Predictive Back (Android 14+): the system Back gesture is under way at
    /// `progress` (0 to 1), or `None` when it was cancelled. The modal on top
    /// previews its exit (it shrinks toward its edge); committing the gesture
    /// is [`Widget::dismiss_active_modal`]. Routed like it: the last opened
    /// modal first. Returns whether a modal took it.
    fn predictive_back(&mut self, progress: Option<f32>) -> bool {
        let children = self.children_mut();
        let top = children
            .iter()
            .enumerate()
            .map(|(i, c)| (c.top_modal_stamp(), i))
            .filter(|(stamp, _)| *stamp > 0)
            .max();
        if let Some(child) = top.and_then(|(_, i)| children.get_mut(i)) {
            if child.predictive_back(progress) {
                return true;
            }
        }
        children
            .iter_mut()
            .rev()
            .any(|child| child.predictive_back(progress))
    }
    /// Asks the descendants to reveal `target` for the keyboard; returns whether anything changed.
    fn request_keyboard_reveal(&mut self, target: WidgetId) -> bool {
        self.children_mut()
            .iter_mut()
            .fold(false, |changed, child| {
                child.request_keyboard_reveal(target) | changed
            })
    }
    /// Collects the scrollable widgets that can take focus by scrolling.
    fn collect_scroll_focus_candidates(
        &self,
        hits: &[WidgetHitBox],
        boxes: &LayoutBoxes,
        out: &mut Vec<WidgetId>,
    ) {
        self.visit_semantic_children(&mut |child| {
            child.collect_scroll_focus_candidates(hits, boxes, out);
            std::ops::ControlFlow::Continue(())
        });
    }
    /// Collects layout stabilization diagnostics from the descendants.
    fn collect_layout_diagnostics(
        &self,
        out: &mut Vec<(WidgetId, crate::layout::engine::LayoutStabilization)>,
    ) {
        self.visit_semantic_children(&mut |child| {
            child.collect_layout_diagnostics(out);
            std::ops::ControlFlow::Continue(())
        });
    }
    /// Only window/workspace commands belong here; text and control activation
    /// continue through the focused target. Wrappers forward this lifecycle hook.
    fn handle_global_shortcut(&mut self, event: &DomEvent, boxes: &LayoutBoxes) -> EventResponse {
        for child in self.children_mut().iter_mut().rev() {
            let response = child.handle_global_shortcut(event, boxes);
            if response != EventResponse::Ignored {
                return response;
            }
        }
        EventResponse::Ignored
    }
    /// Mutable children of this widget; empty by default.
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut []
    }

    /// Returns whether this widget takes part in pointer hit-testing.
    fn is_hit_testable(&self) -> bool {
        true
    }

    /// Geometry of the central focus indicator for this widget at `rect`.
    ///
    /// The ring must follow the shape the widget actually paints (same
    /// rectangle and per-corner radii, including shape morphs), so widgets
    /// whose container is not the plain layout box with 4dp corners override
    /// this. [`FocusRing::Own`] means the widget draws its own indicator.
    /// A modal overlay whose `rect` is the window it dims names the surface
    /// it paints (a dialog card with its slot); a ring that would cover the
    /// whole window is not drawn. The radii come from `theme` (see the
    /// constructors of [`FocusRing`]); the default is the 4dp box.
    fn focus_ring(&self, rect: LayoutRect, theme: &ThemeManager) -> FocusRing {
        FocusRing::themed_default(theme, rect)
    }

    /// The ring of a focusable `id` this widget paints without a widget of its
    /// own (a toast of the toast host), at `rect`. `None` when `id` is not
    /// one of those; the central ring then looks the widget up by id.
    fn focus_ring_of(
        &self,
        _id: WidgetId,
        _rect: LayoutRect,
        _theme: &ThemeManager,
    ) -> Option<FocusRing> {
        None
    }

    /// Returns whether this widget can receive keyboard focus.
    fn is_focusable(&self) -> bool {
        false
    }

    /// The focus target this widget asked to give keyboard focus when it
    /// first appears (`with_autofocus(true)` on the controls): its own id,
    /// or the part that takes focus (the first thumb of a range slider).
    /// The widget itself requests the focus at its first layout; a focus
    /// trap that opens around it (a modal dialog) reads this to give it the
    /// initial focus instead of its own first action. Default `None`.
    fn autofocus_target(&self) -> Option<WidgetId> {
        None
    }

    /// Visits the ids of the focusable parts of this widget that are not
    /// widgets: hit boxes it registers under ids of its own (the two thumbs
    /// of a range slider). They belong to every focus trap that holds the
    /// widget (a modal dialog), so Tab and an initial focus reach them.
    /// Default: none.
    fn visit_focus_parts(&self, visit: &mut dyn FnMut(WidgetId)) {
        let _ = visit;
    }

    /// While focused, this widget receives Tab/Shift+Tab before focus
    /// navigation (to walk inner items, such as links). When going past the last
    /// item it returns `Ignored` and the focus moves on. Default
    /// `false`: Tab only moves the focus.
    fn wants_tab(&self) -> bool {
        false
    }

    /// Returns the widget's drawing and hit-testing Z layer (0 = base/default, 5 = splitters, 10 = overlay, 20 = MDI).
    fn z_layer(&self) -> u32 {
        0
    }

    /// `true` while this widget's overlay is an open modal (dialog, modal
    /// sheet, modal drawer). Its overlay is then drawn above every non-modal
    /// overlay and its hit boxes beat theirs, wherever the widget sits in the
    /// tree: an outer standard sheet never covers an inner modal. Between
    /// modals, the outer one stays on top (paint order). Default `false`.
    fn overlay_is_modal(&self) -> bool {
        false
    }

    /// `true` while this widget's overlay must sit above the open
    /// modals too (a snackbar over a modal sheet, as in Material). Its overlay
    /// paint moves after theirs and its hit boxes beat theirs. Default `false`.
    fn overlay_above_modals(&self) -> bool {
        false
    }

    /// Open order of this widget's own modal ([`crate::core::modal_order::ModalStamp`]);
    /// `0` when it is not an open modal. Among open modals the highest is on
    /// top. A widget that only answers [`Widget::overlay_is_modal`] ranks
    /// below every stamped modal.
    fn modal_stamp(&self) -> u64 {
        0
    }

    /// Highest [`Widget::modal_stamp`] in this subtree: the open modal that
    /// is on top here, `0` when none is open. An open modal defers Escape,
    /// Back and its focus trap to a later modal in the page it wraps.
    fn top_modal_stamp(&self) -> u64 {
        let mut top = self.modal_stamp();
        self.visit_semantic_children(&mut |child| {
            top = top.max(child.top_modal_stamp());
            std::ops::ControlFlow::Continue(())
        });
        top
    }

    /// Opt in to window-bounded overlays (menus/popovers). A fully clipped anchor
    /// still suppresses its overlay; base content keeps normal ancestor clipping.
    fn overlay_uses_window_viewport(&self) -> bool {
        false
    }

    /// Emits GPU SDF primitives drawn on the top layer (overlay), after all children.
    ///
    /// The overlay is above the whole window, later siblings included: it is
    /// for what floats free of the page (menus, popovers, tooltips, dialogs,
    /// drag previews). Chrome that only has to cover the widget's own
    /// children (scrollbars, focus rings of rows) uses
    /// [`Widget::render_raised`], which later siblings still cover.
    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let _ = (rect, clip, theme, instances);
    }

    /// Emits texts drawn on the top layer (overlay), after all children.
    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        let _ = (rect, clip, theme, text_commands);
    }

    /// This widget orders the raised paint of its subtree
    /// ([`Widget::render_raised`]), like a CSS stacking context: what it and
    /// its descendants raise is drawn in the base layer right after its whole
    /// subtree, above every child, and below the siblings painted after it.
    /// A transform, an opacity below 1 or [`Widget::paint_effects`] make a
    /// scope too. Default `false`. Transparent wrappers forward it.
    fn is_stacking_context(&self) -> bool {
        false
    }

    /// Emits GPU SDF primitives drawn above the rest of the nearest enclosing
    /// [`Widget::is_stacking_context`] (this widget itself when it is one):
    /// chrome that must cover the children, such as a scrollbar over the
    /// content or a header stuck over the rows it slid over. Unlike
    /// [`Widget::render_overlay`], it stays in the base layer, so a sibling
    /// painted later (a panel over a list) covers it like any other content.
    /// Called on every walk, even when the widget's box is out of its clip;
    /// `clip` is the one [`Widget::render`] gets. Raised paint of one scope
    /// keeps its emission order: descendants first, the scope's own last.
    fn render_raised(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let _ = (rect, clip, theme, instances);
    }

    /// Emits texts drawn with the raised paint ([`Widget::render_raised`]).
    fn render_raised_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        let _ = (rect, clip, theme, text_commands);
    }

    /// Emits materials drawn right before the raised paint, over the content:
    /// a band that blurs what scrolls under an edge. Only called on the ordered
    /// path, so a widget that uses it says so in
    /// [`Widget::requires_ordered_paint`].
    fn raised_materials(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<crate::scene::PaintCommand>,
    ) {
        let _ = (rect, clip, theme, out);
    }

    /// Notification that an event was consumed or handled by a descendant widget.
    fn on_child_event_handled(&mut self, _rect: LayoutRect) {}

    /// Returns the accessibility semantic node exposed by the widget for assistive technologies and screen readers.
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<crate::core::accessibility::AccessibleNode> {
        let _ = rect;
        None
    }

    /// Semantic items owned by this composite. IDs must remain stable while the
    /// items exist; their actions are delivered to the owner as AccessibilityItem.
    fn virtual_accessibility_nodes(
        &self,
        _rect: LayoutRect,
    ) -> Vec<crate::core::accessibility::AccessibleNode> {
        Vec::new()
    }

    /// Compatible alias for accessibility.
    fn accessible_node(
        &self,
        rect: LayoutRect,
    ) -> Option<crate::core::accessibility::AccessibleNode> {
        self.accessibility_node(rect)
    }

    /// Updates the computed layout boxes downward through the widget tree.
    fn update_layout_boxes(&mut self, box_map: &LayoutBoxes) {
        for child in self.children_mut() {
            place_child(child.as_mut(), box_map);
        }
    }

    /// Lets a widget (such as WorkspaceView during a Drag or an MDI Window during a Drag) request active pointer capture.
    fn active_capture_widget(&self) -> Option<WidgetId> {
        for child in self.children() {
            if let Some(id) = child.active_capture_widget() {
                return Some(id);
            }
        }
        None
    }

    /// Native/application policy override, independent of a controller's own
    /// reduced-motion setting. Containers propagate it to real child widgets.
    fn set_reduced_motion(&mut self, reduced: bool) {
        for child in self.children_mut() {
            child.set_reduced_motion(reduced);
        }
    }

    /// Advances the state of physical animations (springs, ripples) by the elapsed time delta `dt` (in seconds).
    /// Returns `true` if the component or any child still has animations in progress (requiring the next frame).
    fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for child in self.children_mut() {
            if tick_child(child.as_mut(), dt) {
                active = true;
            }
        }
        active
    }

    /// Collects hit boxes and layout boxes for elements drawn in overlay (floating MDI windows, menus, etc).
    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hit_boxes: &mut Vec<WidgetHitBox>,
        box_map: &mut LayoutBoxes,
    ) {
        let _ = (rect, clip, hit_boxes, box_map);
    }

    /// Dispatches an event to a target widget, letting custom containers (such as WorkspaceView with MDI)
    /// redirect to floating subtrees.
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if self.id() == target {
            let response = self.handle_event(event, rect);
            if response != EventResponse::Ignored {
                // A handled event may have started an animation or
                // changed what is drawn; the scheduler and paint must see it.
                self.mark_dirty(Dirty::PAINT);
            }
            return response;
        }
        for child in self.children_mut() {
            let res = child.dispatch_event_to_target(target, event, rect);
            if res != EventResponse::Ignored {
                self.on_child_event_handled(rect);
                return res;
            }
        }
        EventResponse::Ignored
    }
}

/// A semantic child of `widget`, or one of its descendants, has an
/// open popup (the default of [`Widget::has_open_popup`]). A widget that
/// answers for a popup of its own and also has children returns
/// `own || child_has_open_popup(self)`.
pub fn child_has_open_popup<W: Widget + ?Sized>(widget: &W) -> bool {
    any_semantic_child(widget, &mut |child| child.has_open_popup())
}

/// Shape of the central keyboard focus indicator (see [`Widget::focus_ring`]).
///
/// A widget asks the theme for the radii it paints (the constructors below,
/// all resolved against the `&ThemeManager` that `focus_ring` receives), so a
/// themed corner moves the ring too.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FocusRing {
    /// Stroke drawn inside `rect` with corner radii `[tl, tr, br, bl]`.
    Shape {
        /// Rectangle the stroke is drawn inside.
        rect: LayoutRect,
        /// Corner radii `[tl, tr, br, bl]`.
        radii: [f32; 4],
    },
    /// The widget paints its own focus indicator; the central one is skipped.
    Own,
}

/// Gap, in dp, between a painted shape and its focus ring when the ring sits
/// outside the shape (see [`FocusRing::outside`]).
pub const FOCUS_GAP_DP: f32 = 2.0;

impl FocusRing {
    /// The ring moved outside the shape it outlines: [`FOCUS_GAP_DP`] away
    /// from it, plus the stroke width, with the corners grown by the same
    /// amount so they stay concentric. For a shape that paints its own fill
    /// in the focus color (a filled or tonal button, a checked box, the handle
    /// of a slider): a stroke drawn inside the shape would vanish on that
    /// fill. [`FocusRing::Own`] stays `Own`.
    pub fn outside(self, theme: &ThemeManager) -> Self {
        match self {
            Self::Shape { rect, radii } => {
                let out = FOCUS_GAP_DP + theme.focus_indicator().width;
                Self::Shape {
                    rect: LayoutRect::new(
                        rect.x - out,
                        rect.y - out,
                        rect.width + 2.0 * out,
                        rect.height + 2.0 * out,
                    ),
                    radii: radii.map(|r| r + out),
                }
            }
            Self::Own => Self::Own,
        }
    }

    /// Stroke inside `rect` whose corners are the theme's `role`.
    pub fn role(
        theme: &ThemeManager,
        rect: LayoutRect,
        role: md3_design::tokens::CornerRole,
        sides: md3_design::shape::CornerSides,
    ) -> Self {
        Self::Shape {
            rect,
            radii: theme
                .tokens()
                .shape
                .radii(role, sides, rect.height)
                .to_array(),
        }
    }

    /// Stroke inside `rect` with the corners the theme gives `slot`.
    pub fn slot(
        theme: &ThemeManager,
        rect: LayoutRect,
        slot: md3_design::app_style::StyleSlot,
    ) -> Self {
        Self::Shape {
            rect,
            radii: theme.slot(slot, rect.height).radii.to_array(),
        }
    }

    /// Stroke inside `rect` with the corners `slot` has once the instance's
    /// `style` is applied (corner role, explicit radii, sides, direction): the
    /// same geometry the widget's surface is painted with
    /// ([`ThemeManager::slot_with`]).
    pub fn slot_with(
        theme: &ThemeManager,
        rect: LayoutRect,
        slot: md3_design::app_style::StyleSlot,
        style: &md3_design::app_style::StyleOverride,
    ) -> Self {
        Self::Shape {
            rect,
            radii: theme.slot_with(slot, rect.height, style).radii.to_array(),
        }
    }

    /// Stroke inside `rect` with the radii the theme gives `slot`, except the
    /// corners `[tl, tr, br, bl]` that name a role: those take that role from
    /// the corner scale (connected buttons: outer corners from the slot, inner
    /// corners from a role).
    pub fn slot_corners(
        theme: &ThemeManager,
        rect: LayoutRect,
        slot: md3_design::app_style::StyleSlot,
        roles: [Option<md3_design::tokens::CornerRole>; 4],
    ) -> Self {
        let mut radii = theme.slot(slot, rect.height).radii.to_array();
        for (radius, role) in radii.iter_mut().zip(roles) {
            if let Some(role) = role {
                *radius = theme.tokens().shape.radius(role, rect.height);
            }
        }
        Self::Shape { rect, radii }
    }

    /// Stroke inside `rect` whose radius runs from the slot's radii
    /// (`to_circle` `0.0`) to a circle (`1.0`, half the height).
    pub fn slot_morph(
        theme: &ThemeManager,
        rect: LayoutRect,
        slot: md3_design::app_style::StyleSlot,
        to_circle: f32,
    ) -> Self {
        let base = theme.slot(slot, rect.height).radii;
        let circle = md3_design::tokens::CornerRadius4::all(rect.height * 0.5);
        Self::Shape {
            rect,
            radii: base.interpolate(circle, to_circle).to_array(),
        }
    }

    /// The ring of a widget that says nothing: the measured box with the
    /// `ExtraSmall` corners (4dp).
    pub fn themed_default(theme: &ThemeManager, rect: LayoutRect) -> Self {
        Self::role(
            theme,
            rect,
            md3_design::tokens::CornerRole::ExtraSmall,
            md3_design::shape::CornerSides::All,
        )
    }
}

#[cfg(test)]
mod focus_ring_outside_tests {
    use super::*;
    use md3_design::color::contrast_ratio;

    #[test]
    fn outside_is_the_gap_and_stroke_with_concentric_corners() {
        let theme = ThemeManager::default();
        let out = FOCUS_GAP_DP + theme.focus_indicator().width;
        let shape = FocusRing::Shape {
            rect: LayoutRect::new(30.0, 30.0, 40.0, 20.0),
            radii: [8.0, 8.0, 4.0, 0.0],
        };
        assert_eq!(
            shape.outside(&theme),
            FocusRing::Shape {
                rect: LayoutRect::new(30.0 - out, 30.0 - out, 40.0 + 2.0 * out, 20.0 + 2.0 * out),
                radii: [8.0 + out, 8.0 + out, 4.0 + out, out],
            }
        );
        assert_eq!(FocusRing::Own.outside(&theme), FocusRing::Own);
    }

    #[test]
    fn the_focus_color_reads_on_the_surface_around_outside_rings() {
        // WCAG 2.4.11 / 2.4.13: at least 3:1 against the background, light and dark.
        let mut theme = ThemeManager::default();
        for dark in [false, true] {
            theme.set_dark_mode(dark);
            // None (a translucent color) reads as 0: the test fails.
            let ratio =
                contrast_ratio(theme.focus_ring_color(), theme.scheme().surface).unwrap_or(0.0);
            assert!(
                ratio >= 3.0,
                "dark={dark}: focus ring vs surface {ratio:.2}:1"
            );
        }
    }
}
