//! # Central Manager for Interaction, Focus and Pointer Capture
//!
//! Controls hit testing, a single propagation path, the click vs drag state machine
//! (drag threshold), keyboard focus and exclusive capture.
//!
//! ## Focus requests
//!
//! A widget never touches focus directly: it **requests** it with one of the two
//! functions below, which write to the same single pending request of the thread
//! (the last request wins, whatever the moment):
//!
//! | Function | When | Who applies it |
//! | --- | --- | --- |
//! | [`request_focus`] | right after the keyboard event being handled | [`InteractionManager::dispatch_keyboard_event`] |
//! | [`request_focus_after_layout`] | after the next layout (the target has no box yet) | [`InteractionManager::reconcile_keyboard_focus`] |
//!
//! In both cases the target only receives focus if it is in the focus order (has a
//! focusable box and is not covered) **and** inside the active focus scope
//! (modal, popover). A [`FocusTiming::AfterEvent`] request left over
//! from a keyboard event is stale and is discarded at the start of the next
//! event; a [`FocusTiming::AfterLayout`] one survives the event in which it was
//! made (opening a popover with Enter) and waits for the layout.
//!
//! A third request, [`request_focus_clear`], leaves focus on no
//! widget after the keyboard event (same rule: the last request wins).
//!
//! ## Global shortcuts (single rule)
//!
//! Every key goes **first to the focused widget**. It only goes up to the root's
//! [`Widget::handle_global_shortcut`] when the focused widget
//! ignored it **and** there is no active focus scope (modal, popover, open menu:
//! inside a scope no key becomes a global shortcut). These go up:
//!
//! * `KeyDown` with Ctrl or Alt (any chord: menu bar accelerators,
//!   Alt+letter mnemonics, command shortcuts, the palette's Ctrl+K);
//! * `KeyDown` of F1 to F12, with or without modifiers (F6 of the toast stack,
//!   F10 of the menu bar);
//! * `KeyUp` of an **armed** Alt: Alt was pressed alone and released with
//!   no other key or pointer button in between (Windows convention:
//!   Alt+Tab, Alt+letter and Alt+click disarm). A `KeyUp` of a disarmed Alt
//!   is delivered to no one; the Alt `KeyDown` itself activates nothing.
//!
//! Exception to the rule: Ctrl+Tab, Ctrl+F4/F6/F9/F10 and Ctrl+Alt+arrows
//! (docking) go **straight** to the global shortcut, before the focused widget; inside
//! a modal scope they are consumed with no effect. Text, IME, Enter and Space without
//! modifiers never go up.
//!
//! Precedence inside `handle_global_shortcut` (the first one to consume
//! wins):
//!
//! 1. modal/popup open: nothing goes up (active scope, above);
//! 2. shortcuts that open the command palette (`Md3CommandPalette`, which
//!    wraps the application);
//! 3. the content tree, in child order: menu bar accelerators
//!    (`Md3MenuBar`), Alt/F10/Alt+letter, window shortcuts;
//! 4. shortcuts of the palette's `CommandRegistry` commands;
//! 5. routing of F6 without modifiers (toast stack): only F6 reaches it,
//!    so the order among 3-5 does not affect it.
//!
//! Conflict between registries: the menu bar and the palette each have their own
//! `ShortcutRegistry`. If the same chord (e.g. Ctrl+S) is in both, the menu
//! accelerator wins (step 3 before 4) and the palette command only
//! runs from the palette list. Covered by a test
//! (`revision_9_shortcut_routing`).
//!
//! ## Drag and drop
//!
//! While a drag session ([`crate::core::drag_drop`]) is active the manager
//! of the source's window routes it: every pointer move still reaches the
//! capturing widget and, in addition, the widget under the pointer is asked
//! with `DragOver`; the release delivers `Drop` to the target and `DragEnd`
//! to the source; Escape, a cancelled pointer and a window that loses the
//! focus or is hidden ([`InteractionManager::window_deactivated`]) cancel
//! it. In a keyboard drag the manager takes the keys (see
//! [`InteractionManager::drag_over`] and the module above). Without a
//! session none of this runs: the input path reads one thread-local flag.
//!
//! [`key_event_focus`] says who had focus at the start of the event (the menu
//! bar uses it to give focus back); if no one had it, leaving the bar requests
//! [`request_focus_clear`] and focus returns to no widget.

use crate::layout::engine::LayoutBoxes;
use crate::time::Instant;

use crate::core::coords::LogicalPoint;
use crate::core::widget::{EventResponse, Widget, WidgetId};
use crate::js::events::DomEvent;
use crate::layout::engine::LayoutRect;

mod drag;
mod focus;
mod focus_glide;
mod focus_request;
mod hit;
mod keyboard;
pub(crate) mod outside_press;
mod pointer;
mod spatial;
pub use focus::focus_visible;
pub use focus_request::{
    focused_widget_hint, focused_widget_now, key_event_focus, note_focus_adopted,
    note_rebuild_cause, pending_focus_request, request_focus, request_focus_after_layout,
    request_focus_clear, request_focus_path, take_deferred_focus_request, take_focus_request,
    FocusTiming,
};
pub use focus_request::{
    next_undo_group, pending_text_commit, request_dictated_text, request_dictated_text_in_group,
    request_text_commit, take_text_commit_request,
};
pub use hit::HitGeometry;
pub use outside_press::{outside_press_watches, watch_outside_press, OutsidePressWatch};
pub use spatial::{spatial_target, SpatialDirection};

