//! The main and the secondary windows share one input path. The same
//! input sequence, given to the main window's handler path and to the
//! secondary window's (the borrowed [`WindowInput`] / [`HeldKeys`] that
//! `SecondaryNativeWindow::input` and `held_keys` hand out), ends with the
//! same widgets in the same state.

use super::window_input::{key_code, typed_text, wheel_delta, HeldKeys, WindowInput};
use super::*;
use iron_components::widgets::{ButtonVariant, Md3Button, Md3TextArea, Md3TextField};
use iron_engine_core::core::widget::FlexContainer;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use winit::event::MouseScrollDelta;
use winit::keyboard::{Key, ModifiersState, NamedKey, SmolStr};

/// What the widgets of one window ended with.
#[derive(Debug, PartialEq)]
struct Outcome {
    clicks: u32,
    typed: String,
    area_scrolled: bool,
}

struct Window {
    app: WinitApp,
    clicks: Rc<Cell<u32>>,
    typed: Rc<RefCell<String>>,
    button: WidgetId,
    field: WidgetId,
    area: WidgetId,
}

fn window() -> Result<Window, &'static str> {
    let clicks = Rc::new(Cell::new(0));
    let c = clicks.clone();
    let typed = Rc::new(RefCell::new(String::new()));
    let t = typed.clone();
    let button =
        Md3Button::new("Play", ButtonVariant::Filled).with_on_click(move || c.set(c.get() + 1));
    let field = Md3TextField::new("Title").with_on_change(move |v| *t.borrow_mut() = v.to_owned());
    let lines = (1..=40).map(|n| format!("line {n}")).collect::<Vec<_>>();
    let area = Md3TextArea::new("Notes").with_value(&lines.join("\n"));
    let (button_id, field_id, area_id) = (button.id(), field.id(), area.id());
    let mut app = WinitApp::new("Input", 640, 480).with_root(
        FlexContainer::col()
            .with_child(button)
            .with_child(field)
            .with_child(area),
    );
    if !app.build_main_scene(640, 480) {
        return Err("layout");
    }
    Ok(Window {
        app,
        clicks,
        typed,
        button: button_id,
        field: field_id,
        area: area_id,
    })
}

fn center(app: &WinitApp, id: WidgetId) -> Result<LogicalPoint, &'static str> {
    let rect = app.box_map.get(&id).ok_or("widget not laid out")?;
    Ok(LogicalPoint::new(
        rect.x + rect.width / 2.0,
        rect.y + rect.height / 2.0,
    ))
}

impl Window {
    fn outcome(&self) -> Result<Outcome, &'static str> {
        let root = self.app.root_widget.as_deref().ok_or("root")?;
        let area = iron_engine_core::core::widget::find_widget(root, self.area)
            .and_then(|w| w.as_any().downcast_ref::<Md3TextArea>())
            .ok_or("text area")?;
        Ok(Outcome {
            clicks: self.clicks.get(),
            typed: self.typed.borrow().clone(),
            area_scrolled: area.scroll_offset() > 0.0,
        })
    }
}

/// One window as the host's event handler drives it.
trait Drive {
    fn move_to(&mut self, at: LogicalPoint);
    fn button(&mut self, pressed: bool);
    fn modifiers(&mut self, state: ModifiersState);
    fn key(&mut self, key: &Key, text: Option<&str>);
    fn preedit(&mut self, text: &str);
    fn commit(&mut self, text: &str);
    fn wheel(&mut self, delta: MouseScrollDelta);
    fn focus_lost(&mut self);
    fn window(&self) -> &Window;
}

/// The main window: the methods its `window_event` arms call.
struct Main(Window);

impl Drive for Main {
    fn move_to(&mut self, at: LogicalPoint) {
        self.0.app.pointer_moved(at);
    }
    fn button(&mut self, pressed: bool) {
        let (_, transfer) = self.0.app.main_pointer_button(pressed, 0);
        assert!(transfer.is_none(), "nothing to undock");
    }
    fn modifiers(&mut self, state: ModifiersState) {
        self.0.app.main_held_keys().changed(state);
    }
    fn key(&mut self, key: &Key, text: Option<&str>) {
        self.0.app.main_key_press(key_code(key), text);
    }
    fn preedit(&mut self, text: &str) {
        self.0.app.main_ime_preedit(text.to_owned(), None);
    }
    fn commit(&mut self, text: &str) {
        self.0.app.main_ime_commit(text.to_owned());
    }
    fn wheel(&mut self, delta: MouseScrollDelta) {
        let (dx, dy) = wheel_delta(delta);
        self.0.app.main_wheel(dx, dy);
    }
    fn focus_lost(&mut self) {
        self.0.app.main_focus_lost();
    }
    fn window(&self) -> &Window {
        &self.0
    }
}

/// A secondary window: its state borrowed field by field, as
/// `SecondaryNativeWindow::input` / `held_keys` do, and the calls its
/// `window_event` arms make.
struct Secondary(Window);

