//! # Material 3 bottom sheet and side sheet
//!
//! `Md3BottomSheet` and `Md3SideSheet` wrap the screen content (`base`) and
//! open a panel with real content (any scrollable `Widget`) on top
//! of it, on the overlay layer.
//!
//! * **Modal**: 32 % scrim, focus trapped in the panel (focus scope;
//!   focus returns to the previous element on close), Escape and a click or
//!   tap on the scrim close it. The modal side sheet always leaves 56 dp of scrim
//!   on the left, so there is somewhere to tap on a narrow screen.
//! * **Standard**: no scrim, the screen underneath stays interactive.
//!
//! The bottom sheet has a drag handle (32 x 4 dp in a 48 dp area), three
//! detents (`SheetState::{Peek, Partial, Expanded}` plus `Hidden`) and is
//! controlled by a cloneable [`SheetController`]. Dragging the handle moves the
//! panel along with the pointer; on release, it settles on the detent closest
//! to the spring-projected position (the modal one can also go to
//! `Hidden`). The panel body drags too: a part that nobody uses
//! responds to press and drag, and over the content Compose nested scrolling
//! applies: scrolling (wheel or touch) first raises the sheet until it is
//! expanded and, with the content at the top, a scroll back lowers it; the rest
//! scrolls the content. Once scrolling stops for 150 ms, the sheet settles on the
//! closest detent. The content sits in an `Md3ScrollView` with the height of the
//! panel: whatever exceeds it scrolls. Click or Enter/Space on the handle toggle partial/expanded;
//! up/down arrows raise/lower one detent. The side sheet (on the right)
//! has a header with a title and a close button and slides by spring.
//!
//! Patterns followed (Material 3, Compose `ModalBottomSheet`):
//! * **Height from content:** short content gives a low sheet, and the
//!   partial detent is skipped when it coincides with the expanded one.
//! * **System areas** (`LayoutEngine::safe_area`): the panel goes to the
//!   edge, but the content stays above the gesture bar and the expanded sheet
//!   stops below the status bar. A resting sheet immediately follows a
//!   rotated window or a new area.
//! * **Fling:** above 125 dp/s, measured on the tick clock, the sheet
//!   moves on to the next detent in the direction of the gesture; below it, it settles on the
//!   closest one.
//! * **System back** (Android Back, `WinitApp::system_back`): closes the
//!   modal sheet, like Escape.
//! * **Confirmation** (`with_confirm_state_change`): can refuse a change
//!   made by the user, for example with unsaved text.
//!
//! Measurements from `ComponentMetrics::sheet` (Compose tokens `SheetBottomTokens` and
//! `SheetSideTokens`): top corners of 28 dp, maximum width
//! of 640 dp, 72 dp gap at the top when expanded; side 256 to 400 dp and
//! inner corner of 16 dp. Container `surface_container_low`
//! (`surface` on the standard side sheet), handle `on_surface_variant`.
//!
//! Accessibility: the modal panel is a `Dialog`; the standard one is a `Group`; the handle is
//! a virtual `Button` with `expanded`. Programmatic state
//! (`SheetController::set_state`) is silent; `on_state_change` fires once
//! per change made by the user.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;
use md3_design::motion::SpringPreset;

use crate::prelude::*;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleScroll};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::interaction::{KeyboardFocusScope, WidgetHitBox};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::subtree::SubtreeLayout;
use iron_engine_core::core::{graph::Signal, reactive::WidgetWakeBinding};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::LayoutEngine;
use iron_engine_core::locale::{Locale, UiStrings};

/// Panel title: the explicit one (`with_title`) or the locale default.
fn sheet_title<'a>(side: bool, title: &'a Option<String>, s: &'static UiStrings) -> &'a str {
    match title {
        Some(t) => t.as_str(),
        None if side => s.sheet_side_panel,
        None => s.sheet_bottom_panel,
    }
}

