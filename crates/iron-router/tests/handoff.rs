#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Web page routes in the core. `#[web]` routes say they show a
//! web page and may name their own [`WebPolicy`]; a navigator told to hand
//! some routes off answers [`NavOutcome::Handoff`] once the guards allow,
//! without changing the stacks.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::cell::Cell;
use std::rc::Rc;

use iron_platform::OsFamily;
use iron_router::{Decision, NavAction, NavOutcome, Navigator, Routable, Transition, WebPolicy};

iron_router::routes! {
    /// The routes of the test.
    pub enum Route {
        #[route("/")]
        Home,
        #[route("/items/:id")]
        Item { id: u32 },
        #[route("/login")]
        Login,
        #[web("/help/*path")]
        Help { path: String },
        #[web("/manual/:page", NewTab)]
        Manual { page: String },
    }
}

fn help() -> Route {
    Route::Help {
        path: "start".into(),
    }
}

#[test]
fn web_routes_say_so_and_may_name_their_policy() {
    assert!(help().web());
    assert_eq!(help().web_policy(), None, "the router's default applies");
    let manual = Route::Manual { page: "a".into() };
    assert!(manual.web());
    assert_eq!(manual.web_policy(), Some(WebPolicy::NewTab));
    assert_eq!(manual.to_url(), "/manual/a");
    assert_eq!("/manual/a".parse::<Route>().unwrap(), manual);
    assert!(!Route::Home.web());
    assert_eq!(Route::Home.web_policy(), None);
}

#[test]
fn the_default_policy_follows_the_platform_family() {
    assert_eq!(
        WebPolicy::for_family(OsFamily::Web, true),
        WebPolicy::BrowserNavigate
    );
    for family in [
        OsFamily::Windows,
        OsFamily::MacOs,
        OsFamily::Linux,
        OsFamily::Android,
        OsFamily::Ios,
    ] {
        assert_eq!(WebPolicy::for_family(family, true), WebPolicy::Embedded);
        assert_eq!(
            WebPolicy::for_family(family, false),
            WebPolicy::ExternalBrowser,
            "no web view: the system browser"
        );
    }
    assert_eq!(
        WebPolicy::for_family(OsFamily::Other, true),
        WebPolicy::ExternalBrowser
    );
}

fn navigator(blocked: Rc<Cell<bool>>) -> Navigator<Route, ()> {
    Navigator::builder(Route::Home, ())
        .guard_named(
            "help_guard",
            move |t: &Transition<'_, Route>, _: &()| match t.to {
                Some(Route::Help { .. }) if blocked.get() => Decision::Block,
                Some(Route::Login) => Decision::Redirect(help()),
                _ => Decision::Allow,
            },
        )
        .hand_off(Routable::web)
        .build()
}

#[test]
fn handed_off_routes_pass_the_guards_and_leave_the_stacks_alone() {
    let blocked = Rc::new(Cell::new(true));
    let mut nav = navigator(Rc::clone(&blocked));
    nav.push(Route::Item { id: 1 });
    let saved = nav.save();
    assert_eq!(
        nav.push(help()),
        NavOutcome::Blocked {
            guard: "help_guard"
        },
        "the enter guard runs before the hand-off"
    );
    blocked.set(false);
    for outcome in [
        nav.push(help()),
        nav.navigate(help()),
        nav.replace(help()),
        nav.open_url("/help/start").unwrap(),
    ] {
        assert_eq!(outcome, NavOutcome::Handoff(help()));
    }
    assert_eq!(nav.save(), saved, "nothing entered a stack");
    assert_eq!(nav.current(), Some(&Route::Item { id: 1 }));
    // A redirect to a web route is handed off too.
    assert_eq!(nav.push(Route::Login), NavOutcome::Handoff(help()));
    // Other routes enter as usual.
    assert!(matches!(
        nav.push(Route::Item { id: 2 }),
        NavOutcome::Changed(_)
    ));
}

#[test]
fn a_pending_guard_hands_off_when_it_allows() {
    let mut nav = Navigator::builder(Route::Home, ())
        .guard(|t: &Transition<'_, Route>, _: &()| match t.to {
            Some(Route::Help { .. }) => t.pending(),
            _ => Decision::Allow,
        })
        .hand_off(Routable::web)
        .build();
    let NavOutcome::Pending(token) = nav.push(help()) else {
        panic!("pending");
    };
    assert_eq!(
        nav.resolve(token, Decision::Allow).unwrap(),
        NavOutcome::Handoff(help())
    );
    assert_eq!(nav.current(), Some(&Route::Home));
}

#[test]
fn without_a_hand_off_web_routes_enter_like_any_route() {
    let mut nav = Navigator::builder(Route::Home, ()).build();
    assert!(matches!(nav.push(help()), NavOutcome::Changed(_)));
    assert_eq!(nav.current(), Some(&help()));
    // Set later, on a built navigator (the UI binding does it).
    nav.set_hand_off(|route: &Route| route.web_policy() == Some(WebPolicy::NewTab));
    let manual = Route::Manual { page: "x".into() };
    assert_eq!(nav.push(manual.clone()), NavOutcome::Handoff(manual));
    assert!(matches!(
        nav.apply(NavAction::Push(help())),
        NavOutcome::Changed(_)
    ));
}
