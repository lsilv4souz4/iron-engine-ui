//! # W3C DOM Event Model
//!
//! Implementation with Capture, Target and Bubble phases, allowing
//! propagation stopping (stopPropagation) and default action prevention (preventDefault).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Phase of an event in the DOM propagation model.
pub enum EventPhase {
    /// Event is not being dispatched.
    None,
    /// Capture phase, moving down toward the target.
    Capturing,
    /// Event is at its target.
    AtTarget,
    /// Bubble phase, moving up from the target.
    Bubbling,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Phase of a gesture.
pub enum GesturePhase {
    /// Gesture started.
    Started,
    /// Gesture moved.
    Moved,
    /// Gesture ended.
    Ended,
    /// Gesture was cancelled.
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
/// Kind of event and its payload.
pub enum DomEventKind {
    /// Incremental scale ratio (1.0 is unchanged), in logical coordinates.
    Pinch {
        /// Incremental scale ratio (1.0 is unchanged), in logical coordinates.
        scale: f32,
        /// Horizontal focal point of the pinch, in logical coordinates.
        x: f32,
        /// Vertical focal point of the pinch, in logical coordinates.
        y: f32,
        /// Phase of the pinch gesture.
        phase: GesturePhase,
    },
    /// Pointer button was pressed.
    PointerDown {
        /// Horizontal pointer position, in logical coordinates.
        x: f32,
        /// Vertical pointer position, in logical coordinates.
        y: f32,
        /// Pointer button that was pressed.
        button: u32,
    },
    /// A pointer button was pressed outside the area this widget watches
    /// with [`crate::core::interaction::watch_outside_press`]. Sent before
    /// the press is dispatched; the response never stops the press, which
    /// still reaches the widget under the pointer (a non-modal surface closes
    /// here and lets the press through).
    PointerDownOutside {
        /// Horizontal pointer position, in logical coordinates.
        x: f32,
        /// Vertical pointer position, in logical coordinates.
        y: f32,
        /// Pointer button that was pressed.
        button: u32,
    },
    /// Pointer moved.
    PointerMove {
        /// Horizontal pointer position, in logical coordinates.
        x: f32,
        /// Vertical pointer position, in logical coordinates.
        y: f32,
    },
    /// Pointer button was released.
    PointerUp {
        /// Horizontal pointer position, in logical coordinates.
        x: f32,
        /// Vertical pointer position, in logical coordinates.
        y: f32,
        /// Pointer button that was released.
        button: u32,
    },
    /// Pointer entered the element.
    PointerEnter,
    /// Pointer left the element.
    PointerLeave,
    /// Pointer interaction was cancelled.
    PointerCancel,
    /// Double click.
    DoubleClick,
    /// Mouse wheel or touchpad scroll, signed like a finger that drags the
    /// content: a component reads it with [`DomEventKind::wheel_travel`].
    Wheel {
        /// Horizontal scroll delta: negative scrolls to the right.
        delta_x: f32,
        /// Vertical scroll delta: negative scrolls down, toward the end.
        delta_y: f32,
    },
    /// A touch pan or a trackpad gesture that scrolled ended (the
    /// finger lifted). A broadcast: scroll views answer
    /// `Ignored`, so the dispatch walk reaches every one of them; each
    /// releases its overscroll and the one that moved last flings with this
    /// speed.
    ScrollEnd {
        /// Horizontal finger speed in dp/s, signed like `Wheel::delta_x`.
        velocity_x: f32,
        /// Vertical finger speed in dp/s, signed like `Wheel::delta_y` (a
        /// finger moving down is positive).
        velocity_y: f32,
    },
    /// Key was pressed.
    KeyDown {
        /// Platform key code.
        key_code: u32,
        /// Shift was held.
        shift: bool,
        /// Primary shortcut modifier: Ctrl on Windows and Linux, Ctrl or Cmd
        /// on macOS, so shortcuts written as ctrl+W work everywhere.
        ctrl: bool,
        /// Alt was held.
        alt: bool,
    },
    /// Key was released.
    KeyUp {
        /// Platform key code.
        key_code: u32,
    },
    /// A drag session is over this widget or one of its descendants; sent
    /// on every move while a drag is active. A widget that takes the payload
    /// answers with `core::drag_drop::accept_drag` and a response other than
    /// `Ignored`. The payload is read from the session, not from the event.
    DragOver,
    /// The drag session chose this widget as its target.
    DragEnter,
    /// This widget is no longer the target of the drag session.
    DragLeave,
    /// The payload of the drag session was released on this widget, its
    /// current target.
    Drop,
    /// Sent to the source of a drag session when it ends. Exactly one of
    /// three outcomes: a target took the payload (`dropped`), the drag was
    /// cancelled (`cancelled`: Escape, a cancelled pointer, its window lost
    /// the focus or was hidden), or the payload was released where no
    /// target took it (neither; `outside` then says whether that was outside
    /// every window of the app).
    DragEnd {
        /// A target took the payload.
        dropped: bool,
        /// Where the payload was released: the screen position of the
        /// release, in the logical coordinates of the source's window (it
        /// may lie outside that window). By keyboard, where the preview
        /// rested.
        position: crate::core::coords::LogicalPoint,
        /// The release was outside every window of the app (a panel torn
        /// off into a window of its own). Never set for a drop or a cancel.
        outside: bool,
        /// The drag was cancelled.
        cancelled: bool,
    },
    /// Text was typed.
    TextInput(String),
    /// Programmatic assistive action validated by the host, not an IME commit.
    AccessibilitySetValue(String),
    /// Accessibility request to change the text selection.
    AccessibilitySetSelection {
        /// Anchor index of the selection, in flat text positions.
        anchor: usize,
        /// Focus index of the selection, in flat text positions.
        focus: usize,
    },
    /// Input method preedit text and optional selection range inside it.
    ImePreedit(String, Option<(usize, usize)>),
    /// Element gained focus.
    Focus,
    /// Element lost focus.
    Blur,
    /// Click.
    Click,
    /// Action on a semantic child owned by a composite widget. The native host
    /// validates scope, ownership and enabled state before dispatching it.
    AccessibilityItem {
        /// Target semantic child of a composite widget.
        target: crate::core::widget::WidgetId,
        /// Whether to activate the child (not only focus it).
        activate: bool,
    },
    /// Custom event named by the application.
    Custom(&'static str),
}

/// Modifier keys held when a pointer, wheel or key event happened. `ctrl` is the
/// platform action modifier (Cmd on macOS, Ctrl elsewhere).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EventModifiers {
    /// Ctrl or the platform action modifier (Cmd on macOS).
    pub ctrl: bool,
    /// Shift.
    pub shift: bool,
    /// Alt.
    pub alt: bool,
}

/// Event with propagation state in the W3C DOM style.
#[derive(Debug, Clone, PartialEq)]
pub struct DomEvent {
    /// Kind of event and its payload.
    pub kind: DomEventKind,
    /// Modifier keys held when the event happened.
    pub modifiers: EventModifiers,
    /// Propagation phase of the event.
    pub phase: EventPhase,
    /// Horizontal coordinate in client space, in logical pixels.
    pub client_x: f32,
    /// Vertical coordinate in client space, in logical pixels.
    pub client_y: f32,
    /// True after `stop_propagation`.
    pub propagation_stopped: bool,
    /// True after `prevent_default`.
    pub default_prevented: bool,
}

impl DomEventKind {
    /// How far a wheel turn moves a scroll offset, as (right, down) in dp:
    /// positive goes toward the end of the content. `None` for any other
    /// event. The one place that turns the sign of the event into a
    /// direction, so every component scrolls the same way; a component that
    /// zooms goes nearer on a negative vertical travel. A delta that is not
    /// a number moves nothing.
    pub fn wheel_travel(&self) -> Option<(f32, f32)> {
        let Self::Wheel { delta_x, delta_y } = self else {
            return None;
        };
        let travel = |v: f32| if v.is_finite() { -v } else { 0.0 };
        Some((travel(*delta_x), travel(*delta_y)))
    }
}

impl DomEvent {
    /// Whether the event happens at a point, so a transform moves it.
    pub fn has_position(&self) -> bool {
        matches!(
            self.kind,
            DomEventKind::PointerDown { .. }
                | DomEventKind::PointerUp { .. }
                | DomEventKind::PointerMove { .. }
                | DomEventKind::Pinch { .. }
                | DomEventKind::Wheel { .. }
                | DomEventKind::Click
                | DomEventKind::DoubleClick
                | DomEventKind::PointerEnter
        )
    }