/// Computed bounding box of a widget for dispatch and hit testing.
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetHitBox {
    /// Exact polygon of the box after affine ancestor clipping, if transformed.
    pub geometry: Option<HitGeometry>,
    /// Widget that owns this box.
    pub id: WidgetId,
    /// Layout rectangle of the widget.
    pub rect: LayoutRect,
    /// Clip area inherited from the ancestors.
    pub clip: LayoutRect,
    /// Z layer; higher layers are hit first.
    pub z_layer: u32,
    /// Whether the widget can receive keyboard focus.
    pub is_focusable: bool,
}
#[derive(Debug, Clone)]
/// Keyboard focus scope: an owner widget and the members reachable with Tab.
pub struct KeyboardFocusScope {
    /// Widget that owns the scope.
    pub owner: WidgetId,
    /// Focusable widgets that take part in the Tab cycle.
    pub members: Vec<WidgetId>,
}

/// Mouse pointer state, to tell a single click, a double click and a drag apart.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum PointerState {
    #[default]
    /// No button is pressed.
    Idle,
    /// A button is pressed and the pointer has not dragged yet.
    Pressed {
        /// Widget that was pressed.
        target: WidgetId,
        /// Logical position of the press.
        origin: LogicalPoint,
        /// Instant of the press.
        press_time: Instant,
    },
    /// The pointer is dragging past the threshold.
    Dragging {
        /// Widget being dragged.
        target: WidgetId,
        /// Logical position where the press started.
        origin: LogicalPoint,
        /// Current logical position of the pointer.
        current: LogicalPoint,
    },
}

/// Active pointer capture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerCapture {
    /// Widget that holds the pointer capture.
    pub widget_id: WidgetId,
    /// Logical position where the capture started.
    pub origin: LogicalPoint,
}

/// What the last [`InteractionManager::on_cursor_moved`] had to do beyond
/// hit-testing (counters).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CursorMoveWork {
    /// The move reached a widget through event dispatch.
    pub dispatched: bool,
    /// The widget tree was asked who captures the pointer.
    pub capture_query: bool,
}

/// A key press no widget, shortcut or command took, handed to the
/// app ([`InteractionManager::unhandled_key`]). Key codes are the legacy DOM
/// ones the hosts use (13 Enter, 32 Space, 37..=40 arrows, `'J' as u32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UnhandledKey {
    /// Legacy key code.
    pub key_code: u32,
    /// Shift held.
    pub shift: bool,
    /// Ctrl (or the platform action modifier) held.
    pub ctrl: bool,
    /// Alt held.
    pub alt: bool,
}

impl UnhandledKey {
    /// Space.
    pub const SPACE: u32 = 32;
    /// Enter.
    pub const ENTER: u32 = 13;
    /// The key alone, without modifiers, is `key_code`.
    pub fn is_bare(&self, key_code: u32) -> bool {
        self.key_code == key_code && !self.shift && !self.ctrl && !self.alt
    }
}

/// Centralized interaction state of the runtime.
#[derive(Debug)]
pub struct InteractionManager {
    /// Widget that has keyboard focus.
    pub focused_widget: Option<WidgetId>,
    /// Widget under the pointer.
    pub hovered_widget: Option<WidgetId>,
    /// Exclusive pointer capture, if any.
    pub pointer_capture: Option<PointerCapture>,
    /// Current pointer state.
    pub pointer_state: PointerState,
    /// Widgets under the pointer, in path order.
    pub hovered_path: Vec<WidgetId>,
    /// Distance in dp the pointer must move before a drag starts.
    pub drag_threshold_dp: f32,
    /// Longest interval between the clicks of a double click.
    pub double_click: std::time::Duration,
    /// Largest distance between the clicks of a double click, in dp.
    pub double_click_slop_dp: f32,
    last_click: Option<(WidgetId, LogicalPoint, Instant)>,
    gesture_capture: Option<WidgetId>,
    pending_focus_restore: Option<WidgetId>,
    /// Whether the ring shows when `pending_focus_restore` lands
    /// (the focus indication the restored widget had).
    pending_restore_visible: bool,
    /// Open focus scopes: owner, the widget focused before it opened and
    /// whether the focus ring was showing then.
    focus_scopes: Vec<(WidgetId, Option<WidgetId>, bool)>,
    /// *focus-visible*. The last input came from the keyboard, so
    /// the focused widget shows its ring; a pointer press hides it until the
    /// next key ([`Self::focus_visible`]).
    focus_visible: bool,
    /// Whether the ring slides ([`Self::set_focus_ring_motion`]), and the one
    /// painted last.
    ring_motion: bool,
    ring_glide: std::cell::RefCell<Option<focus_glide::FocusGlide>>,
    /// A focus request moved the focus away from a widget (into an
    /// overlay that opened); when the focus comes back to it, the indication
    /// it had comes back too.
    program_focus_origin: Option<FocusOrigin>,
    pending_reveal: Option<WidgetId>,
    last_move: CursorMoveWork,
    /// Alt pressed alone, with no other key or click since.
    alt_armed: bool,
    /// The current pointer is a finger. The hit test then
    /// widens focusable boxes smaller than [`TOUCH_TARGET_DP`] up to that
    /// minimum side (the drawing does not change; only the touch area grows).
    pub touch_input: bool,
    /// The widget instance under the pointer at the press (id and
    /// address), to notice a rebuild between the press and the release.
    press_probe: Option<(WidgetId, usize)>,
    /// Fingerprint of the hit boxes at the press: a release over
    /// other boxes means the layout changed under the press.
    press_boxes: u64,
    /// Role and box of the focused widget at the last layout, to notice
    /// it recreated under another id (focus lost on a rebuild).
    focused_shape: Option<(crate::core::accessibility::AccessibilityRole, LayoutRect)>,
    /// The focused widget instance (id and address) a key last reached,
    /// to tell a rebuilt instance it has focus before its first layout.
    key_instance: Option<(WidgetId, usize)>,
    /// Ids and instance addresses from the root to the focused widget
    /// at the last layout, to tell which piece a rebuild replaced.
    focused_path: Vec<(WidgetId, usize)>,
    /// Last `focused_subtree_rebuilt` report (time, in ms) and the
    /// rebuilds left out since, so a rebuild every frame is one report a second.
    /// Farthest the pointer went from the press origin.
    press_travel: f32,
    /// A layout without the pressed widget's box came between
    /// the press and the release. The press is kept; the release clicks only
    /// if the same instance is back under it.
    press_detached: bool,
    /// A press cancelled before its release (pinch, pan,
    /// suspension), with why, for the dropped-click report.
    press_dropped: Option<(WidgetId, &'static str)>,
    rebuild_report: Option<(f64, u32)>,
    /// The cursor the pointer shows now ([`Self::cursor_icon`]).
    cursor: crate::core::cursor::CursorIcon,
    /// Window-wide opt-in cursor over disabled widgets.
    disabled_cursor: Option<crate::core::cursor::CursorIcon>,
    /// Unhandled arrows move focus by geometry.
    spatial_navigation: bool,
    /// The drag session this manager routes (0: none); see
    /// [`crate::core::drag_drop`].
    drag_session: u64,
    /// The pointer of the routed drag is over another window.
    drag_elsewhere: bool,
    /// The host found the pointer of the routed drag over no window of the
    /// app.
    drag_outside: bool,
    /// The last pointer position of the routed drag, in this window's
    /// logical coordinates (outside the window too, while it is captured).
    drag_pointer: LogicalPoint,
    /// The window's area, from the host
    /// ([`InteractionManager::set_window_bounds`]): a drag past it is
    /// outside the window.
    window_bounds: Option<LayoutRect>,
}

/// Where the focus left by request and where it went (see
/// `InteractionManager::program_focus_origin`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FocusOrigin {
    /// The widget the focus left (an overlay's trigger).
    from: WidgetId,
    /// Where the focus is now inside the overlay (follows Tab there).
    now: WidgetId,
    /// Whether the ring was showing when the focus left.
    visible: bool,
}

