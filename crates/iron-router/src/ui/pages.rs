//! Pages of the app's own site (feature `webview`).
//!
//! A `#[web("/pattern")]` route shows a web page. The router opens it by a
//! [`WebPolicy`], the route's own or the one [`WebPages`] gives (by
//! default the platform's, from `iron-platform-detect`):
//!
//! * [`WebPolicy::Embedded`]: an entry on the stack whose screen is an
//!   `Md3WebView` (or what [`WebPages::with_embedder`] builds). Back walks the
//!   page's own history first ([`Router::page_back`]); a link of the page
//!   to an app route ([`WebPages::with_app_scheme`], [`WebPages::with_app_origin`])
//!   becomes native navigation; a link outside the origins goes to the
//!   system browser.
//! * [`WebPolicy::BrowserNavigate`]: the navigation is saved (the
//!   saved-state registry, [`WEB_PAGES_STATE_KEY`]), the current history
//!   entry is marked, and the browser leaves for the page
//!   (`BrowserHistory::assign`). The browser's Back loads the app on that
//!   entry again: it opens there and the saved stack comes back.
//! * [`WebPolicy::NewTab`]: a new browser tab (`open_in_new_tab`).
//! * [`WebPolicy::ExternalBrowser`]: the platform's `UrlOpener`.
//!
//! The guards run first in every policy: a web route that is not embedded
//! is handed off ([`NavOutcome::Handoff`](crate::NavOutcome::Handoff)) only
//! after they allow it. A page outside [`WebPages::with_origins`] always goes to
//! the system browser.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use iron_engine_ui::core::saved_state::{self, SaveMode, SavedStateEntry, SavedStateError};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::platform::UrlOpener;
use iron_engine_ui::webview::url::Origin;
use iron_engine_ui::webview::{NavigationDecision, WebViewPolicy};
use iron_platform::BrowserHistory;

use super::{Core, Router};
use crate::navigator::{NavCommand, NavHandle, NavOutcome};
use crate::route::{Routable, WebPolicy};
use crate::state::{Entry, EntryId, NavAction, NavState};

/// The saved-state key under which the navigation waits while the browser
/// shows a page ([`WebPolicy::BrowserNavigate`]), unless
/// [`WebPages::with_state_key`] names another.
pub const WEB_PAGES_STATE_KEY: &str = "iron-router/web-pages";
/// Version of that saved text (the navigation's own format inside).
pub const WEB_PAGES_STATE_VERSION: u32 = 1;

/// A page shown embedded, as the router sees it: its own history.
pub trait EmbeddedPage {
    /// Whether the page can go back in its own history.
    fn can_go_back(&self) -> bool;
    /// Goes back in the page's history.
    fn go_back(&self);
    /// Whether the page can go forward in its own history.
    fn can_go_forward(&self) -> bool {
        false
    }
    /// Goes forward in the page's history.
    fn go_forward(&self) {}
}

/// What an embedded page is built from ([`WebPages::with_embedder`]).
#[derive(Debug, Clone)]
pub struct PageRequest {
    /// The page's address.
    pub url: String,
    /// The origins the page may show ([`WebPages::with_origins`], with
    /// `open_external`: a link outside them goes to the system browser).
    pub policy: WebViewPolicy,
    /// Links of the page that the app takes, and the system browser.
    pub links: PageLinks,
    /// Height of the page area ([`WebPages::with_page_height`]).
    pub height: CssValue,
}

type LinkFn = Rc<dyn Fn(&str) -> bool>;

/// The links of an embedded page that leave it: to an app route
/// ([`PageLinks::open`]) or to the system browser
/// ([`PageLinks::open_external`]). Cheap to clone.
#[derive(Clone)]
pub struct PageLinks {
    open: LinkFn,
    external: LinkFn,
}

impl std::fmt::Debug for PageLinks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageLinks").finish_non_exhaustive()
    }
}

impl PageLinks {
    /// The page is about to load `url`. `true` when it is a link to an app
    /// route (the app's scheme, or a path of the route table on the app's
    /// origin, and not a web route): the router navigates there natively
    /// (queued, it runs on the next layout) and the page must not load it.
    pub fn open(&self, url: &str) -> bool {
        (self.open)(url)
    }

    /// Opens `url` in the system browser. `false` when the opener refused.
    pub fn open_external(&self, url: &str) -> bool {
        (self.external)(url)
    }
}