use super::PanelEntrance;
use iron_controls::widget_kit::state_fade::{ItemFade, StateFade, StateMix};
use iron_controls::widget_kit::style::StyleOverride;
use md3_design::app_style::{InteractionState, StyleSlot};

use super::expressive_support::{
    centered, is_activation_key, key_code, shape, state_layer, with_opacity, ExpressiveSpring,
    InteractionFlags, KEY_DOWN, KEY_ESCAPE, KEY_UP,
};

/// Detent of the bottom sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetState {
    /// Closed: nothing is painted.
    #[default]
    Hidden,
    /// Only the handle shows (56 dp); standard sheet only.
    Peek,
    /// Half of the window (`SheetMetrics::partial_fraction`).
    Partial,
    /// Window height minus 72 dp.
    Expanded,
}

/// Opens, closes and changes the detent of a sheet; cloneable.
#[derive(Debug, Clone)]
pub struct SheetController(Signal<SheetState>);

impl Default for SheetController {
    fn default() -> Self {
        Self(Signal::new(SheetState::Hidden))
    }
}

impl SheetController {
    /// Creates a controller with the sheet closed.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a controller already in the given state.
    pub fn with_state(state: SheetState) -> Self {
        Self(Signal::new(state))
    }

    /// Current state of the sheet.
    pub fn state(&self) -> SheetState {
        self.0.get()
    }

    /// Sets the state of the sheet.
    pub fn set_state(&self, state: SheetState) {
        self.0.set_if_changed(state);
    }

    /// Opens at the partial detent (side sheet: open).
    pub fn show(&self) {
        self.set_state(SheetState::Partial);
    }

    /// Expands the sheet.
    pub fn expand(&self) {
        self.set_state(SheetState::Expanded);
    }

    /// Hides the sheet.
    pub fn hide(&self) {
        self.set_state(SheetState::Hidden);
    }

