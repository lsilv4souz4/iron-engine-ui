//! Input: pointer, touch gestures, IME and accessibility actions.

use super::*;
pub(super) fn gesture_phase(
    phase: winit::event::TouchPhase,
) -> iron_engine_core::js::events::GesturePhase {
    use iron_engine_core::js::events::GesturePhase as P;
    match phase {
        winit::event::TouchPhase::Started => P::Started,
        winit::event::TouchPhase::Moved => P::Moved,
        winit::event::TouchPhase::Ended => P::Ended,
        winit::event::TouchPhase::Cancelled => P::Cancelled,
    }
}

pub(super) fn dispatch_native_gestures(
    events: Vec<DomEvent>,
    interaction: &mut InteractionManager,
    root: &mut Box<dyn Widget>,
    hits: &[WidgetHitBox],
    boxes: &HashMap<WidgetId, LayoutRect>,
    cursor: &mut LogicalPoint,
) -> bool {
    let mut changed = false;
    // These pointer events come from fingers, so the hit test
    // grows small focusable targets to 48 dp while they are dispatched.
    let was_touch = std::mem::replace(&mut interaction.touch_input, true);
    for event in events {
        let response = match event.kind {
            DomEventKind::PointerDown { x, y, button } => {
                *cursor = LogicalPoint::new(x, y);
                u8::try_from(button).map_or(EventResponse::Ignored, |button| {
                    interaction.on_pointer_down(*cursor, button, hits, root, boxes)
                })
            }
            DomEventKind::PointerMove { x, y } => {
                *cursor = LogicalPoint::new(x, y);
                if interaction.on_cursor_moved(*cursor, hits, root, boxes) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerUp { x, y, button } => {
                *cursor = LogicalPoint::new(x, y);
                let response = u8::try_from(button).map_or(EventResponse::Ignored, |button| {
                    interaction.on_pointer_up(*cursor, button, hits, root, boxes)
                });
                interaction.on_cursor_moved(LogicalPoint::new(-1.0e10, -1.0e10), hits, root, boxes);
                response
            }
            DomEventKind::PointerCancel => interaction.cancel_interaction(root, boxes),
            DomEventKind::Pinch { x, y, phase, .. } => {
                *cursor = LogicalPoint::new(x, y);
                if phase == iron_engine_core::js::events::GesturePhase::Started {
                    interaction.cancel_interaction(root, boxes);
                }
                interaction.dispatch_pinch(&event, root, hits, boxes)
            }
            _ => EventResponse::Ignored,
        };
        changed |= response != EventResponse::Ignored;
    }
    interaction.touch_input = was_touch;
    changed
}

/// Stable button codes for DomEvent: 0 primary, 1 middle, 2 secondary,
/// 3 back, 4 forward, 5+ other buttons. Extra buttons used to map to 0 and
/// fire primary clicks.
pub(super) fn mouse_button_code(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::Back => 3,
        MouseButton::Forward => 4,
        MouseButton::Other(n) => u8::try_from(n).unwrap_or(u8::MAX).saturating_add(5),
    }
}

/// Keyboard focus of a text widget as the hosts need it: the caret and the
/// field's text input traits on every path. `full` adds what only a page
/// host reads (the Tab neighbours); the other paths skip that work.
pub(super) fn ime_state(
    root: &dyn Widget,
    focused: Option<WidgetId>,
    boxes: &std::collections::HashMap<WidgetId, LayoutRect>,
    hits: &[WidgetHitBox],
    full: bool,
) -> Option<crate::web_bridge::ImeState> {
    let id = focused?;
    let widget = iron_engine_core::core::widget::find_widget(root, id)?;
    let rect = *boxes.get(&id)?;
    let caret = widget.ime_caret_area(rect)?;
    let traits = crate::web_bridge::text_input_traits_of(widget, rect);
    let (tab_next, tab_prev) = if full {
        InteractionManager::tab_targets(root, hits, boxes, focused)
    } else {
        (false, false)
    };
    Some(crate::web_bridge::ImeState {
        widget: id,
        caret,
        traits,
        tab_next,
        tab_prev,
    })
}

