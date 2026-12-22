//! App-F1: `FullscreenView`, a container that presents its single child
//! (typically a video preview) over the whole window, above every other
//! widget (the same top layer as modals), and back inline again.
//!
//! The child is the *same* boxed widget in both places: going in and out
//! never rebuilds it, so its id, state and caches survive. Inline it is laid
//! out by the parent's engine like any child; presented, it is laid out in an
//! embedded [`SubtreeLayout`] at the window size and painted in the overlay
//! pass, with a full-window hit box, a focus trap and a Dialog node.
//!
//! Optionally ([`FullscreenView::with_window_fullscreen`]) entering also asks
//! the host ([`MainContext::set_fullscreen`]) to switch the OS window to full
//! screen and leaving restores the state the window had before. Escape (the
//! host's "dismiss active modal") leaves; focus goes back to the widget that
//! had it before entering. Nothing runs while the view rests.
use crate::prelude::*;
use iron_engine_core::core::conductor::{current_main_handle, MainContext};
use iron_engine_core::core::interaction::{KeyboardFocusScope, WidgetHitBox};
use iron_engine_core::core::subtree::SubtreeLayout;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::LayoutEngine;
use iron_engine_core::locale::{Locale, UiStrings};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;

use super::overlay_core;

/// Controller of a [`FullscreenView`]: enter, exit, toggle and query. It is a
/// `Signal<bool>` underneath, so the state can be bound to app state with
/// [`FullscreenController::from_signal`] and read reactively.
#[derive(Debug, Clone)]
pub struct FullscreenController(Signal<bool>, Arc<WindowSession>);

/// OS window state of a fullscreen session, shared by every clone of
/// the controller, so a `FullscreenView` rebuilt between enter and exit still
/// restores the window (the transition runs once per enter/exit).
#[derive(Debug, Default)]
struct WindowSession {
    /// Whether the window transition was applied for an active session.
    applied: AtomicBool,
    /// State the window had before entering (`PREV_*`).
    previous: Arc<AtomicU8>,
}
impl Default for FullscreenController {
    fn default() -> Self {
        Self(Signal::new(false), Arc::default())
    }
}
impl FullscreenController {
    /// Inactive controller.
    pub fn new() -> Self {
        Self::default()
    }
    /// Controller driven by (and writing to) an existing signal.
    pub fn from_signal(signal: Signal<bool>) -> Self {
        Self(signal, Arc::default())
    }
    /// The underlying signal (`true` while presented full screen).
    pub fn signal(&self) -> Signal<bool> {
        self.0
    }
    /// Presents the child over the whole window.
    pub fn enter(&self) {
        self.0.set_if_changed(true);
    }
    /// Puts the child back in its inline place.
    pub fn exit(&self) {
        self.0.set_if_changed(false);
    }
    /// Enters when inactive, exits when active.
    pub fn toggle(&self) {
        let active = self.0.get();
        self.0.set_if_changed(!active);
    }
    /// Whether the child is presented full screen.
    pub fn is_active(&self) -> bool {
        self.0.get()
    }
}

/// Window state remembered across a fullscreen session (0: none recorded,
/// 1: the window was windowed, 2: it already was full screen).
const PREV_NONE: u8 = 0;
const PREV_WINDOWED: u8 = 1;
const PREV_FULLSCREEN: u8 = 2;

/// Container presenting one child inline or covering the whole window.
#[derive(Debug)]
pub struct FullscreenView {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    /// Open order among modals: the last opened is on top.
    stamp: iron_engine_core::core::modal_order::ModalStamp,
    id: WidgetId,
    child: Box<dyn Widget>,
    style: FlexDivStyle,
    controller: FullscreenController,
    reveal: InteractiveTransition,
    wake_binding: iron_engine_core::core::reactive::WidgetWakeBinding,
    layout: SubtreeLayout,
    viewport: Cell<LayoutRect>,
    label: Option<String>,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<iron_engine_core::core::prop::Bind<String>>,
    strings: &'static UiStrings,
    backdrop: Option<md3_design::color::Argb>,
    window_fullscreen: bool,
    was_active: bool,
    app_keys: bool,
}

