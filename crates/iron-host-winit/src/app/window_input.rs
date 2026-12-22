//! One input path for the main and the secondary windows.
//!
//! Each window keeps its own tree, interaction manager, hit boxes, box map,
//! cursor and held modifiers (the secondary window's fields are public API, the
//! main window's are private). [`WindowInput`] and [`HeldKeys`] borrow them for
//! the length of one event, so both windows run the same functions per event
//! kind. What only the main window does (telemetry, the input recorder, title
//! bar, pointer hints, shortcuts, the unhandled-key handler) stays in its arm.
//!
//! Borrowing costs nothing: a pointer move builds no event and allocates nothing.

use super::*;
use iron_components::docking::NativePanelTransfer;
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::js::events::EventModifiers;
use iron_engine_core::layout::engine::LayoutBoxes;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// Wheel lines are turned into this many logical pixels.
const WHEEL_LINE_DP: f32 = 40.0;

/// The modifier keys a window holds, borrowed from it.
pub(super) struct HeldKeys<'a> {
    pub ctrl: &'a mut bool,
    pub shift: &'a mut bool,
    pub alt: &'a mut bool,
    pub super_key: &'a mut bool,
}

impl HeldKeys<'_> {
    /// `ModifiersChanged`: the new state, published for the whole process.
    /// The shortcut modifier is Cmd on macOS, Ctrl elsewhere.
    pub fn changed(&mut self, state: ModifiersState) {
        *self.ctrl = state.control_key()
            || (crate::platform::shared()
                .family
                .uses_command_as_action_modifier()
                && state.super_key());
        *self.shift = state.shift_key();
        *self.alt = state.alt_key();
        *self.super_key = state.super_key();
        iron_engine_core::js::events::set_held_modifiers(self.event_modifiers());
        iron_engine_core::js::events::set_held_control(state.control_key());
    }

    /// The window lost focus: nothing is held any more.
    pub fn release_all(&mut self) {
        *self.ctrl = false;
        *self.shift = false;
        *self.alt = false;
        *self.super_key = false;
        iron_engine_core::js::events::set_held_modifiers(Default::default());
        iron_engine_core::js::events::set_held_control(false);
    }

    /// Modifiers stamped on events, by [`super::input::platform_event_modifiers`].
    pub fn event_modifiers(&self) -> EventModifiers {
        super::input::platform_event_modifiers(*self.ctrl, *self.shift, *self.alt, *self.super_key)
    }

    /// Whether a key press may type its text ([`super::input::key_types_text`]).
    pub fn types_text(&self) -> bool {
        super::input::key_types_text(self.event_modifiers().ctrl, *self.ctrl, *self.alt)
    }

    /// The `KeyDown` of `key_code` with the held modifiers.
    pub fn key_down(&self, key_code: u32) -> DomEvent {
        let mods = self.event_modifiers();
        DomEvent::new(DomEventKind::KeyDown {
            key_code,
            shift: *self.shift,
            ctrl: *self.ctrl,
            alt: *self.alt,
        })
        .with_modifiers(mods.ctrl, mods.shift, mods.alt)
    }
}

/// The input state of one window, borrowed for one event.
pub(super) struct WindowInput<'a> {
    pub root: &'a mut Box<dyn Widget>,
    pub interaction: &'a mut InteractionManager,
    pub hit_boxes: &'a [WidgetHitBox],
    pub box_map: &'a LayoutBoxes,
    pub cursor: &'a mut LogicalPoint,
    /// The app's diagnostics collector, told about pointer-move work.
    pub diagnostics: Option<&'a UiDiagnostics>,
}