type PageUrlFn<R> = Rc<dyn Fn(&R) -> String>;
type EmbedFn = Rc<dyn Fn(PageRequest) -> (Box<dyn Widget>, Rc<dyn EmbeddedPage>)>;

/// How the router opens the `#[web]` routes ([`Router::set_web_pages`]).
pub struct WebPages<R> {
    page_url: PageUrlFn<R>,
    policy: WebPolicy,
    origins: WebViewPolicy,
    schemes: Vec<String>,
    app_origins: Vec<String>,
    opener: Arc<dyn UrlOpener>,
    embed: Option<EmbedFn>,
    height: CssValue,
    key: String,
    version: u32,
}

impl<R> std::fmt::Debug for WebPages<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebPages")
            .field("policy", &self.policy)
            .field("origins", &self.origins.allow)
            .field("schemes", &self.schemes)
            .field("app_origins", &self.app_origins)
            .finish_non_exhaustive()
    }
}

/// The platform's usual policy: the browser on the web, embedded where the
/// build has a web view engine, else the system browser
/// ([`WebPolicy::for_family`] with `iron_engine_ui::platform::detect_family`).
pub fn platform_web_policy() -> WebPolicy {
    WebPolicy::for_family(
        iron_engine_ui::platform::detect_family(),
        iron_engine_ui::webview::is_supported(),
    )
}

impl<R: Routable> WebPages<R> {
    /// The page of each web route is at `page_url(route)`: an absolute
    /// `http`/`https` URL, or on the web a path of the app's own site
    /// (`/help/intro`). Defaults: [`platform_web_policy`], every `https`
    /// origin (the web view's default policy), the platform's URL opener,
    /// an `Md3WebView` 560 dp tall.
    pub fn new(page_url: impl Fn(&R) -> String + 'static) -> Self {
        Self {
            page_url: Rc::new(page_url),
            policy: platform_web_policy(),
            origins: WebViewPolicy::default(),
            schemes: Vec::new(),
            app_origins: Vec::new(),
            opener: Arc::clone(&iron_engine_ui::platform::shared().url),
            embed: None,
            height: CssValue::Dp(560.0),
            key: WEB_PAGES_STATE_KEY.to_owned(),
            version: WEB_PAGES_STATE_VERSION,
        }
    }

    /// The pages are under `base` (`https://docs.example.com`): the page of
    /// a route is `base` followed by its route URL.
    pub fn at(base: &str) -> Self {
        let base = base.trim_end_matches('/').to_owned();
        Self::new(move |route: &R| format!("{base}{}", route.to_url()))
    }