    /// The event in the space of content seen through a transform whose
    /// inverse is `inverse`. `None` for an event [with a
    /// position](Self::has_position) that falls behind the viewer.
    #[must_use]
    pub fn through(&self, inverse: crate::scene::Projective2) -> Option<Self> {
        let here = [self.client_x, self.client_y];
        let at = inverse.point(self.client_x, self.client_y);
        let [x, y] = at.or((!self.has_position()).then_some(here))?;
        let mut local = self.clone();
        local.client_x = x;
        local.client_y = y;
        match &mut local.kind {
            DomEventKind::PointerDown { x: ex, y: ey, .. }
            | DomEventKind::PointerUp { x: ex, y: ey, .. }
            | DomEventKind::PointerMove { x: ex, y: ey }
            | DomEventKind::Pinch { x: ex, y: ey, .. } => {
                *ex = x;
                *ey = y;
            }
            DomEventKind::Wheel { delta_x, delta_y } => {
                let here = crate::layout::LayoutRect::new(self.client_x, self.client_y, 0.0, 0.0);
                let [a, b, c, d, _, _] = inverse.affine_near(here).0;
                let (dx, dy) = (*delta_x, *delta_y);
                *delta_x = a * dx + c * dy;
                *delta_y = b * dx + d * dy;
            }
            _ => {}
        }
        Some(local)
    }

