//! The router and the REAL session history of a browser page.
//!
//! The in-memory history of `iron-platform` answers `go` as the spec says,
//! but it is still a model. These tests drive a [`Navigator`] and a
//! [`BrowserSync`] over `WebBrowserHistory` in Chrome: `pushState`,
//! `history.go`, `history.length` and the `popstate` the browser fires on a
//! later turn of its event loop.
//!
//! * The app's own back (`Navigator::back`, a pop) must move the browser
//!   back, as the browser's Back button does: no new entry, and the
//!   browser's Forward brings the screen that was left back.
//! * A `history.go` out of the browser's reach does nothing and fires
//!   no `popstate`; the next real `popstate` (the user's Back) must still
//!   reach the app.
//!
//! Chrome only (Node has no `window`; there each test returns at once):
//! `WASM_BINDGEN_USE_BROWSER=1 cargo test -p iron-router --features web
//! --test browser_history --target wasm32-unknown-unknown` with the runner
//! and `CHROMEDRIVER` of `tools/test-wasm.sh --browser`. Every test runs in
//! the same page, one after the other, and only walks the entries it made.
#![cfg(all(target_arch = "wasm32", feature = "web"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::Route;
use iron_platform::{BrowserHistory, HistoryPop, HistorySubscription};
use iron_platform_web::WebBrowserHistory;
use iron_router::web::{BrowserRouting, BrowserSync, WebUrls};
use iron_router::{NavOutcome, Navigator, Routable};
use wasm_bindgen_test::wasm_bindgen_test;

type Nav = Navigator<Route, ()>;

/// The longest wait for a `popstate`; a test never waits forever.
const WAIT_MS: i32 = 2000;

async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        web_sys::window()
            .expect("window")
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .expect("setTimeout");
    });
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .expect("timer");
}

fn browser() -> web_sys::History {
    web_sys::window()
        .expect("window")
        .history()
        .expect("history")
}

/// `history.length`.
fn length() -> u32 {
    browser().length().expect("history.length")
}

/// A navigator and its sync over the page's history, with the `popstate`
/// events queued for the test to hand over.
struct Page {
    history: Rc<WebBrowserHistory>,
    pops: Rc<RefCell<Vec<HistoryPop>>>,
    _subscription: HistorySubscription,
    nav: Nav,
    sync: BrowserSync<Route>,
}

impl Page {
    /// `None` outside a browser (Node).
    fn open(mut nav: Nav) -> Option<Self> {
        web_sys::window()?;
        let history = Rc::new(WebBrowserHistory::new());
        let pops = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&pops);
        let subscription = history
            .subscribe(Box::new(move |pop| seen.borrow_mut().push(pop.clone())))
            .expect("popstate");
        // The test page's own address (`#wbg_style=…`) is no route: the app
        // starts on an entry of its start screen instead.
        let start = format!("{}#{}", document(), nav.current()?.to_url());
        history.replace(&start, "").expect("replaceState");
        let shared: Rc<dyn BrowserHistory> = history.clone();
        let (sync, _) = BrowserSync::attach(shared, BrowserRouting::new(WebUrls::hash()), &mut nav);
        assert_eq!(sync.not_found(), None);
        Some(Self {
            history,
            pops,
            _subscription: subscription,
            nav,
            sync,
        })
    }

    /// Runs `f` on the navigator and tells the sync, as the UI binding does.
    fn act(&mut self, f: impl FnOnce(&mut Nav) -> NavOutcome<Route>) {
        let outcome = f(&mut self.nav);
        self.sync.after(&self.nav, &outcome);
    }

    /// Waits for `count` `popstate` events (at most [`WAIT_MS`]), then a
    /// little more, and hands every one received to the sync. Returns how
    /// many arrived.
    async fn settle(&mut self, count: usize) -> usize {
        let mut waited = 0;
        while self.pops.borrow().len() < count && waited < WAIT_MS {
            sleep(10).await;
            waited += 10;
        }
        sleep(50).await;
        let pops = self.pops.take();
        for pop in &pops {
            self.sync.pop(&mut self.nav, pop);
        }
        pops.len()
    }

    fn current(&self) -> Route {
        self.nav.current().cloned().unwrap()
    }

    /// The route part of the address (hash mode).
    fn route_in_address(&self) -> String {
        let location = self.history.location();
        location
            .split_once('#')
            .map_or(String::new(), |(_, route)| route.to_owned())
    }
}

/// The page's address, before the fragment.
fn document() -> String {
    let location = WebBrowserHistory::new().location();
    location.split('#').next().unwrap_or_default().to_owned()
}

