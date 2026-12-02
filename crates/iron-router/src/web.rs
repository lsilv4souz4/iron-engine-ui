//! The router in the browser's session history (feature `web`).
//!
//! The platform side is the [`BrowserHistory`] contract of `iron-platform`
//! (the History API on the web, an in-memory double in tests); this module
//! is the route knowledge on top of it, with no UI and no platform `cfg`:
//!
//! * [`WebUrls`]: where the route lives in the address. Path mode
//!   (`/plates?page=2`), under a base path for an app served in a sub
//!   folder (`/app/plates`), or hash mode for static hosting
//!   (`/app/#/plates`). Query parameters of the page itself (`?mcp=1`)
//!   can be kept out of the route ([`WebUrls::with_page_parameters`]).
//! * [`BrowserSync`]: keeps a [`Navigator`] and the history together.
//!   Every change of the navigator is one history entry, with the entry id
//!   in `history.state`; the app's own back and forward (Alt+arrows, the
//!   mouse side buttons, a back that brings the entry behind back) move
//!   the browser with `history.go` to the entry of the screen, never past
//!   the entries the browser has, and the echo (matched by the entry it
//!   lands on, not counted) changes nothing; `popstate` brings the marked entry back by walking
//!   the timeline (through the guards, without pushing); an entry without
//!   a mark of this document (typed, from before a reload) opens its
//!   address and is rewritten. The first address is a deep link, so a
//!   reload keeps the place. The page title follows the route. An address
//!   no route reads (outside the base path, a path nobody routes, a
//!   fragment that is not a path) is left as typed and reported by
//!   [`BrowserSync::not_found`], for the UI to show its "page not found";
//!   the root of the page is the app's start, never a miss.
//!
//! The UI binding (`ui::Router::with_browser_history`) drives it; an app
//! without UI can call [`BrowserSync::after`] and [`BrowserSync::pop`]
//! itself.

use std::fmt;
use std::rc::Rc;

use iron_platform::{BrowserHistory, HistoryPop};

use crate::navigator::{NavCause, NavOutcome, Navigator};
use crate::route::Routable;

/// Where the route lives in the page address.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WebUrls {
    base: String,
    hash: bool,
    keep: Vec<String>,
}

/// First text of every mark this module stores in `history.state`.
const MARK: &str = "iron-router/1";
/// Last word of the mark of an entry the app left for a page.
const LEAVING: &str = "leave";

fn split_query(url: &str) -> (&str, &str) {
    url.split_once('?').unwrap_or((url, ""))
}

fn key_of(pair: &str) -> &str {
    pair.split_once('=').map_or(pair, |(key, _)| key)
}

impl WebUrls {
    /// The route is the path and query of the address (`/plates?page=2`).
    /// The server must answer every route path with the app's page.
    pub fn path() -> Self {
        Self::default()
    }

    /// The route is the fragment (`/index.html#/plates?page=2`): any static
    /// host works, the document address never changes.
    pub fn hash() -> Self {
        Self {
            hash: true,
            ..Self::default()
        }
    }

    /// The app is served under `base` (`/app`): the route `/plates` is the
    /// address `/app/plates`. A trailing `/` is ignored. Path mode only.
    pub fn with_base(mut self, base: &str) -> Self {
        let base = base.trim_end_matches('/');
        self.base = if base.is_empty() || base.starts_with('/') {
            base.to_owned()
        } else {
            format!("/{base}")
        };
        self
    }

    /// Query parameters of the page, not of the route (`mcp`, `debug`):
    /// they are left out of the route URL and kept in every address
    /// written. Path mode only (in hash mode the whole query is the page's).
    pub fn with_page_parameters(mut self, names: &[&str]) -> Self {
        self.keep
            .extend(names.iter().map(|name| (*name).to_owned()));
        self
    }

    /// The base path (empty without one).
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Whether the route lives in the fragment.
    pub fn is_hash(&self) -> bool {
        self.hash
    }

    /// The route URL in `address` (path, query and fragment), or `None`
    /// when the address is not under the base path.
    pub fn route_url(&self, address: &str) -> Option<String> {
        if self.hash {
            let fragment = address.split_once('#').map_or("", |(_, f)| f);
            return Some(if fragment.starts_with('/') {
                fragment.to_owned()
            } else {
                String::from("/")
            });
        }
        let without_fragment = address.split('#').next().unwrap_or(address);
        let (path, query) = split_query(without_fragment);
        let rest = path.strip_prefix(self.base.as_str())?;
        if !(rest.is_empty() || rest.starts_with('/')) {
            return None;
        }
        let mut url = if rest.is_empty() {
            String::from("/")
        } else {
            rest.to_owned()
        };
        let pairs: Vec<&str> = query
            .split('&')
            .filter(|pair| !pair.is_empty() && !self.keep.iter().any(|k| k == key_of(pair)))
            .collect();
        if !pairs.is_empty() {
            url.push('?');
            url.push_str(&pairs.join("&"));
        }
        Some(url)
    }

