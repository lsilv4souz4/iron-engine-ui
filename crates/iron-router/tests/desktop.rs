#![cfg_attr(not(feature = "ui"), allow(missing_docs))]
#![cfg(feature = "ui")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The desktop pieces of the UI binding — the browser Back and
//! Forward keys (where the host sends the side mouse buttons), a route in a
//! window of its own with its own navigator and the guard context shared,
//! links through the aliases, and saved state that a launch with an
//! explicit destination does not restore.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use iron_engine_ui::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use common::{Route, Tab};
use iron_engine_ui::core::conductor::HeadlessHost;
use iron_engine_ui::core::host_window::HostWindowId;
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::core::widget::{EventResponse, FlexContainer, Widget};
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_router::ui::{RouteWindow, Router, RouterView, WindowError};
use iron_router::{Decision, LinkAliases, NavOutcome, Navigator, Transition};

fn screen(_: &Route) -> Box<dyn Widget> {
    Box::new(FlexContainer::col())
}

fn layout(view: &mut RouterView<Route>) {
    let mut engine = LayoutEngine::new();
    view.layout(&mut engine, &CssContext::new(800.0, 600.0));
}

fn key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl: false,
        alt: false,
    })
}

#[test]
fn browser_back_and_forward_walk_the_timeline() {
    assert_eq!(KeyCode::BrowserBack.vk(), 166);
    assert_eq!(KeyCode::BrowserForward.vk(), 167);
    assert_eq!(
        KeyCode::from_name("BrowserBack"),
        Some(KeyCode::BrowserBack)
    );
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let mut view = RouterView::new(router.clone(), screen);
    layout(&mut view);
    let boxes = LayoutBoxes::default();
    assert_eq!(
        view.handle_global_shortcut(&key(KeyCode::BrowserBack.vk()), &boxes),
        EventResponse::Ignored,
        "nothing behind: the event goes on"
    );
    router.push(Route::Camera { id: 1 });
    view.sync();
    assert_ne!(
        view.handle_global_shortcut(&key(KeyCode::BrowserBack.vk()), &boxes),
        EventResponse::Ignored
    );
    assert_eq!(router.current(), Some(Route::Cameras));
    assert_ne!(
        view.handle_global_shortcut(&key(KeyCode::BrowserForward.vk()), &boxes),
        EventResponse::Ignored
    );
    assert_eq!(router.current(), Some(Route::Camera { id: 1 }));
}

#[derive(Debug, Clone, Default)]
struct Session {
    logged_in: bool,
}

fn requires_login(t: &Transition<'_, Route>, session: &Session) -> Decision<Route> {
    match t.to {
        Some(Route::Login) | None => Decision::Allow,
        Some(_) if session.logged_in => Decision::Allow,
        Some(_) => Decision::Redirect(Route::Login),
    }
}

fn no_camera_13(t: &Transition<'_, Route>, _: &Session) -> Decision<Route> {
    match t.to {
        Some(Route::Camera { id: 13 }) => Decision::Block,
        _ => Decision::Allow,
    }
}

/// The app's navigator: one per window, built the same way.
fn navigator(session: Session) -> Navigator<Route, Session> {
    Navigator::builder(Route::Cameras, session)
        .guard_named("requires_login", requires_login)
        .guard_named("no_camera_13", no_camera_13)
        .build()
}

fn window_router(router: &Router<Route, Session>, title: &str) -> Router<Route, Session> {
    let opened: Rc<RefCell<Option<Router<Route, Session>>>> = Rc::default();
    let keep = Rc::clone(&opened);
    let returned = router
        .open_window(
            Route::Camera { id: 7 },
            RouteWindow::new(title, 800, 600),
            move |window| {
                *keep.borrow_mut() = Some(window.clone());
                Box::new(RouterView::new(window, |_: &Route| {
                    Box::new(FlexContainer::col()) as Box<dyn Widget>
                }))
            },
        )
        .unwrap();
    let built = opened.borrow().clone().unwrap();
    assert_eq!(built.current(), returned.current());
    returned
}

#[test]
fn a_route_opens_in_a_window_with_its_own_navigator() {
    let mut host = HeadlessHost::new();
    let main = Router::new(navigator(Session { logged_in: true })).with_windows(navigator);
    main.push(Route::Camera { id: 1 });

    let opened: Rc<Cell<Option<HostWindowId>>> = Rc::default();
    let seen = Rc::clone(&opened);
    let window = main
        .open_window(
            Route::Camera { id: 7 },
            RouteWindow::new("Camera 7", 800, 600)
                .with_handle(host.handle())
                .with_on_open(move |id| seen.set(id)),
            |window| Box::new(RouterView::new(window, screen)),
        )
        .unwrap();
    assert!(
        host.opened_windows().is_empty(),
        "the window opens on the host's next turn"
    );
    let _ = host.drain();
    assert_eq!(host.opened_windows().len(), 1);
    assert!(opened.get().is_some());
    assert!(host.opened_windows()[0].is::<RouterView<Route, Session>>());

    // Its own navigator: the deep link's stack, its own timeline.
    assert_eq!(window.current(), Some(Route::Camera { id: 7 }));
    assert!(
        !window.can_history_back(),
        "the window's history starts there"
    );
    window.pop();
    assert_eq!(window.current(), Some(Route::Cameras));
    assert_eq!(
        main.current(),
        Some(Route::Camera { id: 1 }),
        "main unchanged"
    );
    main.history_back();
    assert_eq!(main.current(), Some(Route::Cameras));
    assert_eq!(window.current(), Some(Route::Cameras));
    window.push(Route::Camera { id: 8 });
    assert_eq!(main.current(), Some(Route::Cameras));
    assert_eq!(main.windows(), 2, "the main window and the new one");
}