impl Secondary {
    fn parts(&mut self) -> Option<(WindowInput<'_>, HeldKeys<'_>)> {
        let app = &mut self.0.app;
        let input = WindowInput {
            root: app.root_widget.as_mut()?,
            interaction: &mut app.interaction_manager,
            hit_boxes: &app.hit_boxes,
            box_map: &app.box_map,
            cursor: &mut app.last_cursor_logical,
            diagnostics: app.diagnostics.as_ref(),
        };
        let keys = HeldKeys {
            ctrl: &mut app.ctrl_pressed,
            shift: &mut app.shift_pressed,
            alt: &mut app.alt_pressed,
            super_key: &mut app.super_pressed,
        };
        Some((input, keys))
    }
}

impl Drive for Secondary {
    fn move_to(&mut self, at: LogicalPoint) {
        if let Some((mut input, _)) = self.parts() {
            input.cursor_moved(at);
        }
    }
    fn button(&mut self, pressed: bool) {
        if let Some((mut input, _)) = self.parts() {
            input.pointer_button(pressed, 0);
            if !pressed {
                assert!(input.take_native_transfer().is_none(), "nothing to undock");
            }
        }
    }
    fn modifiers(&mut self, state: ModifiersState) {
        if let Some((_, mut keys)) = self.parts() {
            keys.changed(state);
        }
    }
    fn key(&mut self, key: &Key, text: Option<&str>) {
        if let Some((mut input, keys)) = self.parts() {
            let text = typed_text(text, keys.types_text());
            let key_ev = keys.key_down(key_code(key));
            input.key_press(&key_ev, text);
        }
    }
    fn preedit(&mut self, text: &str) {
        if let Some((mut input, _)) = self.parts() {
            input.keyboard(&crate::web_bridge::preedit(text.to_owned(), None));
        }
    }
    fn commit(&mut self, text: &str) {
        if let Some((mut input, _)) = self.parts() {
            input.keyboard(&crate::web_bridge::text_commit(text.to_owned()));
        }
    }
    fn wheel(&mut self, delta: MouseScrollDelta) {
        if let Some((mut input, keys)) = self.parts() {
            let (dx, dy) = wheel_delta(delta);
            input.wheel(dx, dy, keys.event_modifiers());
        }
    }
    fn focus_lost(&mut self) {
        if let Some((mut input, mut keys)) = self.parts() {
            keys.release_all();
            input.cancel();
        }
    }
    fn window(&self) -> &Window {
        &self.0
    }
}

/// The user's session: click the button, click the field, type with and
/// without Shift, compose with the IME, erase, scroll the notes, leave.
fn session(w: &mut dyn Drive) -> Result<Outcome, &'static str> {
    let (button, field, area) = (w.window().button, w.window().field, w.window().area);
    let at = center(&w.window().app, button)?;
    w.move_to(at);
    w.button(true);
    w.button(false);
    let at = center(&w.window().app, field)?;
    w.move_to(at);
    w.button(true);
    w.button(false);
    w.modifiers(ModifiersState::SHIFT);
    w.key(&Key::Character(SmolStr::new("a")), Some("A"));
    w.modifiers(ModifiersState::empty());
    w.key(&Key::Character(SmolStr::new("b")), Some("b"));
    // Ctrl+B is a shortcut: it types nothing.
    w.modifiers(ModifiersState::CONTROL);
    w.key(&Key::Character(SmolStr::new("b")), Some("b"));
    w.modifiers(ModifiersState::empty());
    w.preedit("c");
    w.commit("cd");
    w.key(&Key::Named(NamedKey::Backspace), None);
    let at = center(&w.window().app, area)?;
    w.move_to(at);
    w.wheel(MouseScrollDelta::LineDelta(0.0, -3.0));
    w.focus_lost();
    w.window().outcome()
}

#[test]
fn main_and_secondary_windows_end_the_same_session_the_same_way() -> Result<(), &'static str> {
    let mut main = Main(window()?);
    let mut secondary = Secondary(window()?);
    let from_main = session(&mut main)?;
    let from_secondary = session(&mut secondary)?;
    assert_eq!(
        from_main,
        Outcome {
            clicks: 1,
            typed: "Abc".to_owned(),
            area_scrolled: true,
        },
        "main window"
    );
    assert_eq!(from_secondary, from_main, "secondary window");
    // Focus lost released every modifier in both windows.
    for app in [&main.0.app, &secondary.0.app] {
        assert!(!app.ctrl_pressed && !app.shift_pressed && !app.alt_pressed);
    }
    Ok(())
}

#[test]
fn a_wheel_carries_the_pointer_position_in_both_windows() -> Result<(), &'static str> {
    // The secondary window used to send its wheel at (0, 0): a text area away
    // from the window's corner ignored it.
    let mut w = Secondary(window()?);
    let at = center(&w.0.app, w.0.area)?;
    w.move_to(at);
    let (mut input, keys) = w.parts().ok_or("root")?;
    let mods = keys.event_modifiers();
    let (target, response) = input.wheel(0.0, -120.0, mods);
    assert_ne!(response, EventResponse::Ignored, "rolou");
    assert_ne!(
        target,
        input.root.id(),
        "the target is what lies under the pointer"
    );
    Ok(())
}

