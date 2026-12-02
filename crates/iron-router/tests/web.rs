#![cfg_attr(not(feature = "web"), allow(missing_docs))]
#![cfg(feature = "web")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The router and the browser's session history, without UI. The
//! in-memory history of `iron-platform` stands in for the browser: the
//! entry id goes in `history.state`, `popstate` brings that entry back
//! (Back and Forward, without pushing again), the first address is a deep
//! link, a reload keeps the place, and the address can carry a base path
//! or live in the fragment.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use std::rc::Rc;

use common::Route;
use iron_platform::{BrowserHistory, MemoryBrowserHistory};
use iron_router::web::{BrowserRouting, BrowserSync, WebUrls};
use iron_router::{Decision, NavCause, NavOutcome, Navigator};

type Nav = Navigator<Route, ()>;

fn nav() -> Nav {
    Navigator::builder(Route::Cameras, ()).build()
}

fn title(route: &Route) -> String {
    match route {
        Route::Cameras => "Cameras".into(),
        Route::Camera { id } => format!("Camera {id}"),
        other => format!("{other:?}"),
    }
}

fn attach(history: &MemoryBrowserHistory, nav: &mut Nav, urls: WebUrls) -> BrowserSync<Route> {
    let routing = BrowserRouting::new(urls).with_title(title);
    let (sync, _outcome) = BrowserSync::attach(Rc::new(history.clone()), routing, nav);
    sync
}

/// Runs `f` on the navigator and tells the sync, as the UI binding does.
fn act(
    sync: &mut BrowserSync<Route>,
    nav: &mut Nav,
    f: impl FnOnce(&mut Nav) -> NavOutcome<Route>,
) {
    let outcome = f(nav);
    sync.after(nav, &outcome);
}

/// The browser delivers its pending moves and the sync answers each one.
fn deliver(history: &MemoryBrowserHistory, sync: &mut BrowserSync<Route>, nav: &mut Nav) {
    let pops = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = Rc::clone(&pops);
    let _subscription = history
        .subscribe(Box::new(move |pop| seen.borrow_mut().push(pop.clone())))
        .unwrap();
    history.deliver();
    for pop in pops.take() {
        sync.pop(nav, &pop);
    }
}

fn press(history: &MemoryBrowserHistory, sync: &mut BrowserSync<Route>, nav: &mut Nav, back: bool) {
    if back {
        history.go(-1).unwrap();
    } else {
        history.go(1).unwrap();
    }
    deliver(history, sync, nav);
}

fn current(nav: &Nav) -> Route {
    nav.current().cloned().unwrap()
}

#[test]
fn every_change_is_an_entry_with_the_entry_id_in_the_state() {
    let history = MemoryBrowserHistory::new("/cameras");
    let mut nav = nav();
    let mut sync = attach(&history, &mut nav, WebUrls::path());
    assert_eq!(history.len(), 1, "the first entry is rewritten, not pushed");
    let mark = history.state().unwrap();
    let top = nav.state().top().unwrap().id().get();
    assert!(
        mark.ends_with(&format!(" {top}")),
        "the entry id goes in history.state: {mark}"
    );
    assert_eq!(history.title(), "Cameras");
    act(&mut sync, &mut nav, |n| n.push(Route::Camera { id: 7 }));
    act(&mut sync, &mut nav, |n| n.push(Route::Camera { id: 8 }));
    assert_eq!(
        history.addresses(),
        vec!["/cameras", "/cameras/7", "/cameras/8"]
    );
    assert_eq!(history.title(), "Camera 8");
    // Another state of the same document, another entry id.
    assert_ne!(history.state().unwrap(), mark);
    assert_eq!(sync.address_of(&Route::Camera { id: 3 }), "/cameras/3");
}

