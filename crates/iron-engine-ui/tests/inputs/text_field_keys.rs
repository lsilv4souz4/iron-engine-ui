//! A focused text field keeps letters, Space, Backspace and Delete away
//! from the application's root shortcuts, even at the edges of the text.

use iron_engine_ui::core::widget::{EventResponse, Widget};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::engine::LayoutRect;
use iron_engine_ui::widgets::Md3TextField;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 320.0, 48.0)
}

fn key(key_code: u32, ctrl: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code,
        shift: false,
        ctrl,
        alt: false,
    })
}

fn field(focused: bool) -> Md3TextField {
    let mut field = Md3TextField::new("Titulo");
    if focused {
        field.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
    }
    field
}

#[test]
fn focused_field_consumes_letters_digits_and_space() {
    let mut f = field(true);
    for code in [83u32, 74, 75, 76, 73, 79, 88, 84, 48, 57, 32] {
        assert_eq!(
            f.handle_event(&key(code, false), rect()),
            EventResponse::Consumed
        );
    }
}

#[test]
fn focused_field_consumes_backspace_and_delete_when_empty() {
    let mut f = field(true);
    assert_eq!(
        f.handle_event(&key(8, false), rect()),
        EventResponse::Consumed
    );
    assert_eq!(
        f.handle_event(&key(46, false), rect()),
        EventResponse::Consumed
    );
}

#[test]
fn ctrl_shortcuts_still_reach_the_application() {
    let mut f = field(true);
    // Ctrl+S (save) is not text.
    assert_eq!(
        f.handle_event(&key(83, true), rect()),
        EventResponse::Ignored
    );
}

#[test]
fn unfocused_field_lets_every_key_through() {
    let mut f = field(false);
    assert_eq!(
        f.handle_event(&key(83, false), rect()),
        EventResponse::Ignored
    );
    assert_eq!(
        f.handle_event(&key(8, false), rect()),
        EventResponse::Ignored
    );
}
