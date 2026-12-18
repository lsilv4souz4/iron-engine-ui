//! A route in a window of its own: one [`Navigator`] per window,
//! the guard context shared by all of them, and the window asked of the
//! host through `MainContext::open_window`.
//!
//! [`Router::with_windows`] tells the router how the app builds a
//! navigator (the same routes, guards and builder options as the main
//! one); [`Router::open_window`] builds one for the new window, opens the
//! route there as a deep link, through the guards, and asks the host for
//! the window. The routers of one app form a family: a change of the
//! context in any of them ([`Router::update_ctx`]) reaches the others, whose
//! guards run again.

use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};

use iron_engine_ui::core::conductor::{
    current_main_handle, MainContext, MainHandle, WindowRequest,
};
use iron_engine_ui::core::graph::Signal;
use iron_engine_ui::core::host_window::HostWindowId;
use iron_engine_ui::core::widget::Widget;

use super::{Core, Later, Router};
use crate::navigator::{NavOutcome, Navigator};
use crate::route::Routable;
use crate::state::NavAction;

type Build<R, Ctx> = Rc<dyn Fn(&Navigator<R, Ctx>) -> Navigator<R, Ctx>>;
type Share<R, Ctx> = Rc<dyn Fn(&Navigator<R, Ctx>, &mut Navigator<R, Ctx>) -> NavOutcome<R>>;
type OnOpen = Box<dyn FnOnce(Option<HostWindowId>)>;
type Live<R, Ctx> = (Rc<RefCell<Core<R, Ctx>>>, Rc<Later<R, Ctx>>);
/// What a change of context leaves to tell: the graph signal, its value and
/// the host wake.
type Notice = (Signal<u64>, u64, Option<super::Wake>);
type Member<R, Ctx> = (Weak<RefCell<Core<R, Ctx>>>, Rc<Later<R, Ctx>>);

/// The routers of one app, one per window.
pub(crate) struct Family<R: Routable, Ctx: 'static> {
    members: RefCell<Vec<Member<R, Ctx>>>,
    /// A navigator for a new window, with the context of the opener.
    build: RefCell<Option<Build<R, Ctx>>>,
    /// Gives a navigator the context of another one (rechecking guards).
    share: RefCell<Option<Share<R, Ctx>>>,
}

impl<R: Routable, Ctx: 'static> Default for Family<R, Ctx> {
    fn default() -> Self {
        Self {
            members: RefCell::new(Vec::new()),
            build: RefCell::new(None),
            share: RefCell::new(None),
        }
    }
}

impl<R: Routable, Ctx: 'static> Family<R, Ctx> {
    pub(crate) fn join(&self, core: &Rc<RefCell<Core<R, Ctx>>>, later: &Rc<Later<R, Ctx>>) {
        let mut members = self.members.borrow_mut();
        members.retain(|(member, _)| member.strong_count() > 0);
        members.push((Rc::downgrade(core), Rc::clone(later)));
    }

    fn live(&self) -> Vec<Live<R, Ctx>> {
        let mut members = self.members.borrow_mut();
        members.retain(|(member, _)| member.strong_count() > 0);
        members
            .iter()
            .filter_map(|(member, later)| Some((member.upgrade()?, Rc::clone(later))))
            .collect()
    }

    /// After `from` changed its context: every other window takes it and
    /// runs its guards again. A window busy at that moment (the change came
    /// from inside one of its guards or listeners) takes it in its next
    /// drain.
    pub(crate) fn share_ctx(&self, from: &Rc<RefCell<Core<R, Ctx>>>) {
        let mut notices = Vec::new();
        for (member, later) in self.live() {
            if Rc::ptr_eq(&member, from) {
                continue;
            }
            if let Some(notice) = self.share_to(from, &member, &later) {
                notices.push(notice);
            }
        }
        for (version, changes, wake) in notices {
            version.set(changes);
            if let Some(wake) = wake {
                wake();
            }
        }
    }

    /// Gives `member` the context of `from`. When either is busy the order
    /// waits in the member's queue and is tried again there. Returns what
    /// to tell the graph and the host when the member changed.
    fn share_to(
        &self,
        from: &Rc<RefCell<Core<R, Ctx>>>,
        member: &Rc<RefCell<Core<R, Ctx>>>,
        later: &Rc<Later<R, Ctx>>,
    ) -> Option<Notice> {
        let share = self.share.borrow().clone()?;
        let (Ok(source), Ok(mut core)) = (from.try_borrow(), member.try_borrow_mut()) else {
            let source = Rc::downgrade(from);
            later.push(Box::new(move |router: &Router<R, Ctx>| {
                if let Some(source) = source.upgrade() {
                    if let Some((version, changes, wake)) =
                        router.family.share_to(&source, &router.core, &router.later)
                    {
                        version.set(changes);
                        if let Some(wake) = wake {
                            wake();
                        }
                    }
                }
            }));
            return None;
        };
        let outcome = share(&source.nav, &mut core.nav);
        core.settle(&outcome, false)
            .then(|| (core.version, core.changes, core.wake.clone()))
    }
}

