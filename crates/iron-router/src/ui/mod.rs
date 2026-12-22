//! The UI binding (feature `ui`): a [`Router`] the UI thread shares,
//! and the [`RouterView`] widget that shows its screens.
//!
//! * [`Router`]: the [`Navigator`] behind an `Rc`, for click handlers and
//!   hooks on the UI thread. Every change bumps a graph signal (so a `Watch`
//!   or an effect that read [`Router::current`] runs again), is reported to
//!   `observe` and, with [`Router::with_telemetry`], to the run telemetry,
//!   and is queued for the view.
//! * [`RouterView`]: applies each [`crate::NavDiff`]: mounts the
//!   created entries, unmounts the removed ones, keeps the hidden ones alive
//!   off the tree and shows the visible ones, each under a stable identity
//!   (`keyed` with the [`crate::EntryId`]). New screens enter with a motion chosen
//!   by the cause. The system back (`predictive_back`, then
//!   `dismiss_active_modal`) runs `begin_back`, `commit` and `cancel` after
//!   the modals inside the screens; Alt+Left and Alt+Right walk the
//!   timeline.
//! * Other threads send through [`Router::handle`]: the command wakes the
//!   host, and the view drains it in `layout`. Nothing polls.
//! * [`Router::save_state`] keeps the navigation text with the saved-state
//!   registry of the engine ([`Router::save_state_only`] when the launch
//!   named its own destination); [`Router::mcp_hooks`] (feature `mcp`)
//!   gives the MCP server the current URL and `open_url`.
//! * Desktop: [`Router::open_window`] opens a route in a window of
//!   its own with its own navigator ([`Router::with_windows`]), the guard
//!   context shared by the windows; the browser Back and Forward keys, which
//!   the host also sends for the side mouse buttons, walk the timeline like
//!   Alt+Left and Alt+Right.
//! * Web: [`Router::with_browser_history`] joins the browser's
//!   session history ([`crate::web::BrowserSync`]): one entry per change
//!   with the entry id in `history.state`, the browser's Back and Forward
//!   bring that entry back, the first address is a deep link, the title
//!   follows the route. [`Router::href`] and [`Router::open_in_new_tab`]
//!   give links their real address.
//! * Feature `webview`: [`Router::set_web_pages`] opens the
//!   `#[web]` routes by a [`crate::WebPolicy`] ([`WebPages`]): embedded in
//!   the shell, handed to the browser with the navigation saved, a new tab
//!   or the system browser; back walks an embedded page's history first,
//!   and its links to app routes navigate natively.

mod async_screen;
#[cfg(feature = "webview")]
mod pages;
mod transition;
mod view;
mod window;

#[cfg(feature = "webview")]
pub use pages::{
    platform_web_policy, EmbeddedPage, PageLinks, PageRequest, WebPages, WEB_PAGES_STATE_KEY,
    WEB_PAGES_STATE_VERSION,
};
pub use transition::ScreenTransition;
pub use view::{entry_scroll, RouterView};
pub use window::{RouteWindow, WindowError};

use window::Family;

use std::cell::{RefCell, RefMut};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use iron_engine_ui::core::graph::Signal;
use iron_engine_ui::core::saved_state::{self, SavedStateEntry, SavedStateError};
use iron_engine_ui::core::telemetry::TelemetryRecorder;

use crate::error::RouteError;
use crate::navigator::{
    BackGesture, Decision, NavCause, NavCommand, NavDiff, NavEvent, NavEventKind, NavHandle,
    NavOutcome, Navigator, Subscription, Token, UnknownToken,
};
use crate::route::Routable;
use crate::state::NavAction;
use crate::web::{BrowserRouting, BrowserSync};
use iron_platform::{BrowserHistory, HistoryPop, HistorySubscription};

/// Host wake, as the engine hands it to widgets.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Changes a view has not applied yet; past this many they are merged into
/// one (a router without a view keeps no more).
const MAX_PENDING: usize = 64;

impl<R: Routable> Change<R> {
    /// The changes a view did not apply, as one change with the
    /// same effect: what they created and did not remove, what they removed
    /// of what existed before, the last route of each entry they updated,
    /// and what the last one showed and hid. Past a restore, only what
    /// followed it counts. Screens that were there stay (they used to be
    /// rebuilt from the state, losing theirs).
    fn merge(changes: Vec<Self>) -> Option<Self> {
        let last = changes.last()?;
        let mut merged = Self {
            diff: NavDiff {
                cause: last.diff.cause,
                created: Vec::new(),
                removed: Vec::new(),
                shown: last.diff.shown.clone(),
                hidden: last.diff.hidden.clone(),
                updated: Vec::new(),
            },
            rebuild: false,
            back: last.back,
        };
        for change in &changes {
            if change.rebuild {
                // Everything before a restore is gone.
                merged.diff.created.clear();
                merged.diff.removed.clear();
                merged.diff.updated.clear();
                merged.rebuild = true;
            }
            for entry in &change.diff.removed {
                let id = entry.id();
                merged.diff.updated.retain(|e| e.id() != id);
                let before = merged.diff.created.len();
                merged.diff.created.retain(|e| e.id() != id);
                if merged.diff.created.len() == before {
                    merged.diff.removed.push(entry.clone());
                }
            }
            for entry in &change.diff.created {
                merged.diff.created.push(entry.clone());
            }
            for entry in &change.diff.updated {
                let id = entry.id();
                if let Some(slot) = merged.diff.created.iter_mut().find(|e| e.id() == id) {
                    *slot = entry.clone();
                } else if let Some(slot) = merged.diff.updated.iter_mut().find(|e| e.id() == id) {
                    *slot = entry.clone();
                } else {
                    merged.diff.updated.push(entry.clone());
                }
            }
        }
        Some(merged)
    }
}

