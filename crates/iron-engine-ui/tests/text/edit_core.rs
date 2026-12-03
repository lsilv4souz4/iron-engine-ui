//! Text editing core (`iron_engine_core::text::edit`) and the first
//! consumers: `Md3TextField` (on_change, on_submit, on_blur,
//! redo, filter, caret blinking via a conductor timer) and
//! `Md3CodeEditor` (undo/redo and drag selection).

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use iron_engine_ui::core::conductor::{HeadlessHost, TestRuntime};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::text::edit::{InputFilter, BLINK_HALF_PERIOD, BLINK_TIMEOUT};
use iron_engine_ui::widgets::{Md3CodeEditor, Md3TextField};

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 320.0, 80.0)
}

fn press(w: &mut dyn Widget, chord: &str) -> Result<EventResponse, String> {
    Ok(w.handle_event(&KeyDsl::press(chord)?, rect()))
}

fn focused(field: &mut Md3TextField) {
    field.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
}

#[test]
fn on_change_fires_once_per_user_edit_and_never_for_moves() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::<String>::new()));
    let c = changes.clone();
    let mut f =
        Md3TextField::new("Name").with_on_change(move |v| c.borrow_mut().push(v.to_owned()));
    focused(&mut f);
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("abc"));
    assert_eq!(*changes.borrow(), ["a", "ab", "abc"]);
    press(&mut f, "Left")?;
    press(&mut f, "Home")?;
    press(&mut f, "Shift+End")?;
    assert_eq!(changes.borrow().len(), 3, "moves do not change the text");
    press(&mut f, "Backspace")?;
    assert_eq!(f.value(), "");
    assert_eq!(changes.borrow().last().map(String::as_str), Some(""));
    // Backspace at the start changes nothing and does not notify.
    press(&mut f, "Backspace")?;
    assert_eq!(changes.borrow().len(), 4);
    // A bound/programmatic change is not a user edit.
    f.set_value("externo");
    press(&mut f, "End")?;
    assert_eq!(changes.borrow().len(), 4);
    Ok(())
}

#[test]
fn on_submit_and_on_blur() -> Result<(), String> {
    let submitted = Rc::new(RefCell::new(Vec::<String>::new()));
    let blurs = Rc::new(RefCell::new(0));
    let (s, b) = (submitted.clone(), blurs.clone());
    let mut f = Md3TextField::new("Search")
        .with_on_submit(move |v| s.borrow_mut().push(v.to_owned()))
        .with_on_blur(move || *b.borrow_mut() += 1);
    focused(&mut f);
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("rust"));
    assert_eq!(press(&mut f, "Enter")?, EventResponse::Consumed);
    assert_eq!(*submitted.borrow(), ["rust"]);
    f.handle_event(&DomEvent::new(DomEventKind::Blur), rect());
    f.handle_event(&DomEvent::new(DomEventKind::Blur), rect());
    assert_eq!(*blurs.borrow(), 1, "only a focused field blurs");
    Ok(())
}

#[test]
fn redo_with_ctrl_y_and_ctrl_shift_z() -> Result<(), String> {
    let mut f = Md3TextField::new("Text");
    focused(&mut f);
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("um"));
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text(" dois"));
    assert_eq!(f.value(), "um dois");
    assert_eq!(press(&mut f, "Ctrl+Z")?, EventResponse::Consumed);
    assert_eq!(f.value(), "um ");
    assert!(f.can_redo());
    assert_eq!(press(&mut f, "Ctrl+Y")?, EventResponse::Consumed);
    assert_eq!(f.value(), "um dois");
    press(&mut f, "Ctrl+Z")?;
    press(&mut f, "Ctrl+Z")?;
    assert_eq!(f.value(), "um");
    assert_eq!(press(&mut f, "Ctrl+Shift+Z")?, EventResponse::Consumed);
    assert_eq!(f.value(), "um ");
    // Nothing left to redo: the shortcut reaches the application.
    press(&mut f, "Ctrl+Y")?;
    assert_eq!(press(&mut f, "Ctrl+Y")?, EventResponse::Ignored);
    // Read-only fields neither undo nor redo.
    let mut ro = Md3TextField::new("RO").with_value("x").with_readonly(true);
    focused(&mut ro);
    assert_eq!(press(&mut ro, "Ctrl+Y")?, EventResponse::Ignored);
    Ok(())
}

#[test]
fn word_motions_and_word_deletion() -> Result<(), String> {
    let mut f = Md3TextField::new("Text").with_value("olá mundo feliz");
    focused(&mut f);
    press(&mut f, "End")?;
    press(&mut f, "Ctrl+Left")?;
    assert_eq!(f.cursor_pos(), 10);
    press(&mut f, "Ctrl+Backspace")?;
    assert_eq!(f.value(), "olá feliz");
    press(&mut f, "Ctrl+Delete")?;
    assert_eq!(f.value(), "olá ");
    Ok(())
}

#[test]
fn input_filter_hook_reformats_with_a_mask() -> Result<(), String> {
    let mask = iron_engine_ui::locale::Mask::new("(99) 99999-9999").map_err(|e| e.to_string())?;
    let mut f = Md3TextField::new("Phone").with_input_filter(InputFilter::mask(mask));
    focused(&mut f);
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("11987654321"));
    assert_eq!(f.value(), "(11) 98765-4321");
    let digits = InputFilter::chars(|c| c.is_ascii_digit());
    let mut n = Md3TextField::new("Age").with_input_filter(digits);
    focused(&mut n);
    KeyDsl::send(&mut n, rect(), &KeyDsl::type_text("4a2"));
    assert_eq!(n.value(), "42");
    Ok(())
}