    /// The policy of the routes that do not name their own.
    pub fn with_policy(mut self, policy: WebPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// The origins the pages may show (the web view's policy: allow and
    /// deny lists, mixed content). A page outside them opens in the system
    /// browser, whatever the policy.
    pub fn with_origins(mut self, origins: WebViewPolicy) -> Self {
        self.origins = origins;
        self
    }

    /// A scheme of the app's own links (`myapp`, as declared for incoming
    /// links): an embedded page's link with it opens the route.
    pub fn with_app_scheme(mut self, scheme: &str) -> Self {
        self.schemes.push(scheme.to_ascii_lowercase());
        self
    }

    /// An origin pattern of the app itself (`https://app.example.com`): an
    /// embedded page's link there whose path is an app route opens it.
    pub fn with_app_origin(mut self, pattern: &str) -> Self {
        self.app_origins.push(pattern.to_owned());
        self
    }

    /// The opener for the system browser (default: the platform's).
    pub fn with_opener(mut self, opener: Arc<dyn UrlOpener>) -> Self {
        self.opener = opener;
        self
    }

    /// Builds the embedded pages instead of an `Md3WebView` (another
    /// widget, or a double in tests): the widget is the entry's screen; the
    /// page answers the router's back. Hook [`PageRequest::links`] to the
    /// page's navigations.
    pub fn with_embedder(
        mut self,
        embed: impl Fn(PageRequest) -> (Box<dyn Widget>, Rc<dyn EmbeddedPage>) + 'static,
    ) -> Self {
        self.embed = Some(Rc::new(embed));
        self
    }

    /// Height of an embedded page (default 560 dp).
    pub fn with_page_height(mut self, height: CssValue) -> Self {
        self.height = height;
        self
    }

    /// The saved-state key and version of the navigation kept while the
    /// browser shows a page (default [`WEB_PAGES_STATE_KEY`]).
    pub fn with_state_key(mut self, key: &str, version: u32) -> Self {
        key.clone_into(&mut self.key);
        self.version = version;
        self
    }

    /// How `route` opens and the page's address; `None` for an app route.
    /// A page outside the origins opens in the system browser; one the
    /// origins refuse outright (denied, insecure, another scheme) too, so
    /// that it never loads inside the app.
    pub fn target(&self, route: &R) -> Option<(WebPolicy, String)> {
        if !route.web() {
            return None;
        }
        let url = (self.page_url)(route);
        let policy = route.web_policy().unwrap_or(self.policy);
        // A path of the app's own site (the web).
        if url.starts_with('/') && !url.starts_with("//") {
            return Some((policy, url));
        }
        match self.origins.decide_navigation(&url) {
            NavigationDecision::Allow => Some((policy, url)),
            _ => Some((WebPolicy::ExternalBrowser, url)),
        }
    }

    /// Whether `url` is a link of the app itself.
    fn is_app_link(&self, url: &str) -> bool {
        let Some((scheme, _)) = url.split_once(':') else {
            return false;
        };
        let scheme = scheme.to_ascii_lowercase();
        if self.schemes.contains(&scheme) {
            return true;
        }
        matches!(scheme.as_str(), "http" | "https")
            && Origin::parse(url)
                .is_some_and(|origin| self.app_origins.iter().any(|p| origin.matches(p)))
    }
}

/// The router's web pages: the configuration, the pages shown and the
/// navigation kept while the browser shows one.
pub(super) struct Pages<R> {
    config: Rc<WebPages<R>>,
    /// The embedded page of each entry that has a screen.
    shown: Vec<(EntryId, Rc<dyn EmbeddedPage>)>,
    /// The navigation saved when the browser left (what the saved-state
    /// entry stores).
    leaving: Rc<RefCell<Option<String>>>,
    /// The navigation restored from an earlier run, until the browser
    /// history says whether this run came back to where that one left.
    returned: Option<String>,
    _entry: Option<SavedStateEntry>,
}

/// What a hand-off does once the router is free again.
pub(super) enum Leave {
    /// Save, then the browser leaves for the page.
    Browser(Rc<dyn BrowserHistory>, String, Arc<dyn UrlOpener>),
    /// A new tab (the system browser without a browser history).
    Tab(Option<Rc<dyn BrowserHistory>>, String, Arc<dyn UrlOpener>),
    /// The system browser.
    External(String, Arc<dyn UrlOpener>),
}

impl Leave {
    pub(super) fn run(self) {
        match self {
            Leave::Browser(history, url, opener) => {
                // The navigation is in the store before the document ends.
                let _ = saved_state::save(SaveMode::Blocking);
                if history.assign(&url).is_err() {
                    let _ = opener.open_url(&url);
                }
            }
            Leave::Tab(history, url, opener) => {
                let opened = history.is_some_and(|h| h.open_in_new_tab(&url).is_ok());
                if !opened {
                    let _ = opener.open_url(&url);
                }
            }
            Leave::External(url, opener) => {
                let _ = opener.open_url(&url);
            }
        }
    }
}

impl<R: Routable, Ctx: 'static> Core<R, Ctx> {
    /// A route the navigator handed off: what to do once free.
    pub(super) fn hand_off_page(&mut self, route: &R) {
        let Some(pages) = self.pages.as_ref() else {
            return;
        };
        let Some((policy, url)) = pages.config.target(route) else {
            return;
        };
        let opener = Arc::clone(&pages.config.opener);
        let history = self.browser.as_ref().map(|sync| Rc::clone(sync.history()));
        let leave = match (policy, history) {
            (WebPolicy::BrowserNavigate, Some(history)) => {
                *pages.leaving.borrow_mut() = Some(self.nav.save());
                if let Some(sync) = self.browser.as_ref() {
                    sync.mark_leaving(&self.nav);
                }
                Leave::Browser(history, url, opener)
            }
            (WebPolicy::NewTab, history) => Leave::Tab(history, url, opener),
            _ => Leave::External(url, opener),
        };
        self.leaves.push(leave);
    }

    /// Forgets the pages of entries that are gone.
    pub(super) fn forget_pages(&mut self) {
        let Some(pages) = self.pages.as_mut() else {
            return;
        };
        let live: Vec<EntryId> = self.nav.state().entries().map(Entry::id).collect();
        pages.shown.retain(|(id, _)| live.contains(id));
    }