#[test]
fn back_and_forward_restore_the_entry_without_pushing() {
    let history = MemoryBrowserHistory::new("/cameras");
    let mut nav = nav();
    let mut sync = attach(&history, &mut nav, WebUrls::path());
    act(&mut sync, &mut nav, |n| n.push(Route::Camera { id: 7 }));
    let seven = nav.state().top().unwrap().id();
    act(&mut sync, &mut nav, |n| n.push(Route::Camera { id: 8 }));
    press(&history, &mut sync, &mut nav, true);
    assert_eq!(current(&nav), Route::Camera { id: 7 });
    assert_eq!(nav.state().top().unwrap().id(), seven, "the same entry");
    assert_eq!(history.len(), 3, "nothing pushed");
    assert_eq!(history.title(), "Camera 7");
    press(&history, &mut sync, &mut nav, true);
    assert_eq!(current(&nav), Route::Cameras);
    press(&history, &mut sync, &mut nav, false);
    press(&history, &mut sync, &mut nav, false);
    assert_eq!(current(&nav), Route::Camera { id: 8 });
    assert_eq!(history.len(), 3);
    assert_eq!(history.index(), 2);
    // Two entries at once (the history menu of the Back button).
    history.go(-2).unwrap();
    deliver(&history, &mut sync, &mut nav);
    assert_eq!(current(&nav), Route::Cameras);
    assert!(!nav.state().can_history_back());
}

#[test]
fn the_app_s_own_back_moves_the_browser_and_its_echo_changes_nothing() {
    let history = MemoryBrowserHistory::new("/cameras");
    let mut nav = nav();
    let mut sync = attach(&history, &mut nav, WebUrls::path());
    act(&mut sync, &mut nav, |n| n.push(Route::Camera { id: 7 }));
    act(&mut sync, &mut nav, |n| n.push(Route::Camera { id: 8 }));
    // Alt+Left twice in the app, before the browser answers.
    act(&mut sync, &mut nav, Navigator::history_back);
    act(&mut sync, &mut nav, Navigator::history_back);
    assert_eq!(current(&nav), Route::Cameras);
    let events = nav.events().count();
    deliver(&history, &mut sync, &mut nav);
    assert_eq!(history.index(), 0, "the browser followed");
    assert_eq!(current(&nav), Route::Cameras);
    assert_eq!(nav.events().count(), events, "the echoes moved nothing");
    act(&mut sync, &mut nav, Navigator::history_forward);
    deliver(&history, &mut sync, &mut nav);
    assert_eq!(history.index(), 1);
    assert_eq!(current(&nav), Route::Camera { id: 7 });
    assert_eq!(history.len(), 3);
}

/// In Chrome (tests/browser_history.rs): the app's back (a
/// pop) is the browser's Back, not a new entry, and the browser's Forward
/// brings the screen that was left back.
#[test]
fn the_app_s_pop_moves_the_browser_back_and_forward_brings_it_again() {
    let history = MemoryBrowserHistory::new("/cameras");
    let mut nav = nav();
    let mut sync = attach(&history, &mut nav, WebUrls::path());
    act(&mut sync, &mut nav, |n| n.push(Route::Camera { id: 7 }));
    act(&mut sync, &mut nav, |n| n.push(Route::Camera { id: 8 }));
    act(&mut sync, &mut nav, Navigator::back);
    deliver(&history, &mut sync, &mut nav);
    assert_eq!(history.len(), 3, "no entry was added");
    assert_eq!(history.location(), "/cameras/7");
    act(&mut sync, &mut nav, Navigator::back);
    deliver(&history, &mut sync, &mut nav);
    assert_eq!(history.index(), 0);
    assert_eq!(current(&nav), Route::Cameras);
    press(&history, &mut sync, &mut nav, false);
    assert_eq!(current(&nav), Route::Camera { id: 7 });
    press(&history, &mut sync, &mut nav, false);
    assert_eq!(current(&nav), Route::Camera { id: 8 });
    assert_eq!(history.len(), 3);
}

/// The app's back lands on a screen whose entry the browser does not
/// have behind (the app opened on a deep link; behind it is another site or
/// nothing). The entry is rewritten with that screen: a new entry left the
/// screen just closed behind it, and the browser's Back brought it again.
#[test]
fn the_app_s_pop_with_no_entry_of_its_own_behind_rewrites_the_entry() {
    let history = MemoryBrowserHistory::new("/cameras/12");
    let mut nav = nav();
    let mut sync = attach(&history, &mut nav, WebUrls::path());
    act(&mut sync, &mut nav, Navigator::back);
    assert_eq!(current(&nav), Route::Cameras, "the app went up");
    deliver(&history, &mut sync, &mut nav);
    assert_eq!(history.addresses(), vec!["/cameras"], "no entry was added");
    assert_eq!(history.title(), "Cameras");
    // The entry is the app's: a push and a Back come back to it.
    act(&mut sync, &mut nav, |n| n.push(Route::Camera { id: 3 }));
    press(&history, &mut sync, &mut nav, true);
    assert_eq!(current(&nav), Route::Cameras);
    assert_eq!(history.len(), 2);
}