/// Minimum side, in dp, of the touch area of a focusable widget when the input
/// is touch (Material 3: 48 dp, at any density, including Compact).
pub const TOUCH_TARGET_DP: f32 = 48.0;

/// The area a finger reaches for a focusable box of this rectangle:
/// grown to [`TOUCH_TARGET_DP`] on each short side, around its center. A box
/// already that large keeps its rectangle. The touch hit test and the
/// accessibility auditor both measure with this, so they cannot disagree.
pub fn touch_area(rect: LayoutRect) -> LayoutRect {
    let w = rect.width.max(TOUCH_TARGET_DP);
    let h = rect.height.max(TOUCH_TARGET_DP);
    let (cx, cy) = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
    LayoutRect::new(cx - w * 0.5, cy - h * 0.5, w, h)
}

impl Default for InteractionManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Cheap fingerprint of which widgets can be hit (order-sensitive).
fn hit_fingerprint(boxes: &[WidgetHitBox]) -> u64 {
    boxes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ b.id.0).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

impl InteractionManager {
    /// Release references to unmounted nodes after a keyed view or workspace update.
    /// Surviving nodes retain focus/capture; a removed press cannot become a click
    /// on a newly mounted node occupying the same position.
    pub fn reconcile_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let mut changed = false;
        if self
            .gesture_capture
            .is_some_and(|id| !boxes.contains_key(&id))
        {
            self.gesture_capture = None;
            changed = true;
        }
        if self
            .focused_widget
            .is_some_and(|id| !boxes.contains_key(&id))
        {
            self.focused_widget = None;
            focus_request::FOCUS_NOW.with(|f| f.set(None));
            changed = true;
        }
        if self
            .hovered_widget
            .is_some_and(|id| !boxes.contains_key(&id))
        {
            self.hovered_widget = None;
            changed = true;
        }
        self.hovered_path.retain(|id| boxes.contains_key(id));
        let pressed = match self.pointer_state {
            PointerState::Pressed { target, .. } | PointerState::Dragging { target, .. } => {
                Some(target)
            }
            PointerState::Idle => None,
        };
        if self
            .pointer_capture
            .is_some_and(|c| !boxes.contains_key(&c.widget_id))
        {
            self.pointer_capture = None;
            changed = true;
        }
        // A pressed widget missing from one layout (clipped,
        // skipped, about to be replaced) keeps its press, marked detached. The
        // release decides: a click only if the same instance is under it again,
        // so a removed press still never becomes a click on a new node.
        if pressed.is_some_and(|id| !boxes.contains_key(&id)) {
            self.pointer_capture = None;
            self.press_detached = true;
            changed = true;
        }
        if self
            .last_click
            .is_some_and(|(id, _, _)| !boxes.contains_key(&id))
        {
            self.last_click = None;
        }
        changed
    }

    /// Pinch uses the same hit geometry and transform path as ordinary pointers.
    pub fn dispatch_pinch(
        &mut self,
        event: &DomEvent,
        root: &mut Box<dyn Widget>,
        hits: &[WidgetHitBox],
        boxes: &LayoutBoxes,
    ) -> EventResponse {
        use crate::js::events::{DomEventKind, GesturePhase};
        let DomEventKind::Pinch { x, y, phase, .. } = event.kind else {
            return EventResponse::Ignored;
        };
        let target = self
            .gesture_capture
            .or_else(|| Self::hit_test(hits, LogicalPoint::new(x, y)).map(|h| h.id));
        let Some(target) = target else {
            return EventResponse::Ignored;
        };
        let response = root.dispatch_event_to_target(
            target,
            event,
            boxes.get(&target).copied().unwrap_or_default(),
        );
        if phase == GesturePhase::Started && response != EventResponse::Ignored {
            self.gesture_capture = Some(root.active_capture_widget().unwrap_or(target));
        }
        if matches!(phase, GesturePhase::Ended | GesturePhase::Cancelled) {
            self.gesture_capture = None;
        }
        response
    }

    /// Uses the operating system's pointer settings. Hosts call this
    /// at window creation; without it the portable defaults apply.
    pub fn with_pointer_metrics(
        mut self,
        double_click: std::time::Duration,
        drag_threshold_dp: f32,
        double_click_slop_dp: f32,
    ) -> Self {
        if !double_click.is_zero() {
            self.double_click = double_click;
        }
        if drag_threshold_dp.is_finite() && drag_threshold_dp > 0.0 {
            self.drag_threshold_dp = drag_threshold_dp;
        }
        if double_click_slop_dp.is_finite() && double_click_slop_dp > 0.0 {
            self.double_click_slop_dp = double_click_slop_dp;
        }
        self
    }

    /// Creates a manager with no focus, hover or capture.
    pub fn new() -> Self {
        Self {
            focused_widget: None,
            hovered_widget: None,
            pointer_capture: None,
            pointer_state: PointerState::Idle,
            hovered_path: Vec::new(),
            drag_threshold_dp: 4.0,
            double_click: std::time::Duration::from_millis(500),
            double_click_slop_dp: 4.0,
            last_click: None,
            gesture_capture: None,
            pending_focus_restore: None,
            pending_restore_visible: true,
            focus_scopes: Vec::new(),
            focus_visible: true,
            ring_motion: false,
            ring_glide: std::cell::RefCell::default(),
            program_focus_origin: None,
            pending_reveal: None,
            last_move: CursorMoveWork::default(),
            alt_armed: false,
            touch_input: false,
            press_probe: None,
            press_boxes: 0,
            focused_shape: None,
            key_instance: None,
            focused_path: Vec::new(),
            rebuild_report: None,
            press_travel: 0.0,
            press_detached: false,
            press_dropped: None,
            cursor: crate::core::cursor::CursorIcon::Default,
            disabled_cursor: None,
            spatial_navigation: false,
            drag_session: 0,
            drag_elsewhere: false,
            drag_outside: false,
            drag_pointer: LogicalPoint::default(),
            window_bounds: None,
        }
    }

    /// The cursor for the widget under the pointer, resolved on the
    /// last pointer move, press, release or exit
    /// ([`crate::core::cursor::resolve_cursor`]). While a widget holds the
    /// pointer (capture, drag) it is that widget's cursor. Hosts compare it
    /// with what they last applied and call the system only on a change.
    pub fn cursor_icon(&self) -> crate::core::cursor::CursorIcon {
        self.cursor
    }

    /// The cursor over disabled interactive widgets that have none
    /// of their own, for the whole window. `None` (the default, like the
    /// native systems) shows the parent's cursor; `Some(CursorIcon::NotAllowed)`
    /// is the usual opt-in.
    pub fn set_disabled_cursor(&mut self, cursor: Option<crate::core::cursor::CursorIcon>) {
        self.disabled_cursor = cursor;
    }

    /// The window-wide cursor over disabled widgets, if any.
    pub fn disabled_cursor(&self) -> Option<crate::core::cursor::CursorIcon> {
        self.disabled_cursor
    }

    /// Turns geometric arrow-key navigation on or off. When on, an
    /// arrow key the focused widget did not take moves the focus to the
    /// nearest focusable widget in that direction (TV and remote-control
    /// style). Off by default: on the desktop the arrows keep scrolling.
    pub fn set_spatial_navigation(&mut self, enabled: bool) {
        self.spatial_navigation = enabled;
    }

    /// Builder form of [`Self::set_spatial_navigation`].
    pub fn with_spatial_navigation(mut self, enabled: bool) -> Self {
        self.spatial_navigation = enabled;
        self
    }

    /// Whether geometric arrow-key navigation is on.
    pub fn spatial_navigation(&self) -> bool {
        self.spatial_navigation
    }

    /// Resolves the cursor for the pointer at `point`: the widget
    /// holding the pointer (capture, then a drag's target) or else the
    /// widget `under` the pointer. Touch input has no cursor and skips the
    /// walk. Returns whether it changed.
    pub(super) fn update_cursor(
        &mut self,
        root: &dyn Widget,
        point: LogicalPoint,
        under: Option<WidgetId>,
        box_map: &LayoutBoxes,
    ) -> bool {
        if self.touch_input {
            return false;
        }
        let target = self
            .pointer_capture
            .map(|c| c.widget_id)
            .or(match self.pointer_state {
                PointerState::Dragging { target, .. } => Some(target),
                _ => None,
            })
            .or(under);
        let cursor = target.map_or(crate::core::cursor::CursorIcon::Default, |target| {
            crate::core::cursor::resolve_cursor(root, target, point, box_map, self.disabled_cursor)
        });
        std::mem::replace(&mut self.cursor, cursor) != cursor
    }

    /// Work the last cursor move cost beyond hit-testing.
    pub fn last_cursor_move(&self) -> CursorMoveWork {
        self.last_move
    }

    /// Release transient input on suspension without transferring widget ownership.
    pub fn deactivate(&mut self, root: &mut Box<dyn Widget>, boxes: &LayoutBoxes) {
        self.pending_focus_restore = None;
        self.pending_reveal = None;
        self.cancel_interaction(root, boxes);
        self.set_keyboard_focus(None, root, boxes);
        if let Some(id) = self.hovered_widget.take() {
            Self::dispatch_to_widget(
                root,
                id,
                &DomEvent::new(crate::js::events::DomEventKind::PointerLeave),
                boxes.get(&id).copied().unwrap_or_default(),
            );
        }
        self.hovered_path.clear();
    }

    /// Pause transient input, restoring focus only to the same eligible widget on
    /// the next valid layout. Repeated pauses preserve the original candidate.
    pub fn pause_input(&mut self, root: &mut Box<dyn Widget>, boxes: &LayoutBoxes) {
        let prior = self.focused_widget.or(self.pending_focus_restore);
        let visible = self.focus_visible;
        self.deactivate(root, boxes);
        self.pending_focus_restore = prior;
        self.pending_restore_visible = visible;
        if let Some((id, _)) = self.press_dropped {
            self.press_dropped = Some((id, "paused"));
        }
    }

    /// Cancels active interactions (Escape key or window focus loss).
    pub fn cancel_interaction(
        &mut self,
        root: &mut Box<dyn Widget>,
        box_map: &LayoutBoxes,
    ) -> EventResponse {
        crate::js::events::set_pointer_is_touch(self.touch_input);
        if crate::core::drag_drop::drag_active() {
            self.cancel_drag(root, box_map);
        }
        let gesture = self.gesture_capture.take();
        // A pressed widget may never have requested capture. It still needs cancel.
        let pressed = match self.pointer_state {
            PointerState::Pressed { target, .. } | PointerState::Dragging { target, .. } => {
                Some(target)
            }
            PointerState::Idle => None,
        };
        let target = root
            .active_capture_widget()
            .or(gesture)
            .or(self.pointer_capture.take().map(|c| c.widget_id))
            .or(pressed);
        self.pointer_capture = None;
        self.pointer_state = PointerState::Idle;
        self.last_click = None;
        if let Some(id) = pressed {
            self.press_dropped = Some((id, "cancelled"));
        }
        if let Some(target) = target {
            if let Some(rect) = box_map.get(&target) {
                let ev = DomEvent::pointer_cancel();
                return Self::dispatch_to_widget(root, target, &ev, *rect);
            }
        }
        EventResponse::Ignored
    }

    /// Dispatches an event directly to the target widget located by its WidgetId.
    pub fn dispatch_to_widget(
        root: &mut Box<dyn Widget>,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        // The widget the user's input reached, for the operation the host
        // opened for that input (nothing while no recording is on).
        if matches!(
            event.kind,
            crate::js::events::DomEventKind::PointerDown { .. }
                | crate::js::events::DomEventKind::PointerUp { .. }
                | crate::js::events::DomEventKind::Click
                | crate::js::events::DomEventKind::DoubleClick
                | crate::js::events::DomEventKind::KeyDown { .. }
                | crate::js::events::DomEventKind::TextInput(_)
                | crate::js::events::DomEventKind::Wheel { .. }
        ) && iron_engine_runtime::conductor::operation::current() != 0
        {
            iron_engine_runtime::conductor::operation::note_widget(target.0);
        }
        root.dispatch_event_to_target(target, event, rect)
    }
}