    /// The event for a panel painted through `matrix`, in the place the
    /// layout gave the panel. The event itself while the panel is there.
    pub fn placed(&self, matrix: crate::scene::Affine2) -> std::borrow::Cow<'_, Self> {
        if matrix == crate::scene::Affine2::IDENTITY {
            return std::borrow::Cow::Borrowed(self);
        }
        crate::scene::Projective2::from(matrix)
            .inverse()
            .and_then(|inverse| self.through(inverse))
            .map_or(std::borrow::Cow::Borrowed(self), std::borrow::Cow::Owned)
    }

    /// Creates an event of the given kind with zero coordinates.
    pub fn new(kind: DomEventKind) -> Self {
        let (cx, cy) = match &kind {
            DomEventKind::PointerDown { x, y, .. }
            | DomEventKind::PointerDownOutside { x, y, .. }
            | DomEventKind::PointerMove { x, y }
            | DomEventKind::PointerUp { x, y, .. } => (*x, *y),
            DomEventKind::Pinch { x, y, .. } => (*x, *y),
            _ => (0.0, 0.0),
        };

        Self {
            kind,
            modifiers: EventModifiers::default(),
            phase: EventPhase::None,
            client_x: cx,
            client_y: cy,
            propagation_stopped: false,
            default_prevented: false,
        }
    }

    /// Creates an event of the given kind at the given coordinates.
    pub fn with_coords(kind: DomEventKind, x: f32, y: f32) -> Self {
        Self {
            kind,
            modifiers: EventModifiers::default(),
            phase: EventPhase::None,
            client_x: x,
            client_y: y,
            propagation_stopped: false,
            default_prevented: false,
        }
    }

    /// The same event with the modifiers held while it happened.
    pub fn with_modifiers(mut self, ctrl: bool, shift: bool, alt: bool) -> Self {
        self.modifiers = EventModifiers { ctrl, shift, alt };
        self
    }

    /// The same event stamped with [`held_modifiers`], the state the host published last.
    /// `InteractionManager` uses it for pointer down/up/move, click and double click.
    pub fn with_held_modifiers(mut self) -> Self {
        self.modifiers = held_modifiers();
        self
    }

    /// Creates a pointer move event at the given coordinates.
    pub fn pointer_move(x: f32, y: f32) -> Self {
        Self::new(DomEventKind::PointerMove { x, y })
    }

    /// Creates a pointer down event at the given coordinates and button.
    pub fn pointer_down(x: f32, y: f32, button: u32) -> Self {
        Self::new(DomEventKind::PointerDown { x, y, button })
    }

    /// Creates a press-outside event (see [`DomEventKind::PointerDownOutside`]).
    pub fn pointer_down_outside(x: f32, y: f32, button: u32) -> Self {
        Self::new(DomEventKind::PointerDownOutside { x, y, button })
    }

    /// Creates a pointer up event at the given coordinates and button.
    pub fn pointer_up(x: f32, y: f32, button: u32) -> Self {
        Self::new(DomEventKind::PointerUp { x, y, button })
    }

    /// Creates a click event at the given coordinates.
    pub fn click(x: f32, y: f32) -> Self {
        Self::with_coords(DomEventKind::Click, x, y)
    }

    /// Creates a double click event at the given coordinates.
    pub fn double_click(x: f32, y: f32) -> Self {
        Self::with_coords(DomEventKind::DoubleClick, x, y)
    }

    /// Creates a pointer cancel event.
    pub fn pointer_cancel() -> Self {
        Self::new(DomEventKind::PointerCancel)
    }

    /// Stops the event from propagating to further targets.
    pub fn stop_propagation(&mut self) {
        self.propagation_stopped = true;
    }

