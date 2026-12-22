#![cfg_attr(any(not(feature = "ui"), target_arch = "wasm32"), allow(missing_docs))]
#![cfg(feature = "ui")]
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Screens whose data loads off the UI thread: the load runs on a worker
//! and only for a screen that is shown, a load asked for ahead is not run
//! twice, a failure can be tried again, and the screen belongs to its entry
//! like any other.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use common::Route;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::prelude::{ScrollState, WinitApp};
use iron_engine_ui::widgets::DeferRetry;
use iron_router::ui::{Router, RouterView};
use iron_router::Navigator;

fn empty() -> Box<dyn Widget> {
    Box::new(FlexContainer::col())
}

/// The labels of the accessible nodes under `widget`.
fn labels(widget: &dyn Widget, out: &mut Vec<String>) {
    if let Some(label) = widget
        .accessibility_node(LayoutRect::default())
        .and_then(|node| node.label)
    {
        out.push(label);
    }
    for child in widget.children() {
        labels(child.as_ref(), out);
    }
}

fn is_camera(route: &Route) -> bool {
    matches!(route, Route::Camera { .. })
}

/// The app of a test, and frames until something is true.
struct Stage {
    app: WinitApp,
    now: Instant,
}

impl Stage {
    fn new(view: RouterView<Route>) -> Self {
        let mut stage = Self {
            app: WinitApp::new("async screens", 412, 900).with_root(view),
            now: Instant::now(),
        };
        stage.frames(3);
        stage
    }
    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.now += Duration::from_millis(16);
            let _ = self.app.step_frame_with_now(self.now);
            let _ = self.app.build_main_scene(412, 900);
        }
    }
    /// Frames, a few real milliseconds apart (the loads run on workers),
    /// until `done` or ten seconds.
    fn until(&mut self, done: impl Fn() -> bool) -> bool {
        let limit = Instant::now() + Duration::from_secs(10);
        while !done() && Instant::now() < limit {
            self.frames(1);
            std::thread::sleep(Duration::from_millis(3));
        }
        self.frames(2);
        done()
    }
}

/// What the loads and the screens of a test did.
#[derive(Clone, Default)]
struct Seen {
    /// The camera ids loaded, in order.
    loads: Arc<Mutex<Vec<u32>>>,
    /// The data each screen was built with.
    built: Rc<RefCell<Vec<u32>>>,
    pending: Rc<Cell<usize>>,
}

impl Seen {
    fn loads(&self) -> Vec<u32> {
        self.loads.lock().unwrap().clone()
    }
    fn built(&self) -> Vec<u32> {
        self.built.borrow().clone()
    }
    /// A view whose camera screens load `id * 10`.
    fn view(&self, router: &Router<Route>) -> RouterView<Route> {
        let (loads, built, pending) = (
            Arc::clone(&self.loads),
            Rc::clone(&self.built),
            Rc::clone(&self.pending),
        );
        RouterView::new(router.clone(), |_route: &Route| empty())
            .with_async_screen(
                is_camera,
                move |route: &Route| {
                    let Route::Camera { id } = route else {
                        return Err("not a camera");
                    };
                    loads.lock().unwrap().push(*id);
                    Ok(*id * 10)
                },
                move |_route: &Route, data: u32| {
                    built.borrow_mut().push(data);
                    empty()
                },
            )
            .with_pending(move |_route: &Route| {
                pending.set(pending.get() + 1);
                empty()
            })
    }
}

fn router() -> Router<Route> {
    Router::new(Navigator::builder(Route::Cameras, ()).build())
}

#[test]
fn an_async_screen_loads_on_a_worker_and_then_shows() {
    let router = router();
    let ui = std::thread::current().id();
    let worker = Arc::new(Mutex::new(None));
    let (seen_on, built) = (Arc::clone(&worker), Rc::new(RefCell::new(Vec::new())));
    let log = Rc::clone(&built);
    let view = RouterView::new(router.clone(), |_route: &Route| empty()).with_async_screen(
        is_camera,
        move |_route: &Route| {
            *seen_on.lock().unwrap() = Some(std::thread::current().id());
            Ok::<_, String>(7u32)
        },
        move |route: &Route, data: u32| {
            log.borrow_mut().push((route.clone(), data));
            empty()
        },
    );
    let mut stage = Stage::new(view);
    assert!(built.borrow().is_empty(), "the first route is not async");
    router.push(Route::Camera { id: 1 });
    assert!(stage.until(|| !built.borrow().is_empty()));
    assert_eq!(*built.borrow(), vec![(Route::Camera { id: 1 }, 7)]);
    let ran_on = worker.lock().unwrap().expect("the load ran");
    assert_ne!(ran_on, ui, "the load ran on the UI thread");
}

/// Two navigations with no frame in between: only the screen that shows
/// loads; the one under it loads when the user goes back to it.
#[test]
fn navigating_twice_in_a_row_loads_only_the_screen_that_shows() {
    let router = router();
    let seen = Seen::default();
    let mut stage = Stage::new(seen.view(&router));
    router.push(Route::Camera { id: 1 });
    router.push(Route::Camera { id: 2 });
    assert!(stage.until(|| !seen.built().is_empty()));
    stage.frames(20);
    assert_eq!(seen.loads(), vec![2]);
    assert_eq!(seen.built(), vec![20]);

    router.history_back();
    assert!(stage.until(|| seen.built().len() == 2));
    assert_eq!(seen.loads(), vec![2, 1]);
    assert_eq!(seen.built(), vec![20, 10]);
}