/// Work for a navigator that was busy when it was asked.
type Job<R, Ctx> = Box<dyn FnOnce(&Router<R, Ctx>)>;

/// The orders a [`Router`] could not run because its navigator was busy (an
/// order given from a guard, a listener or a typed result). They wait here,
/// outside the navigator's borrow, and run in [`Router::drain`]; the host is
/// woken, so none of them waits for an unrelated event. Nothing polls.
pub(crate) struct Later<R: Routable, Ctx: 'static> {
    jobs: RefCell<VecDeque<Job<R, Ctx>>>,
    wake: RefCell<Option<Wake>>,
    /// Routes whose data the app asked to load ahead, for the view.
    prefetch: RefCell<Vec<R>>,
}

impl<R: Routable, Ctx: 'static> Later<R, Ctx> {
    fn new() -> Self {
        Self {
            jobs: RefCell::new(VecDeque::new()),
            wake: RefCell::new(None),
            prefetch: RefCell::new(Vec::new()),
        }
    }

    /// Queues `job` and wakes the host.
    pub(crate) fn push(&self, job: Job<R, Ctx>) {
        self.jobs.borrow_mut().push_back(job);
        let wake = self.wake.borrow().clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    fn is_empty(&self) -> bool {
        self.jobs.borrow().is_empty() && self.prefetch.borrow().is_empty()
    }

    fn take(&self) -> Vec<Job<R, Ctx>> {
        self.jobs.borrow_mut().drain(..).collect()
    }
}

/// A change waiting for the view.
#[derive(Debug, Clone)]
pub(crate) struct Change<R> {
    pub(crate) diff: NavDiff<R>,
    /// The whole state was replaced (restore): every screen is rebuilt.
    pub(crate) rebuild: bool,
    /// The change goes back (pop, dismiss, history back): screens enter
    /// from the start edge.
    pub(crate) back: bool,
}

struct Core<R: Routable, Ctx: 'static> {
    nav: Navigator<R, Ctx>,
    pending: Vec<Change<R>>,
    rebuild_all: bool,
    next_event: u64,
    telemetry: Option<TelemetryRecorder>,
    wake: Option<Wake>,
    changes: u64,
    version: Signal<u64>,
    /// The browser history this router writes to.
    browser: Option<BrowserSync<R>>,
    browser_subscription: Option<HistorySubscription>,
    /// The change came from the browser: it is already in the history.
    browser_quiet: bool,
    /// The web pages, and the hand-offs to run once free.
    #[cfg(feature = "webview")]
    pages: Option<pages::Pages<R>>,
    #[cfg(feature = "webview")]
    leaves: Vec<pages::Leave>,
}

/// The hand-offs a change left to run outside the borrow.
#[cfg(feature = "webview")]
type Leaves = Vec<pages::Leave>;
/// Without web pages there is nothing to run.
#[cfg(not(feature = "webview"))]
struct Leaves;

#[cfg(feature = "webview")]
fn run_leaves(leaves: Leaves) {
    for leave in leaves {
        leave.run();
    }
}
#[cfg(not(feature = "webview"))]
fn run_leaves(_: Leaves) {}

impl<R: Routable, Ctx: 'static> Drop for Core<R, Ctx> {
    fn drop(&mut self) {
        self.version.dispose();
    }
}

/// The navigator of one window, shared on the UI thread. Clones share it.
///
/// Every method that navigates runs at once when called from the UI
/// thread; a call made while the navigator is busy (from a guard, a typed
/// result or a listener) is queued like a [`NavHandle`] command and
/// answers [`NavOutcome::Unchanged`]. The same holds for every other
/// order that changes the router ([`Router::update_ctx`],
/// [`Router::clear_history`], [`Router::resolve`], [`Router::set_telemetry`],
/// the web pages, the context shared with other windows): none is dropped,
/// each runs in the next [`Router::drain`]. The ones that cannot wait say so
/// with an error ([`WindowError::Busy`]).
pub struct Router<R: Routable, Ctx: 'static = ()> {
    core: Rc<RefCell<Core<R, Ctx>>>,
    version: Signal<u64>,
    handle: NavHandle<R>,
    /// The routers of the same app in other windows.
    family: Rc<Family<R, Ctx>>,
    /// The orders a busy navigator could not take.
    later: Rc<Later<R, Ctx>>,
}

impl<R: Routable, Ctx: 'static> Clone for Router<R, Ctx> {
    fn clone(&self) -> Self {
        Self {
            core: Rc::clone(&self.core),
            version: self.version,
            handle: self.handle.clone(),
            family: Rc::clone(&self.family),
            later: Rc::clone(&self.later),
        }
    }
}

impl<R: Routable, Ctx: 'static> std::fmt::Debug for Router<R, Ctx> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Router")
            .field(
                "current",
                &self
                    .core
                    .try_borrow()
                    .ok()
                    .map(|c| c.nav.current().cloned()),
            )
            .finish_non_exhaustive()
    }
}