    /// Indicates whether the sheet is open, that is, not hidden.
    pub fn is_open(&self) -> bool {
        self.state() != SheetState::Hidden
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Bottom,
    Side,
}

#[derive(Debug, Clone, Copy, Default)]
struct Drag {
    start_y: f32,
    start_height: f32,
    last_y: f32,
    /// Side sheet: the drag is horizontal.
    start_x: f32,
    last_x: f32,
    velocity: Velocity,
    moved: bool,
}

// Speed of a drag in dp/s (positive: the sheet grows).
use md3_design::motion::{DragAxis, DragGate, DragGateState, Inertia, VelocityTracker as Velocity};

/// Speed (dp/s) above which a released drag goes on to the next height in its
/// direction, instead of the nearest one (Material 3 `ModalBottomSheet`).
const FLING_VELOCITY: f32 = 125.0;
/// Background strip that a modal side sheet always leaves on the left, so
/// room to tap outside and close (a modal drawer on a phone, Material).
const SIDE_SCRIM_GUTTER: f32 = 56.0;
/// With no scrolling for this time (s), the scroll drag settles on a detent.
const WHEEL_DRAG_SETTLE: f32 = 0.15;

/// Sheet drag by nested scrolling (wheel or touch over the content).
#[derive(Debug, Clone, Copy)]
struct WheelDrag {
    velocity: Velocity,
    idle: f32,
}

/// Minimum displacement (dp) for a drag not to count as a click.
const DRAG_SLOP: f32 = 4.0;

type StateCallback = Rc<dyn Fn(SheetState)>;

struct SheetCore {
    kind: Kind,
    id: WidgetId,
    base: Box<dyn Widget>,
    /// The panel of the sheet: its content and, in a standard sheet, its part
    /// of the accessibility tree.
    panel: SheetPanel,
    layout: SubtreeLayout,
    controller: SheetController,
    modal: bool,
    title: Option<String>,
    strings: &'static UiStrings,
    metrics: UiMetrics,
    viewport: Cell<LayoutRect>,
    wake_binding: WidgetWakeBinding,
    /// Bottom: height in dp. Side: progress 0 to 1.
    progress: ExpressiveSpring,
    entrance: PanelEntrance,
    /// How far an entrance in place is, 0 to 1; the sheet then has its full
    /// height from the start.
    emerge: InteractiveTransition,
    /// The first layout with a real viewport ran: a sheet created open has
    /// settled on its height, and later openings animate.
    measured: bool,
    partial_height: Option<f32>,
    side_width: Option<f32>,
    /// A limit of the app, over the one of the theme.
    max_width: Option<iron_engine_core::css::MaxWidth>,
    /// Text direction of the last layout. In RTL the side sheet is
    /// anchored to the left edge and the close buttons sit on the left.
    rtl: bool,
    close_button: bool,
    drag: Option<Drag>,
    /// The content widget that took the current press (a list
    /// item, a button). The press is also a drag candidate: a vertical
    /// movement past the slop moves the sheet and cancels the press; a
    /// sideways one hands the pointer back to the widget.
    content_press: Option<WidgetId>,
    /// A drag that starts over content that took the press still
    /// moves the sheet (on by default; `with_body_drag(false)` leaves such
    /// presses to the content).
    body_drag: bool,
    wheel_drag: Option<WheelDrag>,
    /// System areas of the window `[top, right, bottom, left]` in dp (status
    /// and gesture bars): the panel reaches the edge, the content stays clear.
    insets: Cell<[f32; 4]>,
    /// How far the on-screen keyboard reaches above the bottom system
    /// area, in dp: the partial detent rises by it (`insets` already ends the
    /// content above the keyboard).
    keyboard_lift: Cell<f32>,
    /// Natural height of the content: a short content gives a short sheet.
    natural: Cell<Option<f32>>,
    suppress_click: bool,
    focused: bool,
    handle: InteractionFlags,
    handle_id: WidgetId,
    close_flags: InteractionFlags,
    /// Required decision: the user cannot hide the sheet (no X, scrim, drag,
    /// Escape or Back); only the controller closes it.
    required: bool,
    close_id: WidgetId,
    on_state_change: Option<StateCallback>,
    /// Asked before a change made by the user (drag, scrim, Escape, back):
    /// `false` keeps the current state (unsaved changes, for instance).
    confirm: Option<Rc<dyn Fn(SheetState) -> bool>>,
    /// Open order among modals: the last opened is on top.
    stamp: iron_engine_core::core::modal_order::ModalStamp,
    /// Predictive Back progress (0 to 1): the panel shrinks toward its edge.
    back: f32,
    /// Glass on the navigation layer (bottom sheet), read from the layout
    /// context.
    glass: bool,
    /// Retained layout and tick scheduling. The sheet lays out its
    /// page and, open, its content (in its own subtree): it is clean when
    /// both are and it was laid out in the controller's current state.
    retained: Retained,
    /// Open or not at the last layout.
    laid_out_open: Cell<Option<bool>>,
    /// Follows the controller and marks the sheet (the state can be set by
    /// the app, outside any event).
    follow: Watch,
    /// Reduced motion last pushed to the parts (layout pushes a change).
    reduced: Option<bool>,
    /// Per-instance changes over the theme's slot of the panel (`Sheet`,
    /// or `SheetDocked` for a standard side sheet).
    style: StyleOverride,
    /// Style of the panel's interaction state (dragged), and the change
    /// between states.
    surface_fade: StateFade,
    /// State style of the drag handle and of the close button (the
    /// `ToolbarItem` slot).
    parts_fade: ItemFade<SheetPart>,
}

/// The panel of a standard sheet as a semantic child after the page: a group
/// with the handle, the close button and the content. The page is not part of
/// that group, and is read before it. It has an id of its own because the
/// sheet, whose child the page is, may be the root of the window.
#[derive(Debug)]
struct SheetPanel {
    id: WidgetId,
    node: RefCell<Option<AccessibleNode>>,
    controls: SheetControls,
    content: Box<dyn Widget>,
}

impl Widget for SheetPanel {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, engine: &mut LayoutEngine, _: &CssContext) -> NodeId {
        engine.fallback_leaf_node()
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn handle_event(&mut self, _: &DomEvent, _: LayoutRect) -> EventResponse {
        EventResponse::Ignored
    }
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        vec![&self.controls, self.content.as_ref()]
    }
    fn accessibility_node(&self, _: LayoutRect) -> Option<AccessibleNode> {
        self.node.borrow().clone()
    }
}