#[test]
fn the_guard_context_is_shared_by_the_windows() {
    let _host = HeadlessHost::new();
    let main = Router::new(navigator(Session { logged_in: true })).with_windows(navigator);
    main.push(Route::Camera { id: 1 });
    let window = window_router(&main, "Camera");
    assert_eq!(window.current(), Some(Route::Camera { id: 7 }));
    assert!(window.read(|nav| nav.ctx().logged_in).unwrap());

    // Logging out in one window rechecks the guards of every window.
    window.update_ctx(|session| session.logged_in = false);
    assert!(!main.read(|nav| nav.ctx().logged_in).unwrap());
    assert_eq!(window.current(), Some(Route::Login));
    assert_eq!(main.current(), Some(Route::Login));
    main.update_ctx(|session| session.logged_in = true);
    assert!(window.read(|nav| nav.ctx().logged_in).unwrap());
    assert_eq!(main.windows(), 2);
}

#[test]
fn a_window_the_guards_or_the_host_refuse() {
    // Without `with_windows` the router cannot build a navigator.
    let _host = HeadlessHost::new();
    let plain = Router::new(navigator(Session { logged_in: true }));
    assert!(matches!(
        plain.open_window(Route::Cameras, RouteWindow::new("x", 10, 10), |w| {
            Box::new(RouterView::new(w, screen))
        }),
        Err(WindowError::NotConfigured)
    ));

    // A guard says no: nothing is posted.
    let mut host = HeadlessHost::new();
    let main = Router::new(navigator(Session { logged_in: true })).with_windows(navigator);
    assert!(matches!(
        main.open_window(
            Route::Camera { id: 13 },
            RouteWindow::new("x", 10, 10).with_handle(host.handle()),
            |w| Box::new(RouterView::new(w, screen)),
        ),
        Err(WindowError::Refused(outcome))
            if *outcome == NavOutcome::Blocked { guard: "no_camera_13" }
    ));
    let _ = host.drain();
    assert!(host.opened_windows().is_empty());
    assert_eq!(main.windows(), 1);

    // A host without other windows (web page, phone): `on_open(None)`.
    let mut host = HeadlessHost::new().without_new_windows();
    let answer: Rc<Cell<Option<Option<HostWindowId>>>> = Rc::default();
    let seen = Rc::clone(&answer);
    let window = main
        .open_window(
            Route::Camera { id: 2 },
            RouteWindow::new("x", 10, 10)
                .with_handle(host.handle())
                .with_on_open(move |id| seen.set(Some(id))),
            |w| Box::new(RouterView::new(w, screen)),
        )
        .unwrap();
    let _ = host.drain();
    assert_eq!(answer.get(), Some(None), "refused");
    drop(window);
    assert_eq!(main.windows(), 1, "the refused window's router is gone");
}

#[test]
fn links_go_through_the_aliases_and_the_guards() {
    let router = Router::new(
        Navigator::builder(Route::Cameras, ())
            .link_aliases(
                LinkAliases::new()
                    .alias("/camera/:id", "/cameras/:id")
                    .unwrap(),
            )
            .build(),
    );
    assert!(matches!(
        router.open_url("app://camera/5"),
        Ok(NavOutcome::Changed(_))
    ));
    assert_eq!(router.current(), Some(Route::Camera { id: 5 }));
    assert!(router.open_url("app://nowhere/at/all").is_err());
}

#[test]
fn an_explicit_destination_keeps_the_saved_state_from_restoring() {
    use iron_engine_ui::core::saved_state::{self, MemoryStore, SaveMode, SaveOutcome};
    let store = MemoryStore::default();
    let first = store.clone();
    std::thread::spawn(move || {
        let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
        let _entry = router.save_state("nav", 1).unwrap();
        saved_state::open(Some(Arc::new(first)));
        router.push(Route::Camera { id: 5 });
        router.switch_tab(Tab::Plates);
        assert_eq!(saved_state::save(SaveMode::Blocking), SaveOutcome::Written);
    })
    .join()
    .unwrap();
    let second = store.clone();
    let explicit = std::thread::spawn(move || {
        // The launch named a page: it wins over the saved navigation, which
        // is still saved from this run on.
        let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
        router.open_url("/cameras/9").unwrap();
        let _entry = router.save_state_only("nav", 1).unwrap();
        saved_state::open(Some(Arc::new(second)));
        assert_eq!(router.current(), Some(Route::Camera { id: 9 }));
        assert_eq!(saved_state::save(SaveMode::Blocking), SaveOutcome::Written);
        router.read(|nav| nav.save()).unwrap()
    })
    .join()
    .unwrap();
    std::thread::spawn(move || {
        let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
        let _entry = router.save_state("nav", 1).unwrap();
        saved_state::open(Some(Arc::new(store)));
        assert_eq!(router.read(|nav| nav.save()).unwrap(), explicit);
        assert_eq!(router.current(), Some(Route::Camera { id: 9 }));
    })
    .join()
    .unwrap();
}