/// A [`Router`] that does not keep its navigator alive: what the router
/// hands out to outlive its window (the saved-state registry, the MCP
/// hooks) holds this, and finds the router again only while the window
/// does.
struct WeakRouter<R: Routable, Ctx: 'static> {
    core: Weak<RefCell<Core<R, Ctx>>>,
    version: Signal<u64>,
    handle: NavHandle<R>,
    family: Rc<Family<R, Ctx>>,
    later: Rc<Later<R, Ctx>>,
}

impl<R: Routable, Ctx: 'static> WeakRouter<R, Ctx> {
    fn upgrade(&self) -> Option<Router<R, Ctx>> {
        Some(Router {
            core: self.core.upgrade()?,
            version: self.version,
            handle: self.handle.clone(),
            family: Rc::clone(&self.family),
            later: Rc::clone(&self.later),
        })
    }
}

/// Whether a command goes back (its screens enter from the start edge).
fn goes_back<R: Routable>(command: &NavCommand<R>) -> bool {
    matches!(
        command,
        NavCommand::Back
            | NavCommand::HistoryBack
            | NavCommand::Action(NavAction::Pop | NavAction::PopToRoot | NavAction::Dismiss)
    )
}

/// The path of a URL, without its query: what the telemetry calls a page.
fn path_of(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

fn event_name(kind: NavEventKind) -> &'static str {
    match kind {
        NavEventKind::Committed => "router.committed",
        NavEventKind::Blocked => "router.blocked",
        NavEventKind::Redirected => "router.redirected",
        NavEventKind::Pending => "router.pending",
        NavEventKind::RedirectLimit => "router.redirect_limit",
        NavEventKind::Refused => "router.refused",
        NavEventKind::ExitApp => "router.exit_app",
    }
}

impl<R: Routable, Ctx: 'static> Core<R, Ctx> {
    /// Queues the change for the view and reports the new events.
    /// Returns whether the state changed.
    fn settle(&mut self, outcome: &NavOutcome<R>, back: bool) -> bool {
        let changed = match outcome {
            NavOutcome::Changed(diff) => {
                self.pending.push(Change {
                    diff: diff.clone(),
                    rebuild: false,
                    back: back || matches!(diff.cause, NavCause::Pop | NavCause::Dismiss),
                });
                true
            }
            NavOutcome::Rebuild(diff) => {
                self.pending.push(Change {
                    diff: diff.clone(),
                    rebuild: true,
                    back: false,
                });
                true
            }
            _ => false,
        };
        #[cfg(feature = "webview")]
        match outcome {
            NavOutcome::Handoff(route) => {
                let observer = iron_engine_ui::observe::global();
                if observer.is_enabled() {
                    observer.instant(
                        "router",
                        "router.handoff",
                        0,
                        iron_engine_ui::observe::now_ms(),
                    );
                }
                self.hand_off_page(route);
            }
            NavOutcome::Changed(_) | NavOutcome::Rebuild(_) => self.forget_pages(),
            _ => {}
        }
        if !self.browser_quiet {
            if let Some(browser) = self.browser.as_mut() {
                browser.after(&self.nav, outcome);
            }
        }
        if self.pending.len() > MAX_PENDING {
            let all = std::mem::take(&mut self.pending);
            self.pending.extend(Change::merge(all));
        }
        self.report_events();
        if changed {
            self.changes += 1;
        }
        changed
    }

    fn report_events(&mut self) {
        let observer = iron_engine_ui::observe::global();
        let mut next = self.next_event;
        for event in self.nav.events().filter(|e| e.seq >= self.next_event) {
            next = event.seq + 1;
            if observer.is_enabled() {
                observer.instant(
                    "router",
                    event_name(event.kind),
                    0,
                    iron_engine_ui::observe::now_ms(),
                );
            }
            if event.kind == NavEventKind::Committed {
                if let (Some(telemetry), Some(to)) = (&self.telemetry, &event.to) {
                    telemetry.record_navigation(path_of(&to.to_url()));
                }
            }
        }
        self.next_event = next;
    }

    /// The hand-offs to run once the borrow ends.
    #[cfg(feature = "webview")]
    fn take_leaves(&mut self) -> Leaves {
        std::mem::take(&mut self.leaves)
    }
    #[cfg(not(feature = "webview"))]
    fn take_leaves(&mut self) -> Leaves {
        Leaves
    }
}