/// What the input method is told about the focused field through winit: a
/// secret field asks for no learning and no suggestions. winit's vocabulary
/// has nothing finer; the rest of the traits reach the platform through
/// [`platform_text_hints`] and the
/// [`ImeObserver`](crate::web_bridge::ImeObserver).
pub(super) fn ime_purpose(
    traits: &iron_engine_core::core::text_input::TextInputTraits,
) -> winit::window::ImePurpose {
    if traits.is_secret() {
        winit::window::ImePurpose::Password
    } else {
        winit::window::ImePurpose::Normal
    }
}

/// The platform's words for the traits of the focused text field, for
/// [`NativeWindowQueries::set_text_input_hints`](crate::platform::NativeWindowQueries::set_text_input_hints).
/// `None` only when no text field has the focus: the system keyboard keeps
/// its own defaults. A focused field always sends what it declares, the
/// plain traits included, so the same field behaves the same on every host.
/// The two vocabularies say the same on
/// each side of the platform boundary; the matches are exhaustive, so a
/// variant added to one side does not compile without a counterpart.
pub(crate) fn platform_text_hints(
    traits: Option<&iron_engine_core::core::text_input::TextInputTraits>,
) -> Option<crate::platform::TextInputHints> {
    use crate::platform::{TextAutofill, TextCapitalization, TextEnterKey, TextKeyboard};
    use iron_engine_core::core::text_input::{
        AutofillHint, Capitalization, EnterAction, KeyboardKind,
    };
    let traits = traits?;
    let keyboard = match traits.keyboard {
        KeyboardKind::Text => TextKeyboard::Text,
        KeyboardKind::Number => TextKeyboard::Number,
        KeyboardKind::Decimal => TextKeyboard::Decimal,
        KeyboardKind::Phone => TextKeyboard::Phone,
        KeyboardKind::Email => TextKeyboard::Email,
        KeyboardKind::Url => TextKeyboard::Url,
        KeyboardKind::Search => TextKeyboard::Search,
        KeyboardKind::Password => TextKeyboard::Password,
    };
    let autofill = traits.autofill.map(|hint| match hint {
        AutofillHint::Username => TextAutofill::Username,
        AutofillHint::Password => TextAutofill::Password,
        AutofillHint::NewPassword => TextAutofill::NewPassword,
        AutofillHint::OneTimeCode => TextAutofill::OneTimeCode,
        AutofillHint::Email => TextAutofill::Email,
        AutofillHint::Name => TextAutofill::Name,
        AutofillHint::GivenName => TextAutofill::GivenName,
        AutofillHint::FamilyName => TextAutofill::FamilyName,
        AutofillHint::Phone => TextAutofill::Phone,
        AutofillHint::StreetAddress => TextAutofill::StreetAddress,
        AutofillHint::City => TextAutofill::City,
        AutofillHint::Region => TextAutofill::Region,
        AutofillHint::PostalCode => TextAutofill::PostalCode,
        AutofillHint::Country => TextAutofill::Country,
        AutofillHint::Organization => TextAutofill::Organization,
        AutofillHint::CreditCardNumber => TextAutofill::CreditCardNumber,
        AutofillHint::CreditCardExpiry => TextAutofill::CreditCardExpiry,
        AutofillHint::CreditCardSecurityCode => TextAutofill::CreditCardSecurityCode,
        AutofillHint::CreditCardName => TextAutofill::CreditCardName,
        AutofillHint::Birthday => TextAutofill::Birthday,
        AutofillHint::Url => TextAutofill::Url,
    });
    let enter = match traits.resolved_enter() {
        EnterAction::Default => TextEnterKey::Default,
        EnterAction::Done => TextEnterKey::Done,
        EnterAction::Go => TextEnterKey::Go,
        EnterAction::Next => TextEnterKey::Next,
        EnterAction::Previous => TextEnterKey::Previous,
        EnterAction::Search => TextEnterKey::Search,
        EnterAction::Send => TextEnterKey::Send,
        EnterAction::NewLine => TextEnterKey::NewLine,
    };
    let capitalization = match traits.capitalization {
        Capitalization::None => TextCapitalization::None,
        Capitalization::Words => TextCapitalization::Words,
        Capitalization::Sentences => TextCapitalization::Sentences,
        Capitalization::Characters => TextCapitalization::Characters,
    };
    Some(crate::platform::TextInputHints {
        keyboard,
        autofill,
        enter,
        capitalization,
        autocorrect: traits.allows_autocorrect(),
        secret: traits.is_secret(),
    })
}

