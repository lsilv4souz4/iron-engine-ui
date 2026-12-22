#![cfg_attr(not(feature = "webview"), allow(missing_docs))]
#![cfg(feature = "webview")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Pages of the app's own site. A `#[web]` route opens by the
//! router's `WebPolicy`: embedded in the shell (a web view as the screen of
//! the entry), handed to the browser (the state saved first, restored when
//! the browser comes back), in a new tab, or in the system browser. The
//! guards run first in every policy; a page outside the allowed origins
//! goes to the system browser; back walks the page's own history before the
//! route; a page link to an app route becomes native navigation. Doubles:
//! a fake embedded page, `MemoryBrowserHistory`, `MockPlatform` as the URL
//! opener and `MemoryStore` as the saved state.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_ui::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::webview::WebViewPolicy;
use iron_platform::mock::MockPlatform;
use iron_platform::{BrowserHistory, MemoryBrowserHistory};
use iron_router::ui::{EmbeddedPage, PageLinks, PageRequest, Router, RouterView, WebPages};
use iron_router::web::{BrowserRouting, WebUrls};
use iron_router::{Decision, NavOutcome, Navigator, Transition, WebPolicy};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
/// The tabs of the test.
pub enum Tab {
    /// The only tab.
    Cameras,
}

iron_router::routes! {
    #[tabs(Tab)]
    /// The routes of the test.
    pub enum Route {
        /// The cameras.
        #[shell(Tab::Cameras)]
        #[route("/cameras")]
        Cameras,
        #[shell(Tab::Cameras)]
        #[route("/cameras/:id")]
        Camera { id: u32 },
        #[shell(Tab::Cameras)]
        #[web("/help/*path")]
        Help { path: String },
        #[web("/manual/:page", NewTab)]
        Manual { page: String },
        #[web("/elsewhere/:page")]
        Elsewhere { page: String },
    }
}

fn help() -> Route {
    Route::Help {
        path: "intro".into(),
    }
}

/// Where each web route's page lives.
fn page_url(route: &Route) -> String {
    match route {
        Route::Elsewhere { page } => format!("https://other.example.org/{page}"),
        other => format!("https://docs.example.com{other}"),
    }
}

/// A web page shown embedded, without an engine.
#[derive(Default)]
struct FakePage {
    can_back: Cell<bool>,
    can_forward: Cell<bool>,
    backs: Cell<u32>,
    forwards: Cell<u32>,
}

impl EmbeddedPage for FakePage {
    fn can_go_back(&self) -> bool {
        self.can_back.get()
    }
    fn go_back(&self) {
        self.backs.set(self.backs.get() + 1);
    }
    fn can_go_forward(&self) -> bool {
        self.can_forward.get()
    }
    fn go_forward(&self) {
        self.forwards.set(self.forwards.get() + 1);
    }
}

/// What the fake embedder was asked for.
#[derive(Default)]
struct Embedded {
    urls: RefCell<Vec<String>>,
    policies: RefCell<Vec<WebViewPolicy>>,
    pages: RefCell<Vec<Rc<FakePage>>>,
    links: RefCell<Vec<PageLinks>>,
}

impl Embedded {
    fn last_page(&self) -> Rc<FakePage> {
        Rc::clone(self.pages.borrow().last().unwrap())
    }
    fn last_links(&self) -> PageLinks {
        self.links.borrow().last().unwrap().clone()
    }
}

fn pages(
    policy: WebPolicy,
    opener: &Arc<MockPlatform>,
    embedded: &Rc<Embedded>,
) -> WebPages<Route> {
    let seen = Rc::clone(embedded);
    WebPages::new(page_url)
        .with_policy(policy)
        .with_origins(WebViewPolicy::allow_only(["https://docs.example.com"]))
        .with_app_scheme("app")
        .with_app_origin("https://app.example.com")
        .with_opener(Arc::clone(opener) as Arc<dyn iron_platform::UrlOpener>)
        .with_embedder(move |request: PageRequest| {
            let page = Rc::new(FakePage::default());
            seen.urls.borrow_mut().push(request.url.clone());
            seen.policies.borrow_mut().push(request.policy.clone());
            seen.pages.borrow_mut().push(Rc::clone(&page));
            seen.links.borrow_mut().push(request.links.clone());
            let page: Rc<dyn EmbeddedPage> = page;
            (Box::new(FlexContainer::col()) as Box<dyn Widget>, page)
        })
}