impl<R: Routable, Ctx: 'static> Router<R, Ctx> {
    /// Shares `nav` with the UI.
    pub fn new(nav: Navigator<R, Ctx>) -> Self {
        Self::in_family(nav, Rc::new(Family::default()))
    }

    /// Shares `nav` with the UI, as one more window of `family`.
    fn in_family(nav: Navigator<R, Ctx>, family: Rc<Family<R, Ctx>>) -> Self {
        let version = Signal::new_unscoped(0_u64);
        let next_event = nav.events().last().map_or(0, |e| e.seq + 1);
        let handle = nav.handle();
        let later = Rc::new(Later::new());
        let core = Rc::new(RefCell::new(Core {
            nav,
            pending: Vec::new(),
            rebuild_all: false,
            next_event,
            telemetry: None,
            wake: None,
            changes: 0,
            version,
            browser: None,
            browser_subscription: None,
            browser_quiet: false,
            #[cfg(feature = "webview")]
            pages: None,
            #[cfg(feature = "webview")]
            leaves: Vec::new(),
        }));
        family.join(&core, &later);
        Self {
            handle,
            core,
            version,
            family,
            later,
        }
    }

    /// Runs `command` now, or queues it while the navigator is busy.
    fn command(&self, command: NavCommand<R>) -> NavOutcome<R> {
        let back = goes_back(&command);
        let Ok(mut core) = self.core.try_borrow_mut() else {
            self.handle().send(command);
            return NavOutcome::Unchanged;
        };
        let outcome = core.nav.run_command(command);
        self.finish(core, &outcome, back);
        outcome
    }

    /// Settles `outcome` and, outside the borrow, tells the graph and the
    /// host and runs the hand-offs it left.
    fn finish(&self, mut core: RefMut<'_, Core<R, Ctx>>, outcome: &NavOutcome<R>, back: bool) {
        let changed = core.settle(outcome, back);
        let wake = core.wake.clone();
        let changes = core.changes;
        let leaves = core.take_leaves();
        drop(core);
        if changed {
            self.notify(changes, wake);
        }
        run_leaves(leaves);
    }

    /// Runs `f` on the navigator and settles its outcome. While the
    /// navigator is busy `f` comes back untouched, for the caller to queue.
    fn with_nav<F>(&self, back: bool, f: F) -> Result<NavOutcome<R>, F>
    where
        F: FnOnce(&mut Navigator<R, Ctx>) -> NavOutcome<R>,
    {
        let Ok(mut core) = self.core.try_borrow_mut() else {
            return Err(f);
        };
        let outcome = f(&mut core.nav);
        self.finish(core, &outcome, back);
        Ok(outcome)
    }

    fn downgrade(&self) -> WeakRouter<R, Ctx> {
        WeakRouter {
            core: Rc::downgrade(&self.core),
            version: self.version,
            handle: self.handle.clone(),
            family: Rc::clone(&self.family),
            later: Rc::clone(&self.later),
        }
    }

    /// Queues `job` for the next [`Router::drain`].
    fn defer(&self, job: impl FnOnce(&Router<R, Ctx>) + 'static) {
        self.later.push(Box::new(job));
    }

    /// After a change, outside the borrow: the graph hears it (effects may
    /// navigate again) and the host wakes for the view.
    fn notify(&self, changes: u64, wake: Option<Wake>) {
        self.version.set(changes);
        if let Some(wake) = wake {
            wake();
        }
    }

    // ----- navigation -------------------------------------------------------

    /// [`Navigator::apply`].
    pub fn apply(&self, action: NavAction<R>) -> NavOutcome<R> {
        self.command(NavCommand::Action(action))
    }
    /// [`Navigator::push`].
    pub fn push(&self, route: R) -> NavOutcome<R> {
        let action = if route.present() {
            NavAction::Present(route)
        } else {
            NavAction::Push(route)
        };
        self.apply(action)
    }
    /// [`Navigator::navigate`]: the route on its own tab.
    pub fn navigate(&self, route: R) -> NavOutcome<R> {
        let action = if route.present() {
            NavAction::Present(route)
        } else {
            NavAction::Navigate(route)
        };
        self.apply(action)
    }
    /// [`Navigator::update`]: the top entry's route, in place.
    pub fn update(&self, route: R) -> NavOutcome<R> {
        self.apply(NavAction::Update(route))
    }
    /// [`Navigator::replace`].
    pub fn replace(&self, route: R) -> NavOutcome<R> {
        self.apply(NavAction::Replace(route))
    }
    /// [`Navigator::pop`].
    pub fn pop(&self) -> NavOutcome<R> {
        self.apply(NavAction::Pop)
    }
    /// [`Navigator::pop_to_root`].
    pub fn pop_to_root(&self) -> NavOutcome<R> {
        self.apply(NavAction::PopToRoot)
    }
    /// [`Navigator::switch_tab`].
    pub fn switch_tab(&self, tab: R::Tab) -> NavOutcome<R> {
        self.apply(NavAction::SwitchTab(tab))
    }
    /// [`Navigator::present`].
    pub fn present(&self, route: R) -> NavOutcome<R> {
        self.apply(NavAction::Present(route))
    }
    /// [`Navigator::dismiss`].
    pub fn dismiss(&self) -> NavOutcome<R> {
        self.apply(NavAction::Dismiss)
    }
    /// [`Navigator::reset`].
    pub fn reset(&self, routes: Vec<R>) -> NavOutcome<R> {
        self.apply(NavAction::Reset(routes))
    }
    /// [`Navigator::back`]: the system back. An embedded page on
    /// top goes back in its own history first ([`NavOutcome::Unchanged`]).
    pub fn back(&self) -> NavOutcome<R> {
        #[cfg(feature = "webview")]
        if self.page_back() {
            return NavOutcome::Unchanged;
        }
        self.command(NavCommand::Back)
    }
    /// [`Navigator::history_back`], after the embedded page on top.
    pub fn history_back(&self) -> NavOutcome<R> {
        #[cfg(feature = "webview")]
        if self.page_back() {
            return NavOutcome::Unchanged;
        }
        self.command(NavCommand::HistoryBack)
    }
    /// [`Navigator::history_forward`], after the embedded page on top.
    pub fn history_forward(&self) -> NavOutcome<R> {
        #[cfg(feature = "webview")]
        if self.page_forward() {
            return NavOutcome::Unchanged;
        }
        self.command(NavCommand::HistoryForward)
    }
    /// [`Navigator::open_url`]: a link, read and built into its stack.
    ///
    /// The URL is read with the navigator's link aliases
    /// ([`Navigator::read_url`]); one that no route nor alias reads is an
    /// error. While the navigator is busy the link is queued unchecked.
    pub fn open_url(&self, url: &str) -> Result<NavOutcome<R>, RouteError> {
        if let Ok(core) = self.core.try_borrow() {
            core.nav.read_url(url)?;
        }
        Ok(self.command(NavCommand::OpenUrl(url.to_owned())))
    }
    /// [`Navigator::resolve`]. While the navigator is busy (the answer came
    /// from a guard or a listener) it is queued like a [`NavHandle`] command
    /// and answers `Ok(`[`NavOutcome::Unchanged`]`)`; a token that is no
    /// longer pending then goes unreported.
    pub fn resolve(
        &self,
        token: Token,
        decision: Decision<R>,
    ) -> Result<NavOutcome<R>, UnknownToken> {
        let Ok(mut core) = self.core.try_borrow_mut() else {
            self.handle().send(NavCommand::Resolve(token, decision));
            return Ok(NavOutcome::Unchanged);
        };
        let result = core.nav.resolve(token, decision);
        let outcome = match &result {
            Ok(outcome) => outcome.clone(),
            Err(_) => NavOutcome::Unchanged,
        };
        self.finish(core, &outcome, false);
        result
    }
    /// [`Navigator::update_ctx`]. With [`Router::with_windows`], the new
    /// context goes to the navigator of every other window too, whose
    /// guards run again (logging out in one window closes the protected
    /// screens of all of them). The outcome is this window's. While the
    /// navigator is busy the change is queued (answering
    /// [`NavOutcome::Unchanged`]) and made in the next [`Router::drain`]; a
    /// window that is busy takes the shared context there too.
    pub fn update_ctx(&self, change: impl FnOnce(&mut Ctx) + 'static) -> NavOutcome<R> {
        let Ok(mut core) = self.core.try_borrow_mut() else {
            self.defer(move |router| {
                router.update_ctx(change);
            });
            return NavOutcome::Unchanged;
        };
        let outcome = core.nav.update_ctx(change);
        self.finish(core, &outcome, false);
        self.family.share_ctx(&self.core);
        outcome
    }
    /// [`Navigator::clear_history`]. Queued while the navigator is busy.
    pub fn clear_history(&self) {
        match self.core.try_borrow_mut() {
            Ok(mut core) => core.nav.clear_history(),
            Err(_) => self.defer(|router| router.clear_history()),
        }
    }

    /// Runs the commands other threads queued. Returns how many changed the
    /// state. The view calls it in `layout`; an app that reads the route
    /// before its view lays out calls it first.
    pub fn drain(&self) -> usize {
        let later = self.run_later();
        let Ok(mut core) = self.core.try_borrow_mut() else {
            return later;
        };
        if core.nav.queued() == 0 {
            return later;
        }
        let outcomes = core.nav.drain();
        let mut changed = 0;
        for outcome in &outcomes {
            if core.settle(outcome, false) {
                changed += 1;
            }
        }
        let wake = core.wake.clone();
        let changes = core.changes;
        let leaves = core.take_leaves();
        drop(core);
        if changed > 0 {
            self.notify(changes, wake);
        }
        run_leaves(leaves);
        changed + later
    }

    /// Runs the orders a busy navigator left, once it is free.
    /// Returns how many changes they made.
    fn run_later(&self) -> usize {
        if self.later.is_empty() {
            return 0;
        }
        let before = match self.core.try_borrow_mut() {
            Ok(core) => core.changes,
            Err(_) => return 0,
        };
        for job in self.later.take() {
            job(self);
        }
        let after = self.core.try_borrow().map_or(before, |core| core.changes);
        usize::try_from(after.saturating_sub(before)).unwrap_or(usize::MAX)
    }

    // ----- back gesture -------------------------------------------------------

    pub(crate) fn begin_back(&self) -> Option<BackGesture<R>> {
        self.core.try_borrow_mut().ok()?.nav.begin_back()
    }
    pub(crate) fn commit(&self) -> NavOutcome<R> {
        self.with_nav(true, Navigator::commit).unwrap_or_else(|_| {
            self.defer(|router| {
                router.commit();
            });
            NavOutcome::Unchanged
        })
    }
    pub(crate) fn cancel(&self) {
        match self.core.try_borrow_mut() {
            Ok(mut core) => core.nav.cancel(),
            Err(_) => self.defer(|router| router.cancel()),
        }
    }

    // ----- reading -------------------------------------------------------------

    /// Reads the navigator. Tracked: an effect or `Watch` that calls it runs
    /// again after the next change. `None` while the navigator is busy.
    pub fn read<T>(&self, f: impl FnOnce(&Navigator<R, Ctx>) -> T) -> Option<T> {
        let _ = self.version.try_get();
        let core = self.core.try_borrow().ok()?;
        Some(f(&core.nav))
    }
    /// The route on top (tracked).
    pub fn current(&self) -> Option<R> {
        self.read(|nav| nav.current().cloned()).flatten()
    }
    /// The URL of the route on top (tracked).
    pub fn current_url(&self) -> Option<String> {
        self.read(|nav| nav.current().map(Routable::to_url))
            .flatten()
    }
    /// Whether the timeline can go back (tracked).
    pub fn can_history_back(&self) -> bool {
        self.read(|nav| nav.state().can_history_back())
            .unwrap_or(false)
    }
    /// Whether the timeline can go forward (tracked).
    pub fn can_history_forward(&self) -> bool {
        self.read(|nav| nav.state().can_history_forward())
            .unwrap_or(false)
    }
    /// How many changes the router made (tracked): the signal effects and
    /// watches follow.
    pub fn version(&self) -> u64 {
        self.version.try_get().unwrap_or(0)
    }
    /// A handle for other threads ([`Navigator::handle`]).
    pub fn handle(&self) -> NavHandle<R> {
        self.handle.clone()
    }
    /// Listens to every navigation event ([`Navigator::subscribe`]). The
    /// listener runs inside the navigator: it must not navigate directly
    /// (a call made there is queued). `None` while the navigator is busy.
    pub fn subscribe(&self, listener: impl FnMut(&NavEvent<R>) + 'static) -> Option<Subscription> {
        Some(self.core.try_borrow_mut().ok()?.nav.subscribe(listener))
    }
    /// Removes a listener.
    pub fn unsubscribe(&self, id: Subscription) -> bool {
        self.core
            .try_borrow_mut()
            .is_ok_and(|mut core| core.nav.unsubscribe(id))
    }

    // ----- integrations ------------------------------------------------------

    /// The host wake: told after every change and by every command another
    /// thread queues. The view sets it when the host gives it one.
    pub fn set_waker(&self, wake: Wake) {
        *self.later.wake.borrow_mut() = Some(Arc::clone(&wake));
        match self.core.try_borrow_mut() {
            Ok(mut core) => {
                let queued = Arc::clone(&wake);
                core.nav.set_waker(move || queued());
                core.wake = Some(wake);
            }
            Err(_) => self.defer(move |router| router.set_waker(wake)),
        }
    }

    /// Reports every screen shown to `telemetry` as the path of its URL
    /// (the query is screen state, not another page), starting with the
    /// current one. The recorder ignores the same page twice in a row.
    pub fn with_telemetry(self, telemetry: TelemetryRecorder) -> Self {
        self.set_telemetry(telemetry);
        self
    }

    /// [`Router::with_telemetry`] on a shared router.
    pub fn set_telemetry(&self, telemetry: TelemetryRecorder) {
        match self.core.try_borrow_mut() {
            Ok(mut core) => {
                if let Some(route) = core.nav.current() {
                    telemetry.record_navigation(path_of(&route.to_url()));
                }
                core.telemetry = Some(telemetry);
            }
            // Busy: it is set in the next drain.
            Err(_) => self.defer(move |router| router.set_telemetry(telemetry)),
        }
    }

    /// Keeps the navigation across runs with the engine's saved-state
    /// registry (`iron_engine_core::core::saved_state`): the text of
    /// [`Navigator::save`] is saved under `key` and `version`, and restored
    /// once when the host opens the store (the view then rebuilds). Keep the
    /// returned entry for as long as the state should be saved.
    pub fn save_state(&self, key: &str, version: u32) -> Result<SavedStateEntry, SavedStateError> {
        self.register_state(key, version, true)
    }

    /// Like [`Router::save_state`], without restoring: the launch
    /// named its own destination (a link, a page given on the command line
    /// or in the page address), which wins over the saved navigation. The
    /// navigation of this run is saved as usual, so the next launch without
    /// a destination opens where this one ended.
    pub fn save_state_only(
        &self,
        key: &str,
        version: u32,
    ) -> Result<SavedStateEntry, SavedStateError> {
        self.register_state(key, version, false)
    }

    fn register_state(
        &self,
        key: &str,
        version: u32,
        restore: bool,
    ) -> Result<SavedStateEntry, SavedStateError> {
        let saving = Rc::downgrade(&self.core);
        let restoring = self.downgrade();
        saved_state::register(
            key,
            version,
            move || {
                let core = saving.upgrade()?;
                let core = core.try_borrow().ok()?;
                Some(core.nav.save())
            },
            move |text| {
                if let (true, Some(text), Some(router)) = (restore, text, restoring.upgrade()) {
                    router.restore_text(text);
                }
            },
        )
    }

    /// Restores the navigation `text` kept; queued while the navigator is
    /// busy.
    fn restore_text(&self, text: &str) {
        let restored = self.with_nav(false, |nav| {
            nav.restore(text)
                .map_or(NavOutcome::Unchanged, |(outcome, _)| outcome)
        });
        if restored.is_err() {
            let text = text.to_owned();
            self.defer(move |router| router.restore_text(&text));
        }
    }

    /// [`Router::restore_text`] that says whether `text` was a navigation
    /// of these routes.
    #[cfg(feature = "mcp")]
    fn restore_checked(&self, text: &str) -> bool {
        let valid = std::cell::Cell::new(true);
        let restored = self.with_nav(false, |nav| match nav.restore(text) {
            Ok((outcome, _)) => outcome,
            Err(_) => {
                valid.set(false);
                NavOutcome::Unchanged
            }
        });
        if restored.is_err() {
            // Busy: it goes back in the next drain.
            let text = text.to_owned();
            self.defer(move |router| router.restore_text(&text));
        }
        valid.get()
    }

    /// What the MCP server needs: `pages` as given (`(id, title)`, ids
    /// being URLs the router opens), the current page as the current URL,
    /// navigation by [`Router::open_url`], and the whole navigation (the
    /// text of [`Navigator::save`]) as part of the state `lifecycle` keeps
    /// and restores. A link that does not parse, or that a guard or the
    /// state refuses, answers `false`.
    #[cfg(feature = "mcp")]
    pub fn mcp_hooks(&self, pages: Vec<(String, String)>) -> iron_engine_ui::mcp::AppHooks {
        // Weak: the hooks live in the MCP server, past the window.
        let reading = self.downgrade();
        let opening = self.downgrade();
        let saving = Rc::downgrade(&self.core);
        let restoring = self.downgrade();
        iron_engine_ui::mcp::AppHooks {
            pages,
            navigation_state: Some(iron_engine_ui::mcp::NavigationState {
                capture: Rc::new(move || {
                    let core = saving.upgrade()?;
                    let core = core.try_borrow().ok()?;
                    Some(core.nav.save())
                }),
                restore: Rc::new(move |text: &str| {
                    restoring
                        .upgrade()
                        .is_some_and(|router| router.restore_checked(text))
                }),
            }),
            current_page: Some(Rc::new(move || {
                reading
                    .upgrade()
                    .and_then(|router| router.current_url())
                    .unwrap_or_default()
            })),
            navigate: Some(Rc::new(move |url: &str| {
                opening.upgrade().is_some_and(|router| {
                    matches!(
                        router.open_url(url),
                        Ok(NavOutcome::Changed(_)
                            | NavOutcome::Unchanged
                            | NavOutcome::Pending(_)
                            | NavOutcome::Handoff(_))
                    )
                })
            })),
            // The rest stays as the app sets it; `..Default` keeps this
            // literal building when the MCP adds a hook.
            ..Default::default()
        }
    }

    // ----- browser history ------------------------------------------------

    /// Joins the session history of the page that runs the app (the
    /// History API on the web, from `iron-platform-detect`); off the web
    /// nothing changes. See [`Router::attach_browser_history`].
    pub fn with_browser_history(self, routing: BrowserRouting<R>) -> Self {
        self.attach_browser_history(
            iron_engine_ui::platform::platform_browser_history(),
            routing,
        );
        self
    }

    /// Joins `history` ([`BrowserSync::attach`]): the route in the address
    /// opens as a deep link (the view gets it like any change), the entry
    /// is rewritten with the route's address and mark, and from now on:
    /// every change is a new entry, the app's own back and forward move
    /// the browser, and the browser's Back and Forward (`popstate`) bring
    /// the marked entry back through the guards. `false` when the history
    /// is unsupported (desktop, mobile) or the navigator is busy.
    pub fn attach_browser_history(
        &self,
        history: Rc<dyn BrowserHistory>,
        routing: BrowserRouting<R>,
    ) -> bool {
        if !history.is_supported() {
            return false;
        }
        let Ok(mut core) = self.core.try_borrow_mut() else {
            return false;
        };
        core.browser_subscription = None;
        core.browser = None;
        let (sync, outcome) = BrowserSync::attach(Rc::clone(&history), routing, &mut core.nav);
        let mut changed = core.settle(&outcome, false);
        // The address matched no route: the view shows its page.
        if sync.not_found().is_some() {
            core.changes += 1;
            changed = true;
        }
        core.browser = Some(sync);
        let weak = Rc::downgrade(&self.core);
        let version = self.version;
        core.browser_subscription = history
            .subscribe(Box::new(move |pop: &HistoryPop| {
                if let Some(core) = weak.upgrade() {
                    browser_pop(&core, version, pop);
                }
            }))
            .ok();
        let wake = core.wake.clone();
        let changes = core.changes;
        let leaves = core.take_leaves();
        drop(core);
        if changed {
            self.notify(changes, wake);
        }
        run_leaves(leaves);
        // Back from a page the browser showed.
        #[cfg(feature = "webview")]
        come_back(&self.core, self.version);
        true
    }

    /// The page address no route reads, while the page shows it
    /// (tracked): the app stays where it is, the address is left as typed
    /// and [`RouterView`] shows a "page not found" (its own, or the app's
    /// [`RouterView::with_not_found`]). It ends when the app navigates, the
    /// browser reaches an entry of the app, or [`Router::dismiss_not_found`].
    pub fn not_found(&self) -> Option<String> {
        let _ = self.version.try_get();
        let core = self.core.try_borrow().ok()?;
        core.browser.as_ref()?.not_found().map(str::to_owned)
    }

    /// Ends [`Router::not_found`] without navigating (the page's "go to the
    /// start"): the address becomes the route the app is on. `false` when
    /// there was nothing to end; queued while the navigator is busy.
    pub fn dismiss_not_found(&self) -> bool {
        let Ok(mut core) = self.core.try_borrow_mut() else {
            self.defer(|router| {
                router.dismiss_not_found();
            });
            return false;
        };
        let Some(mut sync) = core.browser.take() else {
            return false;
        };
        let was = sync.not_found().is_some();
        sync.leave_not_found(&core.nav);
        core.browser = Some(sync);
        if !was {
            return false;
        }
        core.changes += 1;
        let changes = core.changes;
        let wake = core.wake.clone();
        drop(core);
        self.notify(changes, wake);
        true
    }

    /// The page title the browser history gets for `route`
    /// ([`BrowserRouting::with_title`]), when the router has one.
    pub(crate) fn title_of(&self, route: &R) -> Option<String> {
        self.core
            .try_borrow()
            .ok()?
            .browser
            .as_ref()?
            .title_of(route)
    }

    /// Whether the router writes to a browser history.
    pub fn has_browser_history(&self) -> bool {
        self.core
            .try_borrow()
            .is_ok_and(|core| core.browser.is_some())
    }

    /// The address of `route` for a link (`href`): in the page's format
    /// with a browser history ([`crate::web::WebUrls`]), its route URL
    /// otherwise.
    pub fn href(&self, route: &R) -> String {
        #[cfg(feature = "webview")]
        if let Some((_, url)) = self.web_page(route) {
            return url;
        }
        match self.core.try_borrow() {
            Ok(core) => match &core.browser {
                Some(browser) => browser.address_of(route),
                None => route.to_url(),
            },
            Err(_) => route.to_url(),
        }
    }

    /// Opens `route` in a new browser tab (Ctrl+click or middle click on a
    /// link). `false` without a browser history, or when the browser
    /// refused.
    pub fn open_in_new_tab(&self, route: &R) -> bool {
        #[cfg(feature = "webview")]
        if let Some((_, url)) = self.web_page(route) {
            return self.core.try_borrow().is_ok_and(|core| {
                core.browser
                    .as_ref()
                    .is_some_and(|browser| browser.history().open_in_new_tab(&url).is_ok())
            });
        }
        self.core.try_borrow().is_ok_and(|core| {
            core.browser
                .as_ref()
                .is_some_and(|browser| browser.open_in_new_tab(route))
        })
    }

    // ----- for the view ------------------------------------------------------------

    /// Starts loading the data of `route` ahead of its screen, for a view
    /// with [`RouterView::with_async_screen`]: called when the user points
    /// at what leads there (a hover, a focus, a list row coming into view).
    /// The navigation that follows finds the data ready, or waits for this
    /// same load. A route that is not an async screen, or a view without
    /// one, ignores it; the view keeps the latest few loads.
    pub fn prefetch(&self, route: &R) {
        {
            let mut asked = self.later.prefetch.borrow_mut();
            if asked.iter().any(|r| r == route) {
                return;
            }
            asked.push(route.clone());
        }
        let wake = self.later.wake.borrow().clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    /// The routes [`prefetch`](Self::prefetch) asked for since the last call.
    pub(crate) fn take_prefetch(&self) -> Vec<R> {
        std::mem::take(&mut *self.later.prefetch.borrow_mut())
    }

    /// The changes since the last call, and whether the view must rebuild
    /// everything from the state.
    pub(crate) fn take_changes(&self) -> (Vec<Change<R>>, bool) {
        match self.core.try_borrow_mut() {
            Ok(mut core) => {
                let rebuild = std::mem::take(&mut core.rebuild_all);
                (std::mem::take(&mut core.pending), rebuild)
            }
            Err(_) => (Vec::new(), false),
        }
    }

    /// Whether a view has something to apply (changes or queued commands).
    /// An app that runs [`drain`](Self::drain) in its own layout is not clean
    /// while this is `true`.
    pub fn has_work(&self) -> bool {
        !self.later.is_empty()
            || self.core.try_borrow().is_ok_and(|core| {
                core.rebuild_all || !core.pending.is_empty() || core.nav.queued() > 0
            })
    }
}