    /// Whether `address` is not a destination at all: the fragment of a
    /// hash address that is no path (`#plates`).
    fn is_odd_fragment(&self, address: &str) -> bool {
        self.hash
            && address
                .split_once('#')
                .is_some_and(|(_, fragment)| !fragment.is_empty() && !fragment.starts_with('/'))
    }

    /// The part of `address` that stays the same for every route: the
    /// kept query pairs in path mode, the whole document address (before
    /// `#`) in hash mode.
    pub fn page_part(&self, address: &str) -> String {
        if self.hash {
            return address.split('#').next().unwrap_or_default().to_owned();
        }
        let without_fragment = address.split('#').next().unwrap_or(address);
        split_query(without_fragment)
            .1
            .split('&')
            .filter(|pair| !pair.is_empty() && self.keep.iter().any(|k| k == key_of(pair)))
            .collect::<Vec<_>>()
            .join("&")
    }

    /// The address of `route_url`, with the [`WebUrls::page_part`] of the
    /// page.
    pub fn address(&self, route_url: &str, page_part: &str) -> String {
        if self.hash {
            let document = if page_part.is_empty() { "/" } else { page_part };
            return format!("{document}#{route_url}");
        }
        let (path, query) = split_query(route_url);
        let mut address = self.base.clone();
        address.push_str(if path.is_empty() { "/" } else { path });
        let pairs: Vec<&str> = [query, page_part]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        if !pairs.is_empty() {
            address.push('?');
            address.push_str(&pairs.join("&"));
        }
        address
    }
}

/// The page title of a route.
pub type TitleFn<R> = Rc<dyn Fn(&R) -> String>;

/// How a router takes part in the browser history.
pub struct BrowserRouting<R> {
    urls: WebUrls,
    title: Option<TitleFn<R>>,
    initial: Option<String>,
}

impl<R> fmt::Debug for BrowserRouting<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserRouting")
            .field("urls", &self.urls)
            .field("title", &self.title.is_some())
            .field("initial", &self.initial)
            .finish()
    }
}

impl<R> BrowserRouting<R> {
    /// The route lives in the address as `urls` says.
    pub fn new(urls: WebUrls) -> Self {
        Self {
            urls,
            title: None,
            initial: None,
        }
    }

    /// The page title of each route (`document.title`). Without it the
    /// title is left alone.
    pub fn with_title(mut self, title: impl Fn(&R) -> String + 'static) -> Self {
        self.title = Some(Rc::new(title));
        self
    }

    /// Opens `url` (a route URL) instead of the one in the address, which
    /// is then rewritten to it: an older link shape the app reads itself
    /// (`?page=<id>`). `None` keeps the address.
    pub fn with_initial_url(mut self, url: impl Into<String>) -> Self {
        self.initial = Some(url.into());
        self
    }
}

/// A [`Navigator`] and the browser history, kept together.
pub struct BrowserSync<R: Routable> {
    history: Rc<dyn BrowserHistory>,
    urls: WebUrls,
    page: String,
    title: Option<TitleFn<R>>,
    document: u64,
    /// The browser entries this sync knows, oldest first (from the
    /// one it attached to; `None` while an entry holds no route of the
    /// app), and which one the browser is on. The app's moves go to these
    /// entries by their marks, never by a count of timeline steps: a back
    /// that brings the entry behind back is the browser's Back, and a
    /// `history.go` never aims past the entries the browser has.
    trail: Vec<Option<(u64, String)>>,
    at: usize,
    /// Where each `history.go` of the app should land, oldest
    /// first. A `popstate` that lands on one of them is its echo; one that
    /// lands anywhere else is a real move (a `go` out of the browser's
    /// reach fires nothing, so a count would swallow the next real one).
    pending: Vec<(u64, String)>,
    /// The first entry carried the mark of a page the app left
    /// for ([`BrowserSync::mark_leaving`]).
    arrived: bool,
    /// The address no route reads, while the page shows it.
    not_found: Option<String>,
}

/// Whether a route URL is the start of the app (`/`, with or without a
/// query): no destination was asked, so nothing is missing.
fn is_start(url: &str) -> bool {
    matches!(url.split(['?', '#']).next(), None | Some("" | "/"))
}

