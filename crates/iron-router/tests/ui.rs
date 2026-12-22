#![cfg_attr(not(feature = "ui"), allow(missing_docs))]
#![cfg(feature = "ui")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The UI binding — `RouterView` applies the diff (mount, unmount,
//! park, show), animates by cause, takes the system back, drains the handle
//! in `layout`, and reports to telemetry, `observe`, saved state and MCP.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use iron_engine_ui::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::{Route, Tab};
use iron_engine_ui::core::widget::{EventResponse, FlexContainer, Widget, WidgetId};
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::Md3Transform;
use iron_router::ui::{Router, RouterView};
use iron_router::{NavOutcome, Navigator};

/// A router over the hand-written routes of `common`, and a view whose
/// screens are empty columns; `built` counts the screens built.
fn setup() -> (Router<Route>, RouterView<Route>, Rc<Cell<usize>>) {
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let built = Rc::new(Cell::new(0));
    let count = Rc::clone(&built);
    let view = RouterView::new(router.clone(), move |_route: &Route| {
        count.set(count.get() + 1);
        Box::new(FlexContainer::col()) as Box<dyn Widget>
    });
    (router, view, built)
}

fn layout(view: &mut RouterView<Route>) {
    let mut engine = LayoutEngine::new();
    view.layout(&mut engine, &CssContext::new(800.0, 600.0));
}

fn top_id(router: &Router<Route>) -> iron_router::EntryId {
    router
        .read(|nav| nav.state().top().map(|e| e.id()))
        .flatten()
        .unwrap()
}

fn shown_frame(view: &RouterView<Route>) -> &dyn Widget {
    view.children().last().unwrap().as_ref()
}

#[test]
fn the_view_mounts_parks_shows_and_unmounts_by_the_diff() {
    let (router, mut view, built) = setup();
    layout(&mut view);
    let cameras = top_id(&router);
    assert_eq!(view.mounted_count(), 1);
    assert_eq!(view.children().len(), 1);
    let cameras_screen = view.screen_id(cameras).unwrap();

    // Push: the new entry shows, the old one waits off the tree, alive.
    assert!(matches!(
        router.push(Route::Camera { id: 1 }),
        NavOutcome::Changed(_)
    ));
    view.sync();
    let camera = top_id(&router);
    assert_eq!(view.mounted_count(), 2);
    assert_eq!(
        view.children().len(),
        1,
        "only the visible entry is in the tree"
    );
    assert_eq!(view.visible_entries(), [camera]);
    assert!(
        view.screen_id(cameras).is_some(),
        "the hidden entry stays mounted"
    );
    assert_eq!(built.get(), 2);

    // Pop: the removed entry is unmounted, the hidden one comes back as it was.
    router.pop();
    view.sync();
    assert_eq!(view.mounted_count(), 1);
    assert_eq!(view.visible_entries(), [cameras]);
    assert_eq!(view.screen_id(cameras), Some(cameras_screen));
    assert_eq!(built.get(), 2, "the screen was kept, not built again");
    assert!(view.screen_id(camera).is_none());

    // The timeline brings the removed entry back with its id: same identity.
    router.history_back();
    view.sync();
    assert_eq!(view.visible_entries(), [camera]);
    let again = view.screen_id(camera).unwrap();
    router.history_forward();
    view.sync();
    assert!(view.screen_id(camera).is_none());
    router.history_back();
    view.sync();
    assert_eq!(view.screen_id(camera), Some(again), "keyed by the EntryId");
}

#[test]
fn update_keeps_the_screen_and_tells_the_hook() {
    let (router, view, built) = setup();
    let updates: Rc<RefCell<Vec<Route>>> = Rc::default();
    let seen = Rc::clone(&updates);
    let mut view = view.with_update(move |route: &Route, _screen: &mut dyn Widget| {
        seen.borrow_mut().push(route.clone());
    });
    layout(&mut view);
    router.push(Route::Camera { id: 1 });
    view.sync();
    let screen = view.screen_id(top_id(&router)).unwrap();
    assert!(matches!(
        router.update(Route::Camera { id: 2 }),
        NavOutcome::Changed(_)
    ));
    view.sync();
    assert_eq!(*updates.borrow(), [Route::Camera { id: 2 }]);
    assert_eq!(view.screen_id(top_id(&router)), Some(screen));
    assert_eq!(built.get(), 2);
}

