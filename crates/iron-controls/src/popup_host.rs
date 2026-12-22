//! # Anchored popup host
//!
//! `PopupHost<A, P>` attaches a popup `P` to an anchor widget `A` without creating a layout
//! node or a semantic node of its own: it is a transparent wrapper
//! (`delegate_anchor_structure!`), so focus, hit testing and accessibility
//! keep addressing the anchor. The host handles what every popup repeats:
//!
//! - paints the popup on the overlay layer, with the window viewport as the clip
//!   (the popup escapes the clipping of its ancestors);
//! - hit boxes: the whole viewport at z=10 (click outside closes, "light
//!   dismiss") and each popup rectangle at z=11 (submenus included);
//! - `has_open_popup`, Escape closes, optional trap (Tab does not leave the popup);
//! - enter and exit fade through `InteractiveTransition`;
//! - `FocusRestore`: remembers who had focus on opening and returns it in
//!   [`PopupHost::take_focus_restore`] on closing.
//!
//! The popup implements [`PopupContent`]; `Md3ContextMenu` is the first.
//! Popups as operating-system windows are in the backlog.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};

use iron_engine_core::core::animation::InteractiveTransition;
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::keyboard::{FocusRestore, KeyCode};
use iron_engine_core::core::metrics::UiMetrics;
use iron_engine_core::core::popup_window::{
    allocate_popup_window_id, close_popup_window, open_popup_window, os_popup_windows_available,
    push_popup_window_event, take_popup_window_dismissal, take_popup_window_events,
    update_popup_window, PopupWindowId,
};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::Affine2;

use crate::menus::menu::Md3ContextMenu;

/// Hit box Z of the viewport while a popup is open (light dismiss).
pub const POPUP_DISMISS_Z: u32 = 10;
/// Hit box Z of the popup rectangles.
pub const POPUP_Z: u32 = 11;

/// The content of a [`PopupHost`].
pub trait PopupContent: std::fmt::Debug + Clone {
    /// Whether the popup is open.
    fn is_open(&self) -> bool;
    /// A host rebuilt by the app while open opens again (see
    /// `popup_carry`). `false` for a popup whose content a new instance
    /// does not have (suggestions that came from a query). Default `true`.
    fn carries_open_state(&self) -> bool {
        true
    }
    /// Opens or closes the popup.
    fn set_open(&mut self, open: bool);
    /// Places the popup for the anchor inside the viewport (via [`Anchored`](iron_engine_core::core::anchored::Anchored)).
    fn place(&mut self, anchor: LayoutRect, viewport: LayoutRect);
    /// Rectangles covered by the already-placed popup (the main one and the nested ones).
    fn popup_rects(&self, out: &mut Vec<LayoutRect>);
    /// Paints the popup on the overlay layer, clipped by `clip`.
    fn render_popup(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    );
    /// Paints the popup text, clipped by `clip`.
    fn render_popup_text(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    );
    /// Event with the popup open and already placed.
    fn handle_popup_event(&mut self, event: &DomEvent) -> EventResponse;
    /// Receives the current UI metrics (default: no effect).
    fn set_ui_metrics(&mut self, _metrics: UiMetrics) {}
    /// Adds to `into` the floating surfaces the last
    /// [`render_popup`](Self::render_popup) emitted (they become glass).
    /// Default: none.
    fn popup_surfaces(&self, _into: &crate::widget_kit::glass_chrome::SurfaceMarks) {}
    /// Records whether the popup's items have state patches in the theme of
    /// `ctx` or on the instance. The host calls it from its layout, since it
    /// never lays the popup out. Default: no style by state.
    fn sync_state_style(&mut self, _ctx: &CssContext) {}
    /// Whether [`Self::tick_state_style`] would change nothing now. Default
    /// `true`.
    fn state_style_idle(&self) -> bool {
        true
    }
    /// Advances the change between the state styles of the popup's items;
    /// `true` while it needs frames. Default: nothing to advance.
    fn tick_state_style(&mut self, _dt: f32) -> bool {
        false
    }
    /// The reduced-motion policy for the change between state styles.
    fn set_state_style_reduced_motion(&mut self, _reduced: bool) {}
}