impl<R: Routable> fmt::Debug for BrowserSync<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserSync")
            .field("urls", &self.urls)
            .field("page", &self.page)
            .field("trail", &self.trail)
            .field("at", &self.at)
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

/// The mark of the entry on top: its id and route URL.
fn top_of<R: Routable, Ctx>(nav: &Navigator<R, Ctx>) -> Option<(u64, String)> {
    nav.state()
        .top()
        .map(|top| (top.id().get(), top.route().to_url()))
}

/// Whether the change moved the state.
fn changed<R>(outcome: &NavOutcome<R>) -> bool {
    matches!(outcome, NavOutcome::Changed(_) | NavOutcome::Rebuild(_))
}

impl<R: Routable> BrowserSync<R> {
    /// Joins `nav` to `history`. The route in the address (or the
    /// [`BrowserRouting::with_initial_url`]) opens as a deep link, with
    /// [`Navigator::open_url`], and the timeline starts there; an address
    /// no route reads keeps the navigator where it is. The current entry is
    /// then rewritten with the route's address and mark. Returns the sync
    /// and what opening the link did (for the UI to apply).
    pub fn attach<Ctx>(
        history: Rc<dyn BrowserHistory>,
        routing: BrowserRouting<R>,
        nav: &mut Navigator<R, Ctx>,
    ) -> (Self, NavOutcome<R>) {
        let location = history.location();
        let arrived = history.state().is_some_and(|state| {
            state.starts_with(MARK) && state.split(' ').next_back() == Some(LEAVING)
        });
        let BrowserRouting {
            urls,
            title,
            initial,
        } = routing;
        let page = urls.page_part(&location);
        let target = initial.or_else(|| urls.route_url(&location));
        let mut outcome = NavOutcome::Unchanged;
        // An address no route reads is not swapped for the
        // current route any more; it is reported.
        let mut not_found = urls.is_odd_fragment(&location).then(|| location.clone());
        match target {
            Some(url) => {
                let here = nav.current().map(Routable::to_url);
                if here.as_deref() != Some(url.as_str()) {
                    match nav.open_url(&url) {
                        Ok(opened) => {
                            if changed(&opened) {
                                nav.clear_history();
                            }
                            outcome = opened;
                        }
                        Err(_) if !is_start(&url) => not_found = Some(location.clone()),
                        Err(_) => {}
                    }
                }
            }
            None => not_found = Some(location.clone()),
        }
        let mut sync = Self {
            document: history.document_id(),
            history,
            urls,
            page,
            title,
            trail: vec![None],
            at: 0,
            pending: Vec::new(),
            arrived,
            not_found,
        };
        if sync.not_found.is_none() {
            sync.write(nav, false);
        }
        (sync, outcome)
    }

    /// The page address no route reads, as the browser has it,
    /// while the page shows it: after [`BrowserSync::attach`] or a
    /// [`BrowserSync::pop`] that could not match it, until the app navigates
    /// ([`BrowserSync::after`]) or another entry is reached. The address is
    /// not rewritten meanwhile. The UI shows its "page not found" for it.
    pub fn not_found(&self) -> Option<&str> {
        self.not_found.as_deref()
    }

    /// Ends [`BrowserSync::not_found`] without a navigation (the page's
    /// "go to the start"): the current entry is rewritten with the route
    /// the app is on.
    pub fn leave_not_found<Ctx>(&mut self, nav: &Navigator<R, Ctx>) {
        if self.not_found.take().is_some() {
            self.write(nav, false);
        }
    }

    /// The page title of `route` ([`BrowserRouting::with_title`]). Only the
    /// UI binding asks for it.
    #[cfg(feature = "ui")]
    pub(crate) fn title_of(&self, route: &R) -> Option<String> {
        self.title.as_ref().map(|title| title(route))
    }

    /// The address of `route` in this page (for a link's `href`).
    pub fn address_of(&self, route: &R) -> String {
        self.urls.address(&route.to_url(), &self.page)
    }

    /// The history this sync writes to.
    pub fn history(&self) -> &Rc<dyn BrowserHistory> {
        &self.history
    }

    /// Opens `route` in a new browser tab. `false` when the browser refused.
    pub fn open_in_new_tab(&self, route: &R) -> bool {
        self.history
            .open_in_new_tab(&self.address_of(route))
            .is_ok()
    }

    /// The app leaves for a page (the browser navigates away): the
    /// current entry's mark says so, so the run the browser's Back starts
    /// there knows it came back ([`BrowserSync::arrived_leaving`]).
    pub fn mark_leaving<Ctx>(&self, nav: &Navigator<R, Ctx>) {
        let Some(top) = nav.state().top() else {
            return;
        };
        let address = self.urls.address(&top.route().to_url(), &self.page);
        let mark = format!("{} {LEAVING}", self.mark(Some(top.id().get())));
        let _ = self.history.replace(&address, &mark);
    }