#[test]
fn unfocused_field_is_tick_idle_and_paints_steadily() -> Result<(), String> {
    let mut f = Md3TextField::new("Name").with_value("abc");
    let r = std_layout(&mut f, 320.0)?;
    assert!(f.tick_idle(), "unfocused: zero idle work");
    assert_idle(&mut f, r)?;
    // Focused without a host: no timer, the caret is steady and visible.
    focused(&mut f);
    assert!(f.tick_idle());
    assert!(f.caret_visible());
    Ok(())
}

#[test]
fn caret_blinks_on_conductor_timers_and_stops_when_idle_or_blurred() {
    let rt = TestRuntime::new();
    let mut host = HeadlessHost::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    let mut f = Md3TextField::new("Name");
    f.set_wakeup_notifier(Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    }));
    focused(&mut f);
    assert!(
        !f.tick_idle(),
        "focused under a host: the blink timer is armed"
    );
    assert!(!f.tick(FRAME), "nothing is due before the half period");
    rt.advance(BLINK_HALF_PERIOD);
    let _ = host.drain();
    assert_eq!(wakes.load(Ordering::Relaxed), 1, "one wake per half period");
    assert!(f.tick(FRAME), "the caret toggles once");
    assert!(!f.caret_visible());
    assert!(!f.tick(FRAME), "and stays put until the next timer");
    // Typing shows the caret and restarts the cycle.
    KeyDsl::send(&mut f, rect(), &KeyDsl::type_text("a"));
    assert!(f.caret_visible());
    // After the timeout the caret stays on and the widget goes idle.
    let mut steps = 0;
    while !f.tick_idle() && steps < 40 {
        rt.advance(BLINK_HALF_PERIOD);
        let _ = host.drain();
        f.tick(FRAME);
        steps += 1;
    }
    assert!(f.tick_idle(), "blinking stops after {BLINK_TIMEOUT:?}");
    assert!(f.caret_visible());
    assert!(steps as u32 <= BLINK_TIMEOUT.as_millis() as u32 / 530 + 2);
    // Blur disarms at once.
    focused(&mut f);
    assert!(!f.tick_idle());
    f.handle_event(&DomEvent::new(DomEventKind::Blur), rect());
    assert!(f.tick_idle());
    rt.advance(Duration::from_secs(2));
    let before = wakes.load(Ordering::Relaxed);
    let _ = host.drain();
    assert_eq!(wakes.load(Ordering::Relaxed), before, "no timer after blur");
}

#[test]
fn reduced_motion_never_blinks() {
    let _rt = TestRuntime::new();
    let _host = HeadlessHost::new();
    let mut f = Md3TextField::new("Name");
    f.set_wakeup_notifier(Arc::new(|| {}));
    f.set_reduced_motion(true);
    focused(&mut f);
    assert!(f.tick_idle());
    assert!(f.caret_visible());
}

fn editor_rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 400.0, 240.0)
}

#[test]
fn code_editor_gains_undo_and_redo() -> Result<(), String> {
    let mut e = Md3CodeEditor::from_text("fn main() {}");
    e.handle_event(&DomEvent::new(DomEventKind::Focus), editor_rect());
    e.is_focused = true;
    e.handle_event(&KeyDsl::press("Ctrl+End")?, editor_rect());
    e.handle_event(&KeyDsl::press("Enter")?, editor_rect());
    KeyDsl::send(&mut e, editor_rect(), &KeyDsl::type_text("x"));
    assert_eq!(e.text(), "fn main() {}\nx");
    assert_eq!(
        e.handle_event(&KeyDsl::press("Ctrl+Z")?, editor_rect()),
        EventResponse::Consumed
    );
    assert_eq!(e.text(), "fn main() {}\n");
    e.handle_event(&KeyDsl::press("Ctrl+Z")?, editor_rect());
    assert_eq!(e.text(), "fn main() {}");
    e.handle_event(&KeyDsl::press("Ctrl+Shift+Z")?, editor_rect());
    e.handle_event(&KeyDsl::press("Ctrl+Y")?, editor_rect());
    assert_eq!(e.text(), "fn main() {}\nx");
    assert_eq!((e.cursor_line, e.cursor_col), (1, 1));
    Ok(())
}

#[test]
fn code_editor_selects_by_pointer_drag() {
    let mut e = Md3CodeEditor::from_text("alpha\nbeta\ngamma");
    let r = editor_rect();
    // Press at the start of "beta" (x left of the text clamps to column 0).
    let line_h = 22.0;
    e.handle_event(&DomEvent::pointer_down(0.0, 4.0 + line_h * 1.5, 0), r);
    assert!(e.is_focused);
    assert!(e.selected_text().is_none());
    // Drag past the end of the last line.
    e.handle_event(&DomEvent::pointer_move(399.0, 4.0 + line_h * 2.5), r);
    e.handle_event(&DomEvent::pointer_up(399.0, 4.0 + line_h * 2.5, 0), r);
    assert_eq!(e.selected_text().as_deref(), Some("beta\ngamma"));
    // The click that follows the drag keeps the selection.
    e.handle_event(
        &DomEvent::with_coords(DomEventKind::Click, 399.0, 4.0 + line_h * 2.5),
        r,
    );
    assert_eq!(e.selected_text().as_deref(), Some("beta\ngamma"));
    // Moves after the release do not extend it.
    e.handle_event(&DomEvent::pointer_move(0.0, 4.0), r);
    assert_eq!(e.selected_text().as_deref(), Some("beta\ngamma"));
}