/// The handle and the close button of a standard sheet. The part answers with
/// the id of the sheet, so what assistive technology does to its nodes reaches
/// the sheet.
#[derive(Debug)]
struct SheetControls {
    id: Cell<WidgetId>,
    nodes: RefCell<Vec<AccessibleNode>>,
}

impl Widget for SheetControls {
    fn id(&self) -> WidgetId {
        self.id.get()
    }
    fn layout(&mut self, engine: &mut LayoutEngine, _: &CssContext) -> NodeId {
        engine.fallback_leaf_node()
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn handle_event(&mut self, _: &DomEvent, _: LayoutRect) -> EventResponse {
        EventResponse::Ignored
    }
    fn virtual_accessibility_nodes(&self, _: LayoutRect) -> Vec<AccessibleNode> {
        self.nodes.borrow().clone()
    }
}

/// An area of the sheet it paints and hit-tests by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SheetPart {
    /// The drag handle of a bottom sheet.
    Handle,
    /// The close button.
    Close,
}

/// What an event or a gesture can change in the sheet's own paint.
type SheetPaintKey = (
    u32,
    u32,
    bool,
    InteractionFlags,
    InteractionFlags,
    Option<bool>,
    bool,
);

impl std::fmt::Debug for SheetCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SheetCore")
            .field("kind", &self.kind)
            .field("id", &self.id)
            .field("state", &self.controller.state())
            .field("modal", &self.modal)
            .finish_non_exhaustive()
    }
}

struct Geo {
    panel: LayoutRect,
    /// Handle (bottom) or header (side).
    header: LayoutRect,
    close: LayoutRect,
    content: LayoutRect,
}

impl SheetCore {
    /// Window line where an open standard bottom sheet starts covering the
    /// page; `None` when nothing covers it (closed, modal or side sheet).
    fn cover_line(&self) -> Option<f32> {
        (self.kind == Kind::Bottom && !self.modal && self.controller.is_open())
            .then(|| self.geo(self.viewport.get()).panel.y)
    }
}

