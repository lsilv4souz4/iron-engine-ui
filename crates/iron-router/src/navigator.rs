//! The navigator: the state plus guards, diffs, the two-step back
//! gesture, typed results, deep links, a thread-safe command queue and
//! events. Pure logic: no UI, no clock, no thread of its own.

use std::any::Any;
use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::error::RouteError;
use crate::link::LinkAliases;
use crate::route::Routable;
use crate::state::{ActionError, Entry, EntryId, NavAction, NavState, RestoreError};
use crate::url::RouteUrl;

/// Why the navigation state changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavCause {
    /// A route was pushed on the active stack.
    Push,
    /// The top of the active stack was removed (also `PopToRoot`).
    Pop,
    /// The top of the active stack was replaced.
    Replace,
    /// Another tab became active.
    SwitchTab,
    /// A route opened in the modal layer.
    Present,
    /// The top modal closed.
    Dismiss,
    /// Stacks were replaced (`Reset`, deep links, guard redirects on a
    /// context change).
    Reset,
    /// A saved state was restored.
    Restore,
    /// The timeline moved back or forward (browser-style history).
    Traverse,
    /// The route of an entry changed in place ([`NavAction::Update`]): the
    /// entry and its screen stay.
    Update,
}

/// What a guard answers.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision<R> {
    /// The transition goes on.
    Allow,
    /// Go to this route instead.
    Redirect(R),
    /// The transition does not happen.
    Block,
    /// The answer comes later, through [`Navigator::resolve`] with this
    /// token (from [`Transition::pending`]).
    Pending(Token),
}

/// Identifies a transition waiting for a guard's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Token(u64);

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "token {}", self.0)
    }
}

/// What a guard sees.
#[derive(Debug)]
pub struct Transition<'a, R> {
    /// The route on top before the transition.
    pub from: Option<&'a R>,
    /// The route on top after it.
    pub to: Option<&'a R>,
    /// Why the state would change.
    pub cause: NavCause,
    /// True when the guard runs again because the context changed
    /// ([`Navigator::update_ctx`]); then `from` and `to` are the current top.
    pub recheck: bool,
    token: Token,
}

impl<R> Transition<'_, R> {
    /// The answer "later": [`Decision::Pending`] with this transition's token.
    pub fn pending(&self) -> Decision<R> {
        Decision::Pending(self.token)
    }
    /// The token [`Transition::pending`] uses.
    pub fn token(&self) -> Token {
        self.token
    }
}

/// What a transition did to the screens. The UI mounts `created`, unmounts
/// `removed`, and shows or hides the rest.
#[derive(Debug, Clone, PartialEq)]
pub struct NavDiff<R> {
    /// Why it changed.
    pub cause: NavCause,
    /// New entries.
    pub created: Vec<Entry<R>>,
    /// Entries that no longer exist.
    pub removed: Vec<Entry<R>>,
    /// Entries that became visible.
    pub shown: Vec<Entry<R>>,
    /// Entries still alive that are no longer visible.
    pub hidden: Vec<Entry<R>>,
    /// Entries that kept their id but now hold another route (an
    /// [`NavAction::Update`], or the timeline bringing an older route of
    /// the same entry back), with the new route.
    pub updated: Vec<Entry<R>>,
}

/// The result of a navigation request.
#[derive(Debug, Clone, PartialEq)]
pub enum NavOutcome<R> {
    /// The state changed.
    Changed(NavDiff<R>),
    /// Nothing to do (switching to the active tab, a stale gesture).
    Unchanged,
    /// The state cannot do it (`Dismiss` without a modal, empty reset).
    Refused(ActionError),
    /// A guard will answer later: [`Navigator::resolve`] with this token.
    Pending(Token),
    /// A guard said no.
    Blocked {
        /// The guard that decided.
        guard: &'static str,
    },
    /// Guards kept redirecting past the limit
    /// ([`NavigatorBuilder::redirect_limit`]): a loop between guards, not a
    /// refusal. The state did not change.
    RedirectLoop {
        /// The guard whose redirect went past the limit.
        guard: &'static str,
    },
    /// The whole state was replaced (restore): rebuild every screen.
    Rebuild(NavDiff<R>),
    /// The guards allowed the route, and the navigator hands it off
    /// instead of entering it ([`NavigatorBuilder::hand_off`]): a web page
    /// that opens outside the app (the browser, a new tab, the system
    /// browser). The stacks did not change.
    Handoff(R),
    /// Back at the root with nothing to close: the app may exit.
    ExitApp,
}

/// What happened, for logs, telemetry and tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavEventKind {
    /// A transition was applied.
    Committed,
    /// A guard blocked it.
    Blocked,
    /// A guard redirected it.
    Redirected,
    /// A guard will answer later.
    Pending,
    /// Redirects went past the limit.
    RedirectLimit,
    /// The state refused the action.
    Refused,
    /// Back at the root.
    ExitApp,
}

/// One navigation event.
#[derive(Debug, Clone, PartialEq)]
pub struct NavEvent<R> {
    /// Increasing number, never reused by a navigator.
    pub seq: u64,
    /// What happened.
    pub kind: NavEventKind,
    /// The route on top before.
    pub from: Option<R>,
    /// The route on top after (for `Committed`), or the target.
    pub to: Option<R>,
    /// The cause of the transition.
    pub cause: NavCause,
    /// The guard that decided, if a guard did.
    pub guard: Option<&'static str>,
}

/// Id of a listener from [`Navigator::subscribe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Subscription(u64);

/// The preview of a back gesture: what leaves and what appears.
#[derive(Debug, Clone, PartialEq)]
pub struct BackGesture<R> {
    /// The entry that would close.
    pub from: Entry<R>,
    /// The entry that would show.
    pub to: Option<Entry<R>>,
    /// True when a guard would not allow the back right now: the commit
    /// may block or wait, so the UI should not animate a full close.
    pub guarded: bool,
}

/// [`Navigator::resolve`] with a token that is not pending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownToken(pub Token);

impl fmt::Display for UnknownToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} is not pending", self.0)
    }
}

impl std::error::Error for UnknownToken {}