/// Enables the input method only while a text widget has focus, keeps the
/// candidate window at its caret and tells it when the field is secret.
/// Talks to the OS only on change. Without a window (headless) only the page
/// bridge hears of it.
pub(super) fn sync_ime(
    window: Option<&Window>,
    root: &dyn Widget,
    focused: Option<WidgetId>,
    boxes: &std::collections::HashMap<WidgetId, LayoutRect>,
    hits: &[WidgetHitBox],
    last: &mut Option<Option<crate::web_bridge::ImeState>>,
    bridge: Option<&mut crate::web_bridge::PageBridge>,
) {
    let state = ime_state(root, focused, boxes, hits, bridge.is_some());
    if last.as_ref() == Some(&state) {
        return;
    }
    let area = state.map(|s| s.caret);
    let area_changed = last.as_ref().map(|s| s.map(|s| s.caret)) != Some(area);
    // With no field the purpose is back to normal, which is also what the
    // system starts with: the system's purpose is always the last state's.
    let purpose_of = |state: Option<crate::web_bridge::ImeState>| {
        state.map_or(winit::window::ImePurpose::Normal, |s| {
            ime_purpose(&s.traits)
        })
    };
    let purpose = purpose_of(state);
    let purpose_changed = purpose_of(last.flatten()) != purpose;
    let hints = platform_text_hints(state.as_ref().map(|s| &s.traits));
    let hints_changed = platform_text_hints(last.flatten().as_ref().map(|s| &s.traits)) != hints;
    *last = Some(state);
    // The page host moves its hidden text input to the caret.
    if let Some(bridge) = bridge {
        bridge.notify_ime(state);
    }
    let Some(window) = window else {
        return;
    };
    // Before the input method is allowed, so it starts with the right purpose.
    if purpose_changed {
        window.set_ime_purpose(purpose);
    }
    // Where native code configures the system keyboard (the others answer
    // "unsupported", which changes nothing).
    if hints_changed {
        if let Some(handle) = crate::native_queries::window_handle(window) {
            let _ = crate::platform::shared()
                .window
                .set_text_input_hints(handle, hints.as_ref());
        }
    }
    if !area_changed {
        return;
    }
    match area {
        Some(caret) => {
            window.set_ime_allowed(true);
            window.set_ime_cursor_area(
                winit::dpi::LogicalPosition::new(caret.x, caret.y),
                winit::dpi::LogicalSize::new(caret.width.max(1.0), caret.height.max(1.0)),
            );
        }
        None => window.set_ime_allowed(false),
    }
}

impl WinitApp {
    /// When the page host recorded the position of the DOM event
    /// behind the wheel or button event being handled, moves the pointer there
    /// first (hit-test and hover included, like a `CursorMoved`). Returns
    /// whether anything visible changed. No hint, or the same position: no-op.
    pub(crate) fn apply_pointer_hint(&mut self) -> bool {
        match super::pointer_hint::take_pointer_hint() {
            Some(hint) if hint != self.last_cursor_logical => self.pointer_moved(hint),
            _ => false,
        }
    }