fn pose(frame: &dyn Widget) -> Option<([f32; 6], f32)> {
    frame
        .as_any()
        .downcast_ref::<Md3Transform>()
        .map(|t| (t.transform.0, t.opacity))
}

#[test]
fn transitions_follow_the_cause_and_reduced_motion() {
    let (router, view, _) = setup();
    let mut view = view.with_motion(true);
    layout(&mut view);
    assert!(
        pose(shown_frame(&view)).is_none(),
        "the first screen opens still"
    );

    router.push(Route::Camera { id: 1 });
    view.sync();
    let (m, opacity) = pose(shown_frame(&view)).expect("push enters with motion");
    assert!(m[4] > 0.0, "push enters from the end edge: {m:?}");
    assert!(opacity < 0.5);

    router.pop();
    view.sync();
    let (m, _) = pose(shown_frame(&view)).expect("pop enters with motion");
    assert!(m[4] < 0.0, "pop enters from the start edge: {m:?}");

    router.switch_tab(Tab::Plates);
    view.sync();
    let (m, opacity) = pose(shown_frame(&view)).expect("tab switch fades");
    assert_eq!(m[4], 0.0);
    assert!(m[0] < 1.0 && opacity < 0.5, "fade and scale: {m:?}");

    // Right to left: the edges swap.
    let mut engine = LayoutEngine::new();
    let mut ctx = CssContext::new(800.0, 600.0);
    ctx.direction = iron_engine_ui::core::theme::TextDirection::Rtl;
    view.layout(&mut engine, &ctx);
    router.push(Route::Plates {
        search: Some("x".into()),
        page: 1,
    });
    view.sync();
    let (m, _) = pose(shown_frame(&view)).unwrap();
    assert!(m[4] < 0.0, "rtl push enters from the left: {m:?}");

    // Reduced motion: opacity only.
    view.set_reduced_motion(true);
    router.pop();
    view.sync();
    let (m, opacity) = pose(shown_frame(&view)).unwrap();
    assert_eq!(m[4], 0.0);
    assert_eq!(m[0], 1.0);
    assert!(opacity < 0.5);
}

#[test]
fn hidden_screens_beyond_the_budget_are_dropped_and_rebuilt_when_shown() {
    let (router, view, built) = setup();
    let mut view = view.with_hidden_limit(1);
    layout(&mut view);
    for id in 1..=3 {
        router.push(Route::Camera { id });
        view.sync();
    }
    assert_eq!(view.mounted_count(), 2, "the visible one and one hidden");
    assert_eq!(built.get(), 4);
    router.pop();
    view.sync();
    router.pop();
    view.sync();
    assert_eq!(
        built.get(),
        5,
        "an evicted entry is built again when it shows"
    );
}

#[test]
fn system_back_previews_commits_and_cancels_after_the_modals() {
    let (router, mut view, _) = setup();
    layout(&mut view);
    assert!(
        !view.predictive_back(Some(0.2)),
        "at the root back leaves the app"
    );
    assert!(!view.dismiss_active_modal());

    router.push(Route::Camera { id: 1 });
    view.sync();
    assert!(view.predictive_back(Some(0.3)));
    assert!(view.predictive_back(Some(0.6)), "the gesture goes on");
    assert!(view.predictive_back(None), "cancelled");
    view.sync();
    assert_eq!(router.current(), Some(Route::Camera { id: 1 }));

    assert!(view.predictive_back(Some(0.5)));
    assert!(view.dismiss_active_modal(), "commit");
    view.sync();
    assert_eq!(router.current(), Some(Route::Cameras));

    // A modal route closes first.
    router.push(Route::Filter);
    view.sync();
    assert_eq!(
        view.visible_entries().len(),
        2,
        "the stack top under the modal"
    );
    assert!(view.dismiss_active_modal());
    view.sync();
    assert_eq!(router.current(), Some(Route::Cameras));
}

