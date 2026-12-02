//! A `RedrawRequested` the system sends on its own (Windows
//! `WM_PAINT` while the window is dragged by its title bar) over an
//! unchanged frame draws nothing; every redraw the host asks for draws.
use super::scene::{note_host_redraw, system_redraw_is_redundant, take_host_redraw, PresentedKey};
use super::*;

fn key(width: u32, theme_revision: u64) -> PresentedKey {
    PresentedKey {
        size: [width, 600],
        scale_bits: 1.0f32.to_bits(),
        theme_revision,
    }
}

#[test]
fn host_requests_are_tracked_per_window_and_taken_once() {
    let (a, b) = (WindowId::from(41), WindowId::from(42));
    assert!(!take_host_redraw(a), "nothing asked yet: a system redraw");
    note_host_redraw(a);
    note_host_redraw(a);
    assert!(!take_host_redraw(b));
    assert!(take_host_redraw(a), "the host asked for this one");
    assert!(!take_host_redraw(a), "served: the next one is the system's");
}

#[test]
fn only_a_system_redraw_of_the_presented_frame_is_skipped() {
    let shown = key(800, 3);
    // The window was dragged: the system repaints, nothing changed.
    assert!(system_redraw_is_redundant(false, Some(shown), shown));
    // The host asked (input, tick, job, wake, resize, theme...): draw.
    assert!(!system_redraw_is_redundant(true, Some(shown), shown));
    // Nothing presented yet, or the last attempt failed: draw.
    assert!(!system_redraw_is_redundant(false, None, shown));
    // Size, scale or theme differ from what is on screen: draw.
    assert!(!system_redraw_is_redundant(false, Some(shown), key(801, 3)));
    assert!(!system_redraw_is_redundant(false, Some(shown), key(800, 4)));
    let mut scaled = shown;
    scaled.scale_bits = 1.25f32.to_bits();
    assert!(!system_redraw_is_redundant(false, Some(shown), scaled));
}

#[test]
fn a_headless_host_request_goes_through_the_tracker() {
    // `request_redraw` needs a real window; the tracker it feeds is the
    // same one the main window's RedrawRequested consults.
    let id = WindowId::from(43);
    note_host_redraw(id);
    let app = WinitApp::new("Redraw", 800, 600);
    assert!(app.main_presented.is_none(), "first frame always draws");
    assert!(take_host_redraw(id));
}