    /// A mouse button press (`pressed`) or release at the last pointer position
    /// of the main window, as `WindowEvent::MouseInput` dispatches it to the
    /// widgets. Headless tests drive clicks with it. A handled press or release
    /// asks for a tick, like a real event.
    pub fn pointer_button(&mut self, pressed: bool, button: u8) -> EventResponse {
        self.note_activity(crate::HostInstant::now());
        self.apply_pointer_hint();
        let Some(mut input) = self.main_input() else {
            return EventResponse::Ignored;
        };
        // A panel asking to undock stays pending: headless has no event loop
        // to open its window.
        let response = input.pointer_button(pressed, button);
        self.sync_main_cursor();
        self.telemetry_pointer_button(pressed, button, response);
        self.request_tick_all();
        response
    }

    /// While `held`, the pointer belongs to an automated press (an
    /// MCP click: press, then release at the same place). The system cursor
    /// is elsewhere under automation, and a move of it that Windows
    /// delivered in between (the real mouse, or a repeat) entered the press
    /// as travel: 168 dp away, the click was taken for a drag and dropped
    /// (a gallery script, once in a battery). Moves of the system cursor do
    /// not enter a held press; a button of the real mouse ends the hold.
    pub fn hold_pointer_for_automation(&mut self, held: bool) {
        self.automation_hold = held;
    }

    /// A move of the system cursor to `phys` (physical): `true` when the
    /// screen must be redrawn.
    pub(crate) fn os_cursor_moved(&mut self, phys: PhysicalPoint) -> bool {
        // Changing the system cursor makes Windows repeat the last
        // move (a synthetic WM_MOUSEMOVE at the same place). A repeat says
        // nothing new, and under automation, which moves the pointer without
        // the system cursor, it would undo the scripted position.
        if self.last_os_cursor.replace(phys) == Some(phys) {
            return false;
        }
        let logical = phys.to_logical(self.scale_factor);
        self.report_user_input(super::UserInput::PointerMove {
            x: logical.x,
            y: logical.y,
        });
        // An automated press holds the pointer.
        if self.automation_hold {
            return false;
        }
        // Resize cursor over the edges of an undecorated window.
        self.title_bar_pointer_moved(logical);
        self.pointer_moved(logical)
    }

    /// A pointer move in the main window, exactly as `WindowEvent::CursorMoved`
    /// handles it: hit-test, hover enter/leave, capture while a button is down.
    /// Returns whether anything visible changed (the window then redraws and the
    /// tree is ticked); a move over content that does not react returns `false`
    /// and costs the hit-test only. Public so headless tests drive the
    /// same path.
    pub fn pointer_moved(&mut self, logical: LogicalPoint) -> bool {
        self.note_activity(crate::HostInstant::now());
        super::pointer_hint::clear_pointer_hint();
        self.last_cursor_logical = logical;
        let Some(mut input) = self.main_input() else {
            return false;
        };
        let changed = input.cursor_moved(logical);
        self.sync_main_cursor();
        self.telemetry_pointer_moved(changed);
        #[cfg(feature = "inspector")]
        let changed = self.inspector.pointer_moved(logical) || changed;
        if changed {
            self.settle_check_note_input();
            self.main_tick_pending = true;
        }
        changed
    }

    /// The pointer left the main window (`WindowEvent::CursorLeft`): hover
    /// ends, the telemetry closes its hover span, and the window redraws when
    /// a widget's look changed. Returns that change. Public for headless tests.
    pub fn pointer_left(&mut self) -> bool {
        self.telemetry_pointer_left();
        let Some(mut input) = self.main_input() else {
            return false;
        };
        let changed = input.cursor_left();
        self.sync_main_cursor();
        if changed {
            self.settle_check_note_input();
            self.main_tick_pending = true;
            if let Some(win) = &self.window {
                request_redraw(win.as_ref(), &self.diagnostics);
            }
        }
        changed
    }