#[test]
fn handle_commands_wake_the_host_and_run_in_layout_only() {
    let (router, mut view, _) = setup();
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&wakes);
    view.set_wakeup_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    layout(&mut view);
    let handle = router.handle();
    std::thread::spawn(move || {
        assert!(handle.push(Route::Camera { id: 9 }));
    })
    .join()
    .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "the command woke the host");
    assert_eq!(router.current(), Some(Route::Cameras), "nothing ran yet");
    assert!(!view.layout_clean(), "work is waiting");
    layout(&mut view);
    assert_eq!(router.current(), Some(Route::Camera { id: 9 }));
    assert_eq!(view.visible_entries(), [top_id(&router)]);
    let after = wakes.load(Ordering::SeqCst);
    // At rest: more layouts wake nothing.
    for _ in 0..5 {
        layout(&mut view);
    }
    assert_eq!(wakes.load(Ordering::SeqCst), after);
}

fn alt_key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl: false,
        alt: true,
    })
}

#[test]
fn alt_arrows_walk_the_timeline() {
    let (router, mut view, _) = setup();
    layout(&mut view);
    router.push(Route::Camera { id: 1 });
    view.sync();
    let boxes = LayoutBoxes::default();
    assert_ne!(
        view.handle_global_shortcut(&alt_key(37), &boxes),
        EventResponse::Ignored
    );
    assert_eq!(router.current(), Some(Route::Cameras));
    assert_ne!(
        view.handle_global_shortcut(&alt_key(39), &boxes),
        EventResponse::Ignored
    );
    assert_eq!(router.current(), Some(Route::Camera { id: 1 }));
    assert_eq!(
        view.handle_global_shortcut(&alt_key(39), &boxes),
        EventResponse::Ignored,
        "nothing ahead"
    );
}

#[test]
fn telemetry_hears_the_url_path_of_each_screen() {
    use iron_engine_ui::core::telemetry::TelemetryRecorder;
    let telemetry = TelemetryRecorder::new("test", "0");
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build())
        .with_telemetry(telemetry.clone());
    router.push(Route::Camera { id: 4 });
    router.switch_tab(Tab::Plates);
    router.update(Route::Plates {
        search: Some("abc".into()),
        page: 1,
    });
    let json = telemetry.to_json();
    let path: Vec<&str> = json
        .split("\"navigation\": [")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .unwrap()
        .split("\"page\": \"")
        .skip(1)
        .filter_map(|p| p.split('"').next())
        .collect();
    assert_eq!(path, ["/cameras", "/cameras/4", "/plates"], "{json}");
}