type GuardFn<R, Ctx> = Box<dyn Fn(&Transition<'_, R>, &Ctx) -> Decision<R>>;
type ResultFn = Box<dyn FnOnce(Option<Box<dyn Any>>)>;
type Listener<R> = Box<dyn FnMut(&NavEvent<R>)>;
type Waker = Arc<dyn Fn() + Send + Sync>;
type StackFor<R> = Box<dyn Fn(&R) -> Vec<R>>;
type TabRoot<R> = Box<dyn Fn(<R as Routable>::Tab) -> Option<R>>;
/// The link aliases, behind a closure: an app without aliases links none of
/// their code (the wasm budget).
type Rewrite = Box<dyn Fn(&RouteUrl) -> Option<RouteUrl>>;
/// Which routes are handed off instead of entered.
type HandOff<R> = Box<dyn Fn(&R) -> bool>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuardKind {
    Enter,
    Leave,
}

struct Guard<R, Ctx> {
    name: &'static str,
    kind: GuardKind,
    check: GuardFn<R, Ctx>,
}

/// A request in flight: the action, or a recheck of the current top.
enum Request<R: Routable> {
    Action(NavAction<R>),
    Recheck,
    /// A timeline step (`true` = back).
    Traverse(bool),
    /// Closing the top entry with a value for its opener.
    PopWith(Box<dyn Any>),
}

struct PendingNav<R: Routable> {
    token: Token,
    request: Request<R>,
    /// Guards already passed, in evaluation order.
    next_guard: usize,
    redirects: usize,
    result: Option<ResultFn>,
}

/// A command sent through a [`NavHandle`].
#[derive(Debug, Clone, PartialEq)]
pub enum NavCommand<R: Routable> {
    /// [`Navigator::apply`].
    Action(NavAction<R>),
    /// [`Navigator::back`].
    Back,
    /// [`Navigator::open_url`].
    OpenUrl(String),
    /// [`Navigator::resolve`].
    Resolve(Token, Decision<R>),
    /// [`Navigator::history_back`].
    HistoryBack,
    /// [`Navigator::history_forward`].
    HistoryForward,
}

/// Most commands a [`NavHandle`] queues before refusing more.
pub const MAX_QUEUED_COMMANDS: usize = 1024;

struct Queue<R: Routable> {
    commands: Mutex<VecDeque<NavCommand<R>>>,
    waker: Mutex<Option<Waker>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Sends navigation requests from any thread. The UI thread runs them with
/// [`Navigator::drain`]; the optional waker (see
/// [`NavigatorBuilder::waker`]) tells it there is work, so nothing polls.
pub struct NavHandle<R: Routable> {
    queue: Arc<Queue<R>>,
}

impl<R: Routable> Clone for NavHandle<R> {
    fn clone(&self) -> Self {
        Self {
            queue: Arc::clone(&self.queue),
        }
    }
}

impl<R: Routable> fmt::Debug for NavHandle<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NavHandle")
            .field("queued", &lock(&self.queue.commands).len())
            .finish()
    }
}

impl<R: Routable> NavHandle<R> {
    /// Queues a command. `false` when [`MAX_QUEUED_COMMANDS`] are waiting.
    pub fn send(&self, command: NavCommand<R>) -> bool {
        {
            let mut commands = lock(&self.queue.commands);
            if commands.len() >= MAX_QUEUED_COMMANDS {
                return false;
            }
            commands.push_back(command);
        }
        let waker = lock(&self.queue.waker).clone();
        if let Some(waker) = waker {
            waker();
        }
        true
    }
    /// Queues a push.
    pub fn push(&self, route: R) -> bool {
        self.send(NavCommand::Action(NavAction::Push(route)))
    }
    /// Queues a system back.
    pub fn back(&self) -> bool {
        self.send(NavCommand::Back)
    }
    /// Queues a deep link.
    pub fn open_url(&self, url: impl Into<String>) -> bool {
        self.send(NavCommand::OpenUrl(url.into()))
    }
    /// Queues the answer of a pending guard.
    pub fn resolve(&self, token: Token, decision: Decision<R>) -> bool {
        self.send(NavCommand::Resolve(token, decision))
    }
    /// Queues a step back in the timeline.
    pub fn history_back(&self) -> bool {
        self.send(NavCommand::HistoryBack)
    }
    /// Queues a step forward in the timeline.
    pub fn history_forward(&self) -> bool {
        self.send(NavCommand::HistoryForward)
    }
}

/// Default number of events kept by a navigator.
pub const DEFAULT_EVENT_CAPACITY: usize = 64;
/// Default limit of chained redirects.
pub const DEFAULT_REDIRECT_LIMIT: usize = 8;
/// Longest `nest` chain the default [`Navigator::stack_for`] follows.
pub const MAX_NEST_DEPTH: usize = 32;

/// Builds a [`Navigator`].
pub struct NavigatorBuilder<R: Routable, Ctx> {
    root: R,
    ctx: Ctx,
    guards: Vec<Guard<R, Ctx>>,
    stack_for: Option<StackFor<R>>,
    tab_root: Option<TabRoot<R>>,
    links: Option<Rewrite>,
    hand_off: Option<HandOff<R>>,
    redirect_limit: usize,
    event_capacity: usize,
    timeline_limit: Option<usize>,
    stack_limit: Option<usize>,
    waker: Option<Waker>,
}

impl<R: Routable, Ctx> fmt::Debug for NavigatorBuilder<R, Ctx> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NavigatorBuilder")
            .field("root", &self.root)
            .field("guards", &self.guards.len())
            .finish_non_exhaustive()
    }
}