/// The window [`Router::open_window`] asks for: title, size, the host to
/// ask and who hears whether it opened.
pub struct RouteWindow {
    title: String,
    width: u32,
    height: u32,
    handle: Option<MainHandle>,
    on_open: Option<OnOpen>,
}

impl fmt::Debug for RouteWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RouteWindow")
            .field("title", &self.title)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl RouteWindow {
    /// A window titled `title`, `width` × `height` logical pixels.
    pub fn new(title: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            title: title.into(),
            width,
            height,
            handle: None,
            on_open: None,
        }
    }

    /// The host to ask (default: the host of this thread,
    /// `current_main_handle`).
    pub fn with_handle(mut self, handle: MainHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Called once on the UI thread: `Some(id)` when the window opened,
    /// `None` when the host or the system refused it (a web page or a phone
    /// has one surface only).
    pub fn with_on_open(mut self, on_open: impl FnOnce(Option<HostWindowId>) + 'static) -> Self {
        self.on_open = Some(Box::new(on_open));
        self
    }
}

/// Why [`Router::open_window`] opened nothing.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum WindowError<R> {
    /// [`Router::with_windows`] was not called: the router cannot build a
    /// navigator for another window.
    NotConfigured,
    /// No host to ask (no `MainHandle` given and none on this thread), or
    /// its mailbox is full.
    NoHost,
    /// The router's navigator is busy (the call came from a guard, a
    /// listener or a typed result), so it cannot build the new window's
    /// navigator now. Nothing was opened; ask again once it is free.
    Busy,
    /// The new window's navigator did not open the route: a guard blocked
    /// it, or the state refused it.
    Refused(Box<NavOutcome<R>>),
}

impl<R: fmt::Debug> fmt::Display for WindowError<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConfigured => f.write_str("the router has no navigator for other windows"),
            Self::NoHost => f.write_str("no host to open the window"),
            Self::Busy => f.write_str("the navigator is busy; ask again when it is free"),
            Self::Refused(outcome) => write!(f, "the route did not open: {outcome:?}"),
        }
    }
}

impl<R: fmt::Debug> std::error::Error for WindowError<R> {}