/// A load asked for ahead serves the navigation that follows: one load,
/// and the pending screen never shows.
#[test]
fn a_prefetched_route_opens_without_loading_again() {
    let router = router();
    let seen = Seen::default();
    let mut stage = Stage::new(seen.view(&router));
    router.prefetch(&Route::Camera { id: 3 });
    router.prefetch(&Route::Camera { id: 3 });
    router.prefetch(&Route::Login);
    assert!(stage.until(|| seen.loads() == vec![3]));
    assert!(seen.built().is_empty(), "prefetch builds no screen");
    std::thread::sleep(Duration::from_millis(30));

    router.push(Route::Camera { id: 3 });
    assert!(stage.until(|| !seen.built().is_empty()));
    stage.frames(20);
    assert_eq!(seen.loads(), vec![3], "the data was loaded once");
    assert_eq!(seen.built(), vec![30]);
    assert_eq!(seen.pending.get(), 0, "the pending screen showed");
}

#[test]
fn a_slow_load_shows_the_pending_screen_and_then_the_screen() {
    let router = router();
    let (release, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let (pending, built) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (p, b) = (Rc::clone(&pending), Rc::clone(&built));
    let view = RouterView::new(router.clone(), |_route: &Route| empty())
        .with_async_screen(
            is_camera,
            move |_route: &Route| {
                gate.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(|_| "never released")
            },
            move |_route: &Route, (): ()| {
                b.set(b.get() + 1);
                empty()
            },
        )
        .with_pending(move |_route: &Route| {
            p.set(p.get() + 1);
            empty()
        });
    let mut stage = Stage::new(view);
    router.push(Route::Camera { id: 1 });
    assert!(stage.until(|| pending.get() == 1), "no pending screen");
    assert_eq!(built.get(), 0);
    release.send(()).unwrap();
    assert!(stage.until(|| built.get() == 1));
    assert_eq!(pending.get(), 1);
}

#[test]
fn a_failed_load_shows_the_error_and_loads_again() {
    let router = router();
    let tries = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&tries);
    let errors: Rc<RefCell<Vec<(String, DeferRetry)>>> = Rc::default();
    let (log, built) = (Rc::clone(&errors), Rc::new(Cell::new(0)));
    let b = Rc::clone(&built);
    let view = RouterView::new(router.clone(), |_route: &Route| empty())
        .with_async_screen(
            is_camera,
            move |_route: &Route| {
                if count.fetch_add(1, Ordering::SeqCst) == 0 {
                    Err("offline")
                } else {
                    Ok(())
                }
            },
            move |_route: &Route, (): ()| {
                b.set(b.get() + 1);
                empty()
            },
        )
        .with_load_error(move |route: &Route, message: &str, retry| {
            assert_eq!(route, &Route::Camera { id: 1 });
            log.borrow_mut().push((message.to_owned(), retry));
            empty()
        });
    let mut stage = Stage::new(view);
    router.push(Route::Camera { id: 1 });
    assert!(stage.until(|| !errors.borrow().is_empty()));
    stage.frames(20);
    assert_eq!(tries.load(Ordering::SeqCst), 1, "loaded again by itself");
    assert_eq!(errors.borrow()[0].0, "offline");
    assert_eq!(built.get(), 0);

    errors.borrow()[0].1.retry();
    assert!(stage.until(|| built.get() == 1));
    assert_eq!(tries.load(Ordering::SeqCst), 2);
}

/// Without `with_load_error` the view shows its own page, which can load
/// again too.
#[test]
fn a_failed_load_without_an_error_page_shows_the_library_one() {
    let router = router();
    let tries = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&tries);
    let view = RouterView::new(router.clone(), |_route: &Route| empty()).with_async_screen(
        is_camera,
        move |_route: &Route| {
            count.fetch_add(1, Ordering::SeqCst);
            Err::<(), _>("offline")
        },
        |_route: &Route, (): ()| empty(),
    );
    let mut stage = Stage::new(view);
    router.push(Route::Camera { id: 1 });
    assert!(stage.until(|| tries.load(Ordering::SeqCst) == 1));
    stage.frames(20);
    let mut texts = Vec::new();
    labels(stage.app.root_widget().expect("a root"), &mut texts);
    assert!(texts.iter().any(|t| t == "offline"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Reload"), "{texts:?}");
}

/// The app's screen is built later, but inside its entry: it finds the
/// entry's scroll state again when it is built a second time.
#[test]
fn an_async_screen_keeps_the_scroll_of_its_entry() {
    let router = router();
    let states: Rc<RefCell<Vec<ScrollState>>> = Rc::default();
    let log = Rc::clone(&states);
    let view = RouterView::new(router.clone(), |_route: &Route| empty()).with_async_screen(
        is_camera,
        |_route: &Route| Ok::<_, String>(()),
        move |_route: &Route, (): ()| {
            log.borrow_mut().push(iron_router::ui::entry_scroll("list"));
            empty()
        },
    );
    let mut stage = Stage::new(view);
    router.push(Route::Camera { id: 1 });
    assert!(stage.until(|| states.borrow().len() == 1));
    states.borrow()[0].store(0.0, 240.0);

    router.history_back();
    stage.frames(5);
    router.history_forward();
    assert!(
        stage.until(|| states.borrow().len() == 2),
        "not built again"
    );
    assert_eq!(states.borrow()[1].offset(), 240.0, "where the user left it");
}