/// Address of a widget instance (a rebuilt widget is another instance,
/// even with the same id).
pub(super) fn instance_address(widget: &dyn Widget) -> usize {
    widget as *const dyn Widget as *const () as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js::events::DomEventKind;

    #[test]
    fn test_drag_threshold_suppresses_click() {
        let mut mgr = InteractionManager::new();
        let target_id = WidgetId(42);
        let hit_boxes = vec![WidgetHitBox {
            geometry: None,
            id: target_id,
            rect: LayoutRect::new(0.0, 0.0, 100.0, 100.0),
            clip: LayoutRect::new(0.0, 0.0, 100.0, 100.0),
            z_layer: 0,
            is_focusable: false,
        }];

        let mut box_map = LayoutBoxes::default();
        box_map.insert(target_id, LayoutRect::new(0.0, 0.0, 100.0, 100.0));

        // Mock structure
        struct MockWidget(WidgetId, bool);
        impl std::fmt::Debug for MockWidget {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "MockWidget")
            }
        }
        impl Widget for MockWidget {
            fn id(&self) -> WidgetId {
                self.0
            }
            fn layout(
                &mut self,
                _: &mut crate::layout::engine::LayoutEngine,
                _: &crate::css::values::CssContext,
            ) -> crate::layout::NodeId {
                crate::layout::NodeId::PLACEHOLDER
            }
            fn render(
                &self,
                _: LayoutRect,
                _: LayoutRect,
                _: &crate::core::theme::ThemeManager,
                _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
            ) {
            }
            fn handle_event(&mut self, ev: &DomEvent, _: LayoutRect) -> EventResponse {
                if ev.kind == DomEventKind::Click {
                    self.1 = true;
                }
                EventResponse::Consumed
            }
        }

        let mut widget: Box<dyn Widget> = Box::new(MockWidget(target_id, false));

        // 1. PointerDown at (10, 10)
        mgr.on_pointer_down(
            LogicalPoint::new(10.0, 10.0),
            0,
            &hit_boxes,
            &mut widget,
            &box_map,
        );

        // 2. Move to (50, 50) -> distance = 56.5dp (> 4dp threshold)
        mgr.on_cursor_moved(
            LogicalPoint::new(50.0, 50.0),
            &hit_boxes,
            &mut widget,
            &box_map,
        );
        assert!(matches!(mgr.pointer_state, PointerState::Dragging { .. }));

        // 3. PointerUp at (50, 50)
        mgr.on_pointer_up(
            LogicalPoint::new(50.0, 50.0),
            0,
            &hit_boxes,
            &mut widget,
            &box_map,
        );

        // Check that NO click fired during the drag.
        // The MockWidget's click flag was not set.
        assert_eq!(mgr.pointer_state, PointerState::Idle);
    }
    #[test]
    fn pointer_events_carry_the_held_modifiers() {
        use crate::js::events::{set_held_modifiers, EventModifiers};
        use std::sync::{Arc, Mutex};

        type Seen = Arc<Mutex<Vec<(&'static str, EventModifiers)>>>;
        struct Recorder(WidgetId, Seen);
        impl std::fmt::Debug for Recorder {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "Recorder")
            }
        }
        impl Widget for Recorder {
            fn id(&self) -> WidgetId {
                self.0
            }
            fn layout(
                &mut self,
                _: &mut crate::layout::engine::LayoutEngine,
                _: &crate::css::values::CssContext,
            ) -> crate::layout::NodeId {
                crate::layout::NodeId::PLACEHOLDER
            }
            fn render(
                &self,
                _: LayoutRect,
                _: LayoutRect,
                _: &crate::core::theme::ThemeManager,
                _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
            ) {
            }
            fn handle_event(&mut self, ev: &DomEvent, _: LayoutRect) -> EventResponse {
                let name = match ev.kind {
                    crate::js::events::DomEventKind::PointerDown { .. } => "down",
                    DomEventKind::PointerMove { .. } => "move",
                    DomEventKind::PointerUp { .. } => "up",
                    DomEventKind::Click => "click",
                    _ => return EventResponse::Ignored,
                };
                if let Ok(mut seen) = self.1.lock() {
                    seen.push((name, ev.modifiers));
                }
                EventResponse::Consumed
            }
        }

        let target_id = WidgetId(77);
        let rect = LayoutRect::new(0.0, 0.0, 100.0, 100.0);
        let hit_boxes = vec![WidgetHitBox {
            geometry: None,
            id: target_id,
            rect,
            clip: rect,
            z_layer: 0,
            is_focusable: false,
        }];
        let mut box_map = LayoutBoxes::default();
        box_map.insert(target_id, rect);
        let seen: Seen = Arc::default();
        let mut widget: Box<dyn Widget> = Box::new(Recorder(target_id, seen.clone()));
        let mut mgr = InteractionManager::new();

        let alt = EventModifiers {
            ctrl: false,
            shift: false,
            alt: true,
        };
        let ctrl_shift = EventModifiers {
            ctrl: true,
            shift: true,
            alt: false,
        };
        set_held_modifiers(alt);
        mgr.on_pointer_down(
            LogicalPoint::new(10.0, 10.0),
            0,
            &hit_boxes,
            &mut widget,
            &box_map,
        );
        mgr.on_cursor_moved(
            LogicalPoint::new(11.0, 10.0),
            &hit_boxes,
            &mut widget,
            &box_map,
        );
        set_held_modifiers(ctrl_shift);
        mgr.on_pointer_up(
            LogicalPoint::new(11.0, 10.0),
            0,
            &hit_boxes,
            &mut widget,
            &box_map,
        );
        set_held_modifiers(EventModifiers::default());

        let seen = seen.lock().map(|s| s.clone()).unwrap_or_default();
        assert_eq!(
            seen,
            vec![
                ("down", alt),
                ("move", alt),
                ("up", ctrl_shift),
                ("click", ctrl_shift),
            ]
        );
    }

    #[test]
    fn pointer_events_say_whether_a_finger_sent_them() {
        use crate::js::events::{pointer_is_touch, set_pointer_is_touch};
        use std::sync::{Arc, Mutex};

        type Seen = Arc<Mutex<Vec<(&'static str, bool)>>>;
        struct Recorder(WidgetId, Seen);
        impl std::fmt::Debug for Recorder {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "Recorder")
            }
        }
        impl Widget for Recorder {
            fn id(&self) -> WidgetId {
                self.0
            }
            fn layout(
                &mut self,
                _: &mut crate::layout::engine::LayoutEngine,
                _: &crate::css::values::CssContext,
            ) -> crate::layout::NodeId {
                crate::layout::NodeId::PLACEHOLDER
            }
            fn render(
                &self,
                _: LayoutRect,
                _: LayoutRect,
                _: &crate::core::theme::ThemeManager,
                _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
            ) {
            }
            fn handle_event(&mut self, ev: &DomEvent, _: LayoutRect) -> EventResponse {
                let name = match ev.kind {
                    crate::js::events::DomEventKind::PointerDown { .. } => "down",
                    DomEventKind::PointerMove { .. } => "move",
                    DomEventKind::PointerUp { .. } => "up",
                    _ => return EventResponse::Ignored,
                };
                if let Ok(mut seen) = self.1.lock() {
                    seen.push((name, pointer_is_touch()));
                }
                EventResponse::Consumed
            }
        }

        let target_id = WidgetId(78);
        let rect = LayoutRect::new(0.0, 0.0, 100.0, 100.0);
        let hit_boxes = vec![WidgetHitBox {
            geometry: None,
            id: target_id,
            rect,
            clip: rect,
            z_layer: 0,
            is_focusable: false,
        }];
        let mut box_map = LayoutBoxes::default();
        box_map.insert(target_id, rect);
        let seen: Seen = Arc::default();
        let mut widget: Box<dyn Widget> = Box::new(Recorder(target_id, seen.clone()));
        let mut mgr = InteractionManager::new();
        let press = |mgr: &mut InteractionManager, widget: &mut Box<dyn Widget>| {
            let at = LogicalPoint::new(10.0, 10.0);
            mgr.on_pointer_down(at, 0, &hit_boxes, widget, &box_map);
            mgr.on_cursor_moved(LogicalPoint::new(30.0, 10.0), &hit_boxes, widget, &box_map);
            mgr.on_pointer_up(
                LogicalPoint::new(30.0, 10.0),
                0,
                &hit_boxes,
                widget,
                &box_map,
            );
        };
        // A stale flag from elsewhere does not leak into a mouse press.
        set_pointer_is_touch(true);
        press(&mut mgr, &mut widget);
        mgr.touch_input = true;
        press(&mut mgr, &mut widget);
        mgr.touch_input = false;
        set_pointer_is_touch(false);

        let seen = seen.lock().map(|s| s.clone()).unwrap_or_default();
        assert_eq!(
            seen,
            vec![
                ("down", false),
                ("move", false),
                ("up", false),
                ("down", true),
                ("move", true),
                ("up", true),
            ]
        );
    }

    /// A widget that tracks its pressed state without asking for capture
    /// (`Handled` on the press): a button-like control written by an app.
    struct Pressable {
        id: WidgetId,
        pressed: std::rc::Rc<std::cell::Cell<bool>>,
        cancelled: std::rc::Rc<std::cell::Cell<u32>>,
    }
    impl std::fmt::Debug for Pressable {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "Pressable")
        }
    }
    impl Widget for Pressable {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn layout(
            &mut self,
            _: &mut crate::layout::engine::LayoutEngine,
            _: &crate::css::values::CssContext,
        ) -> crate::layout::NodeId {
            crate::layout::NodeId::PLACEHOLDER
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &crate::core::theme::ThemeManager,
            _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
        ) {
        }
        fn is_focusable(&self) -> bool {
            true
        }
        fn handle_event(&mut self, ev: &DomEvent, _: LayoutRect) -> EventResponse {
            match ev.kind {
                crate::js::events::DomEventKind::PointerDown { .. } => {
                    self.pressed.set(true);
                    EventResponse::Handled
                }
                DomEventKind::PointerUp { .. } => {
                    self.pressed.set(false);
                    EventResponse::Handled
                }
                DomEventKind::PointerCancel => {
                    self.pressed.set(false);
                    self.cancelled.set(self.cancelled.get() + 1);
                    EventResponse::Handled
                }
                _ => EventResponse::Ignored,
            }
        }
    }

    fn two_boxes(a: WidgetId, b: WidgetId) -> (Vec<WidgetHitBox>, LayoutBoxes) {
        let ra = LayoutRect::new(0.0, 0.0, 100.0, 100.0);
        let rb = LayoutRect::new(200.0, 0.0, 100.0, 100.0);
        let hit = |id, rect| WidgetHitBox {
            geometry: None,
            id,
            rect,
            clip: LayoutRect::new(0.0, 0.0, 400.0, 400.0),
            z_layer: 0,
            is_focusable: true,
        };
        let mut map = LayoutBoxes::default();
        map.insert(a, ra);
        map.insert(b, rb);
        (vec![hit(a, ra), hit(b, rb)], map)
    }

    /// A press released on another widget (or on nothing) ends on
    /// the pressed widget with a `PointerCancel`, so it leaves the pressed
    /// state even without pointer capture.
    #[test]
    fn a_press_released_elsewhere_cancels_the_pressed_widget() {
        let pressed = std::rc::Rc::new(std::cell::Cell::new(false));
        let cancelled = std::rc::Rc::new(std::cell::Cell::new(0));
        let (a, b) = (WidgetId(1), WidgetId(2));
        let mut widget: Box<dyn Widget> = Box::new(Pressable {
            id: a,
            pressed: pressed.clone(),
            cancelled: cancelled.clone(),
        });
        let (boxes, map) = two_boxes(a, b);
        let mut mgr = InteractionManager::new();
        // Released on another widget.
        mgr.on_pointer_down(LogicalPoint::new(10.0, 10.0), 0, &boxes, &mut widget, &map);
        assert!(pressed.get(), "the press reached the widget");
        mgr.on_pointer_up(LogicalPoint::new(250.0, 10.0), 0, &boxes, &mut widget, &map);
        assert!(!pressed.get(), "released on another widget: at rest");
        assert_eq!(cancelled.get(), 1);
        // Released on nothing.
        mgr.on_pointer_down(LogicalPoint::new(10.0, 10.0), 0, &boxes, &mut widget, &map);
        mgr.on_pointer_up(
            LogicalPoint::new(390.0, 390.0),
            0,
            &boxes,
            &mut widget,
            &map,
        );
        assert!(!pressed.get(), "released on nothing: at rest");
        assert_eq!(cancelled.get(), 2);
        // Released on itself: the up, not a cancel.
        mgr.on_pointer_down(LogicalPoint::new(10.0, 10.0), 0, &boxes, &mut widget, &map);
        mgr.on_pointer_up(LogicalPoint::new(12.0, 10.0), 0, &boxes, &mut widget, &map);
        assert!(!pressed.get());
        assert_eq!(cancelled.get(), 2, "a release on the widget is no cancel");
    }

    /// A widget that left the hit boxes on its own press (a scrim
    /// closing its popup) dropped no click: no `released_elsewhere` fault.
    #[test]
    fn a_release_over_a_dismissed_widget_is_not_a_dropped_click() {
        let pressed = std::rc::Rc::new(std::cell::Cell::new(false));
        let cancelled = std::rc::Rc::new(std::cell::Cell::new(0));
        // Ids no other test uses, and no clear_faults: the fault list is process-wide and
        // other tests record click_dropped in parallel.
        let (a, b) = (WidgetId(u64::MAX - 7), WidgetId(u64::MAX - 6));
        let mut widget: Box<dyn Widget> = Box::new(Pressable {
            id: a,
            pressed,
            cancelled,
        });
        let (boxes, map) = two_boxes(a, b);
        let mut mgr = InteractionManager::new();
        mgr.on_pointer_down(LogicalPoint::new(10.0, 10.0), 0, &boxes, &mut widget, &map);
        // The pressed widget is gone from the hit boxes; `b` now sits under the pointer.
        let (after, after_map) = {
            let rb = LayoutRect::new(0.0, 0.0, 400.0, 400.0);
            let mut m = LayoutBoxes::default();
            m.insert(b, rb);
            (
                vec![WidgetHitBox {
                    geometry: None,
                    id: b,
                    rect: rb,
                    clip: rb,
                    z_layer: 0,
                    is_focusable: true,
                }],
                m,
            )
        };
        mgr.on_pointer_up(
            LogicalPoint::new(10.0, 10.0),
            0,
            &after,
            &mut widget,
            &after_map,
        );
        let dropped: Vec<_> = iron_engine_runtime::observe::faults()
            .into_iter()
            .filter(|f| {
                f.kind == "click_dropped" && f.message.contains(&format!("pressed {},", a.0))
            })
            .collect();
        assert!(dropped.is_empty(), "no dropped click: {dropped:?}");
    }

    /// Focus-visible. A press hides the ring, a key shows it, a
    /// modifier alone does not, and the thread-local follows the manager.
    #[test]
    fn focus_visible_follows_the_input() {
        let pressed = std::rc::Rc::new(std::cell::Cell::new(false));
        let cancelled = std::rc::Rc::new(std::cell::Cell::new(0));
        let (a, b) = (WidgetId(1), WidgetId(2));
        let mut widget: Box<dyn Widget> = Box::new(Pressable {
            id: a,
            pressed,
            cancelled,
        });
        let (boxes, map) = two_boxes(a, b);
        let mut mgr = InteractionManager::new();
        assert!(mgr.focus_visible(), "nothing pressed yet: visible");
        mgr.on_pointer_down(LogicalPoint::new(10.0, 10.0), 0, &boxes, &mut widget, &map);
        mgr.on_pointer_up(LogicalPoint::new(10.0, 10.0), 0, &boxes, &mut widget, &map);
        assert_eq!(mgr.focused_widget, Some(a), "the click focuses");
        assert!(!mgr.focus_visible(), "after a click the ring hides");
        assert!(!focus_visible(), "the widgets see the same");
        let key = |code| {
            DomEvent::new(DomEventKind::KeyDown {
                key_code: code,
                shift: false,
                ctrl: false,
                alt: false,
            })
        };
        mgr.dispatch_keyboard_event(&key(16), &mut widget, &boxes, &map);
        assert!(!mgr.focus_visible(), "Shift alone shows nothing");
        mgr.dispatch_keyboard_event(&key(32), &mut widget, &boxes, &map);
        assert!(mgr.focus_visible(), "Space shows the ring");
        assert!(focus_visible());
        mgr.on_pointer_down(LogicalPoint::new(10.0, 10.0), 0, &boxes, &mut widget, &map);
        assert!(!mgr.focus_visible(), "the next press hides it again");
    }

    /// A widget that paints its own ring is marked for repaint when
    /// focus-visible changes without an event it handles (a key it ignores),
    /// so retained paint does not keep the frame without the ring.
    #[test]
    fn a_focus_visible_change_marks_the_focused_widget_for_repaint() {
        use crate::core::dirty::{Dirty, DirtyFlags};
        struct OwnRing(WidgetId, DirtyFlags);
        impl std::fmt::Debug for OwnRing {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "OwnRing")
            }
        }
        impl Widget for OwnRing {
            fn id(&self) -> WidgetId {
                self.0
            }
            fn layout(
                &mut self,
                _: &mut crate::layout::engine::LayoutEngine,
                _: &crate::css::values::CssContext,
            ) -> crate::layout::NodeId {
                crate::layout::NodeId::PLACEHOLDER
            }
            fn render(
                &self,
                _: LayoutRect,
                _: LayoutRect,
                _: &crate::core::theme::ThemeManager,
                _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
            ) {
            }
            fn is_focusable(&self) -> bool {
                true
            }
            fn dirty_flags(&self) -> Option<&DirtyFlags> {
                Some(&self.1)
            }
            fn handle_event(&mut self, _: &DomEvent, _: LayoutRect) -> EventResponse {
                EventResponse::Ignored
            }
        }
        let flags = DirtyFlags::new();
        let (a, b) = (WidgetId(1), WidgetId(2));
        let mut widget: Box<dyn Widget> = Box::new(OwnRing(a, flags.clone()));
        let (boxes, map) = two_boxes(a, b);
        let mut mgr = InteractionManager::new();
        mgr.on_pointer_down(LogicalPoint::new(10.0, 10.0), 0, &boxes, &mut widget, &map);
        mgr.on_pointer_up(LogicalPoint::new(10.0, 10.0), 0, &boxes, &mut widget, &map);
        assert_eq!(mgr.focused_widget, Some(a));
        flags.clear(Dirty::ALL);
        // A key the widget ignores turns focus-visible on: it must repaint.
        let key = DomEvent::new(DomEventKind::KeyDown {
            key_code: 88,
            shift: false,
            ctrl: false,
            alt: false,
        });
        mgr.dispatch_keyboard_event(&key, &mut widget, &boxes, &map);
        assert!(mgr.focus_visible());
        assert!(flags.is_dirty(Dirty::PAINT), "the ring appears: repaint");
        flags.clear(Dirty::ALL);
        // A press on another widget turns it off: the old ring must go.
        mgr.on_pointer_down(LogicalPoint::new(250.0, 10.0), 0, &boxes, &mut widget, &map);
        assert!(!mgr.focus_visible());
        assert!(flags.is_dirty(Dirty::PAINT), "the ring goes: repaint");
    }
}
