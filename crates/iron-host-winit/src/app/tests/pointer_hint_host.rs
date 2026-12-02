//! Decision 11: the DOM event position (wheel/pointerdown/click) applies to the
//! next button or wheel event, and a newer move discards it.
use super::*;

#[test]
fn button_uses_dom_hint_and_a_newer_move_discards_it() {
    let mut app = WinitApp::new("Hint", 200, 200);
    app.pointer_moved(LogicalPoint::new(5.0, 5.0));
    set_pointer_hint(LogicalPoint::new(120.0, 80.0));
    app.pointer_button(true, 0);
    assert_eq!(app.last_cursor_logical, LogicalPoint::new(120.0, 80.0));
    app.pointer_button(false, 0);
    assert_eq!(app.last_cursor_logical, LogicalPoint::new(120.0, 80.0));

    set_pointer_hint(LogicalPoint::new(1.0, 1.0));
    app.pointer_moved(LogicalPoint::new(50.0, 60.0));
    app.pointer_button(true, 0);
    assert_eq!(app.last_cursor_logical, LogicalPoint::new(50.0, 60.0));
}
