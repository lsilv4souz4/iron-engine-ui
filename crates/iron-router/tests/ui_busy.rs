#![cfg_attr(not(feature = "ui"), allow(missing_docs))]
#![cfg(feature = "ui")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! E64.11: an order given while the navigator is busy (from a guard, a
//! listener or a typed result) is queued or answered with an error of its
//! own; none disappears. Every test gives the order from inside a
//! listener, where the navigator is borrowed.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use common::Route;
use iron_engine_ui::core::telemetry::TelemetryRecorder;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_router::ui::{RouteWindow, Router, RouterView};
use iron_router::{Decision, NavOutcome, Navigator, Token, Transition};

#[derive(Debug, Clone, Default)]
struct Session {
    logged_in: bool,
}

fn session_router() -> Router<Route, Session> {
    Router::new(Navigator::builder(Route::Cameras, Session { logged_in: true }).build())
}

/// Runs `order` once, inside the navigator, on the first event it reports.
fn from_inside(router: &Router<Route, Session>, order: impl Fn() + 'static) {
    let done = Cell::new(false);
    let _ = router
        .subscribe(move |_| {
            if !done.replace(true) {
                order();
            }
        })
        .unwrap();
}

#[test]
fn a_context_change_given_while_busy_is_made_in_the_next_drain() {
    let router = session_router();
    let inside = router.clone();
    from_inside(&router, move || {
        inside.update_ctx(|session| session.logged_in = false);
    });
    router.push(Route::Camera { id: 1 });
    router.drain();
    assert!(
        !router.read(|nav| nav.ctx().logged_in).unwrap(),
        "the change was dropped"
    );
}

#[test]
fn clearing_the_history_while_busy_is_made_in_the_next_drain() {
    let router = session_router();
    router.push(Route::Camera { id: 1 });
    assert!(router.can_history_back());
    let inside = router.clone();
    from_inside(&router, move || inside.clear_history());
    router.push(Route::Camera { id: 2 });
    router.drain();
    assert!(!router.can_history_back(), "clear_history was dropped");
}

#[test]
fn a_telemetry_recorder_given_while_busy_is_set_in_the_next_drain() {
    let telemetry = TelemetryRecorder::new("test", "0");
    let router = session_router();
    let inside = router.clone();
    let given = telemetry.clone();
    from_inside(&router, move || inside.set_telemetry(given.clone()));
    router.push(Route::Camera { id: 1 });
    router.drain();
    router.push(Route::Camera { id: 2 });
    assert!(
        telemetry.to_json().contains("/cameras/2"),
        "the recorder was dropped: {}",
        telemetry.to_json()
    );
}

#[test]
fn an_answer_given_by_a_guard_is_queued_not_refused() {
    let slot: Rc<RefCell<Option<Router<Route, Session>>>> = Rc::default();
    let answered: Rc<RefCell<Option<Token>>> = Rc::default();
    let (inside, token_out) = (Rc::clone(&slot), Rc::clone(&answered));
    let nav = Navigator::builder(Route::Cameras, Session::default())
        .guard(move |t: &Transition<'_, Route>, _: &Session| match t.to {
            Some(Route::Camera { id: 5 }) => {
                // The answer comes at once, from inside the guard.
                if let Some(router) = inside.borrow().as_ref() {
                    let reply = router.resolve(t.token(), Decision::Allow);
                    *token_out.borrow_mut() = Some(t.token());
                    assert!(reply.is_ok(), "the answer was refused as unknown");
                }
                t.pending()
            }
            _ => Decision::Allow,
        })
        .build();
    let router = Router::new(nav);
    *slot.borrow_mut() = Some(router.clone());
    assert!(matches!(
        router.push(Route::Camera { id: 5 }),
        NavOutcome::Pending(_)
    ));
    assert!(answered.borrow().is_some());
    router.drain();
    assert_eq!(router.current(), Some(Route::Camera { id: 5 }));
}