impl PopupContent for Md3ContextMenu {
    fn is_open(&self) -> bool {
        Md3ContextMenu::is_open(self)
    }
    fn set_open(&mut self, open: bool) {
        if open {
            let (x, y) = (self.x(), self.y());
            self.show(x, y);
        } else {
            self.dismiss();
        }
    }
    fn place(&mut self, anchor: LayoutRect, viewport: LayoutRect) {
        self.place_in(anchor, viewport);
    }
    fn popup_rects(&self, out: &mut Vec<LayoutRect>) {
        Md3ContextMenu::popup_rects(self, out);
    }
    fn render_popup(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if Md3ContextMenu::is_open(self) {
            // Already open: draw by reference, without copying the items.
            Widget::render(self, self.bounds(), clip, theme, out);
            return;
        }
        // Closed (leaving through the fade): copy only to force `is_open`.
        let menu = self.opened_copy();
        menu.render(menu.bounds(), clip, theme, out);
        self.surfaces().begin(0);
        self.surfaces().absorb(menu.surfaces());
    }
    fn popup_surfaces(&self, into: &crate::widget_kit::glass_chrome::SurfaceMarks) {
        into.absorb(self.surfaces());
    }
    fn render_popup_text(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if Md3ContextMenu::is_open(self) {
            // Already open: draw by reference, without copying the items.
            Widget::render_text(self, self.bounds(), clip, theme, out);
            return;
        }
        // Closed (leaving through the fade): copy only to force `is_open`.
        let menu = self.opened_copy();
        menu.render_text(menu.bounds(), clip, theme, out);
    }
    fn sync_state_style(&mut self, ctx: &CssContext) {
        self.sync_rows(ctx);
    }
    fn state_style_idle(&self) -> bool {
        self.rows_idle()
    }
    fn tick_state_style(&mut self, dt: f32) -> bool {
        self.tick_rows(dt)
    }
    fn set_state_style_reduced_motion(&mut self, reduced: bool) {
        self.set_rows_reduced_motion(reduced);
    }
    fn handle_popup_event(&mut self, event: &DomEvent) -> EventResponse {
        let bounds = self.bounds();
        self.handle_event(event, bounds)
    }
    fn set_ui_metrics(&mut self, metrics: UiMetrics) {
        Md3ContextMenu::set_ui_metrics(self, metrics);
    }
}

/// Anchor `A` with a popup `P` on the overlay layer.
#[derive(Debug)]
pub struct PopupHost<A, P> {
    anchor: A,
    popup: P,
    reveal: InteractiveTransition,
    viewport: Cell<LayoutRect>,
    anchor_rect: Cell<LayoutRect>,
    trap: bool,
    focused: bool,
    restore: FocusRestore,
    restored: Option<WidgetId>,
    /// Glass on the navigation layer (menu popups), read from the layout
    /// context.
    glass: bool,
    /// Floating surfaces of the last popup paint (they become glass).
    surfaces: crate::widget_kit::glass_chrome::SurfaceMarks,
    /// Open across the app's rebuild (`popup_carry`).
    carry: crate::widget_kit::popup_carry::OpenCarry,
    /// The popup may leave the window when it does not fit.
    os_windows: bool,
    /// The OS window holding the popup now, if any.
    os_window: Cell<Option<PopupWindowId>>,
    /// The popup changed since the OS window last saw it.
    os_dirty: Cell<bool>,
    /// The real popup is placed for this (anchor, viewport) and has
    /// not changed since, so paint and hit testing read it by reference.
    placed_for: Cell<Option<(LayoutRect, LayoutRect)>>,
    /// A placed copy for another (anchor, viewport) (a popup fading
    /// out, an OS window's wide viewport), kept until the popup changes.
    /// Every change of the popup goes through `&mut self`, which drops both.
    placed_copy: RefCell<Option<(LayoutRect, LayoutRect, P)>>,
}

/// A window far larger than any screen, so a popup placed in it is
/// never flipped or clamped by the main window's edges.
const WIDE_MARGIN_DP: f32 = 4096.0;

/// Smallest rectangle around `rects` (none when the list is empty).
fn union_rects(rects: &[LayoutRect]) -> Option<LayoutRect> {
    let mut it = rects.iter();
    let first = *it.next()?;
    let (mut x0, mut y0) = (first.x, first.y);
    let (mut x1, mut y1) = (first.x + first.width, first.y + first.height);
    for r in it {
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.x + r.width);
        y1 = y1.max(r.y + r.height);
    }
    Some(LayoutRect::new(x0, y0, x1 - x0, y1 - y0))
}

fn inside(outer: LayoutRect, inner: LayoutRect) -> bool {
    inner.x >= outer.x - 0.5
        && inner.y >= outer.y - 0.5
        && inner.x + inner.width <= outer.x + outer.width + 0.5
        && inner.y + inner.height <= outer.y + outer.height + 0.5
}