fn screen(_: &Route) -> Box<dyn Widget> {
    Box::new(FlexContainer::col())
}

fn layout(view: &mut RouterView<Route>) {
    let mut engine = LayoutEngine::new();
    view.layout(&mut engine, &CssContext::new(800.0, 600.0));
}

struct Setup {
    router: Router<Route>,
    view: RouterView<Route>,
    opener: Arc<MockPlatform>,
    embedded: Rc<Embedded>,
    history: MemoryBrowserHistory,
}

fn setup(policy: WebPolicy, guard_blocks: Rc<Cell<bool>>) -> Setup {
    let nav = Navigator::builder(Route::Cameras, ())
        .guard_named(
            "no_help",
            move |t: &Transition<'_, Route>, _: &()| match t.to {
                Some(Route::Help { .. } | Route::Manual { .. } | Route::Elsewhere { .. })
                    if guard_blocks.get() =>
                {
                    Decision::Block
                }
                _ => Decision::Allow,
            },
        )
        .build();
    let router = Router::new(nav);
    let history = MemoryBrowserHistory::new("/cameras");
    assert!(router.attach_browser_history(
        Rc::new(history.clone()),
        BrowserRouting::new(WebUrls::path())
    ));
    let opener = Arc::new(MockPlatform::new());
    let embedded = Rc::new(Embedded::default());
    // Several routers live in one test thread: one saved-state key each.
    thread_local!(static ROUTERS: Cell<u32> = const { Cell::new(0) });
    let n = ROUTERS.with(|n| n.replace(n.get() + 1));
    router
        .set_web_pages(pages(policy, &opener, &embedded).with_state_key(&format!("pages/{n}"), 1))
        .unwrap();
    let mut view = RouterView::new(router.clone(), screen);
    layout(&mut view);
    Setup {
        router,
        view,
        opener,
        embedded,
        history,
    }
}

#[test]
fn the_four_policies() {
    // Embedded: an entry on the stack, its screen is the embedded page.
    let mut s = setup(WebPolicy::Embedded, Rc::new(Cell::new(false)));
    assert!(matches!(s.router.navigate(help()), NavOutcome::Changed(_)));
    assert_eq!(s.router.current(), Some(help()));
    layout(&mut s.view);
    assert_eq!(
        *s.embedded.urls.borrow(),
        ["https://docs.example.com/help/intro"]
    );
    let policy = s.embedded.policies.borrow()[0].clone();
    assert_eq!(policy.allow, ["https://docs.example.com"]);
    assert!(
        policy.open_external,
        "links outside the list leave the view"
    );
    assert_eq!(s.history.location(), "/help/intro", "an app entry");
    assert!(s.opener.opened_urls().is_empty());

    // BrowserNavigate: the browser leaves for the page; the stack stays.
    let s = setup(WebPolicy::BrowserNavigate, Rc::new(Cell::new(false)));
    assert_eq!(s.router.navigate(help()), NavOutcome::Handoff(help()));
    assert_eq!(s.router.current(), Some(Route::Cameras));
    assert_eq!(
        s.history.assigned(),
        ["https://docs.example.com/help/intro"]
    );
    assert!(s.embedded.urls.borrow().is_empty());

    // NewTab: a new browser tab, the app stays where it is.
    let s = setup(WebPolicy::NewTab, Rc::new(Cell::new(false)));
    assert_eq!(s.router.navigate(help()), NavOutcome::Handoff(help()));
    assert_eq!(
        s.history.opened_tabs(),
        ["https://docs.example.com/help/intro"]
    );
    assert!(s.history.assigned().is_empty());

    // ExternalBrowser: the platform's URL opener.
    let s = setup(WebPolicy::ExternalBrowser, Rc::new(Cell::new(false)));
    assert_eq!(s.router.navigate(help()), NavOutcome::Handoff(help()));
    assert_eq!(
        s.opener.opened_urls(),
        ["https://docs.example.com/help/intro"]
    );

    // A route may name its own policy, over the router's.
    let s = setup(WebPolicy::Embedded, Rc::new(Cell::new(false)));
    let manual = Route::Manual { page: "a".into() };
    assert_eq!(s.router.push(manual.clone()), NavOutcome::Handoff(manual));
    assert_eq!(
        s.history.opened_tabs(),
        ["https://docs.example.com/manual/a"]
    );
    // Without a browser history, the tab is the system browser's.
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let opener = Arc::new(MockPlatform::new());
    router
        .set_web_pages(pages(WebPolicy::BrowserNavigate, &opener, &Rc::default()))
        .unwrap();
    assert_eq!(router.navigate(help()), NavOutcome::Handoff(help()));
    assert_eq!(
        opener.opened_urls(),
        ["https://docs.example.com/help/intro"]
    );
    // Links get the page's address.
    assert_eq!(
        s.router.href(&help()),
        "https://docs.example.com/help/intro"
    );
    assert_eq!(s.router.href(&Route::Camera { id: 2 }), "/cameras/2");
}

