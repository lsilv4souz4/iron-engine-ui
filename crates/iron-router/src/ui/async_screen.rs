//! Screens whose data loads off the UI thread
//! ([`RouterView::with_async_screen`](super::RouterView::with_async_screen)).
//!
//! The screen of such a route is a deferred block: its load starts when the
//! screen is first painted, a pending widget shows if the load outlasts the
//! block's delay, and the app's screen is built with the data when it
//! arrives. A load asked for ahead ([`Router::prefetch`](super::Router::prefetch))
//! shares its result with the screen: finished, the screen is built at once;
//! still running, the screen waits for that same load instead of starting
//! another.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use iron_engine_ui::core::graph::Owner;
use iron_engine_ui::core::widget::{keyed, FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::locale::{Locale, UiStrings};
use iron_engine_ui::prelude::{ButtonVariant, Md3Button, Md3Text, TypeRole};
use iron_engine_ui::widgets::{DeferRetry, DeferTrigger, Md3Deferred};

use super::Wake;
use crate::route::Routable;

/// Loads asked for ahead that a view keeps; the oldest gives its place.
pub(super) const PREFETCH_LIMIT: usize = 8;

/// The widget shown while a route's data loads.
pub(super) type PendingFn<R> = Rc<dyn Fn(&R) -> Box<dyn Widget>>;
/// The widget shown when a route's data failed to load.
pub(super) type LoadErrorFn<R> = Rc<dyn Fn(&R, &str, DeferRetry) -> Box<dyn Widget>>;

/// One load, shared by whoever asked first (a prefetch) and the screen.
struct Slot<T> {
    state: Mutex<Load<T>>,
    changed: Condvar,
}

enum Load<T> {
    /// Nobody ran it, or its result was taken: the next to ask runs it.
    Empty,
    Running,
    Done(Result<T, String>),
}

impl<T> Slot<T> {
    fn new() -> Self {
        Self {
            state: Mutex::new(Load::Empty),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Load<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `load` here unless someone already did or is doing it.
    fn fill(&self, load: impl FnOnce() -> Result<T, String>) {
        {
            let mut state = self.lock();
            if !matches!(*state, Load::Empty) {
                return;
            }
            *state = Load::Running;
        }
        self.run(load);
    }

    /// The result: taken if it is there, waited for if someone is running
    /// the load, loaded here otherwise.
    fn take_or_run(&self, load: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let mut state = self.lock();
        loop {
            match std::mem::replace(&mut *state, Load::Empty) {
                Load::Done(result) => return result,
                Load::Empty => {
                    *state = Load::Running;
                    drop(state);
                    self.run(load);
                    return match std::mem::replace(&mut *self.lock(), Load::Empty) {
                        Load::Done(result) => result,
                        _ => Err(String::new()),
                    };
                }
                Load::Running => {
                    *state = Load::Running;
                    state = self
                        .changed
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
        }
    }

    /// The finished result, if there is one.
    fn take_done(&self) -> Option<Result<T, String>> {
        let mut state = self.lock();
        match std::mem::replace(&mut *state, Load::Empty) {
            Load::Done(result) => Some(result),
            other => {
                *state = other;
                None
            }
        }
    }

    /// Runs `load` for a slot marked running; a load that panics leaves the
    /// slot empty, so nobody waits for it for ever.
    fn run(&self, load: impl FnOnce() -> Result<T, String>) {
        struct Reset<'a, T>(&'a Slot<T>);
        impl<T> Drop for Reset<'_, T> {
            fn drop(&mut self) {
                let mut state = self.0.lock();
                if matches!(*state, Load::Running) {
                    *state = Load::Empty;
                }
                drop(state);
                self.0.changed.notify_all();
            }
        }
        let reset = Reset(self);
        let result = load();
        *self.lock() = Load::Done(result);
        drop(reset);
    }
}

/// What the view gives the builder of one screen.
pub(super) struct ScreenEnv<'a, R> {
    /// Owner of what the app's screen creates: a child of the entry's.
    pub(super) content: Rc<Owner>,
    /// The key of the screen's widget ids.
    pub(super) key: (u64, u64),
    pub(super) pending: Option<&'a PendingFn<R>>,
    pub(super) error: Option<&'a LoadErrorFn<R>>,
    pub(super) locale: Locale,
}

type BuildFn<R> = Box<dyn Fn(&R, ScreenEnv<'_, R>) -> Box<dyn Widget>>;
type PrefetchFn<R> = Box<dyn Fn(&R, Option<&Wake>)>;
type BlockErrorFn = Box<dyn Fn(&str, DeferRetry) -> Box<dyn Widget>>;

/// The async screens of a view, with the type of their data hidden.
pub(super) struct AsyncScreens<R> {
    /// Which routes load their data.
    pub(super) when: Box<dyn Fn(&R) -> bool>,
    /// The screen of a route, inside the entry's owner and key.
    pub(super) build: BuildFn<R>,
    /// Starts the load of a route ahead of its screen.
    pub(super) prefetch: PrefetchFn<R>,
    /// A host took the view: the loads asked for before it start.
    pub(super) host: Box<dyn Fn(&Wake)>,
    /// How many loads asked for ahead wait for their screen.
    pub(super) waiting: Box<dyn Fn() -> usize>,
}

/// A load asked for ahead of its screen.
struct Ahead<R, T> {
    route: R,
    slot: Arc<Slot<T>>,
    /// Runs the load off the UI thread; dropped, a load not yet started
    /// is skipped.
    job: Md3Deferred,
}

impl<R: Routable + Send + Sync> AsyncScreens<R> {
    pub(super) fn new<T, E>(
        when: impl Fn(&R) -> bool + 'static,
        load: impl Fn(&R) -> Result<T, E> + Send + Sync + 'static,
        screen: impl Fn(&R, T) -> Box<dyn Widget> + 'static,
    ) -> Self
    where
        T: Send + 'static,
        E: std::fmt::Display,
    {
        type LoadFn<R, T> = Arc<dyn Fn(&R) -> Result<T, String> + Send + Sync>;
        let load: LoadFn<R, T> = Arc::new(move |route| load(route).map_err(|e| e.to_string()));
        let screen = Rc::new(screen);
        let ahead: Rc<RefCell<Vec<Ahead<R, T>>>> = Rc::default();

        let (kept, loader) = (Rc::clone(&ahead), Arc::clone(&load));
        let prefetch = move |route: &R, wake: Option<&Wake>| {
            let mut kept = kept.borrow_mut();
            if kept.iter().any(|a| a.route == *route) {
                return;
            }
            let slot = Arc::new(Slot::new());
            let (job_slot, job_route, job_load) =
                (Arc::clone(&slot), route.clone(), Arc::clone(&loader));
            let mut job = Md3Deferred::background(
                move || job_slot.fill(|| job_load(&job_route)),
                |()| Box::new(FlexContainer::col()) as Box<dyn Widget>,
            );
            if let Some(wake) = wake {
                job.set_wakeup_notifier(Arc::clone(wake));
            }
            if kept.len() >= PREFETCH_LIMIT {
                kept.remove(0);
            }
            kept.push(Ahead {
                route: route.clone(),
                slot,
                job,
            });
        };

        let kept = Rc::clone(&ahead);
        let host = move |wake: &Wake| {
            for a in kept.borrow_mut().iter_mut() {
                a.job.set_wakeup_notifier(Arc::clone(wake));
            }
        };

        let kept = Rc::clone(&ahead);
        let waiting = move || kept.borrow().len();

        let kept = ahead;
        let build = move |route: &R, env: ScreenEnv<'_, R>| -> Box<dyn Widget> {
            let found = {
                let mut kept = kept.borrow_mut();
                kept.iter()
                    .position(|a| a.route == *route)
                    .map(|at| kept.remove(at))
            };
            let slot = match found {
                Some(a) => match a.slot.take_done() {
                    // Loaded ahead: the screen is there at once.
                    Some(Ok(data)) => return screen(route, data),
                    Some(Err(message)) => {
                        // The block shows the failure and can try again.
                        let slot = Arc::new(Slot::new());
                        *slot.lock() = Load::Done(Err(message));
                        slot
                    }
                    None => a.slot,
                },
                None => Arc::new(Slot::new()),
            };
            let (job_route, job_load) = (route.clone(), Arc::clone(&load));
            let (build_route, screen) = (route.clone(), Rc::clone(&screen));
            let (content, key) = (env.content, env.key);
            let mut block = Md3Deferred::try_background(
                move || slot.take_or_run(|| job_load(&job_route)),
                move |data| content.run(|| keyed(key, || screen(&build_route, data))),
            )
            // A screen kept under another never loads: the load starts
            // with its first paint.
            .with_prefetch(DeferTrigger::Immediate)
            .with_trigger(DeferTrigger::Immediate)
            .with_fill(true);
            if let Some(pending) = env.pending {
                let (pending, route) = (Rc::clone(pending), route.clone());
                block = block.with_loading(move || pending(&route));
            }
            let locale = env.locale;
            let on_error: BlockErrorFn = match env.error {
                Some(error) => {
                    let (error, route) = (Rc::clone(error), route.clone());
                    Box::new(move |message, retry| error(&route, message, retry))
                }
                None => Box::new(move |message, retry| default_error(locale, message, retry)),
            };
            Box::new(block.with_error(on_error))
        };

        Self {
            when: Box::new(when),
            build: Box::new(build),
            prefetch: Box::new(prefetch),
            host: Box::new(host),
            waiting: Box::new(waiting),
        }
    }
}

/// The library's own page for a load that failed: a title, the message
/// and a button that loads again, in the locale of the layout context.
fn default_error(locale: Locale, message: &str, retry: DeferRetry) -> Box<dyn Widget> {
    let strings = UiStrings::of(locale);
    let mut page = FlexContainer::col();
    page.style = iron_engine_ui::css::flexbox::FlexDivStyle::col()
        .with_width(CssValue::Percent(100.0))
        .with_gap(12.0)
        .with_padding_all(24.0);
    page.add_child(Md3Text::new(strings.failure_title).with_role(TypeRole::HeadlineSmall));
    if !message.is_empty() {
        page.add_child(Md3Text::new(message));
    }
    page.add_child(
        Md3Button::new(strings.reload, ButtonVariant::Tonal).with_on_click(move || retry.retry()),
    );
    Box::new(page)
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_filled_slot_gives_its_result_without_loading_again() {
        let runs = AtomicUsize::new(0);
        let slot = Slot::new();
        slot.fill(|| {
            runs.fetch_add(1, Ordering::SeqCst);
            Ok(7u32)
        });
        slot.fill(|| {
            runs.fetch_add(1, Ordering::SeqCst);
            Ok(8)
        });
        let got = slot.take_or_run(|| {
            runs.fetch_add(1, Ordering::SeqCst);
            Ok(9)
        });
        assert_eq!((got, runs.load(Ordering::SeqCst)), (Ok(7), 1));
        // Taken: the next to ask loads again (another try).
        assert_eq!(slot.take_or_run(|| Ok(9)), Ok(9));
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn the_screen_waits_for_a_load_that_is_running() {
        let slot = Arc::new(Slot::new());
        let (started, go) = (
            Arc::new(std::sync::Barrier::new(2)),
            Arc::new(std::sync::Barrier::new(2)),
        );
        let (s, st, g) = (Arc::clone(&slot), Arc::clone(&started), Arc::clone(&go));
        let ahead = std::thread::spawn(move || {
            s.fill(|| {
                st.wait();
                g.wait();
                Ok(1u32)
            });
        });
        started.wait();
        let s = Arc::clone(&slot);
        let screen = std::thread::spawn(move || s.take_or_run(|| Ok(2)));
        go.wait();
        ahead.join().unwrap();
        assert_eq!(screen.join().unwrap(), Ok(1), "one load served both");
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn a_load_that_panics_leaves_the_slot_free() {
        let slot = Arc::new(Slot::<u32>::new());
        let s = Arc::clone(&slot);
        let lost = std::thread::spawn(move || s.fill(|| panic!("load failed")));
        assert!(lost.join().is_err());
        assert_eq!(slot.take_or_run(|| Ok(3)), Ok(3));
    }
}