/// The same event moved by (`dx`, `dy`): the popup window's client
/// coordinates become the main window's.
fn translate_event(event: &DomEvent, dx: f32, dy: f32) -> DomEvent {
    let mut out = event.clone();
    out.client_x += dx;
    out.client_y += dy;
    match &mut out.kind {
        DomEventKind::PointerDown { x, y, .. }
        | DomEventKind::PointerMove { x, y }
        | DomEventKind::PointerUp { x, y, .. }
        | DomEventKind::Pinch { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
        _ => {}
    }
    out
}

/// The root of a popup window. It paints a placed copy of the
/// popup moved to the window's origin and hands every event of the window
/// back to the owning [`PopupHost`] in the main window's coordinates; the
/// real popup never leaves the main widget tree.
#[derive(Debug)]
pub struct PopupMirror<P: PopupContent> {
    id: PopupWindowId,
    widget_id: WidgetId,
    popup: P,
    origin: (f32, f32),
    size: (f32, f32),
}

impl<P: PopupContent + 'static> PopupMirror<P> {
    /// The popup window this mirror paints.
    pub fn popup_window(&self) -> PopupWindowId {
        self.id
    }

    /// Top-left corner of the mirrored popup in the main window, dp.
    pub fn origin(&self) -> (f32, f32) {
        self.origin
    }

    /// Size of the mirrored popup, dp.
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    fn bounds(&self) -> LayoutRect {
        LayoutRect::new(self.origin.0, self.origin.1, self.size.0, self.size.1)
    }
}

impl<P: PopupContent + 'static> Widget for PopupMirror<P> {
    fn id(&self) -> WidgetId {
        self.widget_id
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let style = iron_engine_core::css::flexbox::FlexDivStyle::col()
            .with_width(iron_engine_core::css::values::CssValue::Dp(self.size.0))
            .with_height(iron_engine_core::css::values::CssValue::Dp(self.size.1));
        engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node())
    }

    fn is_hit_testable(&self) -> bool {
        true
    }

    fn requires_ordered_paint(&self) -> bool {
        true
    }

    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.popup.render_popup(self.bounds(), theme, out);
    }

    fn render_text(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        self.popup.render_popup_text(self.bounds(), theme, out);
    }

    /// The popup was painted in main-window coordinates: move it so its
    /// corner lands on the window's origin.
    fn ordered_paint(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        _overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        let mut commands = Vec::new();
        iron_engine_core::scene::paint::append_paint(&mut commands, primitives, text);
        out.push(iron_engine_core::scene::paint::PaintCommand::Transform {
            matrix: Affine2::translation(-self.origin.0, -self.origin.1),
            clip: LayoutRect::new(0.0, 0.0, self.size.0, self.size.1),
            opacity: 1.0,
            commands,
        });
    }

    fn handle_event(&mut self, event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        push_popup_window_event(
            self.id,
            translate_event(event, self.origin.0, self.origin.1),
        );
        EventResponse::Handled
    }
}