#[test]
fn a_guard_blocks_before_anything_opens() {
    for policy in [
        WebPolicy::Embedded,
        WebPolicy::BrowserNavigate,
        WebPolicy::NewTab,
        WebPolicy::ExternalBrowser,
    ] {
        let blocks = Rc::new(Cell::new(true));
        let mut s = setup(policy, Rc::clone(&blocks));
        assert_eq!(
            s.router.navigate(help()),
            NavOutcome::Blocked { guard: "no_help" },
            "{policy:?}"
        );
        layout(&mut s.view);
        assert!(s.embedded.urls.borrow().is_empty(), "{policy:?}");
        assert!(s.history.assigned().is_empty(), "{policy:?}");
        assert!(s.history.opened_tabs().is_empty(), "{policy:?}");
        assert!(s.opener.opened_urls().is_empty(), "{policy:?}");
        assert_eq!(s.router.current(), Some(Route::Cameras));
    }
}

#[test]
fn a_page_outside_the_origins_goes_to_the_system_browser() {
    for policy in [WebPolicy::Embedded, WebPolicy::BrowserNavigate] {
        let mut s = setup(policy, Rc::new(Cell::new(false)));
        let route = Route::Elsewhere { page: "x".into() };
        assert_eq!(s.router.navigate(route.clone()), NavOutcome::Handoff(route));
        layout(&mut s.view);
        assert_eq!(
            s.opener.opened_urls(),
            ["https://other.example.org/x"],
            "{policy:?}"
        );
        assert!(s.embedded.urls.borrow().is_empty());
        assert!(s.history.assigned().is_empty());
        assert_eq!(s.router.current(), Some(Route::Cameras));
    }
}

fn key(code: u32, alt: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl: false,
        alt,
    })
}

#[test]
fn back_walks_the_page_history_before_the_route() {
    let mut s = setup(WebPolicy::Embedded, Rc::new(Cell::new(false)));
    s.router.navigate(help());
    layout(&mut s.view);
    let page = s.embedded.last_page();
    page.can_back.set(true);

    // The system back, committed at once.
    assert!(s.view.dismiss_active_modal());
    assert_eq!(page.backs.get(), 1, "the page went back");
    assert_eq!(s.router.current(), Some(help()), "the route stays");

    // The two-step gesture: the page previews and takes the commit.
    assert!(s.view.predictive_back(Some(0.4)));
    assert!(s.view.dismiss_active_modal());
    assert_eq!(page.backs.get(), 2);
    assert_eq!(s.router.current(), Some(help()));
    // A cancelled gesture changes nothing.
    assert!(s.view.predictive_back(Some(0.4)));
    s.view.predictive_back(None);
    assert_eq!(page.backs.get(), 2);

    // The router's own back keys and buttons ask the page first too.
    let boxes = LayoutBoxes::default();
    s.view.handle_global_shortcut(&key(0x25, true), &boxes); // Alt+Left
    s.view.handle_global_shortcut(&key(0xA6, false), &boxes); // BrowserBack
    assert_eq!(page.backs.get(), 4);
    assert_eq!(s.router.back(), NavOutcome::Unchanged);
    assert_eq!(s.router.history_back(), NavOutcome::Unchanged);
    assert_eq!(page.backs.get(), 6);
    assert_eq!(s.router.current(), Some(help()));
    page.can_forward.set(true);
    s.view.handle_global_shortcut(&key(0x27, true), &boxes); // Alt+Right
    assert_eq!(page.forwards.get(), 1);

    // No page history left: the route pops.
    page.can_back.set(false);
    assert!(s.view.dismiss_active_modal());
    assert_eq!(s.router.current(), Some(Route::Cameras));
    assert_eq!(page.backs.get(), 6);
    layout(&mut s.view);
    // A page that is no longer on top is not asked.
    page.can_back.set(true);
    assert!(!s.router.page_back());
}