impl WindowInput<'_> {
    /// `CursorMoved` at logical `pos`: hit-test, hover, capture. Returns whether
    /// anything visible changed.
    pub fn cursor_moved(&mut self, pos: LogicalPoint) -> bool {
        *self.cursor = pos;
        let changed =
            self.interaction
                .on_cursor_moved(pos, self.hit_boxes, self.root, self.box_map);
        if let Some(d) = self.diagnostics {
            let work = self.interaction.last_cursor_move();
            d.pointer_move(work.dispatched, work.capture_query);
        }
        changed
    }

    /// `CursorLeft`: hover ends. Returns whether a widget's look changed.
    pub fn cursor_left(&mut self) -> bool {
        self.interaction.on_cursor_left(self.root, self.box_map)
    }

    /// `MouseInput` at the last cursor position.
    ///
    /// A press of a side button (3 Back, 4 Forward) goes first to
    /// the whole tree as the browser Back or Forward key
    /// (`KeyCode::BrowserBack`/`BrowserForward`) through
    /// `handle_global_shortcut`, as the keyboard's global shortcuts do, so a
    /// router's view walks its timeline wherever the pointer is. When
    /// nothing takes it, or a modal holds a focus scope, the press reaches
    /// the widget under the pointer as before. The host has no route logic:
    /// what the keys mean is the tree's.
    pub fn pointer_button(&mut self, pressed: bool, button: u8) -> EventResponse {
        if pressed {
            let response = self.navigation_button(button);
            if response != EventResponse::Ignored {
                return response;
            }
        }
        let pos = *self.cursor;
        if pressed {
            self.interaction
                .on_pointer_down(pos, button, self.hit_boxes, self.root, self.box_map)
        } else {
            self.interaction
                .on_pointer_up(pos, button, self.hit_boxes, self.root, self.box_map)
        }
    }

    /// A side button pressed, as the browser key it stands for, to
    /// the tree's global shortcuts. `Ignored` for other buttons, with a
    /// focus scope open, or when nothing took it.
    fn navigation_button(&mut self, button: u8) -> EventResponse {
        let key = match button {
            3 => KeyCode::BrowserBack,
            4 => KeyCode::BrowserForward,
            _ => return EventResponse::Ignored,
        };
        if self.root.keyboard_focus_scope().is_some() {
            return EventResponse::Ignored;
        }
        let event = DomEvent::new(DomEventKind::KeyDown {
            key_code: key.vk(),
            shift: false,
            ctrl: false,
            alt: false,
        });
        self.root.handle_global_shortcut(&event, self.box_map)
    }

    /// After a release: the panel a docking host asked to undock into its own
    /// native window, if any.
    pub fn take_native_transfer(&mut self) -> Option<NativePanelTransfer> {
        iron_components::docking::host::take_pending_native_transfer(self.root.as_mut())
    }

    /// `MouseWheel` of (`dx`, `dy`) logical pixels at the last cursor
    /// position, to the widget under it (the root when none). Returns the
    /// target and its response.
    pub fn wheel(&mut self, dx: f32, dy: f32, mods: EventModifiers) -> (WidgetId, EventResponse) {
        let pos = *self.cursor;
        let event = DomEvent::with_coords(
            DomEventKind::Wheel {
                delta_x: dx,
                delta_y: dy,
            },
            pos.x,
            pos.y,
        )
        .with_modifiers(mods.ctrl, mods.shift, mods.alt);
        let target = InteractionManager::hit_test(self.hit_boxes, pos)
            .map_or_else(|| self.root.id(), |hit| hit.id);
        let rect = self.box_map.get(&target).copied().unwrap_or_default();
        let response = InteractionManager::dispatch_to_widget(self.root, target, &event, rect);
        (target, response)
    }

    /// Cancels a press, drag or capture in progress (focus lost, Escape).
    pub fn cancel(&mut self) -> EventResponse {
        self.interaction.cancel_interaction(self.root, self.box_map)
    }

    /// A keyboard-class event (key, text commit, preedit) to the focused widget.
    pub fn keyboard(&mut self, event: &DomEvent) -> EventResponse {
        self.interaction
            .dispatch_keyboard_event(event, self.root, self.hit_boxes, self.box_map)
    }

    /// A key press: its `KeyDown`, then the `text` it types, if any. Returns
    /// whether a widget took either.
    pub fn key_press(&mut self, key_down: &DomEvent, text: Option<&str>) -> bool {
        let mut handled = self.keyboard(key_down) != EventResponse::Ignored;
        if let Some(text) = text {
            let text = crate::web_bridge::text_commit(text.to_owned());
            handled |= self.keyboard(&text) != EventResponse::Ignored;
        }
        handled
    }
}

/// Wheel deltas in logical pixels (a line is [`WHEEL_LINE_DP`]). A
/// component that is not a number scrolls nothing.
pub(super) fn wheel_delta(delta: winit::event::MouseScrollDelta) -> (f32, f32) {
    let (x, y) = match delta {
        winit::event::MouseScrollDelta::LineDelta(x, y) => (x * WHEEL_LINE_DP, y * WHEEL_LINE_DP),
        winit::event::MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32),
    };
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    (finite(x), finite(y))
}