impl<A: Widget, P: PopupContent + 'static> PopupHost<A, P> {
    /// Creates the host with the anchor and the popup, initially closed.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(anchor: A, popup: P) -> Self {
        Self {
            anchor,
            popup,
            reveal: InteractiveTransition::default(),
            viewport: Cell::new(LayoutRect::default()),
            anchor_rect: Cell::new(LayoutRect::default()),
            trap: false,
            focused: false,
            restore: FocusRestore::new(),
            restored: None,
            glass: false,
            surfaces: Default::default(),
            carry: crate::widget_kit::popup_carry::OpenCarry::new(
                std::any::type_name::<P>()
                    .rsplit("::")
                    .next()
                    .unwrap_or("popup"),
            ),
            os_windows: false,
            os_window: Cell::new(None),
            os_dirty: Cell::new(false),
            placed_for: Cell::new(None),
            placed_copy: RefCell::new(None),
        }
    }

    /// The popup may have changed: its placement is not known.
    fn forget_placement(&mut self) {
        self.placed_for.set(None);
        *self.placed_copy.get_mut() = None;
    }

    /// Places the real popup for `anchor` in `viewport` while it is
    /// open (a closed one keeps the point it opens at) and remembers for
    /// what, so the paint that follows reads it as it is.
    fn place_open(&mut self, anchor: LayoutRect, viewport: LayoutRect) {
        self.forget_placement();
        if self.popup.is_open() && viewport.width > 0.0 {
            self.popup.place(anchor, viewport);
            self.placed_for.set(Some((anchor, viewport)));
        }
    }

    /// Runs `f` on the popup placed for `anchor` in `viewport`, the
    /// same popup [`placed`](Self::placed) returns, without copying it when
    /// the real one is already placed there; otherwise one placed copy is
    /// made and kept until the popup changes.
    pub fn with_placed<R>(
        &self,
        anchor: LayoutRect,
        viewport: LayoutRect,
        f: impl FnOnce(&P) -> R,
    ) -> R {
        if self.placed_for.get() == Some((anchor, viewport)) {
            return f(&self.popup);
        }
        if let Ok(copy) = self.placed_copy.try_borrow() {
            if let Some((_, _, popup)) = copy
                .as_ref()
                .filter(|(a, v, _)| (*a, *v) == (anchor, viewport))
            {
                return f(popup);
            }
        }
        let placed = self.placed(anchor, viewport);
        let out = f(&placed);
        if let Ok(mut copy) = self.placed_copy.try_borrow_mut() {
            *copy = Some((anchor, viewport, placed));
        }
        out
    }

    /// Lets the popup leave the window. When the host can open popup
    /// windows (Windows first) and the placed popup would be cut by the
    /// window, it opens in an undecorated, always-on-top, non-activating
    /// window at its screen position instead; it keeps painting inside the
    /// window everywhere else. Off by default.
    pub fn with_os_windows(mut self, on: bool) -> Self {
        self.os_windows = on;
        self
    }

    /// Changes [`Self::with_os_windows`] after construction.
    pub fn set_os_windows(&mut self, on: bool) {
        self.os_windows = on;
        if !on {
            self.close_os_window();
        }
    }

    /// The popup window holding the popup now, if any.
    pub fn os_window(&self) -> Option<PopupWindowId> {
        self.os_window.get()
    }

    /// Viewport in which an OS-window popup is placed: the window, widened
    /// so nothing flips or clamps against its edges.
    fn wide_viewport(clip: LayoutRect) -> LayoutRect {
        LayoutRect::new(
            clip.x - WIDE_MARGIN_DP,
            clip.y - WIDE_MARGIN_DP,
            clip.width + 2.0 * WIDE_MARGIN_DP,
            clip.height + 2.0 * WIDE_MARGIN_DP,
        )
    }

    /// Opens, updates or leaves alone the OS window for the popup placed
    /// against `anchor` in `clip`. `true` when the popup lives in a window
    /// (the overlay paints nothing for it). Called from the paint path.
    fn service_os_window(&self, anchor: LayoutRect, clip: LayoutRect) -> bool {
        if !self.os_windows || !os_popup_windows_available() || !self.popup.is_open() {
            self.close_os_window();
            return false;
        }
        let current = self.os_window.get();
        let wide = Self::wide_viewport(clip);
        let mut rects = Vec::new();
        self.with_placed(anchor, wide, |p| p.popup_rects(&mut rects));
        let Some(bounds) = union_rects(&rects) else {
            return false;
        };
        if current.is_none() {
            // Fits when the popup placed in the window is as large as its
            // natural size and inside it (a menu that scrolls or flips to fit
            // is smaller or moved: it leaves instead).
            let mut shown = Vec::new();
            self.with_placed(anchor, clip, |p| p.popup_rects(&mut shown));
            let fits = union_rects(&shown).is_some_and(|s| {
                inside(clip, s) && s.width + 0.5 >= bounds.width && s.height + 0.5 >= bounds.height
            });
            if fits {
                return false;
            }
        }
        let position = (bounds.x, bounds.y);
        let size = (bounds.width.max(1.0), bounds.height.max(1.0));
        match current {
            None => {
                let id = allocate_popup_window_id();
                let mirror = PopupMirror {
                    id,
                    widget_id: WidgetId::next(),
                    popup: self.placed(anchor, wide),
                    origin: position,
                    size,
                };
                open_popup_window(id, Box::new(mirror), position, size);
                self.os_window.set(Some(id));
                self.os_dirty.set(false);
            }
            Some(id) if self.os_dirty.replace(false) => {
                let mirror = PopupMirror {
                    id,
                    widget_id: WidgetId::next(),
                    popup: self.placed(anchor, wide),
                    origin: position,
                    size,
                };
                update_popup_window(id, Box::new(mirror), position, size);
            }
            Some(_) => {}
        }
        true
    }

    /// Closes the OS window, if the popup is in one.
    fn close_os_window(&self) {
        if let Some(id) = self.os_window.take() {
            close_popup_window(id);
        }
    }

    /// Events the popup window delivered since the last frame are routed to
    /// the real popup; a dismissal closes it. Returns whether anything changed.
    fn service_os_window_events(&mut self) -> bool {
        let Some(id) = self.os_window.get() else {
            return false;
        };
        let events = take_popup_window_events(id);
        let mut changed = false;
        if !events.is_empty() {
            let (anchor, clip) = (self.anchor_rect.get(), self.viewport.get());
            let wide = Self::wide_viewport(clip);
            self.popup.place(anchor, wide);
            for event in &events {
                let _ = self.popup.handle_popup_event(event);
            }
            self.place_open(anchor, wide);
            self.os_dirty.set(true);
            changed = true;
        }
        if take_popup_window_dismissal(id) {
            self.popup.set_open(false);
            self.forget_placement();
            changed = true;
        }
        if !self.popup.is_open() {
            self.finish_close();
        }
        changed
    }

    /// At every layout (wrappers that lay the anchor out themselves
    /// call it): rebuilt by the app while open, with the same anchor id, the
    /// popup opens again at once (no entrance fade).
    pub fn service_carry(&mut self) {
        if !self.popup.carries_open_state() {
            return;
        }
        let (id, open) = (self.anchor.id(), self.popup.is_open());
        let anchor = &self.anchor;
        if self.carry.layout(id, open, || anchor_label(anchor)) && !open {
            self.popup.set_open(true);
            self.forget_placement();
            self.reveal.set_target(1.0);
            self.reveal.finish();
        }
    }

    /// What the popup takes from a layout pass (the open-state carry, the
    /// metrics, the placement, glass, reduced motion), for an owner that lays
    /// out its anchor itself.
    pub fn layout_popup(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) {
        self.service_carry();
        self.popup.set_ui_metrics(ctx.ui_metrics);
        self.popup.sync_state_style(ctx);
        // The metrics may have changed the popup's size.
        let (anchor, viewport) = (self.anchor_rect.get(), self.viewport.get());
        self.place_open(anchor, viewport);
        self.glass = ctx.is_glass(md3_design::StyleSlot::Menu);
        if let Some(reduced) = engine.reduced_motion {
            self.set_reveal_reduced_motion(reduced);
        }
    }

    /// Notes the open state for a rebuild before the next layout.
    fn note_open(&mut self) {
        if !self.popup.carries_open_state() {
            return;
        }
        let (id, open) = (self.anchor.id(), self.popup.is_open());
        let anchor = &self.anchor;
        self.carry.note(id, open, || anchor_label(anchor));
    }

    /// Tab does not take focus out of the popup while it is open.
    pub fn with_trap(mut self, trap: bool) -> Self {
        self.trap = trap;
        self
    }

    /// Turns the animated enter and exit fade on or off.
    pub fn with_animated_reveal(mut self, enabled: bool) -> Self {
        self.reveal.set_enabled(enabled);
        self
    }

    /// Turns the animated enter and exit fade on or off.
    pub fn set_animated_reveal(&mut self, enabled: bool) {
        self.reveal.set_enabled(enabled);
    }

    /// Reference to the anchor.
    pub fn anchor(&self) -> &A {
        &self.anchor
    }

    /// Mutable reference to the anchor.
    pub fn anchor_mut(&mut self) -> &mut A {
        &mut self.anchor
    }

    /// Reference to the popup.
    pub fn popup(&self) -> &P {
        &self.popup
    }

    /// Mutable reference to the popup. The next paint places it
    /// again (the copy placed for paint is dropped).
    pub fn popup_mut(&mut self) -> &mut P {
        self.forget_placement();
        &mut self.popup
    }

    /// Whether the popup is open (not counting the exit fade).
    pub fn is_open(&self) -> bool {
        self.popup.is_open()
    }

    /// Open or still leaving through the fade.
    pub fn visible(&self) -> bool {
        self.popup.is_open() || self.reveal.value() > 0.0
    }

    /// Current opacity of the fade (0..=1).
    pub fn reveal_value(&self) -> f32 {
        self.reveal.value()
    }

    /// Whether the anchor has keyboard focus (for [`FocusRestore`]); kept by
    /// `route_event`, or by the owner when it routes Focus/Blur itself.
    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    /// Opens the popup, saving the anchor focus for restoration.
    pub fn open(&mut self) {
        if !self.popup.is_open() {
            self.restore.save(self.focused.then(|| self.anchor.id()));
            self.popup.set_open(true);
            self.forget_placement();
            // The fade starts; the scheduler must visit the host.
            self.anchor
                .mark_dirty(iron_engine_core::core::dirty::Dirty::PAINT);
        }
        self.note_open();
    }

    /// Closes the popup and records the focus to return (see `take_focus_restore`).
    ///
    /// Like [`Self::open`], it tells the open-state carry at once: an owner
    /// that closes outside `route_event` (a pick through the accessibility
    /// tree) and whose callback makes the app rebuild it must not leave the
    /// last layout's "open" for the rebuilt instance.
    pub fn close(&mut self) {
        if self.popup.is_open() {
            // The fade starts; the scheduler must visit the host.
            self.anchor
                .mark_dirty(iron_engine_core::core::dirty::Dirty::PAINT);
        }
        self.popup.set_open(false);
        self.forget_placement();
        self.finish_close();
        self.note_open();
    }

    fn finish_close(&mut self) {
        if !self.popup.is_open() {
            self.close_os_window();
            if let Some(id) = self.restore.take(|_| true) {
                self.restored = Some(id);
            }
        }
    }

    /// Focus to return after the popup closed (the widget that had focus when it
    /// opened). The popup uses an active descendant, so in general this is the anchor itself.
    pub fn take_focus_restore(&mut self) -> Option<WidgetId> {
        self.restored.take()
    }

    /// Viewport of the last paint (the window).
    pub fn viewport(&self) -> LayoutRect {
        self.viewport.get()
    }

    /// Rectangle of the anchor in the last paint.
    pub fn anchor_rect(&self) -> LayoutRect {
        self.anchor_rect.get()
    }

    /// Copy of the popup placed for `anchor` in `viewport`.
    pub fn placed(&self, anchor: LayoutRect, viewport: LayoutRect) -> P {
        let mut popup = self.popup.clone();
        popup.place(anchor, viewport);
        popup
    }

    /// Places the real popup against the last viewport.
    pub fn place(&mut self, anchor: LayoutRect) {
        let viewport = self.viewport.get();
        self.popup.place(anchor, viewport);
        *self.placed_copy.get_mut() = None;
        self.placed_for.set(Some((anchor, viewport)));
    }

    /// Geometry of the trigger for an event: overlay hit boxes cover the
    /// window, so with the popup open the anchor's own box is used.
    pub fn event_anchor(&self, rect: LayoutRect) -> LayoutRect {
        if self.popup.is_open() && self.viewport.get().width > 0.0 {
            self.anchor_rect.get()
        } else {
            rect
        }
    }

    fn inside_popup(&self, x: f32, y: f32) -> bool {
        let mut rects = Vec::new();
        self.popup.popup_rects(&mut rects);
        rects.iter().any(|r| r.contains_point(x, y))
    }

    /// Events with the popup open: Escape, trap, light dismiss and the rest to
    /// the popup. When closed, everything goes to the anchor.
    pub fn route_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let response = self.route_event_inner(event, rect);
        self.note_open();
        response
    }

    fn route_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        match event.kind {
            DomEventKind::Focus => self.focused = true,
            DomEventKind::Blur => self.focused = false,
            _ => {}
        }
        let anchor = self.event_anchor(rect);
        if !self.popup.is_open() {
            return self.anchor.handle_event(event, anchor);
        }
        self.place(anchor);
        let key = match event.kind {
            DomEventKind::KeyDown { key_code, .. } => KeyCode::from_vk(key_code),
            _ => None,
        };
        let response = match (key, &event.kind) {
            (Some(KeyCode::Escape), _) if self.popup_has_no_nested_escape() => {
                self.popup.set_open(false);
                EventResponse::Consumed
            }
            (Some(KeyCode::Tab), _) if self.trap => EventResponse::Consumed,
            (_, DomEventKind::PointerDown { .. } | DomEventKind::Click)
                if !self.inside_popup(event.client_x, event.client_y)
                    && !anchor.contains_point(event.client_x, event.client_y) =>
            {
                self.popup.set_open(false);
                EventResponse::Consumed
            }
            _ => self.popup.handle_popup_event(event),
        };
        // Placed again after the change, for the paint that follows.
        let viewport = self.viewport.get();
        self.place_open(anchor, viewport);
        self.finish_close();
        response
    }

    /// Escape closes the whole popup only when no nested level is open (a
    /// submenu closes first, through the popup itself).
    fn popup_has_no_nested_escape(&self) -> bool {
        let mut rects = Vec::new();
        self.popup.popup_rects(&mut rects);
        rects.len() <= 1
    }

    /// The fade still has frames to give: it is moving or has not reached the
    /// target of the current state (open = 1, closed = 0). Basis of the `tick_idle`
    /// of whoever wraps the host.
    pub fn reveal_pending(&self) -> bool {
        let target = if self.popup.is_open() { 1.0 } else { 0.0 };
        // A popup in an OS window keeps the host ticking so the
        // window's events reach the popup every frame.
        self.reveal.is_active()
            || self.reveal.value() != target
            || self.os_window.get().is_some()
            || !self.popup.state_style_idle()
    }

    /// Advances the enter and exit fade; returns `true` while animating.
    pub fn tick_reveal(&mut self, dt: f32) -> bool {
        self.note_open();
        let os_changed = self.service_os_window_events();
        self.reveal
            .set_target(if self.popup.is_open() { 1.0 } else { 0.0 });
        // The state styles of the popup's items. The fade does not move the
        // popup: its placement stands, only a placed copy is stale.
        let mut styling = false;
        if !self.popup.state_style_idle() {
            styling = self.popup.tick_state_style(dt);
            *self.placed_copy.get_mut() = None;
        }
        self.reveal.tick(dt) || os_changed || self.os_window.get().is_some() || styling
    }

    /// Sets reduced motion: the fade settles immediately.
    pub fn set_reveal_reduced_motion(&mut self, reduced: bool) {
        self.popup.set_state_style_reduced_motion(reduced);
        self.reveal.set_reduced_motion(reduced);
        self.reveal
            .set_target(if self.popup.is_open() { 1.0 } else { 0.0 });
    }

    /// Paints the popup on the overlay layer, the viewport (`clip`) as its clip.
    /// The popup is the first thing the calling widget pushes to `out`; when
    /// something comes before it, use [`Self::paint_popup_from`].
    pub fn paint_popup(
        &self,
        anchor: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.paint_popup_from(out.len(), anchor, clip, theme, out);
    }

    /// [`Self::paint_popup`] for a widget whose own primitives start at
    /// `origin` of `out` (its length when the widget began painting).
    pub fn paint_popup_from(
        &self,
        origin: usize,
        anchor: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.surfaces.begin(origin);
        self.viewport.set(clip);
        self.anchor_rect.set(anchor);
        if self.service_os_window(anchor, clip) {
            return;
        }
        if self.visible() {
            self.with_placed(anchor, clip, |p| {
                p.render_popup(clip, theme, out);
                p.popup_surfaces(&self.surfaces);
            });
        }
    }

    /// Paints the popup text positioned for `anchor`, clipped by `clip`.
    pub fn paint_popup_text(
        &self,
        anchor: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.os_window.get().is_some() {
            return;
        }
        if self.visible() {
            self.with_placed(anchor, clip, |p| p.render_popup_text(clip, theme, out));
        }
    }

    /// Viewport at z=10 (light dismiss) and each popup rectangle at z=11,
    /// all with the anchor id.
    pub fn popup_hit_boxes(
        &self,
        anchor: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
    ) {
        self.viewport.set(clip);
        self.anchor_rect.set(anchor);
        if !self.popup.is_open() {
            return;
        }
        let id = self.anchor.id();
        hits.push(WidgetHitBox {
            geometry: None,
            id,
            rect: clip,
            clip,
            z_layer: POPUP_DISMISS_Z,
            is_focusable: true,
        });
        // In an OS window the popup has its own hit boxes there;
        // only the light-dismiss box stays in the main window.
        if self.os_window.get().is_some() {
            return;
        }
        let mut rects = Vec::new();
        self.with_placed(anchor, clip, |p| p.popup_rects(&mut rects));
        for rect in rects {
            hits.push(WidgetHitBox {
                geometry: None,
                id,
                rect: rect.intersect(clip),
                clip,
                z_layer: POPUP_Z,
                is_focusable: true,
            });
        }
    }

    /// M3 menu enter/exit motion. While the fade runs, the popup
    /// also scales vertically from 80% to 100% around the edge that touches
    /// the anchor (top when it opens below, bottom when it flips above).
    /// Reduced motion settles the fade at once, so no scale is applied.
    fn reveal_matrix(&self, clip: LayoutRect) -> Affine2 {
        let v = self.reveal.value();
        if v >= 1.0 {
            return Affine2::IDENTITY;
        }
        let anchor = self.anchor_rect.get();
        let mut rects = Vec::new();
        self.with_placed(anchor, clip, |p| p.popup_rects(&mut rects));
        let Some(popup) = rects.first().copied() else {
            return Affine2::IDENTITY;
        };
        let below = popup.y + popup.height * 0.5 >= anchor.y + anchor.height * 0.5;
        let origin_y = if below {
            popup.y
        } else {
            popup.y + popup.height
        };
        let s = 0.8 + 0.2 * v.clamp(0.0, 1.0);
        Affine2::scale(1.0, s).around(popup.x + popup.width * 0.5, origin_y)
    }

    /// Overlay paint wrapped in one group whose opacity is the fade.
    #[allow(clippy::too_many_arguments)]
    pub fn ordered_popup_paint(
        &self,
        clip: LayoutRect,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        self.popup_paint(clip, None, primitives, text, overlay, out);
    }

    /// Glass on the navigation layer, for owners that lay out the anchor
    /// themselves.
    pub fn set_glass(&mut self, glass: bool) {
        self.glass = glass;
    }

    /// [`Self::ordered_popup_paint`] with the theme: menu popups become glass
    /// when the navigation layer has it.
    pub fn ordered_popup_paint_themed(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        self.popup_paint(clip, Some(theme), primitives, text, overlay, out);
    }

    fn popup_paint(
        &self,
        clip: LayoutRect,
        theme: Option<&ThemeManager>,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        if overlay && self.visible() {
            let mut commands = Vec::new();
            // Once: it used to append the popup twice (doubled shadows and
            // state layers).
            match theme {
                Some(theme) => crate::widget_kit::glass_chrome::paint_menu_glass(
                    self.glass,
                    &self.surfaces,
                    clip,
                    theme,
                    primitives,
                    text,
                    &mut commands,
                ),
                None => {
                    iron_engine_core::scene::paint::append_paint(&mut commands, primitives, text)
                }
            }
            let matrix = self.reveal_matrix(clip);
            out.push(iron_engine_core::scene::paint::PaintCommand::Transform {
                matrix,
                clip,
                opacity: self.reveal.value(),
                commands,
            });
        } else {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
        }
    }
}