#[test]
fn a_page_link_to_an_app_route_navigates_natively() {
    let mut s = setup(WebPolicy::Embedded, Rc::new(Cell::new(false)));
    s.router.navigate(help());
    layout(&mut s.view);
    let links = s.embedded.last_links();
    // The app's own scheme (as the incoming links).
    assert!(links.open("app://cameras/7"));
    assert_eq!(s.router.current(), Some(help()), "queued, not run inside");
    layout(&mut s.view);
    assert_eq!(s.router.current(), Some(Route::Camera { id: 7 }));
    // A path of the table on the app's own origin.
    assert!(links.open("https://app.example.com/cameras/8"));
    s.router.drain();
    assert_eq!(s.router.current(), Some(Route::Camera { id: 8 }));
    // Back returns to the page entry.
    s.router.pop();
    s.router.pop();
    assert_eq!(s.router.current(), Some(help()));
    // Not the app's: the page keeps them.
    assert!(!links.open("https://docs.example.com/cameras/9"));
    assert!(!links.open("https://evil.example.net/cameras/9"));
    assert!(!links.open("other://cameras/9"));
    assert!(!links.open("app://nothing/here"));
    // A link to a web route is the page's own navigation.
    assert!(!links.open("app://help/more"));
    s.router.drain();
    assert_eq!(s.router.current(), Some(help()));
    // Outside the origins: the system browser.
    assert!(links.open_external("https://other.example.org/y"));
    assert_eq!(s.opener.opened_urls(), ["https://other.example.org/y"]);
}

/// A browser history that remembers whether the saved state was already
/// written when the app left the page.
struct Watching {
    inner: MemoryBrowserHistory,
    store: iron_engine_ui::core::saved_state::MemoryStore,
    saved_when_leaving: Cell<Option<bool>>,
}

impl BrowserHistory for Watching {
    fn is_supported(&self) -> bool {
        true
    }
    fn location(&self) -> String {
        self.inner.location()
    }
    fn state(&self) -> Option<String> {
        self.inner.state()
    }
    fn push(&self, address: &str, state: &str) -> iron_platform::PlatformResult<()> {
        self.inner.push(address, state)
    }
    fn replace(&self, address: &str, state: &str) -> iron_platform::PlatformResult<()> {
        self.inner.replace(address, state)
    }
    fn go(&self, delta: i32) -> iron_platform::PlatformResult<()> {
        self.inner.go(delta)
    }
    fn title(&self) -> String {
        self.inner.title()
    }
    fn set_title(&self, title: &str) {
        self.inner.set_title(title);
    }
    fn document_id(&self) -> u64 {
        self.inner.document_id()
    }
    fn subscribe(
        &self,
        listener: iron_platform::PopListener,
    ) -> iron_platform::PlatformResult<iron_platform::HistorySubscription> {
        self.inner.subscribe(listener)
    }
    fn open_in_new_tab(&self, address: &str) -> iron_platform::PlatformResult<()> {
        self.inner.open_in_new_tab(address)
    }
    fn assign(&self, address: &str) -> iron_platform::PlatformResult<()> {
        self.saved_when_leaving
            .set(Some(self.store.contents().is_some()));
        self.inner.assign(address)
    }
}

