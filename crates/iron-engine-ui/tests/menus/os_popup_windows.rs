//! A menu that does not fit the window may leave it as an OS popup
//! window (opt-in `with_os_windows(true)`, when the host says it can). The
//! widget side is headless here: the request queue of
//! `iron_engine_core::core::popup_window` stands in for the host.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use crate::support;
use support::*;

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::core::popup_window::{
    dismiss_popup_window, push_popup_window_event, set_os_popup_windows_available,
    take_popup_window_requests, PopupWindowRequest,
};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3MenuButton;

fn many(n: usize) -> Vec<Md3MenuItem> {
    (0..n)
        .map(|i| Md3MenuItem::new(format!("item{i}"), format!("Item {i}")))
        .collect()
}

fn open_menu(root: &mut Box<dyn Widget>, w: f32, h: f32) -> LayoutRect {
    let frame = Frame::draw(root, w, h);
    let rect = frame.boxes[&root.id()];
    let mut e = DomEvent::new(DomEventKind::Click);
    e.client_x = rect.x + rect.width * 0.5;
    e.client_y = rect.y + rect.height * 0.5;
    root.handle_event(&e, rect);
    rect
}

fn menu(root: &dyn Widget) -> &Md3MenuButton {
    root.as_any().downcast_ref().expect("menu button")
}

#[test]
fn a_menu_that_does_not_fit_leaves_the_window_when_allowed() {
    let _ = take_popup_window_requests();
    set_os_popup_windows_available(true);
    let mut root: Box<dyn Widget> =
        Box::new(Md3MenuButton::new("More", many(40)).with_os_windows(true));
    let rect = open_menu(&mut root, 600.0, 160.0);
    assert!(menu(root.as_ref()).is_open());
    // The paint decides: the 40 items do not fit 160 dp.
    let frame = Frame::draw(&mut root, 600.0, 160.0);
    let id = menu(root.as_ref())
        .os_popup_window()
        .expect("the menu went to an OS window");
    let requests = take_popup_window_requests();
    let open = requests
        .iter()
        .find_map(|r| match r {
            PopupWindowRequest::Open {
                id: rid,
                position,
                size,
                ..
            } if *rid == id => Some((*position, *size)),
            _ => None,
        })
        .expect("one Open request");
    assert!(open.1 .1 > 160.0, "taller than the window: {open:?}");
    assert!(open.0 .1 >= rect.y, "placed under the anchor: {open:?}");
    // Nothing of the menu is painted on the overlay of the main window.
    assert!(
        !frame.overlay_text.iter().any(|t| t.text == "Item 30"),
        "the items live in the popup window"
    );
    // An event from the popup window reaches the real menu on the next tick,
    // and the mirror is refreshed.
    let mut hover = DomEvent::new(DomEventKind::PointerMove {
        x: open.0 .0 + 20.0,
        y: open.0 .1 + 30.0,
    });
    hover.client_x = open.0 .0 + 20.0;
    hover.client_y = open.0 .1 + 30.0;
    push_popup_window_event(id, hover);
    assert!(
        root.tick(1.0 / 60.0),
        "the host keeps ticking while the popup is out"
    );
    let _ = Frame::draw(&mut root, 600.0, 160.0);
    let requests = take_popup_window_requests();
    assert!(
        requests
            .iter()
            .any(|r| matches!(r, PopupWindowRequest::Update { id: rid, .. } if *rid == id)),
        "an Update follows the event: {requests:?}"
    );
    // The host dismisses it (the main window lost focus): the menu closes
    // and the window is asked to close.
    dismiss_popup_window(id);
    root.tick(1.0 / 60.0);
    assert!(!menu(root.as_ref()).is_open());
    assert_eq!(menu(root.as_ref()).os_popup_window(), None);
    let requests = take_popup_window_requests();
    assert!(
        requests
            .iter()
            .any(|r| matches!(r, PopupWindowRequest::Close { id: rid } if *rid == id)),
        "{requests:?}"
    );
    set_os_popup_windows_available(false);
}

#[test]
fn a_menu_that_fits_or_a_host_without_popup_windows_stays_inside() {
    let _ = take_popup_window_requests();
    set_os_popup_windows_available(true);
    // Fits: 4 items in 400 dp.
    let mut root: Box<dyn Widget> =
        Box::new(Md3MenuButton::new("More", many(4)).with_os_windows(true));
    open_menu(&mut root, 600.0, 400.0);
    let frame = Frame::draw(&mut root, 600.0, 400.0);
    assert_eq!(menu(root.as_ref()).os_popup_window(), None);
    assert!(take_popup_window_requests().is_empty());
    assert!(frame.overlay_text.iter().any(|t| t.text == "Item 2"));
    // Does not fit, but the host cannot: painted (and cut) inside.
    set_os_popup_windows_available(false);
    let mut root: Box<dyn Widget> =
        Box::new(Md3MenuButton::new("More", many(40)).with_os_windows(true));
    open_menu(&mut root, 600.0, 160.0);
    let frame = Frame::draw(&mut root, 600.0, 160.0);
    assert_eq!(menu(root.as_ref()).os_popup_window(), None);
    assert!(take_popup_window_requests().is_empty());
    assert!(frame.overlay_text.iter().any(|t| t.text == "Item 0"));
    // Not asked for: inside, whatever the host can do.
    set_os_popup_windows_available(true);
    let mut root: Box<dyn Widget> = Box::new(Md3MenuButton::new("More", many(40)));
    open_menu(&mut root, 600.0, 160.0);
    let _ = Frame::draw(&mut root, 600.0, 160.0);
    assert_eq!(menu(root.as_ref()).os_popup_window(), None);
    assert!(take_popup_window_requests().is_empty());
    set_os_popup_windows_available(false);
}

#[test]
fn closing_the_menu_from_the_main_window_closes_the_popup_window() {
    let _ = take_popup_window_requests();
    set_os_popup_windows_available(true);
    let mut root: Box<dyn Widget> =
        Box::new(Md3MenuButton::new("More", many(40)).with_os_windows(true));
    let rect = open_menu(&mut root, 600.0, 160.0);
    let _ = Frame::draw(&mut root, 600.0, 160.0);
    let id = menu(root.as_ref()).os_popup_window().expect("out");
    let _ = take_popup_window_requests();
    // Escape in the main window.
    root.handle_event(&key(KeyCode::Escape.vk()), rect);
    assert!(!menu(root.as_ref()).is_open());
    assert_eq!(menu(root.as_ref()).os_popup_window(), None);
    let requests = take_popup_window_requests();
    assert!(
        matches!(requests.as_slice(), [PopupWindowRequest::Close { id: rid }] if *rid == id),
        "{requests:?}"
    );
    assert_idle(root.as_mut(), rect).expect("rests after closing");
    set_os_popup_windows_available(false);
}