impl<A: Widget + 'static, P: PopupContent + 'static> Widget for PopupHost<A, P> {
    iron_engine_core::delegate_widget! {
        anchor;
        // The host is its anchor's node (`delegate_widget!`): it shares the
        // anchor's marks and, since its `layout` only adds what the context gives
        // (compared by the containers' records), the anchor's retained layout.
        fn retained_layout(&self) -> bool {
            self.anchor.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.anchor.layout_clean()
        }
        /// Idle with the fade settled and the anchor idle; `open` and `close` mark
        /// the anchor, so the scheduler sees them.
        fn tick_idle(&self) -> bool {
            !self.reveal_pending() && self.anchor.tick_idle()
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> iron_engine_core::layout::NodeId {
            self.layout_popup(engine, ctx);
            self.anchor.laid_out(engine, ctx)
        }

        fn requires_ordered_paint(&self) -> bool {
            self.visible() || self.anchor.requires_ordered_paint()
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
            self.ordered_popup_paint_themed(clip, theme, primitives, text, overlay, out);
        }

        fn has_open_popup(&self) -> bool {
            self.popup.is_open() || self.anchor.has_open_popup()
        }

        fn overlay_uses_window_viewport(&self) -> bool {
            true
        }

        fn set_reduced_motion(&mut self, reduced: bool) {
            self.anchor.set_reduced_motion(reduced);
            self.set_reveal_reduced_motion(reduced);
        }

        fn tick(&mut self, dt: f32) -> bool {
            self.tick_reveal(dt) | self.anchor.tick(dt)
        }

        fn render_overlay(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            let origin = out.len();
            self.anchor.render_overlay(rect, clip, theme, out);
            self.paint_popup_from(origin, rect, clip, theme, out);
        }

        fn render_overlay_text(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<TextDrawCommand>,
        ) {
            self.anchor.render_overlay_text(rect, clip, theme, out);
            self.paint_popup_text(rect, clip, theme, out);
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
            self.popup_hit_boxes(rect, clip, hits);
        }

        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            self.route_event(event, rect)
        }

        fn accessibility_node(
            &self,
            rect: LayoutRect,
        ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
            self.anchor
                .accessibility_node(rect)
                .map(|node| node.with_expanded(self.popup.is_open()))
        }
    }
}

/// The anchor's accessible name, for the rebuild warning.
fn anchor_label(anchor: &dyn Widget) -> String {
    anchor
        .accessibility_node(LayoutRect::default())
        .and_then(|n| n.label)
        .unwrap_or_default()
}