#[test]
fn the_state_is_saved_before_the_hand_off_and_restored_on_return() {
    use iron_engine_ui::core::saved_state::{self, MemoryStore};
    let store = MemoryStore::default();
    // First run: a stack, then the help page leaves through the browser.
    let (address, state, stack) = {
        let store = store.clone();
        std::thread::spawn(move || {
            let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
            let watching = Rc::new(Watching {
                inner: MemoryBrowserHistory::new("/cameras"),
                store: store.clone(),
                saved_when_leaving: Cell::new(None),
            });
            assert!(router.attach_browser_history(
                Rc::clone(&watching) as Rc<dyn BrowserHistory>,
                BrowserRouting::new(WebUrls::path())
            ));
            let opener = Arc::new(MockPlatform::new());
            router
                .set_web_pages(pages(WebPolicy::BrowserNavigate, &opener, &Rc::default()))
                .unwrap();
            saved_state::open(Some(Arc::new(store)));
            router.push(Route::Camera { id: 4 });
            router.push(Route::Camera { id: 5 });
            let stack = router.read(|nav| nav.save()).unwrap();
            assert_eq!(router.navigate(help()), NavOutcome::Handoff(help()));
            assert_eq!(
                watching.saved_when_leaving.get(),
                Some(true),
                "saved before the browser left"
            );
            assert_eq!(
                watching.inner.assigned(),
                ["https://docs.example.com/help/intro"]
            );
            // The app's entry, before the page's.
            watching.inner.back();
            (
                watching.inner.location(),
                watching.inner.state().unwrap(),
                stack,
            )
        })
        .join()
        .unwrap()
    };
    assert_eq!(address, "/cameras/5");
    // Second run: the browser's Back loads the app again on that entry.
    let left = store.clone();
    std::thread::spawn(move || {
        let history = MemoryBrowserHistory::new(&address);
        history.replace(&address, &state).unwrap();
        history.reload();
        let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
        let mut view = RouterView::new(router.clone(), screen);
        assert!(router.attach_browser_history(
            Rc::new(history.clone()),
            BrowserRouting::new(WebUrls::path())
        ));
        assert_eq!(router.current(), Some(Route::Camera { id: 5 }), "deep link");
        let opener = Arc::new(MockPlatform::new());
        router
            .set_web_pages(pages(WebPolicy::BrowserNavigate, &opener, &Rc::default()))
            .unwrap();
        saved_state::open(Some(Arc::new(store)));
        assert_eq!(
            router.read(|nav| nav.save()).unwrap(),
            stack,
            "the whole stack is back"
        );
        layout(&mut view);
        assert_eq!(view.visible_entries().len(), 1);
        assert_eq!(history.location(), "/cameras/5");
        // Used once: the next save keeps no copy of it.
        saved_state::save(saved_state::SaveMode::Blocking);
        let left = left
            .contents()
            .map(|blob| String::from_utf8_lossy(&blob).into_owned());
        assert!(
            !left
                .unwrap_or_default()
                .contains(iron_router::ui::WEB_PAGES_STATE_KEY),
            "the hand-off copy is gone"
        );
    })
    .join()
    .unwrap();
}

/// `set_web_pages` while the navigator is busy used to answer `Ok`
/// and install nothing (the pages and their saved-state entry were
/// dropped). It now installs them in the next drain.
#[test]
fn web_pages_set_while_the_navigator_is_busy_are_installed_in_the_next_drain() {
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let opener = Arc::new(MockPlatform::new());
    let inside = router.clone();
    let answered: Rc<Cell<Option<bool>>> = Rc::default();
    let seen = Rc::clone(&answered);
    let done = Cell::new(false);
    let _ = router
        .subscribe(move |_| {
            if !done.replace(true) {
                let pages = pages(WebPolicy::Embedded, &opener, &Rc::default())
                    .with_state_key("pages/busy", 1);
                seen.set(Some(inside.set_web_pages(pages).is_ok()));
            }
        })
        .unwrap();
    router.push(Route::Camera { id: 1 });
    assert_eq!(answered.get(), Some(true));
    router.drain();
    assert!(
        router.web_page(&help()).is_some(),
        "answered Ok but the pages were never installed"
    );
}