    /// Whether this page opened on an entry the app had left for a page
    /// ([`BrowserSync::mark_leaving`]): the browser's Back brought it here.
    pub fn arrived_leaving(&self) -> bool {
        self.arrived
    }

    fn mark(&self, nav_top: Option<u64>) -> String {
        match nav_top {
            Some(entry) => format!("{MARK} {} {entry}", self.document),
            None => format!("{MARK} {}", self.document),
        }
    }

    /// The entry id in a mark of this document.
    fn read_mark(&self, state: Option<&str>) -> Option<u64> {
        let mut parts = state?.split(' ');
        if parts.next() != Some(MARK) {
            return None;
        }
        let document: u64 = parts.next()?.parse().ok()?;
        if document != self.document {
            return None;
        }
        parts.next()?.parse().ok()
    }

    /// Writes the current route into the history (a new entry, or the
    /// current one rewritten) and sets the title.
    fn write<Ctx>(&mut self, nav: &Navigator<R, Ctx>, push: bool) {
        let Some(top) = nav.state().top() else {
            return;
        };
        let address = self.urls.address(&top.route().to_url(), &self.page);
        let mark = self.mark(Some(top.id().get()));
        let written = if push {
            self.history.push(&address, &mark)
        } else {
            self.history.replace(&address, &mark)
        };
        if written.is_ok() {
            let entry = Some((top.id().get(), top.route().to_url()));
            if push {
                self.trail.truncate(self.at + 1);
                self.trail.push(entry);
                self.at = self.trail.len() - 1;
            } else if let Some(slot) = self.trail.get_mut(self.at) {
                *slot = entry;
            }
        }
        self.retitle(nav);
    }

    /// The known entry showing `entry` nearest to the browser's (the
    /// earlier one on a tie).
    fn nearest(&self, entry: &(u64, String)) -> Option<usize> {
        self.trail
            .iter()
            .enumerate()
            .filter(|(_, known)| known.as_ref() == Some(entry))
            .map(|(i, _)| i)
            .min_by_key(|i| i.abs_diff(self.at))
    }

    /// `history.go` to the known entry `to`, which shows `entry`; its
    /// `popstate` is then awaited as an echo. `false` when the browser
    /// refused.
    fn go_to(&mut self, to: usize, entry: (u64, String)) -> bool {
        if to == self.at {
            return true;
        }
        let delta = if to > self.at {
            i32::try_from(to - self.at)
        } else {
            i32::try_from(self.at - to).map(|n| -n)
        };
        let Ok(delta) = delta else {
            return false;
        };
        if self.history.go(delta).is_err() {
            return false;
        }
        self.at = to;
        self.pending.push(entry);
        true
    }

    /// Puts the browser on an entry showing the app's top: the known one
    /// nearest, or a new entry when the browser has none (the timeline can
    /// hold states the browser never saw, as a restored navigation does).
    fn follow<Ctx>(&mut self, nav: &Navigator<R, Ctx>) {
        let Some(top) = top_of(nav) else {
            return;
        };
        match self.nearest(&top) {
            Some(to) if self.go_to(to, top) => self.retitle(nav),
            _ => self.write(nav, true),
        }
    }

    fn retitle<Ctx>(&self, nav: &Navigator<R, Ctx>) {
        if let (Some(title), Some(route)) = (&self.title, nav.current()) {
            self.history.set_title(&title(route));
        }
    }

    /// Tells the browser about a change the app made: a new entry for
    /// every change; `history.go` to the entry of the screen for a move in
    /// the timeline, and for a back (a pop or a dismiss) that brings the
    /// entry just behind back, as the browser's Back does (the `popstate`
    /// echo then changes nothing); the entry rewritten after a restore.
    /// Call it after every navigation that did not come from
    /// [`BrowserSync::pop`].
    pub fn after<Ctx>(&mut self, nav: &Navigator<R, Ctx>, outcome: &NavOutcome<R>) {
        if changed(outcome) {
            self.not_found = None;
        }
        match outcome {
            NavOutcome::Changed(diff) if diff.cause == NavCause::Traverse => self.follow(nav),
            NavOutcome::Changed(diff)
                if matches!(diff.cause, NavCause::Pop | NavCause::Dismiss) =>
            {
                // The screen now on top is the browser's entry
                // behind: move back to it, as the browser's Back would,
                // instead of a new entry that leaves nothing forward.
                let behind = self
                    .at
                    .checked_sub(1)
                    .and_then(|behind| Some((behind, self.trail.get(behind)?.clone()?)));
                match (behind, top_of(nav)) {
                    (Some((behind, known)), Some(top)) if known == top => {
                        if self.go_to(behind, top) {
                            self.retitle(nav);
                        } else {
                            self.write(nav, true);
                        }
                    }
                    // Behind is no entry of the app (it opened on a
                    // deep link: another site or nothing is there). The
                    // screen just closed has no place to stay: its entry
                    // shows the screen now on top. A new entry left the
                    // closed screen behind, for the browser's Back to bring
                    // again.
                    (None, _) => self.write(nav, false),
                    _ => self.write(nav, true),
                }
            }
            NavOutcome::Changed(_) => self.write(nav, true),
            NavOutcome::Rebuild(_) => self.write(nav, false),
            _ => {}
        }
    }