impl FullscreenView {
    /// Wraps `child`; the inline box fills its parent (override with
    /// [`FullscreenView::with_layout_style`]).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(child: impl Widget + 'static, controller: FullscreenController) -> Self {
        Self::from_box(Box::new(child), controller)
    }
    /// Same as [`FullscreenView::new`] with an already boxed child.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_box(child: Box<dyn Widget>, controller: FullscreenController) -> Self {
        Self {
            motion_seen: Default::default(),
            stamp: iron_engine_core::core::modal_order::ModalStamp::new(),
            id: WidgetId::next(),
            child,
            style: FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
            // An app that rebuilds the view around an active
            // controller must not restart the reveal from 0 (black screen).
            reveal: InteractiveTransition::new(
                if controller.is_active() { 1.0 } else { 0.0 },
                SpringPreset::DefaultEffects,
            ),
            controller,
            wake_binding: Default::default(),
            layout: SubtreeLayout::default(),
            viewport: Cell::new(LayoutRect::default()),
            label: None,
            label_bind: None,
            strings: UiStrings::of(Locale::default()),
            backdrop: None,
            window_fullscreen: false,
            was_active: false,
            app_keys: false,
        }
    }
    with_id_builder!();
    /// Style of the inline box (it keeps its size while the child is away).
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.style = style;
        self
    }
    /// Accessible name of the presented view (default: the locale's
    /// `UiStrings::fullscreen_view`).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(
        mut self,
        label: impl Into<iron_engine_core::core::prop::Prop<String>>,
    ) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = Some(label);
        self.label_bind = bind;
        self
    }
    /// Color behind the child while presented (default: the scheme's scrim,
    /// opaque, which is black in the baseline schemes).
    pub fn with_backdrop(mut self, color: md3_design::color::Argb) -> Self {
        self.backdrop = Some(color);
        self
    }
    /// Also switch the OS window to full screen while presented, restoring
    /// its previous state on exit (default `false`). The window state lives
    /// in the [`FullscreenController`], so a view rebuilt while presented
    /// still restores the window, and the OS transition runs once per
    /// enter/exit.
    pub fn with_window_fullscreen(mut self, enabled: bool) -> Self {
        self.window_fullscreen = enabled;
        self
    }
    /// While presented, keys the child ignores reach the app's
    /// unhandled-key handler (Space plays and pauses a video preview) instead
    /// of stopping at the view, as they would outside full screen. Escape
    /// still leaves and Tab stays inside the view. Default `false`.
    pub fn with_app_keys(mut self, enabled: bool) -> Self {
        self.app_keys = enabled;
        self
    }
    /// Enables or disables the animated (spring) reveal.
    pub fn with_animated_reveal(mut self, enabled: bool) -> Self {
        self.reveal.set_enabled(enabled);
        self
    }
    /// The controller.
    pub fn controller(&self) -> &FullscreenController {
        &self.controller
    }
    /// Whether the child is presented full screen.
    pub fn is_active(&self) -> bool {
        self.controller.is_active()
    }
    /// The child (same instance inline and full screen).
    pub fn child(&self) -> &dyn Widget {
        self.child.as_ref()
    }
    /// Presented or still animating its exit.
    fn presented(&self) -> bool {
        self.controller.is_active() || self.reveal.value() > 0.0
    }
    fn owns(&self, id: WidgetId) -> bool {
        iron_engine_core::core::widget::find_widget(self.child.as_ref(), id).is_some()
    }
    /// Posts the OS window request of a transition to the host.
    fn request_window(&self, active: bool) {
        if !self.window_fullscreen {
            return;
        }
        // Once per enter/exit across rebuilds and clones of the controller.
        if self.controller.1.applied.swap(active, Ordering::AcqRel) == active {
            return;
        }
        let Some(handle) = current_main_handle() else {
            return;
        };
        let previous = self.controller.1.previous.clone();
        let _ = handle.post(move |ctx: &mut (dyn MainContext + 'static)| {
            if active {
                let was = if ctx.is_fullscreen() {
                    PREV_FULLSCREEN
                } else {
                    PREV_WINDOWED
                };
                previous.store(was, Ordering::Relaxed);
                ctx.set_fullscreen(true);
            } else if previous.swap(PREV_NONE, Ordering::Relaxed) == PREV_WINDOWED {
                ctx.set_fullscreen(false);
            }
        });
    }
}