/// The app's back (a pop of the stack) is the browser's Back: the
/// browser moves to the entry behind, `history.length` does not grow, and
/// the browser's Forward brings the screen that was left back.
#[wasm_bindgen_test]
async fn the_app_s_back_moves_the_browser_back_instead_of_adding_an_entry() {
    let Some(mut page) = Page::open(Navigator::builder(Route::Cameras, ()).build()) else {
        wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
        return;
    };
    page.act(|n| n.push(Route::Camera { id: 7 }));
    let after_first = length();
    page.act(|n| n.push(Route::Camera { id: 8 }));
    assert_eq!(length(), after_first + 1, "a push is a new entry");
    assert_eq!(page.route_in_address(), "/cameras/8");

    // The app's own back button (`Navigator::back`, a pop).
    page.act(Navigator::back);
    assert_eq!(page.current(), Route::Camera { id: 7 });
    page.settle(1).await;
    assert_eq!(
        length(),
        after_first + 1,
        "the app's back added an entry instead of moving the browser back"
    );
    assert_eq!(page.route_in_address(), "/cameras/7");
    assert_eq!(page.current(), Route::Camera { id: 7 });

    // The browser's Forward brings screen 8 back.
    browser().forward().expect("history.forward");
    assert_eq!(page.settle(1).await, 1, "the browser had an entry forward");
    assert_eq!(page.current(), Route::Camera { id: 8 });
    assert_eq!(page.route_in_address(), "/cameras/8");

    // A modal closed by the app's back is the same: the browser goes back.
    page.act(|n| n.present(Route::Filter));
    let with_modal = length();
    page.act(Navigator::back);
    page.settle(1).await;
    assert_eq!(page.current(), Route::Camera { id: 8 });
    assert_eq!(length(), with_modal, "closing the modal added an entry");
    assert_eq!(page.route_in_address(), "/cameras/8");
    browser().forward().expect("history.forward");
    assert_eq!(page.settle(1).await, 1);
    assert_eq!(page.current(), Route::Filter);
}

/// The app opened on a deep link, so the entry behind is not the
/// app's. Its back rewrites the entry with the screen it went up to: no new
/// entry, and the browser's Back does not bring the closed screen again.
#[wasm_bindgen_test]
async fn the_app_s_back_on_a_deep_link_rewrites_the_entry() {
    if web_sys::window().is_none() {
        wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
        return;
    }
    let mut nav = Navigator::builder(Route::Cameras, ()).build();
    nav.open_url("/cameras/12").expect("a route");
    nav.clear_history();
    let Some(mut page) = Page::open(nav) else {
        return;
    };
    let before = length();
    page.act(Navigator::back);
    assert_eq!(page.current(), Route::Cameras);
    assert_eq!(page.settle(0).await, 0, "the browser did not move");
    assert_eq!(length(), before, "the app's back added an entry");
    assert_eq!(page.route_in_address(), "/cameras");
}

/// The app's timeline has steps the browser does not (a navigation
/// restored with its timeline), so the app's `history.go(1)` falls out of
/// the browser's reach: nothing happens and no `popstate` comes. The
/// user's real Back afterwards must still reach the app.
#[wasm_bindgen_test]
async fn a_go_out_of_the_browser_s_reach_does_not_swallow_the_next_back() {
    if web_sys::window().is_none() {
        wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
        return;
    }
    // An entry of the page before the app's, which the user's Back reaches.
    let start = document();
    let raw = WebBrowserHistory::new();
    raw.replace(&format!("{start}#/login"), "").unwrap();
    raw.push(&format!("{start}#/cameras"), "").unwrap();
    // The navigator comes with a timeline forward the browser never saw.
    let mut nav = Navigator::builder(Route::Cameras, ()).build();
    let _ = nav.push(Route::Camera { id: 7 });
    let _ = nav.push(Route::Camera { id: 8 });
    let _ = nav.history_back();
    let _ = nav.history_back();
    assert!(nav.state().can_history_forward());
    let Some(mut page) = Page::open(nav) else {
        return;
    };
    assert_eq!(page.current(), Route::Cameras);

    // Alt+Right twice in the app. Before the fix each one was a
    // `history.go(1)` with nothing forward: no move, no `popstate`, and two
    // echoes counted that never came.
    page.act(Navigator::history_forward);
    page.act(Navigator::history_forward);
    assert_eq!(page.current(), Route::Camera { id: 8 });
    page.settle(2).await;

    // The user's Back: the app follows the browser.
    browser().back().expect("history.back");
    assert_eq!(page.settle(1).await, 1, "the browser moved back");
    assert_ne!(
        page.current(),
        Route::Camera { id: 8 },
        "the user's Back was swallowed as the echo of a go that never moved"
    );
    assert_eq!(
        page.current().to_url(),
        page.route_in_address(),
        "the app shows the entry the browser is on"
    );
    // The app's `go` never aims past the browser's entries: the screens the
    // browser never had became entries, so its Back walks them.
    assert_eq!(page.current(), Route::Camera { id: 7 });
}

/// Guard: two quick app backs in the timeline (Alt+Left twice before the
/// browser answers) land where the app is; the first echo moves nothing.
#[wasm_bindgen_test]
async fn two_quick_app_backs_land_where_the_app_is() {
    let Some(mut page) = Page::open(Navigator::builder(Route::Cameras, ()).build()) else {
        wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
        return;
    };
    page.act(|n| n.push(Route::Camera { id: 7 }));
    page.act(|n| n.push(Route::Camera { id: 8 }));
    let before = length();
    page.act(Navigator::history_back);
    page.act(Navigator::history_back);
    assert_eq!(page.current(), Route::Cameras);
    let events = page.nav.events().count();
    page.settle(2).await;
    assert_eq!(page.current(), Route::Cameras);
    assert_eq!(
        page.nav.events().count(),
        events,
        "the echoes moved nothing"
    );
    assert_eq!(page.route_in_address(), "/cameras");
    assert_eq!(length(), before);
    // The browser's Forward twice walks the app forward.
    browser().forward().expect("history.forward");
    assert_eq!(page.settle(1).await, 1);
    assert_eq!(page.current(), Route::Camera { id: 7 });
    browser().forward().expect("history.forward");
    assert_eq!(page.settle(1).await, 1);
    assert_eq!(page.current(), Route::Camera { id: 8 });
}