/// `popstate`, on the UI thread: the sync walks the navigator to the entry,
/// and the view gets the changes without writing them to the history again.
fn browser_pop<R: Routable, Ctx: 'static>(
    core: &Rc<RefCell<Core<R, Ctx>>>,
    version: Signal<u64>,
    pop: &HistoryPop,
) {
    let Ok(mut core) = core.try_borrow_mut() else {
        return;
    };
    let Some(mut sync) = core.browser.take() else {
        return;
    };
    let forward = core.nav.state().timeline_forward().count();
    let missed = sync.not_found().is_some();
    let outcomes = sync.pop(&mut core.nav, pop);
    // The page entered or left "not found".
    let mut changed = missed != sync.not_found().is_some();
    if changed {
        core.changes += 1;
    }
    core.browser = Some(sync);
    // The timeline grew forward: the browser went back.
    let back = core.nav.state().timeline_forward().count() > forward;
    core.browser_quiet = true;
    for outcome in &outcomes {
        changed |= core.settle(outcome, back);
    }
    core.browser_quiet = false;
    let wake = core.wake.clone();
    let changes = core.changes;
    let leaves = core.take_leaves();
    drop(core);
    if changed {
        version.set(changes);
        if let Some(wake) = wake {
            wake();
        }
    }
    run_leaves(leaves);
}

/// Restores the navigation the browser left with, when this run
/// opened where it left (see `Core::come_back`).
#[cfg(feature = "webview")]
fn come_back<R: Routable, Ctx: 'static>(core: &Rc<RefCell<Core<R, Ctx>>>, version: Signal<u64>) {
    let Ok(mut core) = core.try_borrow_mut() else {
        return;
    };
    let Some(outcome) = core.come_back() else {
        return;
    };
    let changed = core.settle(&outcome, false);
    let wake = core.wake.clone();
    let changes = core.changes;
    drop(core);
    if changed {
        version.set(changes);
        if let Some(wake) = wake {
            wake();
        }
    }
}