#[test]
fn the_first_address_is_a_deep_link_and_a_reload_keeps_the_place() {
    let history = MemoryBrowserHistory::new("/cameras/12");
    let mut nav = nav();
    let mut sync = attach(&history, &mut nav, WebUrls::path());
    assert_eq!(current(&nav), Route::Camera { id: 12 });
    assert!(!nav.state().can_history_back(), "the history starts there");
    act(&mut sync, &mut nav, |n| n.push(Route::Edit { id: 12 }));
    // Reload: a new document and a new navigator on the same entry.
    history.reload();
    let mut nav = self::nav();
    let mut sync = attach(&history, &mut nav, WebUrls::path());
    assert_eq!(current(&nav), Route::Edit { id: 12 });
    assert_eq!(history.len(), 2);
    // Back to an entry of the old document: its mark is stale, its address
    // opens, and the entry is rewritten (no push).
    press(&history, &mut sync, &mut nav, true);
    assert_eq!(current(&nav), Route::Camera { id: 12 });
    assert_eq!(history.len(), 2);
    assert_eq!(history.index(), 0);
    let rewritten = history.state().unwrap();
    assert!(rewritten.contains(&format!(" {} ", history.document_id())));
    // An address no route reads used to be swapped for the
    // route the app was on, silently (the address said `/cameras` while the
    // user had typed `/nowhere`). Now the app stays where it is, the address
    // is left as typed, and the sync reports it as not found, for the UI to
    // show its "page not found".
    let history = MemoryBrowserHistory::new("/nowhere?x=1");
    let mut nav = self::nav();
    let sync = attach(&history, &mut nav, WebUrls::path());
    assert_eq!(current(&nav), Route::Cameras);
    assert_eq!(history.location(), "/nowhere?x=1", "the address is kept");
    assert_eq!(sync.not_found(), Some("/nowhere?x=1"));
}

/// D-B: what counts as "not found", and when it ends.
#[test]
fn an_address_that_matches_no_route_is_reported_until_the_app_moves() {
    // The root of the page (the app's start) is no destination: not a miss.
    for address in ["/", "/?utm=1", "/index.html"] {
        let history = MemoryBrowserHistory::new(address);
        let mut nav = self::nav();
        let sync = attach(&history, &mut nav, WebUrls::path());
        let miss = sync.not_found().is_some();
        // `/index.html` is a path nobody routes: only it is a miss.
        assert_eq!(miss, address == "/index.html", "{address}");
    }
    // Outside the base path.
    let history = MemoryBrowserHistory::new("/elsewhere/cameras");
    let mut nav = self::nav();
    let mut sync = attach(&history, &mut nav, WebUrls::path().with_base("/app"));
    assert_eq!(sync.not_found(), Some("/elsewhere/cameras"));
    // The app navigates: the miss ends and the address is the route's.
    act(&mut sync, &mut nav, |n| n.push(Route::Camera { id: 3 }));
    assert_eq!(sync.not_found(), None);
    assert_eq!(history.location(), "/app/cameras/3");
    // A pop to an entry whose address no route reads is a miss again,
    // without a rewrite; going back to a marked entry ends it.
    history.push("/app/ghost", "").unwrap();
    press(&history, &mut sync, &mut nav, true);
    assert_eq!(sync.not_found(), None, "a marked entry of the app");
    press(&history, &mut sync, &mut nav, false);
    assert_eq!(sync.not_found(), Some("/app/ghost"));
    assert_eq!(history.location(), "/app/ghost", "not rewritten");
    press(&history, &mut sync, &mut nav, true);
    assert_eq!(sync.not_found(), None);
    assert_eq!(current(&nav), Route::Camera { id: 3 });
}