    #[cfg(native_adapter)]
    /// Dispatches an accessibility action to the widget it targets.
    pub fn dispatch_accessibility_action(
        &mut self,
        id: WindowId,
        request: accesskit::ActionRequest,
    ) -> bool {
        let handled = if let Some(sec) = self.secondary_windows.get_mut(&id) {
            if !sec.lifecycle.is_active() {
                return false;
            }
            crate::native_accessibility::dispatch_action(
                &request,
                &mut sec.root_widget,
                &mut sec.interaction_manager,
                &sec.hit_boxes,
                &sec.box_map,
            )
        } else if self.window.as_ref().is_some_and(|w| w.id() == id) && self.lifecycle.is_active() {
            if let Some(root) = &mut self.root_widget {
                crate::native_accessibility::dispatch_action(
                    &request,
                    root,
                    &mut self.interaction_manager,
                    &self.hit_boxes,
                    &self.box_map,
                )
            } else {
                false
            }
        } else {
            false
        };
        self.telemetry_accessibility(Some(WidgetId(request.target_node.0)), handled);
        if handled {
            self.redraw_invalidated = true;
        }
        handled
    }

    /// Returns true if the platform's primary action modifier is pressed
    /// (Command/Super on macOS, Ctrl on Windows and Linux).
    pub fn is_action_modifier_pressed(&self) -> bool {
        self.event_modifiers().ctrl
    }

    /// Modifiers held in this window, by the shared rule of [`super::input::event_modifiers`].
    pub(super) fn event_modifiers(&self) -> iron_engine_core::js::events::EventModifiers {
        super::input::platform_event_modifiers(
            self.ctrl_pressed,
            self.shift_pressed,
            self.alt_pressed,
            self.super_pressed,
        )
    }

    /// Offers a wheel at `pos` to the widget under it; true if something scrolled.
    fn touch_wheel(&mut self, pos: [f32; 2], dy: f32) -> bool {
        self.touch_scroll_event(
            pos,
            DomEventKind::Wheel {
                delta_x: 0.0,
                delta_y: dy,
            },
        )
    }

    /// The finger that scrolled lifted at `pos` moving at `velocity_y`
    /// dp/s: every scroll view releases its stretch, the last one to move
    /// flings. A broadcast (scroll views answer `Ignored`), so the tree is
    /// always ticked and redrawn after it.
    fn touch_scroll_end(&mut self, pos: [f32; 2], velocity_y: f32) {
        iron_engine_core::js::events::set_scroll_gesture_active(false);
        self.touch_scroll_event(
            pos,
            DomEventKind::ScrollEnd {
                velocity_x: 0.0,
                velocity_y,
            },
        );
        self.request_tick_all();
        if let Some(window) = &self.window {
            request_redraw(window, &self.diagnostics);
        }
    }

    fn touch_scroll_event(&mut self, pos: [f32; 2], kind: DomEventKind) -> bool {
        let Some(root) = &mut self.root_widget else {
            return false;
        };
        let point = LogicalPoint::new(pos[0], pos[1]);
        let wheel = DomEvent::with_coords(kind, point.x, point.y);
        let hit = InteractionManager::hit_test(&self.hit_boxes, point);
        let target_id = hit.map(|h| h.id).unwrap_or_else(|| root.id());
        let rect = self.box_map.get(&target_id).copied().unwrap_or_default();
        let res = InteractionManager::dispatch_to_widget(root, target_id, &wheel, rect);
        if res != EventResponse::Ignored {
            // A handled event gets a tick visit, like any other input: the
            // widget may have started an animation (a sheet settling).
            self.request_tick_all();
            if let Some(window) = &self.window {
                request_redraw(window, &self.diagnostics);
            }
            return true;
        }
        false
    }