iron_thread_store::thread_store! {
    /// Requests waiting for the host's turn, by number: the job posted to
    /// the host is `Send` and carries only the number; the request (a
    /// widget tree) stays on this thread, the UI thread that runs the job.
    static WAITING: RefCell<Vec<(u64, WindowRequest)>> = const { RefCell::new(Vec::new()) };
    static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn take_waiting(id: u64) -> Option<WindowRequest> {
    WAITING.with(|waiting| {
        let mut waiting = waiting.borrow_mut();
        let position = waiting.iter().position(|(n, _)| *n == id)?;
        Some(waiting.remove(position).1)
    })
}

/// The job the host runs: open the window, or tell `on_open` it did not.
fn open_waiting(ctx: &mut (dyn MainContext + 'static), id: u64) {
    let Some(request) = take_waiting(id) else {
        return;
    };
    if let Err(request) = ctx.open_window(request) {
        let (_, _, root, on_open) = request.into_parts();
        drop(root);
        if let Some(on_open) = on_open {
            on_open(None);
        }
    }
}

impl<R: Routable, Ctx: Clone + 'static> Router<R, Ctx> {
    /// Lets the router open routes in other windows: `build`
    /// makes the navigator of a new window from the context of the window
    /// that opens it (the same routes, guards and options as the app's
    /// main navigator). The windows share the context: a change through
    /// [`Router::update_ctx`] in one reaches the others.
    pub fn with_windows(self, build: impl Fn(Ctx) -> Navigator<R, Ctx> + 'static) -> Self {
        *self.family.build.borrow_mut() = Some(Rc::new(move |from: &Navigator<R, Ctx>| {
            build(from.ctx().clone())
        }));
        *self.family.share.borrow_mut() = Some(Rc::new(
            |from: &Navigator<R, Ctx>, to: &mut Navigator<R, Ctx>| {
                let ctx = from.ctx().clone();
                to.update_ctx(move |shared| *shared = ctx)
            },
        ));
        self
    }
}

impl<R: Routable, Ctx: 'static> Router<R, Ctx> {
    /// Opens `route` in a new window with a navigator of its own
    /// ([`Router::with_windows`]): the route opens there as a deep link
    /// (its stack by `stack_for`, through the guards) and the window's
    /// history starts with it. `root` builds the window's widget tree
    /// around the new router (usually a [`RouterView`](super::RouterView)).
    /// The host opens the window on its next turn and tells
    /// [`RouteWindow::with_on_open`]; a host without other windows refuses
    /// it, and the router built for it goes away with the root.
    ///
    /// Returns the new window's router (navigating it does not touch this
    /// one).
    pub fn open_window(
        &self,
        route: R,
        window: RouteWindow,
        root: impl FnOnce(Router<R, Ctx>) -> Box<dyn Widget>,
    ) -> Result<Router<R, Ctx>, WindowError<R>> {
        let Some(build) = self.family.build.borrow().clone() else {
            return Err(WindowError::NotConfigured);
        };
        let mut nav = {
            let core = self.core.try_borrow().map_err(|_| WindowError::Busy)?;
            build(&core.nav)
        };
        let handle = window
            .handle
            .clone()
            .or_else(current_main_handle)
            .ok_or(WindowError::NoHost)?;
        let action = if route.present() {
            NavAction::Present(route)
        } else {
            NavAction::ResetTab(nav.stack_for(&route))
        };
        match nav.apply(action) {
            NavOutcome::Changed(_) | NavOutcome::Unchanged | NavOutcome::Pending(_) => {}
            refused => return Err(WindowError::Refused(Box::new(refused))),
        }
        nav.clear_history();
        let router = Router::in_family(nav, std::rc::Rc::clone(&self.family));
        let RouteWindow {
            title,
            width,
            height,
            on_open,
            ..
        } = window;
        let mut request = WindowRequest::new(title, width, height, root(router.clone()));
        if let Some(on_open) = on_open {
            request = request.with_on_open(on_open);
        }
        let id = NEXT.with(|next| {
            let id = next.get();
            next.set(id.wrapping_add(1));
            id
        });
        WAITING.with(|waiting| waiting.borrow_mut().push((id, request)));
        if handle.post(move |ctx| open_waiting(ctx, id)).is_err() {
            drop(take_waiting(id));
            return Err(WindowError::NoHost);
        }
        Ok(router)
    }

    /// How many windows of this app have a router now (this one included).
    pub fn windows(&self) -> usize {
        self.family.live().len()
    }
}