#[test]
fn saved_state_keeps_the_navigation_text() {
    use iron_engine_ui::core::saved_state::{self, MemoryStore, SaveMode, SaveOutcome};
    let store = MemoryStore::default();
    let saved = {
        let store = store.clone();
        std::thread::spawn(move || {
            let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
            let _entry = router.save_state("nav", 1).unwrap();
            saved_state::open(Some(Arc::new(store)));
            router.push(Route::Camera { id: 5 });
            router.switch_tab(Tab::Plates);
            assert_eq!(saved_state::save(SaveMode::Blocking), SaveOutcome::Written);
            router.read(|nav| nav.save()).unwrap()
        })
        .join()
        .unwrap()
    };
    std::thread::spawn(move || {
        let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
        let built = Rc::new(Cell::new(0));
        let count = Rc::clone(&built);
        let mut view = RouterView::new(router.clone(), move |_: &Route| {
            count.set(count.get() + 1);
            Box::new(FlexContainer::col()) as Box<dyn Widget>
        });
        layout(&mut view);
        let _entry = router.save_state("nav", 1).unwrap();
        saved_state::open(Some(Arc::new(store)));
        assert_eq!(router.read(|nav| nav.save()).unwrap(), saved);
        layout(&mut view);
        assert_eq!(
            router.current(),
            Some(Route::Plates {
                search: None,
                page: 1
            })
        );
        assert_eq!(view.visible_entries(), [top_id(&router)]);
        let _: WidgetId = view.screen_id(top_id(&router)).unwrap();
    })
    .join()
    .unwrap();
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_hooks_read_the_url_and_open_links() {
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let hooks = router.mcp_hooks(vec![("/cameras".into(), "Cameras".into())]);
    let current = hooks.current_page.clone().unwrap();
    let navigate = hooks.navigate.clone().unwrap();
    assert_eq!(current(), "/cameras");
    assert!(navigate("/cameras/12"));
    assert_eq!(current(), "/cameras/12");
    assert!(navigate("app://plates?search=a%20b"));
    assert_eq!(current(), "/plates?search=a+b");
    assert!(!navigate("/nowhere/at/all"));
    assert_eq!(hooks.pages.len(), 1);
}

/// A screen that takes its scroll state from the entry finds its place
/// again when the entry's screen is built a second time (Forward after
/// Back; a hidden screen dropped for the budget). Another entry of the same
/// route starts at the top, and what the navigation forgot is not kept.
#[test]
fn an_entry_keeps_its_scroll_while_the_navigation_remembers_it() {
    use iron_engine_ui::prelude::ScrollState;

    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let built: Rc<RefCell<Vec<ScrollState>>> = Rc::default();
    let log = Rc::clone(&built);
    let mut view = RouterView::new(router.clone(), move |_route: &Route| {
        log.borrow_mut().push(iron_router::ui::entry_scroll("list"));
        Box::new(FlexContainer::col()) as Box<dyn Widget>
    });
    let last = |built: &Rc<RefCell<Vec<ScrollState>>>| built.borrow().last().cloned().unwrap();
    view.sync();
    router.push(Route::Camera { id: 1 });
    view.sync();
    last(&built).store(0.0, 240.0);
    assert_eq!(view.kept_scrolls(), 2);

    // Back drops the detail's screen; Forward builds it again.
    router.history_back();
    view.sync();
    assert_eq!(view.kept_scrolls(), 2, "Forward can still show it");
    router.history_forward();
    view.sync();
    assert_eq!(built.borrow().len(), 3, "the screen was built again");
    assert_eq!(last(&built).offset(), 240.0, "where the user left it");

    // The same route opened again is another entry: it starts at the top,
    // and the entry no Back or Forward reaches is forgotten.
    router.history_back();
    router.push(Route::Camera { id: 1 });
    view.sync();
    assert_eq!(last(&built).offset(), 0.0);
    assert_eq!(view.kept_scrolls(), 2);

    // Outside a screen of the view there is nothing to keep.
    assert_eq!(iron_router::ui::entry_scroll("list").offset(), 0.0);
    assert_eq!(view.kept_scrolls(), 2);
}

/// The hooks give the whole navigation, not only the page on top: a state
/// captured through the MCP goes back to the same screens and history.
#[cfg(feature = "mcp")]
#[test]
fn mcp_hooks_capture_and_restore_the_whole_navigation() {
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let hooks = router.mcp_hooks(Vec::new());
    let state = hooks.navigation_state.clone().unwrap();
    router.push(Route::Camera { id: 12 });
    let kept = (state.capture)().unwrap();

    router.pop();
    router.push(Route::Camera { id: 3 });
    assert_eq!(router.current_url().as_deref(), Some("/cameras/3"));
    assert_ne!((state.capture)().unwrap(), kept);

    assert!((state.restore)(&kept));
    assert_eq!(router.current_url().as_deref(), Some("/cameras/12"));
    assert_eq!((state.capture)().unwrap(), kept, "entries and history");
    router.pop();
    assert_eq!(router.current_url().as_deref(), Some("/cameras"));

    // A text that is not a navigation of these routes changes nothing.
    assert!(!(state.restore)("not a navigation"));
    assert_eq!(router.current_url().as_deref(), Some("/cameras"));
}

/// Each entry has its own owner. The screen finds its route, its
/// entry id and the view's context, and what it created goes with the entry.
#[test]
fn each_entry_owns_its_state_and_reads_the_route_by_context() {
    use iron_engine_ui::core::graph::{use_context, Signal};

    #[derive(Clone, Debug, PartialEq)]
    struct Store(&'static str);

    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    type Seen = Vec<(Route, Option<Store>, Signal<u32>)>;
    let seen: Rc<RefCell<Seen>> = Rc::default();
    let log = Rc::clone(&seen);
    let mut view = RouterView::new(router.clone(), move |_route: &Route| {
        let route = use_context::<Route>().unwrap();
        let entry = use_context::<iron_router::EntryId>();
        assert!(entry.is_some());
        // State the screen creates belongs to the entry.
        let state = Signal::new(7_u32);
        log.borrow_mut()
            .push((route, use_context::<Store>(), state));
        Box::new(FlexContainer::col()) as Box<dyn Widget>
    })
    .with_context(Store("app"));
    layout(&mut view);
    router.push(Route::Camera { id: 1 });
    view.sync();
    {
        let seen = seen.borrow();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].0, Route::Cameras);
        assert_eq!(seen[1].0, Route::Camera { id: 1 });
        assert_eq!(seen[1].1, Some(Store("app")));
    }
    let camera_state = seen.borrow()[1].2;
    assert!(camera_state.is_alive());
    router.pop();
    view.sync();
    assert!(!camera_state.is_alive(), "popped entry: its state is gone");
    assert!(
        seen.borrow()[0].2.is_alive(),
        "the entry below keeps its state"
    );
    drop(view);
    assert!(!seen.borrow()[0].2.is_alive(), "the view owns every entry");
}