    /// A vertical one-finger pan scrolls what is under it (main window). Returns true
    /// when the touch event was consumed by the scroll and must not reach the pointer router.
    fn touch_pan_event(&mut self, id: WindowId, event: &WindowEvent) -> bool {
        use super::touch_pan::{Step, TouchPan};
        let WindowEvent::Touch(t) = event else {
            return false;
        };
        if self.secondary_windows.contains_key(&id) {
            return false;
        }
        let pos = [
            t.location.x as f32 / self.scale_factor,
            t.location.y as f32 / self.scale_factor,
        ];
        match t.phase {
            winit::event::TouchPhase::Started => {
                // A new contact ends a pan still scrolling (its stretch
                // must not stay held).
                if self.touch_pan.is_some_and(|p| p.is_scrolling()) {
                    self.touch_scroll_end(pos, 0.0);
                }
                // Only a lone contact can pan; a second finger is a pinch.
                self.touch_pan =
                    (!self.touch_router.is_active()).then(|| TouchPan::begin(t.id, pos));
                false
            }
            winit::event::TouchPhase::Moved => {
                let Some(mut pan) = self.touch_pan.filter(|p| p.id() == t.id) else {
                    return false;
                };
                // A finger that carries a drag does not scroll.
                let step = if iron_engine_core::core::drag_drop::drag_active() {
                    pan.decline();
                    Step::Pass
                } else {
                    pan.moved(pos)
                };
                let consumed = match step {
                    Step::Pass => false,
                    Step::Probe(dy) => {
                        // A stretch made by the finger is held until it lifts.
                        iron_engine_core::js::events::set_scroll_gesture_active(true);
                        if self.touch_wheel(pos, dy) {
                            pan.accept(pos);
                            pan.track(dy, crate::HostInstant::now());
                            // The contact is a scroll now: a button under it must not click.
                            let cancel = self.touch_router.cancel();
                            if let Some(root) = &mut self.root_widget {
                                dispatch_native_gestures(
                                    cancel,
                                    &mut self.interaction_manager,
                                    root,
                                    &self.hit_boxes,
                                    &self.box_map,
                                    &mut self.last_cursor_logical,
                                );
                            }
                            true
                        } else {
                            iron_engine_core::js::events::set_scroll_gesture_active(false);
                            pan.decline();
                            false
                        }
                    }
                    Step::Scroll(dy) => {
                        pan.track(dy, crate::HostInstant::now());
                        self.touch_wheel(pos, dy);
                        true
                    }
                };
                self.touch_pan = Some(pan);
                consumed
            }
            winit::event::TouchPhase::Ended | winit::event::TouchPhase::Cancelled => {
                let pan = self
                    .touch_pan
                    .filter(|p| p.id() == t.id && p.is_scrolling());
                let scrolling = pan.is_some();
                if self.touch_pan.is_some_and(|p| p.id() == t.id) {
                    self.touch_pan = None;
                }
                if let Some(pan) = pan {
                    self.touch_router.clear();
                    let velocity = if t.phase == winit::event::TouchPhase::Ended {
                        pan.release_velocity(crate::HostInstant::now())
                    } else {
                        0.0
                    };
                    self.touch_scroll_end(pos, velocity);
                }
                scrolling
            }
        }
    }