    /// The navigation the browser left with comes back when this run
    /// opened on the entry it left from, at the same route.
    pub(super) fn come_back(&mut self) -> Option<NavOutcome<R>> {
        let arrived = self
            .browser
            .as_ref()
            .is_some_and(|sync| sync.arrived_leaving());
        let pages = self.pages.as_mut()?;
        if !arrived {
            return None;
        }
        let text = pages.returned.take()?;
        let saved_top = NavState::<R>::restore(&text)
            .ok()?
            .state
            .top()
            .map(|entry| entry.route().to_url());
        if saved_top != self.nav.current().map(Routable::to_url) {
            return None;
        }
        self.nav.restore(&text).ok().map(|(outcome, _)| outcome)
    }

    /// The embedded page of the entry on top.
    fn top_page(&self) -> Option<Rc<dyn EmbeddedPage>> {
        let top = self.nav.state().top()?.id();
        self.pages
            .as_ref()?
            .shown
            .iter()
            .find(|(id, _)| *id == top)
            .map(|(_, page)| Rc::clone(page))
    }
}

/// Puts `pages` in the core: the hand-off decision in the navigator, and
/// the text the browser left, kept from the pages it replaces.
fn install_pages<R: Routable, Ctx: 'static>(core: &mut Core<R, Ctx>, mut pages: Pages<R>) {
    let deciding = Rc::clone(&pages.config);
    core.nav.set_hand_off(move |route: &R| {
        deciding
            .target(route)
            .is_some_and(|(policy, _)| policy != WebPolicy::Embedded)
    });
    pages.returned = core.pages.take().and_then(|p| p.returned);
    core.pages = Some(pages);
}

impl<R: Routable, Ctx: 'static> Router<R, Ctx> {
    /// Opens the `#[web]` routes by `pages` (see [`WebPages`]). The guards
    /// run first for every policy; routes that do not embed are handed off
    /// ([`NavOutcome::Handoff`]). The navigation kept while the browser
    /// shows a page is registered with the saved-state registry: the error
    /// says that key could not be (the pages work, but the navigation does
    /// not come back after [`WebPolicy::BrowserNavigate`]).
    pub fn set_web_pages(&self, pages: WebPages<R>) -> Result<(), SavedStateError> {
        let config = Rc::new(pages);
        let leaving: Rc<RefCell<Option<String>>> = Rc::default();
        let saving = Rc::clone(&leaving);
        let core = Rc::downgrade(&self.core);
        let version = self.version;
        let entry = saved_state::register(
            &config.key,
            config.version,
            move || saving.borrow().clone(),
            move |text| {
                if let (Some(text), Some(core)) = (text, core.upgrade()) {
                    returned(&core, version, text.to_owned());
                }
            },
        );
        let (entry, error) = match entry {
            Ok(entry) => (Some(entry), Ok(())),
            Err(error) => (None, Err(error)),
        };
        let pages = Pages {
            config,
            shown: Vec::new(),
            leaving,
            returned: None,
            _entry: entry,
        };
        // A busy navigator used to return `Ok` and drop the pages
        // (and the saved-state entry). They are installed in the next drain.
        match self.core.try_borrow_mut() {
            Ok(mut core) => install_pages(&mut core, pages),
            Err(_) => self.defer(move |router| {
                if let Ok(mut core) = router.core.try_borrow_mut() {
                    install_pages(&mut core, pages);
                }
            }),
        }
        error
    }

    /// [`Router::set_web_pages`], for building; an error of the saved
    /// state is dropped (see there).
    pub fn with_web_pages(self, pages: WebPages<R>) -> Self {
        let _ = self.set_web_pages(pages);
        self
    }

    /// How `route` opens and its page's address, when it is a web route and
    /// the router has [`WebPages`].
    pub fn web_page(&self, route: &R) -> Option<(WebPolicy, String)> {
        let core = self.core.try_borrow().ok()?;
        core.pages.as_ref()?.config.target(route)
    }

    /// Back in the page shown on top, when it is embedded and can go back
    /// (the system back, the gesture, the back keys and [`Router::back`]
    /// ask it before the route). `true` when the page went back.
    pub fn page_back(&self) -> bool {
        let page = self.core.try_borrow().ok().and_then(|core| core.top_page());
        match page {
            Some(page) if page.can_go_back() => {
                page.go_back();
                true
            }
            _ => false,
        }
    }

    /// Whether the page on top can go back (the gesture's preview).
    pub fn page_can_go_back(&self) -> bool {
        self.core
            .try_borrow()
            .ok()
            .and_then(|core| core.top_page())
            .is_some_and(|page| page.can_go_back())
    }

    /// Forward in the page shown on top ([`Router::history_forward`] and the
    /// forward keys ask it first). `true` when the page went forward.
    pub fn page_forward(&self) -> bool {
        let page = self.core.try_borrow().ok().and_then(|core| core.top_page());
        match page {
            Some(page) if page.can_go_forward() => {
                page.go_forward();
                true
            }
            _ => false,
        }
    }

    /// The screen of an embedded web route's entry, or `None` (an app
    /// route, or a web route that does not embed). For the view.
    pub(crate) fn embed(&self, entry: &Entry<R>) -> Option<Box<dyn Widget>> {
        let (config, request) = {
            let core = self.core.try_borrow().ok()?;
            let pages = core.pages.as_ref()?;
            let (policy, url) = pages.config.target(entry.route())?;
            if policy != WebPolicy::Embedded {
                return None;
            }
            let mut origins = pages.config.origins.clone();
            origins.open_external = true;
            let links = self.page_links(&pages.config);
            let request = PageRequest {
                url,
                policy: origins,
                links,
                height: pages.config.height.clone(),
            };
            (Rc::clone(&pages.config), request)
        };
        let (widget, page) = match &config.embed {
            Some(embed) => embed(request),
            None => web_view_page(request),
        };
        if let Ok(mut core) = self.core.try_borrow_mut() {
            if let Some(pages) = core.pages.as_mut() {
                pages.shown.retain(|(id, _)| *id != entry.id());
                pages.shown.push((entry.id(), page));
            }
        }
        Some(widget)
    }

    fn page_links(&self, config: &Rc<WebPages<R>>) -> PageLinks {
        let reading: Weak<RefCell<Core<R, Ctx>>> = Rc::downgrade(&self.core);
        let handle: NavHandle<R> = self.handle.clone();
        let deciding = Rc::clone(config);
        let opener = Arc::clone(&config.opener);
        PageLinks {
            open: Rc::new(move |url: &str| {
                if !deciding.is_app_link(url) {
                    return false;
                }
                let read = reading
                    .upgrade()
                    .and_then(|core| core.try_borrow().ok().map(|c| c.nav.read_url(url)));
                let route = match read {
                    Some(read) => read.ok(),
                    None => R::parse_url(url).ok(),
                };
                match route {
                    Some(route) if !route.web() => {
                        let action = if route.present() {
                            NavAction::Present(route)
                        } else {
                            NavAction::Navigate(route)
                        };
                        handle.send(NavCommand::Action(action))
                    }
                    _ => false,
                }
            }),
            external: Rc::new(move |url: &str| opener.open_url(url).is_ok()),
        }
    }
}