impl Widget for FullscreenView {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn requires_ordered_paint(&self) -> bool {
        self.presented() || self.child.requires_ordered_paint()
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.reveal.set_motion(&ctx.motion);
        self.strings = ctx.strings();
        self.layout.set_context(ctx);
        // The presented child fills the window, as it filled its slot.
        self.layout.set_fill(true);
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        let viewport = LayoutRect::new(0.0, 0.0, ctx.viewport_width, ctx.viewport_height);
        self.viewport.set(viewport);
        let node = engine
            .create_flex_node(&self.style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        if self.presented() {
            self.layout
                .layout(&mut self.child, viewport.width, viewport.height);
        } else {
            let child = self.child.laid_out(engine, ctx);
            let _ = engine.set_children(node, &[child]);
        }
        node
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        if self.presented() {
            &[]
        } else {
            std::slice::from_ref(&self.child)
        }
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        if self.presented() {
            &mut []
        } else {
            std::slice::from_mut(&mut self.child)
        }
    }
    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        visit(self.child.as_mut());
    }
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        vec![self.child.as_ref()]
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }
    fn overlay_is_modal(&self) -> bool {
        self.presented()
    }
    fn modal_stamp(&self) -> u64 {
        self.stamp.track(self.controller.is_active())
    }
    fn keyboard_focus_scope(&self) -> Option<KeyboardFocusScope> {
        if self.controller.is_active() {
            Some(overlay_core::trap_scope(self.id, self.child.as_ref(), true))
        } else {
            self.child.keyboard_focus_scope()
        }
    }
    fn accessibility_node(
        &self,
        r: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        if !self.controller.is_active() {
            return None;
        }
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Dialog, r)
                .with_modal(true)
                .with_label(
                    self.label
                        .clone()
                        .unwrap_or_else(|| self.strings.fullscreen_view.to_owned()),
                ),
        )
    }
    fn is_focusable(&self) -> bool {
        self.controller.is_active()
    }
    /// The view fills the window: a ring around it would outline the app
    /// window (IMM-V5), so the view itself shows no central ring; its
    /// controls show theirs once Tab reaches them.
    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::Own
    }
    fn dismiss_active_modal(&mut self) -> bool {
        if !self.controller.is_active() {
            return self.child.dismiss_active_modal();
        }
        if !self.child.dismiss_active_modal() {
            self.controller.exit();
        }
        true
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.child.active_capture_widget()
    }
    fn ordered_paint(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        if overlay && self.presented() {
            if let Some(scene) = self
                .layout
                .paint(self.child.as_ref(), clip, clip, theme, false)
            {
                let mut commands = Vec::new();
                iron_engine_core::scene::paint::append_paint(
                    &mut commands,
                    primitives
                        .get(..primitives.len().saturating_sub(scene.primitives.len()))
                        .unwrap_or_default(),
                    &[],
                );
                commands.extend(scene.commands.iter().cloned());
                out.push(iron_engine_core::scene::paint::PaintCommand::Transform {
                    matrix: Affine2::IDENTITY,
                    clip,
                    opacity: self.reveal.value(),
                    commands,
                });
                return;
            }
        }
        iron_engine_core::scene::paint::append_paint(out, primitives, text);
    }
    fn render_overlay(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.viewport.set(clip);
        if !self.presented() {
            return;
        }
        let color = self.backdrop.unwrap_or(theme.scheme().scrim);
        let mut backdrop = overlay_core::scrim(clip, 1.0);
        backdrop.bg_color = color.to_linear_f32_rgba();
        out.push(backdrop);
        if let Some(scene) = self
            .layout
            .paint(self.child.as_ref(), clip, clip, theme, true)
        {
            out.extend(scene.primitives.iter().copied());
        }
    }
    fn render_overlay_text(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.presented() {
            if let Some(scene) = self
                .layout
                .paint(self.child.as_ref(), clip, clip, theme, false)
            {
                out.extend(scene.text.iter().cloned());
            }
        }
    }
    fn collect_overlay_hit_boxes(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        boxes: &mut LayoutBoxes,
    ) {
        if !self.controller.is_active() {
            return;
        }
        self.viewport.set(clip);
        hits.push(WidgetHitBox {
            geometry: None,
            id: self.id,
            rect: clip,
            clip,
            z_layer: u32::MAX / 2,
            is_focusable: true,
        });
        let start = hits.len();
        self.layout
            .collect(self.child.as_ref(), clip, clip, hits, boxes);
        for hit in hits.iter_mut().skip(start) {
            hit.z_layer = hit.z_layer.saturating_add(u32::MAX / 2 + 1);
        }
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        if self.presented() {
            let viewport = self.viewport.get();
            let mut embedded = LayoutBoxes::default();
            self.layout.collect(
                self.child.as_ref(),
                viewport,
                viewport,
                &mut Vec::new(),
                &mut embedded,
            );
            self.child.update_layout_boxes(&embedded);
        } else {
            self.child.update_layout_boxes(boxes);
        }
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        r: LayoutRect,
    ) -> EventResponse {
        if target == self.id {
            return self.handle_event(event, r);
        }
        if !self.owns(target) {
            return EventResponse::Ignored;
        }
        let response = self.child.dispatch_event_to_target(target, event, r);
        if self.presented() && response != EventResponse::Ignored {
            self.layout.invalidate();
        }
        response
    }
    fn handle_event(&mut self, event: &DomEvent, _: LayoutRect) -> EventResponse {
        if !self.controller.is_active() || overlay_core::is_hover(event) {
            return EventResponse::Ignored;
        }
        if overlay_core::is_escape(event) {
            self.controller.exit();
        }
        if matches!(event.kind, DomEventKind::Focus | DomEventKind::Blur) {
            return EventResponse::Ignored;
        }
        if self.app_keys
            && matches!(
                event.kind,
                DomEventKind::KeyDown { .. } | DomEventKind::TextInput(_)
            )
        {
            return EventResponse::Ignored;
        }
        EventResponse::Consumed
    }
    fn passes_unhandled_keys(&self) -> bool {
        self.app_keys && self.controller.is_active()
    }
    fn handle_global_shortcut(&mut self, event: &DomEvent, boxes: &LayoutBoxes) -> EventResponse {
        if self.controller.is_active() {
            EventResponse::Consumed
        } else {
            self.child.handle_global_shortcut(event, boxes)
        }
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reveal.set_reduced_motion(reduced);
        self.reveal.set_target(if self.controller.is_active() {
            1.0
        } else {
            0.0
        });
        self.layout.set_reduced_motion(reduced);
        self.child.set_reduced_motion(reduced);
    }
    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self
            .label_bind
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take)
        {
            self.label = Some(label);
        }
        let active = self.controller.is_active();
        let changed = active != self.was_active;
        if changed {
            self.was_active = active;
            self.request_window(active);
            if !active {
                self.layout.invalidate();
            }
        }
        self.reveal.set_target(if active { 1.0 } else { 0.0 });
        let moving = self.reveal.tick(dt);
        let child = iron_engine_core::core::widget::tick_child(self.child.as_mut(), dt);
        if child && self.presented() {
            self.layout.invalidate();
        }
        child | changed | moving
    }
    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        iron_engine_core::core::prop::Bind::wake(self.label_bind.as_ref(), &wakeup);
        self.wake_binding.bind(&self.controller.0, wakeup.clone());
        self.child.set_wakeup_notifier(wakeup);
    }
}