/// Device pixels per dp as the system reports them, the one place
/// that reads them for every window: zero, negative or not a number is 1
/// (layout and the scene divide by it).
impl super::WinitApp {
    /// The monitor's refresh rate is read once and kept (`cached_refresh`).
    /// It is read again after an event that may have changed it: the window
    /// moved or changed scale (it may sit on another monitor now), or came
    /// back to the front (the rate may have been changed in the
    /// system settings, which no window event reports).
    pub(super) fn forget_refresh_rate(&mut self, id: WindowId, event: &WindowEvent) {
        if !matches!(
            event,
            WindowEvent::Moved(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Focused(true)
        ) {
            return;
        }
        if let Some(sec) = self.secondary_windows.get_mut(&id) {
            sec.refresh = None;
        } else {
            self.main_refresh = None;
        }
    }

    /// After the same events, an app in extended range looks at the display
    /// the window is on: whether it has that range, and how bright white is.
    pub(super) fn follow_display_range(&mut self, id: WindowId, event: &WindowEvent) {
        let moved = match event {
            WindowEvent::Moved(_) => true,
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Focused(true) => false,
            _ => return,
        };
        if !self.extended_dynamic_range {
            return;
        }
        let (window, surface) = match self.secondary_windows.get_mut(&id) {
            Some(sec) => (&sec.window, &mut sec.surface),
            None => match &self.window {
                Some(window) => (window, &mut self.surface),
                None => return,
            },
        };
        if surface.follow_display(window, moved) {
            request_redraw(window, &self.diagnostics);
        }
    }

    /// Test access to the main window's cached refresh rate.
    #[cfg(test)]
    pub(super) fn main_refresh_cache(&mut self) -> &mut Option<Option<u32>> {
        &mut self.main_refresh
    }
}

pub(super) fn system_scale(reported: f64) -> f32 {
    let scale = reported as f32;
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// The text a key press types: printable, non-empty, and only when the held
/// modifiers let it type ([`HeldKeys::types_text`]).
pub(super) fn typed_text(text: Option<&str>, types_text: bool) -> Option<&str> {
    text.filter(|text| types_text && !text.is_empty() && text.chars().all(|c| !c.is_control()))
}

/// Legacy key code of a logical key (8 Backspace, 13 Enter, 65 `A`...); 0
/// when it has none.
///
/// A character key gives its virtual key, as the browser's
/// `keyCode` does: letters and digits their uppercase code, punctuation the
/// key it sits on in the US layout (`.` 190, `'` 222...), anything else 0.
/// The code point of a punctuation mark is another key's code: `.` is 46,
/// Delete, and `'` is 39, Right; a field that saw them deleted or moved
/// before inserting the typed text.
pub(super) fn key_code(key: &Key) -> u32 {
    match key {
        Key::Named(named) => match named {
            NamedKey::Backspace => KeyCode::Backspace.vk(),
            NamedKey::Tab => KeyCode::Tab.vk(),
            NamedKey::Enter => KeyCode::Enter.vk(),
            NamedKey::Alt => KeyCode::Alt.vk(),
            NamedKey::Escape => KeyCode::Escape.vk(),
            NamedKey::Space => KeyCode::Space.vk(),
            NamedKey::PageUp => KeyCode::PageUp.vk(),
            NamedKey::PageDown => KeyCode::PageDown.vk(),
            NamedKey::End => KeyCode::End.vk(),
            NamedKey::Home => KeyCode::Home.vk(),
            NamedKey::ArrowLeft => KeyCode::ArrowLeft.vk(),
            NamedKey::ArrowUp => KeyCode::ArrowUp.vk(),
            NamedKey::ArrowRight => KeyCode::ArrowRight.vk(),
            NamedKey::ArrowDown => KeyCode::ArrowDown.vk(),
            NamedKey::Delete => KeyCode::Delete.vk(),
            NamedKey::F4 => KeyCode::F4.vk(),
            NamedKey::F6 => KeyCode::F6.vk(),
            NamedKey::F9 => KeyCode::F9.vk(),
            NamedKey::F10 => KeyCode::F10.vk(),
            NamedKey::F11 => KeyCode::F11.vk(),
            _ => 0,
        },
        Key::Character(s) => s.chars().next().map_or(0, character_key_code),
        _ => 0,
    }
}

/// Virtual key of the key that types `c` (see [`key_code`]).
fn character_key_code(c: char) -> u32 {
    match c {
        'a'..='z' | 'A'..='Z' | '0'..='9' => c.to_ascii_uppercase() as u32,
        ' ' => KeyCode::Space.vk(),
        ';' | ':' => KeyCode::Semicolon.vk(),
        '=' | '+' => KeyCode::Equal.vk(),
        ',' | '<' => KeyCode::Comma.vk(),
        '-' | '_' => KeyCode::Minus.vk(),
        '.' | '>' => KeyCode::Period.vk(),
        '/' | '?' => KeyCode::Slash.vk(),
        '`' | '~' => KeyCode::Backquote.vk(),
        '[' | '{' => KeyCode::BracketLeft.vk(),
        '\\' | '|' => KeyCode::Backslash.vk(),
        ']' | '}' => KeyCode::BracketRight.vk(),
        '\'' | '"' => KeyCode::Quote.vk(),
        _ => 0,
    }
}

impl SecondaryNativeWindow {
    /// The input state of this window, for one event.
    /// `diagnostics` is the app's collector, the one the main window reports to.
    pub(super) fn input<'a>(
        &'a mut self,
        diagnostics: Option<&'a UiDiagnostics>,
    ) -> WindowInput<'a> {
        WindowInput {
            root: &mut self.root_widget,
            interaction: &mut self.interaction_manager,
            hit_boxes: &self.hit_boxes,
            box_map: &self.box_map,
            cursor: &mut self.last_cursor_logical,
            diagnostics,
        }
    }

