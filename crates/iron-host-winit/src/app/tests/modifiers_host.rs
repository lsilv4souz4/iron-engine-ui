//! Main and secondary windows publish modifiers by one rule, the same
//! one the wheel and the shortcut paths use (Cmd is the action key on macOS).

use super::input::event_modifiers;
use super::*;
use iron_engine_core::js::events::EventModifiers;

#[test]
fn action_modifier_is_ctrl_off_macos_and_command_on_macos() {
    let off_mac = event_modifiers(false, true, false, true, false);
    assert_eq!(
        off_mac,
        EventModifiers {
            ctrl: true,
            shift: false,
            alt: true
        }
    );
    // On macOS a raw Ctrl is not the action modifier; Cmd (Super) is.
    assert!(!event_modifiers(true, true, false, false, false).ctrl);
    assert!(event_modifiers(true, false, true, false, true).ctrl);
    assert!(!event_modifiers(false, false, false, false, true).ctrl);
}

#[test]
fn main_window_modifiers_match_the_action_shortcut_rule() {
    let mut app = WinitApp::new("Mods", 800, 600);
    app.ctrl_pressed = true;
    app.alt_pressed = true;
    let mods = app.event_modifiers();
    assert_eq!(mods.ctrl, app.is_action_modifier_pressed());
    assert!(mods.alt && !mods.shift);
}