    /// How many timeline steps lead to the entry `entry` showing `url`:
    /// 0 for the current state, negative back, positive forward.
    fn steps_to<Ctx>(nav: &Navigator<R, Ctx>, entry: u64, url: &str) -> Option<i64> {
        let is = |top: Option<&crate::state::Entry<R>>| {
            top.is_some_and(|e| e.id().get() == entry && e.route().to_url() == url)
        };
        let state = nav.state();
        if is(state.top()) {
            return Some(0);
        }
        if let Some(i) = state.timeline_back().position(is) {
            return i64::try_from(i + 1).ok().map(|n| -n);
        }
        state
            .timeline_forward()
            .position(is)
            .and_then(|i| i64::try_from(i + 1).ok())
    }

    /// The browser moved to another entry (`popstate`). The marked entry is
    /// brought back by walking the timeline, through the guards; if a guard
    /// stops the walk, the browser is moved back to where the app is. An
    /// entry without a mark of this document opens its address (a link),
    /// and is rewritten with the route reached. Nothing is pushed. Returns
    /// what each step did, for the UI to apply; do not pass them to
    /// [`BrowserSync::after`].
    pub fn pop<Ctx>(
        &mut self,
        nav: &mut Navigator<R, Ctx>,
        pop: &HistoryPop,
    ) -> Vec<NavOutcome<R>> {
        let landed = self
            .read_mark(pop.state.as_deref())
            .zip(self.urls.route_url(&pop.location));
        let echo = landed
            .as_ref()
            .and_then(|landed| self.pending.iter().position(|aim| aim == landed));
        match echo {
            Some(answered) => {
                // The answer to the app's own `go` (the browser is where
                // the go put it): only the last one counts.
                self.pending.drain(..=answered);
                if !self.pending.is_empty() {
                    return Vec::new();
                }
            }
            None => {
                // A real move. A `go` still awaited fell out of the
                // browser's reach (no `popstate` comes for it) or was
                // overtaken: it is not waited for any more.
                self.pending.clear();
                match landed.as_ref().and_then(|landed| self.nearest(landed)) {
                    Some(at) => self.at = at,
                    None => {
                        // An entry this sync never wrote: what lies around
                        // it is unknown.
                        self.trail = vec![landed];
                        self.at = 0;
                    }
                }
            }
        }
        let mut outcomes = Vec::new();
        self.not_found = None;
        let Some(url) = self.urls.route_url(&pop.location) else {
            // Outside the base path: not ours, and not rewritten.
            self.not_found = Some(pop.location.clone());
            return outcomes;
        };
        if self.urls.is_odd_fragment(&pop.location) {
            self.not_found = Some(pop.location.clone());
            return outcomes;
        }
        let steps = self
            .read_mark(pop.state.as_deref())
            .and_then(|entry| Self::steps_to(nav, entry, &url));
        match steps {
            Some(0) => self.retitle(nav),
            Some(steps) => {
                let mut done: i64 = 0;
                while done < steps.abs() {
                    let outcome = if steps < 0 {
                        nav.history_back()
                    } else {
                        nav.history_forward()
                    };
                    let moved = changed(&outcome);
                    outcomes.push(outcome);
                    if !moved {
                        break;
                    }
                    done += 1;
                }
                if steps.abs() > done {
                    // Put the browser where the app stopped.
                    self.follow(nav);
                } else {
                    self.retitle(nav);
                }
            }
            None => match nav.open_url(&url) {
                Ok(outcome) => {
                    outcomes.push(outcome);
                    self.write(nav, false);
                }
                Err(_) if !is_start(&url) => self.not_found = Some(pop.location.clone()),
                Err(_) => self.write(nav, false),
            },
        }
        outcomes
    }
}