#[test]
fn an_initial_url_wins_and_kept_parameters_stay_in_the_address() {
    // An old link shape (`?page=`), read by the app, normalized by replace.
    let history = MemoryBrowserHistory::new("/?page=cameras/5&mcp=1");
    let mut nav = nav();
    let routing = BrowserRouting::new(WebUrls::path().with_page_parameters(&["mcp"]))
        .with_initial_url("/cameras/5");
    let (mut sync, outcome) = BrowserSync::attach(Rc::new(history.clone()), routing, &mut nav);
    assert!(matches!(outcome, NavOutcome::Changed(_)));
    assert_eq!(current(&nav), Route::Camera { id: 5 });
    assert_eq!(history.location(), "/cameras/5?mcp=1");
    assert_eq!(history.len(), 1);
    act(&mut sync, &mut nav, |n| {
        n.push(Route::Plates {
            search: Some("a b".into()),
            page: 2,
        })
    });
    assert_eq!(history.location(), "/plates?search=a+b&page=2&mcp=1");
    // The kept parameter is not the route's.
    let url = WebUrls::path().with_page_parameters(&["mcp"]);
    assert_eq!(
        url.route_url("/plates?mcp=1&page=2").as_deref(),
        Some("/plates?page=2")
    );
}

#[test]
fn base_path_and_hash_mode() {
    let base = WebUrls::path().with_base("/app/");
    assert_eq!(base.route_url("/app").as_deref(), Some("/"));
    assert_eq!(base.route_url("/app/").as_deref(), Some("/"));
    assert_eq!(
        base.route_url("/app/cameras/3").as_deref(),
        Some("/cameras/3")
    );
    assert_eq!(base.route_url("/application/x"), None, "not under the base");
    assert_eq!(base.route_url("/other"), None);

    let history = MemoryBrowserHistory::new("/app/cameras/3");
    let mut nav = nav();
    let mut sync = attach(&history, &mut nav, base);
    assert_eq!(current(&nav), Route::Camera { id: 3 });
    act(&mut sync, &mut nav, Navigator::pop);
    assert_eq!(history.location(), "/app/cameras");
    assert_eq!(sync.address_of(&Route::Camera { id: 1 }), "/app/cameras/1");

    let hash = WebUrls::hash();
    assert_eq!(
        hash.route_url("/app/?mcp=1#/cameras/3").as_deref(),
        Some("/cameras/3")
    );
    assert_eq!(hash.route_url("/app/").as_deref(), Some("/"));
    let history = MemoryBrowserHistory::new("/site/index.html?mcp=1#/cameras/4");
    let mut nav = self::nav();
    let mut sync = attach(&history, &mut nav, WebUrls::hash());
    assert_eq!(current(&nav), Route::Camera { id: 4 });
    act(&mut sync, &mut nav, |n| n.push(Route::Edit { id: 4 }));
    assert_eq!(history.location(), "/site/index.html?mcp=1#/cameras/4/edit");
    press(&history, &mut sync, &mut nav, true);
    assert_eq!(current(&nav), Route::Camera { id: 4 });
    assert_eq!(
        sync.address_of(&Route::Cameras),
        "/site/index.html?mcp=1#/cameras"
    );
}

#[test]
fn a_guard_that_blocks_the_back_button_puts_the_browser_back() {
    let history = MemoryBrowserHistory::new("/cameras");
    let mut nav: Nav = Navigator::builder(Route::Cameras, ())
        .leave_guard(|t, _| match t.from {
            Some(Route::Edit { .. }) if t.cause == NavCause::Traverse => Decision::Block,
            _ => Decision::Allow,
        })
        .build();
    let mut sync = attach(&history, &mut nav, WebUrls::path());
    act(&mut sync, &mut nav, |n| n.push(Route::Edit { id: 1 }));
    press(&history, &mut sync, &mut nav, true);
    assert_eq!(current(&nav), Route::Edit { id: 1 }, "blocked");
    assert_eq!(history.index(), 0, "the browser moved first");
    deliver(&history, &mut sync, &mut nav);
    assert_eq!(history.index(), 1, "and was put back");
    assert_eq!(history.location(), "/cameras/1/edit");
    assert_eq!(current(&nav), Route::Edit { id: 1 });
}

#[test]
fn new_tabs_get_the_address_of_the_route() {
    let history = MemoryBrowserHistory::new("/app/#/cameras");
    let mut nav = nav();
    let sync = attach(&history, &mut nav, WebUrls::hash());
    assert!(sync.open_in_new_tab(&Route::Camera { id: 9 }));
    assert_eq!(history.opened_tabs(), vec!["/app/#/cameras/9".to_owned()]);
    assert_eq!(history.len(), 1);
}