    /// Marks the event as default-prevented.
    pub fn prevent_default(&mut self) {
        self.default_prevented = true;
    }
}

iron_thread_store::thread_store! {
    static HELD_CONTROL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static HELD: std::cell::Cell<EventModifiers> = const { std::cell::Cell::new(EventModifiers { ctrl: false, shift: false, alt: false }) };
}

/// Modifier keys held right now on the UI thread. The native host (main and
/// secondary windows) publishes it on every modifier change and `InteractionManager`
/// stamps it on the pointer events it builds, so handlers read `event.modifiers`.
pub fn held_modifiers() -> EventModifiers {
    HELD.with(std::cell::Cell::get)
}

/// The physical Control key, held right now on the UI thread. On macOS it
/// differs from [`EventModifiers::ctrl`] (the action modifier, Cmd), so text
/// fields can offer Emacs-style Ctrl+A/E/K next to Cmd shortcuts. Elsewhere
/// it is the same key as the action modifier.
pub fn held_control() -> bool {
    HELD_CONTROL.with(std::cell::Cell::get)
}

/// Called by the host when the physical Control key changes.
pub fn set_held_control(held: bool) {
    HELD_CONTROL.with(|c| c.set(held));
}

/// Called by the host when the modifier keys change; `ctrl` is the action modifier.
pub fn set_held_modifiers(modifiers: EventModifiers) {
    HELD.with(|held| held.set(modifiers));
}

iron_thread_store::thread_store! {
    static POINTER_TOUCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The pointer event being dispatched comes from a finger on a touch
/// screen, not from a mouse or a pen. `InteractionManager` sets it from its
/// `touch_input` before each pointer down, move, up and cancel it dispatches,
/// so a widget can tell a touch drag (a pan) from a mouse drag (a selection).
pub fn pointer_is_touch() -> bool {
    POINTER_TOUCH.with(std::cell::Cell::get)
}

/// Sets what [`pointer_is_touch`] reports (the interaction manager does it;
/// tests and custom hosts may too).
pub fn set_pointer_is_touch(touch: bool) {
    POINTER_TOUCH.with(|t| t.set(touch));
}

iron_thread_store::thread_store! {
    static KEY_REPEAT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The `KeyDown` being dispatched is an automatic repeat of a held
/// key (the system's key repeat), not a new press. A text field takes
/// repeats (a held Backspace erases on); a button activated by Enter or
/// Space ignores them, so a held key clicks once. The host sets it around
/// the delivery of each key press ([`set_key_repeat`]).
pub fn key_is_repeat() -> bool {
    KEY_REPEAT.with(std::cell::Cell::get)
}

/// Sets what [`key_is_repeat`] reports (the host, before a key press; and
/// back to `false` after it).
pub fn set_key_repeat(repeat: bool) {
    KEY_REPEAT.with(|r| r.set(repeat));
}

iron_thread_store::thread_store! {
    static SCROLL_GESTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A finger (touch pan) or a trackpad gesture is scrolling right
/// now: the wheel events being dispatched come from it, so a scroll view
/// holds its overscroll stretch under the finger until
/// [`DomEventKind::ScrollEnd`] (or until this turns false) instead of
/// releasing it after a short idle time.
pub fn scroll_gesture_active() -> bool {
    SCROLL_GESTURE.with(std::cell::Cell::get)
}

/// Sets what [`scroll_gesture_active`] reports (the host does it at the
/// start and end of a touch pan or trackpad gesture; tests may too).
pub fn set_scroll_gesture_active(active: bool) {
    SCROLL_GESTURE.with(|t| t.set(active));
}

#[cfg(test)]
mod modifier_tests {
    use super::*;

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "needs fresh thread-local state; wasm32 runs every test on one thread"
    )]
    fn held_modifiers_follow_the_host_and_events_can_carry_their_own() {
        assert_eq!(held_modifiers(), EventModifiers::default());
        set_held_modifiers(EventModifiers {
            ctrl: true,
            shift: false,
            alt: true,
        });
        assert!(held_modifiers().alt && held_modifiers().ctrl);
        set_held_modifiers(EventModifiers::default());
        let wheel = DomEvent::new(DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: 40.0,
        })
        .with_modifiers(true, false, false);
        assert!(wheel.modifiers.ctrl && !wheel.modifiers.alt);
        assert_eq!(
            DomEvent::click(1.0, 2.0).modifiers,
            EventModifiers::default()
        );
    }

    #[test]
    fn a_wheel_turned_toward_the_user_travels_toward_the_end() {
        let turn = |delta_x, delta_y| DomEventKind::Wheel { delta_x, delta_y }.wheel_travel();
        assert_eq!(turn(-30.0, -40.0), Some((30.0, 40.0)));
        assert_eq!(turn(f32::NAN, 40.0), Some((0.0, -40.0)));
        assert_eq!(DomEventKind::Click.wheel_travel(), None);
    }
}