/// A router whose guard owns `probe`: `probe`'s count says whether the
/// navigator is still alive.
fn probed_router(probe: &Rc<()>) -> Router<Route, Session> {
    let held = Rc::clone(probe);
    Router::new(
        Navigator::builder(Route::Cameras, Session::default())
            .guard(move |_: &Transition<'_, Route>, _: &Session| {
                let _ = &held;
                Decision::Allow
            })
            .build(),
    )
}

/// U11: what the router hands out (the saved-state entry, the MCP hooks)
/// must not keep the navigator alive after the window is gone.
#[test]
fn a_saved_state_entry_does_not_keep_the_router_alive() {
    let probe = Rc::new(());
    let router = probed_router(&probe);
    let entry = router.save_state("e64-11/alive", 1).unwrap();
    assert!(Rc::strong_count(&probe) > 1);
    drop(router);
    assert_eq!(
        Rc::strong_count(&probe),
        1,
        "the saved-state entry kept the navigator alive"
    );
    drop(entry);
}

#[cfg(feature = "mcp")]
#[test]
fn the_mcp_hooks_do_not_keep_the_router_alive() {
    let probe = Rc::new(());
    let router = probed_router(&probe);
    let hooks = router.mcp_hooks(Vec::new());
    drop(router);
    assert_eq!(
        Rc::strong_count(&probe),
        1,
        "the MCP hooks kept the navigator alive"
    );
    // The hooks answer, politely, with the router gone.
    assert_eq!(
        hooks.current_page.as_ref().map(|page| page()),
        Some(String::new())
    );
    assert_eq!(
        hooks.navigate.as_ref().map(|go| go("/cameras")),
        Some(false)
    );
}

fn window_screen(_: &Route) -> Box<dyn Widget> {
    Box::new(FlexContainer::col())
}

#[test]
fn a_window_asked_while_busy_answers_busy_not_no_host() {
    let router = session_router()
        .with_windows(|session| Navigator::builder(Route::Cameras, session).build());
    let inside = router.clone();
    let reply: Rc<RefCell<Option<String>>> = Rc::default();
    let out = Rc::clone(&reply);
    from_inside(&router, move || {
        let result = inside.open_window(
            Route::Camera { id: 7 },
            RouteWindow::new("x", 10, 10),
            |window| Box::new(RouterView::new(window, window_screen)),
        );
        *out.borrow_mut() = Some(match result {
            Err(error) => format!("{error:?}").to_lowercase(),
            Ok(_) => "opened".to_owned(),
        });
    });
    router.push(Route::Camera { id: 1 });
    assert_eq!(reply.borrow().as_deref(), Some("busy"));
}

#[test]
fn a_busy_window_still_takes_the_shared_context() {
    let build = |session: Session| Navigator::builder(Route::Cameras, session).build();
    let main = Router::new(build(Session { logged_in: true })).with_windows(build);
    let opened: Rc<RefCell<Option<Router<Route, Session>>>> = Rc::default();
    let keep = Rc::clone(&opened);
    let mut host = iron_engine_ui::core::conductor::HeadlessHost::new();
    let _ = main
        .open_window(
            Route::Camera { id: 7 },
            RouteWindow::new("w", 10, 10).with_handle(host.handle()),
            move |window| {
                *keep.borrow_mut() = Some(window.clone());
                Box::new(RouterView::new(window, window_screen))
            },
        )
        .unwrap();
    let _ = host.drain();
    let other = opened.borrow().clone().unwrap();
    // `other` is busy (inside its own listener) when `main` changes the
    // context: it used to skip the change for good.
    let source = main.clone();
    from_inside(&other, move || {
        source.update_ctx(|session| session.logged_in = false);
    });
    other.push(Route::Camera { id: 8 });
    assert!(!main.read(|nav| nav.ctx().logged_in).unwrap());
    other.drain();
    assert!(
        !other.read(|nav| nav.ctx().logged_in).unwrap(),
        "the busy window never took the shared context"
    );
}
