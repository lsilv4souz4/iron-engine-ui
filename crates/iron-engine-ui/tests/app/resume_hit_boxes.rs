//! A window suspended and resumed at the same size, with nothing
//! marked in between, must still answer a click. The host empties its hit
//! boxes and its box map on suspend; the paint cache, which skips a frame in
//! which nothing changed, must not leave them empty.
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::window::WinitApp;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const W: u32 = 600;
const H: u32 = 400;

/// The pointer in an empty corner: nothing is hovered, so suspending marks
/// no widget and the frame after the resume has no reason of its own to paint.
fn pointer_away(app: &mut WinitApp) {
    app.pointer_moved(LogicalPoint::new(W as f32 - 10.0, H as f32 - 10.0));
}

fn press_at_the_button(app: &mut WinitApp) {
    app.pointer_moved(LogicalPoint::new(40.0, 30.0));
    app.pointer_button(true, 0);
    app.pointer_button(false, 0);
}

/// Builds a window with one counting button and settles it.
fn settled_counter() -> (WinitApp, Rc<Cell<u32>>) {
    let clicks = Rc::new(Cell::new(0u32));
    let seen = clicks.clone();
    let button = Md3Button::new("Count", ButtonVariant::Filled)
        .with_on_click(move || seen.set(seen.get() + 1));
    let root = FlexContainer::new(FlexDivStyle::col()).with_child(button);
    let mut app = WinitApp::new("resume", W, H).with_root(root);
    assert!(
        (0..60).any(|i| !frame(&mut app, i)),
        "rests before the click"
    );
    (app, clicks)
}

fn frame(app: &mut WinitApp, index: u32) -> bool {
    let now = base() + Duration::from_millis(17 * (u64::from(index) + 1));
    let (_, animating) = app.step_frame_with_now(now);
    assert!(app.build_main_scene(W, H));
    animating
}

fn base() -> Instant {
    thread_local! {
        static BASE: Instant = Instant::now();
    }
    BASE.with(|b| *b)
}

/// Frames from `from` on, until they stop asking for more.
fn settle(app: &mut WinitApp, from: u32) -> u32 {
    let mut index = from;
    while frame(app, index) && index < from + 200 {
        index += 1;
    }
    index + 1
}

#[test]
fn a_click_lands_after_a_suspend_and_resume_with_nothing_marked() {
    let (mut app, clicks) = settled_counter();
    press_at_the_button(&mut app);
    pointer_away(&mut app);
    let mut at = settle(&mut app, 100);
    assert_eq!(clicks.get(), 1, "the click lands before the suspend");

    // Suspend and resume at the same size; no widget is marked.
    app.suspend_native_windows();
    app.resume_native_windows();
    for _ in 0..3 {
        frame(&mut app, at);
        at += 1;
    }
    press_at_the_button(&mut app);
    settle(&mut app, at);
    assert_eq!(clicks.get(), 2, "the click lands after the resume");
}

/// The same for a window covered and uncovered: the host empties the same
/// two collections when the window is occluded.
#[test]
fn a_click_lands_after_the_window_is_covered_and_uncovered() {
    let (mut app, clicks) = settled_counter();
    press_at_the_button(&mut app);
    pointer_away(&mut app);
    let mut at = settle(&mut app, 100);
    assert_eq!(clicks.get(), 1);

    app.set_main_occluded(true);
    app.set_main_occluded(false);
    for _ in 0..3 {
        frame(&mut app, at);
        at += 1;
    }
    press_at_the_button(&mut app);
    settle(&mut app, at);
    assert_eq!(
        clicks.get(),
        2,
        "the click lands after the window is uncovered"
    );
}