    pub(super) fn native_gesture_event(&mut self, id: WindowId, event: &WindowEvent) -> bool {
        if self.touch_pan_event(id, event) {
            return true;
        }
        let events = if let Some(sec) = self.secondary_windows.get_mut(&id) {
            match event {
                WindowEvent::Touch(t) => Some(sec.touch_router.touch(
                    t.id,
                    gesture_phase(t.phase),
                    t.location.x as f32 / sec.scale_factor,
                    t.location.y as f32 / sec.scale_factor,
                )),
                WindowEvent::PinchGesture { delta, phase, .. } if delta.is_finite() => {
                    Some(vec![DomEvent::new(DomEventKind::Pinch {
                        scale: (1.0 + *delta).clamp(0.05, 20.0) as f32,
                        x: sec.last_cursor_logical.x,
                        y: sec.last_cursor_logical.y,
                        phase: gesture_phase(*phase),
                    })])
                }
                WindowEvent::Focused(false) => Some(sec.touch_router.cancel()),
                _ => None,
            }
        } else {
            match event {
                WindowEvent::Touch(t) => Some(self.touch_router.touch(
                    t.id,
                    gesture_phase(t.phase),
                    t.location.x as f32 / self.scale_factor,
                    t.location.y as f32 / self.scale_factor,
                )),
                WindowEvent::PinchGesture { delta, phase, .. } if delta.is_finite() => {
                    Some(vec![DomEvent::new(DomEventKind::Pinch {
                        scale: (1.0 + *delta).clamp(0.05, 20.0) as f32,
                        x: self.last_cursor_logical.x,
                        y: self.last_cursor_logical.y,
                        phase: gesture_phase(*phase),
                    })])
                }
                WindowEvent::Focused(false) => Some(self.touch_router.cancel()),
                _ => None,
            }
        };
        let Some(events) = events else {
            return false;
        };
        if let Some(sec) = self.secondary_windows.get_mut(&id) {
            if dispatch_native_gestures(
                events,
                &mut sec.interaction_manager,
                &mut sec.root_widget,
                &sec.hit_boxes,
                &sec.box_map,
                &mut sec.last_cursor_logical,
            ) {
                // As with the mouse: a handled touch gets a tick visit.
                sec.tick_pending = true;
                request_redraw(&sec.window, &self.diagnostics);
            }
        } else if let Some(root) = &mut self.root_widget {
            if dispatch_native_gestures(
                events,
                &mut self.interaction_manager,
                root,
                &self.hit_boxes,
                &self.box_map,
                &mut self.last_cursor_logical,
            ) {
                // As with the mouse: a handled touch gets a tick visit, so
                // a drag measures its speed and an animation it starts runs.
                self.request_tick_all();
                if let Some(window) = &self.window {
                    request_redraw(window, &self.diagnostics);
                }
            }
        }
        !matches!(event, WindowEvent::Focused(_))
    }
}

/// The modifiers a window publishes and stamps on its events. `ctrl` is the
/// platform action modifier: Super/Cmd when `command_is_action` (macOS), Ctrl elsewhere.
/// Main and secondary windows share this rule with the wheel and shortcut paths.
/// Whether a key press may type its text: not with the action modifier (a
/// shortcut), and not with a physical Control alone. On macOS Ctrl+A/E/K edit
/// the field and the letter must not be typed too (found on the Mac).
/// Ctrl+Alt is AltGr on Windows and types.
pub(super) fn key_types_text(action_modifier: bool, control: bool, alt: bool) -> bool {
    (control && alt) || (!action_modifier && !control)
}

pub(super) fn event_modifiers(
    command_is_action: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
    super_key: bool,
) -> iron_engine_core::js::events::EventModifiers {
    iron_engine_core::js::events::EventModifiers {
        ctrl: if command_is_action { super_key } else { ctrl },
        shift,
        alt,
    }
}

/// [`event_modifiers`] with the running platform's action modifier.
pub(super) fn platform_event_modifiers(
    ctrl: bool,
    shift: bool,
    alt: bool,
    super_key: bool,
) -> iron_engine_core::js::events::EventModifiers {
    event_modifiers(
        crate::platform::shared()
            .family
            .uses_command_as_action_modifier(),
        ctrl,
        shift,
        alt,
        super_key,
    )
}

#[cfg(test)]
mod key_text_tests {
    use super::key_types_text;

    #[test]
    fn plain_keys_and_altgr_type_shortcuts_and_control_do_not() {
        // (action modifier, physical Control, Alt)
        assert!(key_types_text(false, false, false), "plain key");
        assert!(
            key_types_text(false, false, true),
            "Option on the Mac (ã, é)"
        );
        assert!(key_types_text(true, true, true), "AltGr on Windows");
        assert!(!key_types_text(true, true, false), "Ctrl+A on Windows");
        assert!(!key_types_text(true, false, false), "Cmd+A on the Mac");
        assert!(
            !key_types_text(false, true, false),
            "Ctrl+A on the Mac moves the cursor and does not type"
        );
    }
}