    /// The modifier keys this window holds.
    pub(super) fn held_keys(&mut self) -> HeldKeys<'_> {
        HeldKeys {
            ctrl: &mut self.ctrl_pressed,
            shift: &mut self.shift_pressed,
            alt: &mut self.alt_pressed,
            super_key: &mut self.super_pressed,
        }
    }
}

impl WinitApp {
    /// The input state of the main window, for one event; `None` before a root is set.
    pub(super) fn main_input(&mut self) -> Option<WindowInput<'_>> {
        Some(WindowInput {
            root: self.root_widget.as_mut()?,
            interaction: &mut self.interaction_manager,
            hit_boxes: &self.hit_boxes,
            box_map: &self.box_map,
            cursor: &mut self.last_cursor_logical,
            diagnostics: self.diagnostics.as_ref(),
        })
    }

    /// The modifier keys the main window holds.
    pub(super) fn main_held_keys(&mut self) -> HeldKeys<'_> {
        HeldKeys {
            ctrl: &mut self.ctrl_pressed,
            shift: &mut self.shift_pressed,
            alt: &mut self.alt_pressed,
            super_key: &mut self.super_pressed,
        }
    }

    /// Asks the main window for a frame.
    pub(super) fn redraw_main(&self) {
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
    }

    /// `MouseInput` on the main window after its title bar and pointer hint.
    /// Returns the response and
    /// a panel to undock, if the release asked for one.
    pub(super) fn main_pointer_button(
        &mut self,
        pressed: bool,
        button: u8,
    ) -> (EventResponse, Option<NativePanelTransfer>) {
        let Some(mut input) = self.main_input() else {
            return (EventResponse::Ignored, None);
        };
        let response = input.pointer_button(pressed, button);
        let transfer = if pressed {
            None
        } else {
            input.take_native_transfer()
        };
        self.sync_main_cursor();
        (response, transfer)
    }

    /// `MouseWheel` on the main window at the last cursor position, with its
    /// recorder and telemetry. Returns whether a widget took it.
    pub(super) fn main_wheel(&mut self, dx: f32, dy: f32) -> bool {
        let pos = self.last_cursor_logical;
        self.report_user_input(super::UserInput::Wheel {
            x: pos.x,
            y: pos.y,
            dx,
            dy,
        });
        self.wheel_at_cursor(dx, dy)
    }

    /// The wheel turn itself, at the last cursor position, with its
    /// telemetry: the one path of the real wheel and of
    /// [`inject_wheel`](Self::inject_wheel).
    pub(super) fn wheel_at_cursor(&mut self, dx: f32, dy: f32) -> bool {
        let mods = self.event_modifiers();
        let Some(mut input) = self.main_input() else {
            return false;
        };
        let (target, response) = input.wheel(dx, dy, mods);
        let handled = response != EventResponse::Ignored;
        self.telemetry_wheel(dx, dy, target, handled);
        if handled {
            self.redraw_main();
        }
        handled
    }

    /// A trackpad scroll gesture ended: every scroll view releases its
    /// stretch (the system's own momentum events follow as wheel deltas).
    pub(super) fn main_scroll_end(&mut self) {
        iron_engine_core::js::events::set_scroll_gesture_active(false);
        let pos = self.last_cursor_logical;
        let Some(root) = &mut self.root_widget else {
            return;
        };
        let end = DomEvent::with_coords(
            DomEventKind::ScrollEnd {
                velocity_x: 0.0,
                velocity_y: 0.0,
            },
            pos.x,
            pos.y,
        );
        let target = InteractionManager::hit_test(&self.hit_boxes, pos)
            .map_or_else(|| root.id(), |hit| hit.id);
        let rect = self.box_map.get(&target).copied().unwrap_or_default();
        InteractionManager::dispatch_to_widget(root, target, &end, rect);
        self.request_tick_all();
        self.redraw_main();
    }

    /// `Focused(false)` on the main window: modifiers released, a press in
    /// progress cancelled.
    pub(super) fn main_focus_lost(&mut self) {
        self.main_held_keys().release_all();
        let cancelled = self
            .main_input()
            .is_some_and(|mut input| input.cancel() != EventResponse::Ignored);
        if cancelled {
            self.redraw_main();
        }
    }

    /// A key press on the main window after its own shortcuts: recorder, the
    /// shared `KeyDown` + text, the unhandled-key handler, telemetry.
    pub(super) fn main_key_press(&mut self, key_code: u32, text: Option<&str>) {
        let keys = self.main_held_keys();
        let text = typed_text(text, keys.types_text());
        let mods = keys.event_modifiers();
        let key_ev = keys.key_down(key_code);
        if self.input_recorder.is_some() {
            // Typed characters replay as text; the rest as keys.
            let input = match text {
                Some(text) => super::UserInput::Text(text.to_owned()),
                None => super::UserInput::Key {
                    key_code,
                    shift: mods.shift,
                    ctrl: mods.ctrl,
                    alt: mods.alt,
                },
            };
            self.report_user_input(input);
        }
        let needs_redraw = self.deliver_key_press(&key_ev, text);
        self.telemetry_key(key_code, self.ctrl_pressed, self.alt_pressed, needs_redraw);
        if needs_redraw {
            self.redraw_main();
        }
    }

    /// Escape on the main window: cancels a press in progress, then the
    /// `KeyDown` 27; the unhandled-key handler does not hear it.
    pub(super) fn main_escape(&mut self) {
        let keys = self.main_held_keys();
        let mods = keys.event_modifiers();
        let esc = keys.key_down(KeyCode::Escape.vk());
        self.report_user_input(super::UserInput::Key {
            key_code: KeyCode::Escape.vk(),
            shift: mods.shift,
            ctrl: mods.ctrl,
            alt: mods.alt,
        });
        let Some(mut input) = self.main_input() else {
            return;
        };
        let cancelled = input.cancel();
        let handled = cancelled.merge(input.keyboard(&esc)) != EventResponse::Ignored;
        self.telemetry_key(
            KeyCode::Escape.vk(),
            self.ctrl_pressed,
            self.alt_pressed,
            handled,
        );
        if handled {
            self.redraw_main();
        }
    }

    /// Alt released on the main window (etapa 6: Alt alone acts on release;
    /// the interaction manager decides whether it was a tap).
    pub(super) fn main_alt_released(&mut self) {
        let up = DomEvent::new(DomEventKind::KeyUp {
            key_code: KeyCode::Alt.vk(),
        });
        let handled = self
            .main_input()
            .is_some_and(|mut input| input.keyboard(&up) != EventResponse::Ignored);
        if handled {
            self.redraw_main();
        }
    }

    /// `Ime::Commit` on the main window, with its recorder and telemetry.
    pub(super) fn main_ime_commit(&mut self, text: String) {
        if self.input_recorder.is_some() {
            self.report_user_input(super::UserInput::Text(text.clone()));
        }
        let chars = text.chars().count();
        let Some(mut input) = self.main_input() else {
            return;
        };
        let handled =
            input.keyboard(&crate::web_bridge::text_commit(text)) != EventResponse::Ignored;
        self.telemetry_text(chars, handled);
        if handled {
            self.redraw_main();
        }
    }

    /// `Ime::Preedit` on the main window.
    pub(super) fn main_ime_preedit(&mut self, text: String, cursor: Option<(usize, usize)>) {
        let handled = self.main_input().is_some_and(|mut input| {
            input.keyboard(&crate::web_bridge::preedit(text, cursor)) != EventResponse::Ignored
        });
        if handled {
            self.redraw_main();
        }
    }
}