macro_rules! delegate_sheet_widget {
    ($ty:ty) => {
        impl Widget for $ty {
            fn requires_ordered_paint(&self) -> bool {
                self.core.requires_ordered_paint()
            }
            fn request_keyboard_reveal(&mut self, target: WidgetId) -> bool {
                self.core.request_keyboard_reveal(target)
            }
            fn id(&self) -> WidgetId {
                self.core.id()
            }
            fn dirty_flags(&self) -> Option<&DirtyFlags> {
                self.core.dirty_flags()
            }
            fn retained_layout(&self) -> bool {
                true
            }
            fn layout_clean(&self) -> bool {
                self.core.layout_clean()
            }
            fn tick_idle(&self) -> bool {
                self.core.tick_idle()
            }
            fn cursor_at(
                &self,
                point: ::iron_engine_core::core::coords::LogicalPoint,
                rect: ::iron_engine_core::layout::engine::LayoutRect,
            ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
                self.core.cursor_at(point, rect)
            }
            fn active_capture_widget(&self) -> Option<WidgetId> {
                self.core.active_capture_widget()
            }
            fn dismiss_active_modal(&mut self) -> bool {
                self.core.dismiss_active_modal()
            }
            fn predictive_back(&mut self, progress: Option<f32>) -> bool {
                self.core.predictive_back(progress)
            }
            fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
                self.core.laid_out(engine, ctx)
            }
            fn children(&self) -> &[Box<dyn Widget>] {
                self.core.children()
            }
            fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
                self.core.children_mut()
            }
            fn visit_children_mut<'a>(
                &'a mut self,
                visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static)),
            ) {
                self.core.visit_children_mut(visit)
            }
            fn semantic_children(&self) -> Vec<&dyn Widget> {
                self.core.semantic_children()
            }
            fn keyboard_focus_scope(&self) -> Option<KeyboardFocusScope> {
                self.core.keyboard_focus_scope()
            }
            fn has_open_popup(&self) -> bool {
                self.core.has_open_popup()
            }
            fn overlay_uses_window_viewport(&self) -> bool {
                true
            }
            fn overlay_is_modal(&self) -> bool {
                self.core.overlay_is_modal()
            }
            fn modal_stamp(&self) -> u64 {
                self.core.modal_stamp()
            }
            fn is_focusable(&self) -> bool {
                false
            }
            fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
                self.core.accessibility_node(r)
            }
            fn virtual_accessibility_nodes(&self, r: LayoutRect) -> Vec<AccessibleNode> {
                self.core.virtual_accessibility_nodes(r)
            }
            fn render(
                &self,
                r: LayoutRect,
                c: LayoutRect,
                t: &ThemeManager,
                o: &mut Vec<GpuPrimitiveInstance>,
            ) {
                self.core.render(r, c, t, o)
            }
            #[allow(clippy::too_many_arguments)]
            fn ordered_paint(
                &self,
                r: LayoutRect,
                c: LayoutRect,
                t: &ThemeManager,
                p: &[GpuPrimitiveInstance],
                x: &[TextDrawCommand],
                overlay: bool,
                out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
            ) {
                self.core.ordered_paint(r, c, t, p, x, overlay, out)
            }
            fn render_overlay(
                &self,
                r: LayoutRect,
                c: LayoutRect,
                t: &ThemeManager,
                o: &mut Vec<GpuPrimitiveInstance>,
            ) {
                self.core.render_overlay(r, c, t, o)
            }
            fn render_overlay_text(
                &self,
                r: LayoutRect,
                c: LayoutRect,
                t: &ThemeManager,
                o: &mut Vec<TextDrawCommand>,
            ) {
                self.core.render_overlay_text(r, c, t, o)
            }
            fn collect_overlay_hit_boxes(
                &self,
                r: LayoutRect,
                c: LayoutRect,
                hits: &mut Vec<WidgetHitBox>,
                boxes: &mut LayoutBoxes,
            ) {
                self.core.collect_overlay_hit_boxes(r, c, hits, boxes)
            }
            fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
                self.core.prepare_layout(boxes)
            }
            fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
                self.core.update_layout_boxes(boxes)
            }
            fn dispatch_event_to_target(
                &mut self,
                target: WidgetId,
                event: &DomEvent,
                r: LayoutRect,
            ) -> EventResponse {
                self.core.dispatch_event_to_target(target, event, r)
            }
            fn handle_event(&mut self, event: &DomEvent, r: LayoutRect) -> EventResponse {
                self.core.handle_event(event, r)
            }
            fn handle_global_shortcut(
                &mut self,
                event: &DomEvent,
                boxes: &LayoutBoxes,
            ) -> EventResponse {
                self.core.handle_global_shortcut(event, boxes)
            }
            fn set_reduced_motion(&mut self, reduced: bool) {
                self.core.set_reduced_motion(reduced)
            }
            fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
                self.core.set_wakeup_notifier(wakeup)
            }
            fn tick(&mut self, dt: f32) -> bool {
                iron_engine_core::core::widget::tick_child(&mut self.core, dt)
            }
            fn collect_layout_diagnostics(
                &self,
                out: &mut Vec<(
                    WidgetId,
                    iron_engine_core::layout::engine::LayoutStabilization,
                )>,
            ) {
                self.core.collect_layout_diagnostics(out)
            }
        }
    };
}

mod bottom;
mod core_impl;
mod core_widget;
mod side;
pub use bottom::Md3BottomSheet;
pub use side::Md3SideSheet;