/// A parked screen that shows again (back, or a tab switch) gets its layout
/// back: the same rectangles as before it was hidden. It used to come back
/// with the sizes of the screen shown in its place (same shape, same layout
/// slots): the retained record took the slots for its own.
#[test]
fn a_screen_shown_again_keeps_its_layout() {
    shown_again(true);
}

#[test]
fn a_screen_shown_again_keeps_its_layout_without_motion() {
    shown_again(false);
}

fn shown_again(motion: bool) {
    use iron_engine_ui::prelude::{ButtonVariant, Md3Button, WinitApp};
    use std::collections::HashMap;
    // The host's clock: `std` natively, the engine's own on the web (where
    // `std::time::Instant` is not available).
    use iron_engine_ui::window::HostInstant as Instant;
    use std::time::Duration;

    type Ids = Rc<RefCell<HashMap<String, Vec<WidgetId>>>>;
    let ids: Ids = Rc::default();
    let seen = Rc::clone(&ids);
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let view = RouterView::new(router.clone(), move |route: &Route| {
        let mut col = FlexContainer::col();
        let mut buttons = Vec::new();
        for label in ["Abrir mensagem 7", "Abrir mensagem 42"] {
            let button = Md3Button::new(format!("{label} {route:?}"), ButtonVariant::Tonal);
            buttons.push(button.id);
            col.add_child(button);
        }
        seen.borrow_mut().insert(format!("{route:?}"), buttons);
        Box::new(col) as Box<dyn Widget>
    })
    .with_motion(motion);
    let mut app = WinitApp::new("re-show", 412, 900).with_root(view);
    let mut now = Instant::now();
    let mut settle = |app: &mut WinitApp| {
        for _ in 0..120 {
            now += Duration::from_millis(16);
            let busy = app.step_frame_with_now(now).1;
            assert!(app.build_main_scene(412, 900));
            if !busy {
                break;
            }
        }
    };
    settle(&mut app);
    let cameras = ids.borrow()["Cameras"].clone();
    let rects = |app: &WinitApp| -> Vec<_> {
        cameras
            .iter()
            .map(|id| app.widget_rect(*id).unwrap_or_default())
            .collect()
    };
    let before = rects(&app);
    assert!(
        before.iter().all(|r| r.width > 0.0 && r.height > 0.0),
        "{before:?}"
    );
    // Still the same after more frames and a resize-free relayout.
    settle(&mut app);
    for _ in 0..3 {
        assert!(app.build_main_scene(412, 900));
    }
    assert_eq!(rects(&app), before, "stable at rest");

    // Push then back: the cameras screen was parked and shows again.
    router.push(Route::Camera { id: 7 });
    settle(&mut app);
    router.back();
    settle(&mut app);
    assert_eq!(rects(&app), before, "after back");

    // A tab switch away and back parks and shows it again too.
    router.switch_tab(Tab::Plates);
    settle(&mut app);
    router.switch_tab(Tab::Cameras);
    settle(&mut app);
    assert_eq!(rects(&app), before, "after a tab switch");
}