impl<R: Routable, Ctx> NavigatorBuilder<R, Ctx> {
    /// Adds a guard that runs when a route is entered (push, replace,
    /// present, tab switch, reset, deep link). Named after its type.
    pub fn guard<F>(self, check: F) -> Self
    where
        F: Fn(&Transition<'_, R>, &Ctx) -> Decision<R> + 'static,
    {
        self.guard_named(std::any::type_name::<F>(), check)
    }

    /// [`NavigatorBuilder::guard`] with a name for events.
    pub fn guard_named<F>(mut self, name: &'static str, check: F) -> Self
    where
        F: Fn(&Transition<'_, R>, &Ctx) -> Decision<R> + 'static,
    {
        self.guards.push(Guard {
            name,
            kind: GuardKind::Enter,
            check: Box::new(check),
        });
        self
    }

    /// Adds a guard that runs when the top route is removed (pop, replace,
    /// dismiss, reset). Named after its type.
    pub fn leave_guard<F>(self, check: F) -> Self
    where
        F: Fn(&Transition<'_, R>, &Ctx) -> Decision<R> + 'static,
    {
        self.leave_guard_named(std::any::type_name::<F>(), check)
    }

    /// [`NavigatorBuilder::leave_guard`] with a name for events.
    pub fn leave_guard_named<F>(mut self, name: &'static str, check: F) -> Self
    where
        F: Fn(&Transition<'_, R>, &Ctx) -> Decision<R> + 'static,
    {
        self.guards.push(Guard {
            name,
            kind: GuardKind::Leave,
            check: Box::new(check),
        });
        self
    }

    /// Replaces how a deep link builds its stack (default: follow
    /// [`Routable::nest`]).
    pub fn stack_for(mut self, build: impl Fn(&R) -> Vec<R> + 'static) -> Self {
        self.stack_for = Some(Box::new(build));
        self
    }

    /// The first route of a tab that has no stack yet, before
    /// [`Routable::tab_root`]: for tabs whose first screen needs a
    /// parameter the route cannot build alone. `None` falls back to the
    /// route's own answer.
    pub fn tab_root(mut self, root: impl Fn(R::Tab) -> Option<R> + 'static) -> Self {
        self.tab_root = Some(Box::new(root));
        self
    }

    /// Other shapes of link for the routes (old links, short ones):
    /// [`Navigator::open_url`] and [`Navigator::read_url`] rewrite a URL no
    /// route reads with these aliases.
    pub fn link_aliases(mut self, aliases: LinkAliases) -> Self {
        self.links = Some(Box::new(move |url: &RouteUrl| aliases.rewrite(url)));
        self
    }

    /// Routes `hand_off` answers `true` for are not entered: once
    /// the guards allow them, the navigator answers [`NavOutcome::Handoff`]
    /// and the stacks stay as they were. For web pages that open outside the
    /// app; the UI binding sets it from its web page policy.
    pub fn hand_off(mut self, hand_off: impl Fn(&R) -> bool + 'static) -> Self {
        self.hand_off = Some(Box::new(hand_off));
        self
    }

    /// Limit of chained redirects (default [`DEFAULT_REDIRECT_LIMIT`]).
    pub fn redirect_limit(mut self, limit: usize) -> Self {
        self.redirect_limit = limit;
        self
    }

    /// Events kept (default [`DEFAULT_EVENT_CAPACITY`]).
    pub fn event_capacity(mut self, capacity: usize) -> Self {
        self.event_capacity = capacity;
        self
    }

    /// Past states kept by the timeline.
    pub fn timeline_limit(mut self, limit: usize) -> Self {
        self.timeline_limit = Some(limit);
        self
    }

    /// Most entries one stack keeps (default [`DEFAULT_STACK_LIMIT`](crate::DEFAULT_STACK_LIMIT)); a
    /// deeper stack loses the screens just above its root, oldest first.
    pub fn stack_limit(mut self, limit: usize) -> Self {
        self.stack_limit = Some(limit);
        self
    }

    /// Called (on the sending thread) each time a [`NavHandle`] queues a
    /// command, so the UI thread can wake up and [`Navigator::drain`].
    pub fn waker(mut self, wake: impl Fn() + Send + Sync + 'static) -> Self {
        self.waker = Some(Arc::new(wake));
        self
    }

    /// The navigator. The root route is not checked by the guards.
    pub fn build(self) -> Navigator<R, Ctx> {
        let mut state = NavState::new(self.root);
        if let Some(limit) = self.timeline_limit {
            state.set_timeline_limit(limit);
        }
        if let Some(limit) = self.stack_limit {
            state.set_stack_limit(limit);
        }
        Navigator {
            state,
            ctx: self.ctx,
            guards: self.guards,
            stack_for: self.stack_for,
            tab_root: self.tab_root,
            links: self.links,
            hand_off: self.hand_off,
            redirect_limit: self.redirect_limit,
            pending: None,
            next_token: 0,
            gesture: None,
            version: 0,
            results: Vec::new(),
            events: VecDeque::new(),
            event_capacity: self.event_capacity,
            event_seq: 0,
            listeners: Vec::new(),
            next_listener: 0,
            queue: Arc::new(Queue {
                commands: Mutex::new(VecDeque::new()),
                waker: Mutex::new(self.waker),
            }),
        }
    }
}

/// The navigator of one window: state, guards and context.
pub struct Navigator<R: Routable, Ctx> {
    state: NavState<R>,
    ctx: Ctx,
    guards: Vec<Guard<R, Ctx>>,
    stack_for: Option<StackFor<R>>,
    tab_root: Option<TabRoot<R>>,
    links: Option<Rewrite>,
    hand_off: Option<HandOff<R>>,
    redirect_limit: usize,
    pending: Option<PendingNav<R>>,
    next_token: u64,
    gesture: Option<u64>,
    version: u64,
    results: Vec<(EntryId, ResultFn)>,
    events: VecDeque<NavEvent<R>>,
    event_capacity: usize,
    event_seq: u64,
    listeners: Vec<(Subscription, Listener<R>)>,
    next_listener: u64,
    queue: Arc<Queue<R>>,
}

impl<R: Routable, Ctx> fmt::Debug for Navigator<R, Ctx> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Navigator")
            .field("state", &self.state)
            .field("guards", &self.guards.len())
            .field("pending", &self.pending.as_ref().map(|p| p.token))
            .finish_non_exhaustive()
    }
}

/// What a guard run decided.
enum Verdict<R> {
    Allow,
    Redirect(R, &'static str),
    Block(&'static str),
    Pending(Token, usize, &'static str),
}

/// What a request would do, for the guards.
struct Plan<R> {
    from: Option<R>,
    to: Option<R>,
    cause: NavCause,
    leaving: bool,
    entering: bool,
}

impl<R: Routable, Ctx> Navigator<R, Ctx> {
    /// Starts a builder with the root route and the app context.
    pub fn builder(root: R, ctx: Ctx) -> NavigatorBuilder<R, Ctx> {
        NavigatorBuilder {
            root,
            ctx,
            guards: Vec::new(),
            stack_for: None,
            tab_root: None,
            links: None,
            hand_off: None,
            redirect_limit: DEFAULT_REDIRECT_LIMIT,
            event_capacity: DEFAULT_EVENT_CAPACITY,
            timeline_limit: None,
            stack_limit: None,
            waker: None,
        }
    }

    /// The navigation state.
    pub fn state(&self) -> &NavState<R> {
        &self.state
    }

    /// The route on top of everything.
    pub fn current(&self) -> Option<&R> {
        self.state.top().map(Entry::route)
    }

    /// The app context the guards read.
    pub fn ctx(&self) -> &Ctx {
        &self.ctx
    }

    /// The token of the transition waiting for a guard, if any.
    pub fn pending(&self) -> Option<Token> {
        self.pending.as_ref().map(|p| p.token)
    }

    // ----- requests ---------------------------------------------------------

    /// Applies an action through the guards.
    pub fn apply(&mut self, action: NavAction<R>) -> NavOutcome<R> {
        self.request(Request::Action(action), None)
    }

    /// Pushes a route (a route with [`Routable::present`] opens as a modal).
    pub fn push(&mut self, route: R) -> NavOutcome<R> {
        let action = if route.present() {
            NavAction::Present(route)
        } else {
            NavAction::Push(route)
        };
        self.apply(action)
    }

    /// Pops the active stack.
    pub fn pop(&mut self) -> NavOutcome<R> {
        self.apply(NavAction::Pop)
    }

    /// Pops the active stack to its root.
    pub fn pop_to_root(&mut self) -> NavOutcome<R> {
        self.apply(NavAction::PopToRoot)
    }

    /// Replaces the top of the active stack.
    pub fn replace(&mut self, route: R) -> NavOutcome<R> {
        self.apply(NavAction::Replace(route))
    }

    /// Switches to a tab.
    pub fn switch_tab(&mut self, tab: R::Tab) -> NavOutcome<R> {
        self.apply(NavAction::SwitchTab(tab))
    }

    /// Opens a route in the modal layer.
    pub fn present(&mut self, route: R) -> NavOutcome<R> {
        self.apply(NavAction::Present(route))
    }

    /// Closes the top modal.
    pub fn dismiss(&mut self) -> NavOutcome<R> {
        self.apply(NavAction::Dismiss)
    }

    /// Replaces every stack with one stack of `routes`.
    pub fn reset(&mut self, routes: Vec<R>) -> NavOutcome<R> {
        self.apply(NavAction::Reset(routes))
    }

    /// Changes the route of the top entry in place ([`NavAction::Update`]):
    /// same entry, same screen; the enter guards see the new route.
    pub fn update(&mut self, route: R) -> NavOutcome<R> {
        self.apply(NavAction::Update(route))
    }

    /// Shows `route` where it belongs ([`NavAction::Navigate`]): a modal
    /// route is presented; a route of another tab switches to that tab and
    /// is pushed on its stack (cause [`NavCause::SwitchTab`]); a route of
    /// the active tab is pushed (cause [`NavCause::Push`]); a route already
    /// on top changes nothing.
    pub fn navigate(&mut self, route: R) -> NavOutcome<R> {
        if route.present() {
            self.apply(NavAction::Present(route))
        } else {
            self.apply(NavAction::Navigate(route))
        }
    }

    /// Forgets the timeline ([`NavState::clear_history`]): an app opened on
    /// a deep link starts its back and forward there.
    pub fn clear_history(&mut self) {
        self.state.clear_history();
    }

    /// Sets the waker (see [`NavigatorBuilder::waker`]) after the build: a
    /// UI binding learns the host's wake only once it is mounted.
    pub fn set_waker(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        *lock(&self.queue.waker) = Some(Arc::new(wake));
    }

    /// [`NavigatorBuilder::hand_off`] on a built navigator (replaces it).
    pub fn set_hand_off(&mut self, hand_off: impl Fn(&R) -> bool + 'static) {
        self.hand_off = Some(Box::new(hand_off));
    }

    /// The first route of `tab`: the builder's `tab_root`, else
    /// [`Routable::tab_root`].
    pub fn tab_root_of(&self, tab: R::Tab) -> Option<R> {
        self.tab_root
            .as_ref()
            .and_then(|root| root(tab))
            .or_else(|| R::tab_root(tab))
    }

    /// A tab switch to a tab without a stack, whose root comes from the
    /// builder, becomes a `Navigate` to that root (same state change).
    fn with_tab_root(&self, action: NavAction<R>) -> NavAction<R> {
        if let NavAction::SwitchTab(tab) = &action {
            let has_stack = self.state.stacks().iter().any(|s| s.tab() == Some(*tab));
            if !has_stack {
                if let Some(root) = self.tab_root.as_ref().and_then(|root| root(*tab)) {
                    return NavAction::Navigate(root);
                }
            }
        }
        action
    }

    /// The system back: closes the top modal, else pops the active stack;
    /// at the root it answers [`NavOutcome::ExitApp`].
    pub fn back(&mut self) -> NavOutcome<R> {
        if !self.state.modals().is_empty() {
            self.dismiss()
        } else if self.state.at_root() {
            let top = self.current().cloned();
            self.emit(NavEventKind::ExitApp, top, None, NavCause::Pop, None);
            NavOutcome::ExitApp
        } else {
            self.pop()
        }
    }

    /// Pushes `route` and calls `on_result` once when its entry closes:
    /// with `Some(value)` from [`Navigator::pop_with`], or `None` when it
    /// closes any other way (or the push does not happen).
    pub fn push_for<T: 'static>(
        &mut self,
        route: R,
        on_result: impl FnOnce(Option<T>) + 'static,
    ) -> NavOutcome<R> {
        let action = if route.present() {
            NavAction::Present(route)
        } else {
            NavAction::Push(route)
        };
        let result: ResultFn = Box::new(move |value: Option<Box<dyn Any>>| {
            on_result(value.and_then(|v| v.downcast::<T>().ok()).map(|v| *v));
        });
        self.request(Request::Action(action), Some(result))
    }

    /// Closes the top entry (modal first) and gives `value` to the
    /// [`Navigator::push_for`] that opened it. Leave guards run first (a
    /// screen with unsaved changes can hold the exit); the value is
    /// delivered only when the entry really closes, and dropped when a
    /// guard blocks. A value of another type than the opener expects
    /// arrives as `None`.
    pub fn pop_with<T: 'static>(&mut self, value: T) -> NavOutcome<R> {
        if self.state.top().is_none() || self.state.at_root() {
            return NavOutcome::Refused(ActionError::AtRoot);
        }
        self.request(Request::PopWith(Box::new(value)), None)
    }

    fn close_with(&mut self, value: Box<dyn Any>) -> NavOutcome<R> {
        let (action, cause) = if self.state.modals().is_empty() {
            (NavAction::Pop, NavCause::Pop)
        } else {
            (NavAction::Dismiss, NavCause::Dismiss)
        };
        let Some(top) = self.state.top().map(Entry::id) else {
            return NavOutcome::Refused(ActionError::AtRoot);
        };
        if self.state.at_root() {
            return NavOutcome::Refused(ActionError::AtRoot);
        }
        if let Some(deliver) = self.take_result(top) {
            deliver(Some(value));
        }
        self.commit_action(action, cause, None)
    }

    /// Reads a URL, builds its stack with [`Navigator::stack_for`] and
    /// navigates there through the guards: a modal route is presented,
    /// a route with a tab resets that tab's stack, any other route resets
    /// the active stack.
    pub fn open_url(&mut self, url: &str) -> Result<NavOutcome<R>, RouteError> {
        let route = self.read_url(url)?;
        // The link that is already shown changes nothing (the stack
        // case is settled by the state: `ResetTab` of the same stack).
        if route.present() && self.state.modals().last().map(Entry::route) == Some(&route) {
            return Ok(NavOutcome::Unchanged);
        }
        let action = if route.present() {
            NavAction::Present(route)
        } else {
            NavAction::ResetTab(self.stack_for(&route))
        };
        Ok(self.apply(action))
    }

    /// The route of a URL: read by the routes, or, when none reads it,
    /// rewritten by the builder's [`link aliases`](NavigatorBuilder::link_aliases)
    /// first. No guard runs.
    pub fn read_url(&self, url: &str) -> Result<R, RouteError> {
        let parsed = RouteUrl::parse(url)?;
        match R::from_url(&parsed) {
            Ok(route) => Ok(route),
            Err(error) => match self.links.as_ref().and_then(|rewrite| rewrite(&parsed)) {
                Some(rewritten) => R::from_url(&rewritten),
                None => Err(error),
            },
        }
    }

    /// The stack a deep link to `route` opens: the builder's `stack_for`,
    /// or by default the [`Routable::nest`] chain, outermost first, ending
    /// with `route`.
    pub fn stack_for(&self, route: &R) -> Vec<R> {
        if let Some(build) = &self.stack_for {
            let stack = build(route);
            if !stack.is_empty() {
                return stack;
            }
        }
        let mut stack = vec![route.clone()];
        let mut current = route.clone();
        while let Some(parent) = current.nest() {
            if stack.len() > MAX_NEST_DEPTH || stack.contains(&parent) {
                break;
            }
            stack.push(parent.clone());
            current = parent;
        }
        stack.reverse();
        stack
    }

    /// Moves back in the timeline. When the entry on top changes, the
    /// leave guards of the current top and the enter guards of the next
    /// one run, as for any other navigation.
    pub fn history_back(&mut self) -> NavOutcome<R> {
        self.request(Request::Traverse(true), None)
    }

    /// Moves forward in the timeline, through the guards like
    /// [`Navigator::history_back`].
    pub fn history_forward(&mut self) -> NavOutcome<R> {
        self.request(Request::Traverse(false), None)
    }

    fn traverse(&mut self, back: bool) -> NavOutcome<R> {
        let before = self.snapshot();
        let moved = if back {
            self.state.history_back()
        } else {
            self.state.history_forward()
        };
        if !moved {
            return NavOutcome::Unchanged;
        }
        NavOutcome::Changed(self.finish(before, NavCause::Traverse, None))
    }

    /// Answers a [`Decision::Pending`]: `Allow` runs the remaining guards,
    /// `Redirect` and `Block` act as if the guard had answered them.
    pub fn resolve(
        &mut self,
        token: Token,
        decision: Decision<R>,
    ) -> Result<NavOutcome<R>, UnknownToken> {
        let Some(pending) = self.pending.take_if(|p| p.token == token) else {
            return Err(UnknownToken(token));
        };
        let PendingNav {
            request,
            next_guard,
            redirects,
            result,
            ..
        } = pending;
        let name = self.guard_name_at(&request, next_guard);
        let verdict = match decision {
            Decision::Allow => {
                return Ok(self.run(request, next_guard + 1, redirects, result, Some(token)));
            }
            Decision::Redirect(route) => Verdict::Redirect(route, name),
            Decision::Block => Verdict::Block(name),
            Decision::Pending(_) => Verdict::Pending(token, next_guard, name),
        };
        Ok(self.conclude(request, verdict, redirects, result))
    }

    /// Changes the context and checks the guards of the top route again
    /// (a logout sends a protected screen to the login). A redirect resets
    /// the stacks to the redirect route; a block pops the top entry.
    pub fn update_ctx(&mut self, change: impl FnOnce(&mut Ctx)) -> NavOutcome<R> {
        change(&mut self.ctx);
        self.request(Request::Recheck, None)
    }

    /// Replaces the whole state with a saved one (see [`NavState::save`]).
    pub fn restore(&mut self, text: &str) -> Result<(NavOutcome<R>, usize), RestoreError> {
        let restored = NavState::restore(text)?;
        let before = self.snapshot();
        // The builder's timeline limit survives the restore.
        let limit = self.state.timeline_limit();
        let stack_limit = self.state.stack_limit();
        self.state = restored.state;
        self.state.set_timeline_limit(limit);
        self.state.set_stack_limit(stack_limit);
        // Nothing opened before the restore can still deliver a
        // typed result: the screens it waited for are gone, and a restored
        // entry may reuse an id. Settle them all with `None`.
        if let Some(old) = self.pending.take() {
            if let Some(result) = old.result {
                result(None);
            }
        }
        for (_, result) in std::mem::take(&mut self.results) {
            result(None);
        }
        let diff = self.finish(before, NavCause::Restore, None);
        Ok((NavOutcome::Rebuild(diff), restored.dropped))
    }

    /// The saved text of the current state.
    pub fn save(&self) -> String {
        self.state.save()
    }

    // ----- back gesture ------------------------------------------------------

    /// Starts a back gesture: says what would close and what would show,
    /// without changing anything. `None` when back would exit the app.
    pub fn begin_back(&mut self) -> Option<BackGesture<R>> {
        let from = self.state.top()?.clone();
        let to = if let Some((_, below)) = self.state.modals().split_last() {
            below
                .last()
                .or_else(|| self.state.active_stack().and_then(|s| s.top()))
                .cloned()
        } else {
            let entries = self.state.active_stack()?.entries();
            if entries.len() < 2 {
                return None;
            }
            entries
                .len()
                .checked_sub(2)
                .and_then(|i| entries.get(i))
                .cloned()
        };
        let cause = if self.state.modals().is_empty() {
            NavCause::Pop
        } else {
            NavCause::Dismiss
        };
        let transition = Transition {
            from: Some(from.route()),
            to: to.as_ref().map(Entry::route),
            cause,
            recheck: false,
            token: Token(u64::MAX),
        };
        let guarded = self
            .guards
            .iter()
            .filter(|g| g.kind == GuardKind::Leave)
            .any(|g| (g.check)(&transition, &self.ctx) != Decision::Allow);
        self.gesture = Some(self.version);
        Some(BackGesture { from, to, guarded })
    }

    /// Finishes the gesture: the back happens, through the guards.
    /// `Unchanged` without a gesture, or when the state changed meanwhile.
    pub fn commit(&mut self) -> NavOutcome<R> {
        match self.gesture.take() {
            Some(version) if version == self.version => self.back(),
            _ => NavOutcome::Unchanged,
        }
    }

    /// Cancels the gesture; nothing changes.
    pub fn cancel(&mut self) {
        self.gesture = None;
    }

    // ----- handle -------------------------------------------------------------

    /// A handle other threads use to send requests.
    pub fn handle(&self) -> NavHandle<R> {
        NavHandle {
            queue: Arc::clone(&self.queue),
        }
    }

    /// How many commands a [`NavHandle`] queued and [`Navigator::drain`]
    /// has not run yet.
    pub fn queued(&self) -> usize {
        lock(&self.queue.commands).len()
    }

    /// Runs every queued command, in order, and returns their outcomes. A
    /// URL that does not parse, or an unknown token, is reported as
    /// [`NavOutcome::Unchanged`] (see [`Navigator::run_command`]).
    pub fn drain(&mut self) -> Vec<NavOutcome<R>> {
        let commands: Vec<NavCommand<R>> = lock(&self.queue.commands).drain(..).collect();
        commands
            .into_iter()
            .map(|command| self.run_command(command))
            .collect()
    }

    /// Runs one command now, as [`Navigator::drain`] does for a queued one.
    /// The one place a command becomes an outcome, so every caller (the
    /// queue, the UI binding) reports the same way. A URL that does
    /// not parse stays [`NavOutcome::Unchanged`] but is not silent: it emits
    /// a [`NavEventKind::Refused`] event. An unknown token is `Unchanged`.
    pub fn run_command(&mut self, command: NavCommand<R>) -> NavOutcome<R> {
        match command {
            NavCommand::Action(action) => self.apply(action),
            NavCommand::Back => self.back(),
            NavCommand::OpenUrl(url) => self.open_url(&url).unwrap_or_else(|_| {
                let from = self.current().cloned();
                self.emit(NavEventKind::Refused, from, None, NavCause::Reset, None);
                NavOutcome::Unchanged
            }),
            NavCommand::Resolve(token, decision) => self
                .resolve(token, decision)
                .unwrap_or(NavOutcome::Unchanged),
            NavCommand::HistoryBack => self.history_back(),
            NavCommand::HistoryForward => self.history_forward(),
        }
    }

    // ----- events --------------------------------------------------------------

    /// The last events, oldest first.
    pub fn events(&self) -> impl Iterator<Item = &NavEvent<R>> + '_ {
        self.events.iter()
    }

    /// Calls `listener` for every new event.
    pub fn subscribe(&mut self, listener: impl FnMut(&NavEvent<R>) + 'static) -> Subscription {
        let id = Subscription(self.next_listener);
        self.next_listener += 1;
        self.listeners.push((id, Box::new(listener)));
        id
    }

    /// Removes a listener. `false` if it was already gone.
    pub fn unsubscribe(&mut self, id: Subscription) -> bool {
        let before = self.listeners.len();
        self.listeners.retain(|(known, _)| *known != id);
        self.listeners.len() != before
    }

    fn emit(
        &mut self,
        kind: NavEventKind,
        from: Option<R>,
        to: Option<R>,
        cause: NavCause,
        guard: Option<&'static str>,
    ) {
        let event = NavEvent {
            seq: self.event_seq,
            kind,
            from,
            to,
            cause,
            guard,
        };
        self.event_seq += 1;
        for (_, listener) in &mut self.listeners {
            listener(&event);
        }
        if self.event_capacity == 0 {
            return;
        }
        if self.events.len() >= self.event_capacity {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }

    // ----- internals -------------------------------------------------------------

    fn request(&mut self, request: Request<R>, result: Option<ResultFn>) -> NavOutcome<R> {
        // A new request replaces a transition still waiting for a guard.
        if let Some(old) = self.pending.take() {
            if let Some(result) = old.result {
                result(None);
            }
        }
        self.run(request, 0, 0, result, None)
    }

    /// The order guards run in for a plan: leave guards, then enter guards.
    fn guard_order(&self, plan: &Plan<R>) -> Vec<usize> {
        let pick = |kind: GuardKind, wanted: bool| {
            self.guards
                .iter()
                .enumerate()
                .filter(move |(_, g)| wanted && g.kind == kind)
                .map(|(i, _)| i)
        };
        pick(GuardKind::Leave, plan.leaving && plan.from.is_some())
            .chain(pick(GuardKind::Enter, plan.entering && plan.to.is_some()))
            .collect()
    }

    fn guard_name_at(&self, request: &Request<R>, position: usize) -> &'static str {
        let plan = self.plan(request);
        self.guard_order(&plan)
            .get(position)
            .and_then(|&i| self.guards.get(i))
            .map_or("guard", |g| g.name)
    }

    fn plan(&self, request: &Request<R>) -> Plan<R> {
        let top = self.current().cloned();
        let stack_top = self
            .state
            .active_stack()
            .and_then(|s| s.top())
            .map(|e| e.route().clone());
        let below = || {
            self.state.active_stack().and_then(|s| {
                let entries = s.entries();
                entries
                    .len()
                    .checked_sub(2)
                    .and_then(|i| entries.get(i))
                    .map(|e| e.route().clone())
            })
        };
        let plan = |from, to, cause, leaving, entering| Plan {
            from,
            to,
            cause,
            leaving,
            entering,
        };
        let has_modal = !self.state.modals().is_empty();
        let back_plan = || {
            if has_modal {
                let below = self
                    .state
                    .modals()
                    .split_last()
                    .and_then(|(_, rest)| rest.last())
                    .map(|e| e.route().clone())
                    .or(stack_top.clone());
                plan(top.clone(), below, NavCause::Dismiss, true, false)
            } else {
                plan(stack_top.clone(), below(), NavCause::Pop, true, false)
            }
        };
        match request {
            Request::Recheck => plan(top.clone(), top, NavCause::Reset, false, true),
            Request::PopWith(_) => back_plan(),
            Request::Traverse(back) => {
                let next = if *back {
                    self.state.history_back_top()
                } else {
                    self.state.history_forward_top()
                };
                // No step (start or end of the timeline), or a step that
                // keeps the same entry on top: no screen leaves or enters.
                let moves =
                    next.is_some() && next.map(Entry::id) != self.state.top().map(Entry::id);
                let to = next.map(|e| e.route().clone());
                plan(top, to, NavCause::Traverse, moves, moves)
            }
            Request::Action(action) => match action {
                NavAction::Push(route) => {
                    plan(top, Some(route.clone()), NavCause::Push, false, true)
                }
                NavAction::Pop => plan(stack_top, below(), NavCause::Pop, true, false),
                NavAction::PopToRoot => {
                    let root = self
                        .state
                        .active_stack()
                        .and_then(|s| s.entries().first())
                        .map(|e| e.route().clone());
                    plan(stack_top, root, NavCause::Pop, true, false)
                }
                NavAction::Replace(route) => plan(
                    stack_top,
                    Some(route.clone()),
                    NavCause::Replace,
                    true,
                    true,
                ),
                NavAction::SwitchTab(tab) => {
                    let target = self
                        .state
                        .stacks()
                        .iter()
                        .find(|s| s.tab() == Some(*tab))
                        .and_then(|s| s.top())
                        .map(|e| e.route().clone())
                        .or_else(|| self.tab_root_of(*tab));
                    plan(top, target, NavCause::SwitchTab, has_modal, true)
                }
                NavAction::Update(route) => {
                    plan(top, Some(route.clone()), NavCause::Update, false, true)
                }
                NavAction::Navigate(route) => {
                    let tab = route.shell();
                    let switches = tab.is_some() && tab != self.state.active_tab();
                    let cause = if switches {
                        NavCause::SwitchTab
                    } else {
                        NavCause::Push
                    };
                    plan(top, Some(route.clone()), cause, switches && has_modal, true)
                }
                NavAction::Present(route) => {
                    plan(top, Some(route.clone()), NavCause::Present, false, true)
                }
                NavAction::Dismiss => back_plan(),
                NavAction::Reset(routes) | NavAction::ResetTab(routes) => {
                    plan(top, routes.last().cloned(), NavCause::Reset, true, true)
                }
            },
        }
    }

    /// Runs the guards from `start`, then applies or concludes.
    fn run(
        &mut self,
        request: Request<R>,
        start: usize,
        redirects: usize,
        result: Option<ResultFn>,
        token: Option<Token>,
    ) -> NavOutcome<R> {
        let plan = self.plan(&request);
        let order = self.guard_order(&plan);
        let token = token.unwrap_or_else(|| {
            let token = Token(self.next_token);
            self.next_token += 1;
            token
        });
        let transition = Transition {
            from: plan.from.as_ref(),
            to: plan.to.as_ref(),
            cause: plan.cause,
            recheck: matches!(request, Request::Recheck),
            token,
        };
        let mut verdict = Verdict::Allow;
        for (position, &index) in order.iter().enumerate().skip(start) {
            let Some(guard) = self.guards.get(index) else {
                continue;
            };
            match (guard.check)(&transition, &self.ctx) {
                Decision::Allow => continue,
                Decision::Redirect(route) => verdict = Verdict::Redirect(route, guard.name),
                Decision::Block => verdict = Verdict::Block(guard.name),
                Decision::Pending(_) => verdict = Verdict::Pending(token, position, guard.name),
            }
            break;
        }
        self.conclude(request, verdict, redirects, result)
    }

    fn conclude(
        &mut self,
        request: Request<R>,
        verdict: Verdict<R>,
        redirects: usize,
        result: Option<ResultFn>,
    ) -> NavOutcome<R> {
        let plan = self.plan(&request);
        match verdict {
            Verdict::Allow => match request {
                Request::Recheck => {
                    if let Some(result) = result {
                        result(None);
                    }
                    NavOutcome::Unchanged
                }
                Request::Action(action) => {
                    // The route this action enters (the plan's
                    // target; a tab switch only shows a tab), handed off.
                    if let (Some(hand_off), Some(to), true) = (
                        &self.hand_off,
                        &plan.to,
                        plan.entering && !matches!(action, NavAction::SwitchTab(_)),
                    ) {
                        if hand_off(to) {
                            if let Some(result) = result {
                                result(None);
                            }
                            return NavOutcome::Handoff(to.clone());
                        }
                    }
                    let action = self.with_tab_root(action);
                    self.commit_action(action, plan.cause, result)
                }
                Request::Traverse(back) => {
                    if let Some(result) = result {
                        result(None);
                    }
                    self.traverse(back)
                }
                Request::PopWith(value) => self.close_with(value),
            },
            Verdict::Block(guard) => {
                if let Some(result) = result {
                    result(None);
                }
                self.emit(
                    NavEventKind::Blocked,
                    plan.from,
                    plan.to,
                    plan.cause,
                    Some(guard),
                );
                match request {
                    // A protected top that is no longer allowed is closed.
                    Request::Recheck if !self.state.at_root() => {
                        let action = if self.state.modals().is_empty() {
                            NavAction::Pop
                        } else {
                            NavAction::Dismiss
                        };
                        let cause = if self.state.modals().is_empty() {
                            NavCause::Pop
                        } else {
                            NavCause::Dismiss
                        };
                        self.commit_action(action, cause, None)
                    }
                    _ => NavOutcome::Blocked { guard },
                }
            }
            Verdict::Pending(token, position, guard) => {
                self.emit(
                    NavEventKind::Pending,
                    plan.from,
                    plan.to,
                    plan.cause,
                    Some(guard),
                );
                self.pending = Some(PendingNav {
                    token,
                    request,
                    next_guard: position,
                    redirects,
                    result,
                });
                NavOutcome::Pending(token)
            }
            Verdict::Redirect(route, guard) => {
                if let Some(result) = result {
                    result(None);
                }
                if redirects >= self.redirect_limit {
                    self.emit(
                        NavEventKind::RedirectLimit,
                        plan.from,
                        Some(route),
                        plan.cause,
                        Some(guard),
                    );
                    return NavOutcome::RedirectLoop { guard };
                }
                self.emit(
                    NavEventKind::Redirected,
                    plan.from,
                    Some(route.clone()),
                    plan.cause,
                    Some(guard),
                );
                // The redirect keeps the kind of the action it
                // replaces, so it lands where the original would have:
                // a `Navigate` or `SwitchTab` shows the route on its own
                // tab, a deep link resets only the target tab, a `Reset`
                // (and a failed recheck) starts over.
                let action = match &request {
                    Request::Recheck | Request::Action(NavAction::Reset(_)) => {
                        NavAction::Reset(vec![route])
                    }
                    _ if route.present() => NavAction::Present(route),
                    Request::Action(NavAction::ResetTab(_)) => {
                        NavAction::ResetTab(self.stack_for(&route))
                    }
                    Request::Action(NavAction::Navigate(_) | NavAction::SwitchTab(_)) => {
                        NavAction::Navigate(route)
                    }
                    Request::Action(NavAction::Replace(_)) => NavAction::Replace(route),
                    _ => NavAction::Push(route),
                };
                self.run(Request::Action(action), 0, redirects + 1, None, None)
            }
        }
    }

    fn take_result(&mut self, id: EntryId) -> Option<ResultFn> {
        let position = self.results.iter().position(|(known, _)| *known == id)?;
        Some(self.results.swap_remove(position).1)
    }

    fn snapshot(&self) -> (Vec<Entry<R>>, IdSet) {
        (
            self.state.entries().cloned().collect(),
            self.state.visible().iter().map(|e| e.id()).collect(),
        )
    }

    fn commit_action(
        &mut self,
        action: NavAction<R>,
        cause: NavCause,
        result: Option<ResultFn>,
    ) -> NavOutcome<R> {
        let before = self.snapshot();
        let from = self.current().cloned();
        match self.state.apply(action) {
            Ok(true) => NavOutcome::Changed(self.finish(before, cause, result)),
            Ok(false) => {
                if let Some(result) = result {
                    result(None);
                }
                NavOutcome::Unchanged
            }
            Err(error) => {
                if let Some(result) = result {
                    result(None);
                }
                self.emit(NavEventKind::Refused, from, None, cause, None);
                NavOutcome::Refused(error)
            }
        }
    }

    /// Builds the diff after a change, settles typed results and emits.
    fn finish(
        &mut self,
        (before, visible_before): (Vec<Entry<R>>, IdSet),
        cause: NavCause,
        result: Option<ResultFn>,
    ) -> NavDiff<R> {
        self.version += 1;
        let after: Vec<Entry<R>> = self.state.entries().cloned().collect();
        let visible_after: IdSet = self.state.visible().iter().map(|e| e.id()).collect();
        let updated: Vec<Entry<R>> = after
            .iter()
            .filter(|e| {
                before
                    .iter()
                    .any(|old| old.id() == e.id() && old.route() != e.route())
            })
            .cloned()
            .collect();
        let ids_before = IdSet::of(before.iter().map(Entry::id));
        let ids_after = IdSet::of(after.iter().map(Entry::id));
        let created: Vec<Entry<R>> = after
            .iter()
            .filter(|e| !ids_before.contains(&e.id()))
            .cloned()
            .collect();
        let removed: Vec<Entry<R>> = before
            .iter()
            .filter(|e| !ids_after.contains(&e.id()))
            .cloned()
            .collect();
        let shown = after
            .iter()
            .filter(|e| visible_after.contains(&e.id()) && !visible_before.contains(&e.id()))
            .cloned()
            .collect();
        let hidden = before
            .iter()
            .filter(|e| {
                visible_before.contains(&e.id())
                    && !visible_after.contains(&e.id())
                    && ids_after.contains(&e.id())
            })
            .cloned()
            .collect();
        for entry in &removed {
            if let Some(deliver) = self.take_result(entry.id()) {
                deliver(None);
            }
        }
        if let Some(result) = result {
            match created.last() {
                Some(entry) => {
                    self.results.push((entry.id(), result));
                }
                None => result(None),
            }
        }
        let from = top_of(&before, &visible_before);
        let to = self.current().cloned();
        self.emit(NavEventKind::Committed, from, to, cause, None);
        NavDiff {
            cause,
            created,
            removed,
            shown,
            hidden,
            updated,
        }
    }
}

/// The top route of a snapshot: the last visible entry.
fn top_of<R: Routable>(entries: &[Entry<R>], visible: &IdSet) -> Option<R> {
    entries
        .iter()
        .rev()
        .find(|e| visible.contains(&e.id()))
        .map(|e| e.route().clone())
}

/// The few entry ids of a snapshot. A plain list: snapshots hold a handful
/// of entries, and sorting code would cost more in wasm than it saves.
#[derive(Debug, Default)]
struct IdSet(Vec<EntryId>);

impl IdSet {
    fn of(ids: impl Iterator<Item = EntryId>) -> Self {
        Self(ids.collect())
    }
    fn contains(&self, id: &EntryId) -> bool {
        self.0.contains(id)
    }
}

impl FromIterator<EntryId> for IdSet {
    fn from_iter<I: IntoIterator<Item = EntryId>>(ids: I) -> Self {
        Self::of(ids.into_iter())
    }
}