#[test]
fn key_codes_and_typed_text_follow_one_table() {
    assert_eq!(key_code(&Key::Named(NamedKey::Backspace)), 8);
    assert_eq!(key_code(&Key::Named(NamedKey::Escape)), 27);
    assert_eq!(key_code(&Key::Named(NamedKey::F11)), 122);
    assert_eq!(key_code(&Key::Named(NamedKey::F2)), 0);
    assert_eq!(key_code(&Key::Character(SmolStr::new("q"))), 81);
    assert_eq!(key_code(&Key::Character(SmolStr::new(""))), 0);
    // Punctuation gives its own key, never Delete (46) or Right (39).
    assert_eq!(key_code(&Key::Character(SmolStr::new("."))), 190);
    assert_eq!(key_code(&Key::Character(SmolStr::new("'"))), 222);
    assert_eq!(key_code(&Key::Character(SmolStr::new("/"))), 191);
    assert_eq!(key_code(&Key::Character(SmolStr::new("-"))), 189);
    assert_eq!(key_code(&Key::Character(SmolStr::new("ç"))), 0);
    assert_eq!(typed_text(Some("a"), true), Some("a"));
    assert_eq!(typed_text(Some("a"), false), None);
    assert_eq!(typed_text(Some("\u{8}"), true), None);
    assert_eq!(typed_text(Some(""), true), None);
    assert_eq!(
        wheel_delta(MouseScrollDelta::LineDelta(1.0, -2.0)),
        (40.0, -80.0)
    );
}

/// A wheel delta that is not a number scrolls nothing (it reached the
/// scroll state as NaN), and a scale factor the system reports as zero,
/// negative or not a number is taken as 1 (the scene divides by it).
#[test]
fn input_from_the_system_that_is_not_a_number_is_neutral() {
    use super::window_input::{system_scale, wheel_delta};
    use winit::event::MouseScrollDelta;
    assert_eq!(
        wheel_delta(MouseScrollDelta::LineDelta(f32::NAN, f32::INFINITY)),
        (0.0, 0.0)
    );
    assert_eq!(
        wheel_delta(MouseScrollDelta::PixelDelta(
            winit::dpi::PhysicalPosition::new(f64::NAN, 3.0)
        )),
        (0.0, 3.0)
    );
    for bad in [0.0, -1.5, f64::NAN, f64::INFINITY] {
        assert_eq!(system_scale(bad), 1.0, "{bad}");
    }
    assert_eq!(system_scale(1.5), 1.5);
}

/// The refresh rate is read again when the window comes back to the
/// front (it may have been changed in the system settings), as it already was
/// after a move or a scale change; other events keep it.
#[test]
fn coming_back_to_the_front_reads_the_refresh_rate_again() {
    let mut app = WinitApp::new("R50-11", 320, 200);
    let id = WindowId::from(3);
    for (event, forgets) in [
        (WindowEvent::Focused(true), true),
        (
            WindowEvent::Moved(winit::dpi::PhysicalPosition::new(4, 4)),
            true,
        ),
        (WindowEvent::Focused(false), false),
        (WindowEvent::CloseRequested, false),
    ] {
        *app.main_refresh_cache() = Some(Some(60_000));
        app.forget_refresh_rate(id, &event);
        assert_eq!(app.main_refresh_cache().is_none(), forgets, "{event:?}");
    }
}

/// The precision of the intermediates is the app's choice, compact by
/// default, and can change at run time.
#[test]
fn the_intermediate_precision_is_chosen_by_the_app() {
    use iron_gpu_wgpu::IntermediatePrecision;
    let app = WinitApp::new("R51-10", 320, 200);
    assert_eq!(app.intermediate_precision(), IntermediatePrecision::Compact);
    let mut app = app.with_intermediate_precision(IntermediatePrecision::High);
    assert_eq!(app.intermediate_precision(), IntermediatePrecision::High);
    app.set_intermediate_precision(IntermediatePrecision::Compact);
    assert_eq!(app.intermediate_precision(), IntermediatePrecision::Compact);
}

/// Every code the host's `key_code` emits is a key of the table, and
/// the keys it emits for punctuation are the ones the table names.
#[test]
fn every_code_the_host_emits_is_a_key_of_the_table() {
    use iron_engine_core::core::keyboard::KeyCode;
    for c in (0x20u8..0x7f).map(char::from) {
        let code = key_code(&Key::Character(SmolStr::new(c.to_string())));
        assert!(
            code == 0 || KeyCode::from_vk(code).is_some_and(|k| !k.name().is_empty()),
            "{c:?} gives {code}, a code the table does not know"
        );
    }
    for (c, name) in [
        (';', "Semicolon"),
        ('\'', "Quote"),
        ('[', "BracketLeft"),
        ('`', "Backquote"),
    ] {
        let code = key_code(&Key::Character(SmolStr::new(c.to_string())));
        assert_eq!(KeyCode::from_vk(code).map(KeyCode::name), Some(name));
    }
}