/// The saved navigation of an earlier run arrived (the store opened).
fn returned<R: Routable, Ctx: 'static>(
    core: &Rc<RefCell<Core<R, Ctx>>>,
    version: iron_engine_ui::core::graph::Signal<u64>,
    text: String,
) {
    let Ok(mut borrowed) = core.try_borrow_mut() else {
        return;
    };
    if let Some(pages) = borrowed.pages.as_mut() {
        pages.returned = Some(text);
    }
    drop(borrowed);
    super::come_back(core, version);
}

/// The default embedded page: an `Md3WebView` whose navigations the
/// router reads first.
fn web_view_page(request: PageRequest) -> (Box<dyn Widget>, Rc<dyn EmbeddedPage>) {
    use iron_engine_ui::webview::{Md3WebView, WebView, WebViewEvent};
    let view = WebView::new(request.policy).with_url(&request.url);
    let links = request.links.clone();
    view.intercept_navigation(move |url| links.open(url));
    let external = request.links;
    view.on_event(move |_, event| {
        if let WebViewEvent::ExternalLinkRequested { url } = event {
            external.open_external(url);
        }
    });
    let widget = Md3WebView::new(view.clone()).with_height(request.height);
    (Box::new(widget), Rc::new(WebViewPage(view)))
}

/// An `iron-webview` page as the router sees it.
struct WebViewPage(iron_engine_ui::webview::WebView);

impl EmbeddedPage for WebViewPage {
    fn can_go_back(&self) -> bool {
        self.0.can_go_back()
    }
    fn go_back(&self) {
        self.0.go_back();
    }
    fn can_go_forward(&self) -> bool {
        self.0.can_go_forward()
    }
    fn go_forward(&self) {
        self.0.go_forward();
    }
}
