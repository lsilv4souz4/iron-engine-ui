#![cfg_attr(any(not(feature = "ui"), target_arch = "wasm32"), allow(missing_docs))]
#![cfg(feature = "ui")]
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The view at rest. When a navigation (with its motion, its focus
//! request and its announcement) has finished, nothing asks for a frame or
//! a layout: not the router, not the view, not the host. And a burst of
//! navigations that no layout saw in between does not rebuild the screens
//! that were already there.

mod common;

use std::time::{Duration, Instant};

use common::Route;
use iron_engine_ui::core::accessibility::take_announcements;
use iron_engine_ui::core::interaction::take_deferred_focus_request;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::{ButtonVariant, Md3Button, WinitApp};
use iron_router::ui::{Router, RouterView};
use iron_router::Navigator;

fn screen(route: &Route) -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    for label in ["one", "two"] {
        col.add_child(Md3Button::new(
            format!("{label} {route:?}"),
            ButtonVariant::Tonal,
        ));
    }
    Box::new(col)
}

/// With the transition over, the host asks for no more frames, and the view
/// and the router have nothing to do.
#[test]
fn after_a_navigation_the_view_asks_for_nothing() {
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let view = RouterView::new(router.clone(), screen)
        .with_motion(true)
        .with_title(|route: &Route| format!("{route:?}"));
    let mut app = WinitApp::new("rest", 412, 900).with_root(view);
    let mut now = Instant::now();
    let mut frames = |app: &mut WinitApp, count: usize| -> Vec<bool> {
        (0..count)
            .map(|_| {
                now += Duration::from_millis(16);
                let busy = app.step_frame_with_now(now).1;
                assert!(app.build_main_scene(412, 900), "nothing drawn");
                busy
            })
            .collect()
    };
    // The motion runs for a while, then stops by itself.
    let _ = frames(&mut app, 120);
    router.push(Route::Camera { id: 1 });
    let during = frames(&mut app, 3);
    assert!(
        during.iter().any(|busy| *busy),
        "the transition did not run"
    );
    let _ = frames(&mut app, 200);
    assert!(
        frames(&mut app, 30).iter().all(|busy| !busy),
        "still asking for frames after the transition"
    );
    assert!(!router.has_work(), "the router still has work");
    // The focus request and the announcement were one-shot.
    let _ = take_deferred_focus_request();
    let _ = take_announcements();
    let _ = frames(&mut app, 30);
    assert!(take_announcements().is_empty(), "announced again at rest");
    assert_eq!(
        take_deferred_focus_request(),
        None,
        "asked for focus at rest"
    );
}

/// More navigations than the view queues (64) between two layouts used
/// to clear the queue and rebuild every screen, losing their state.
#[test]
fn a_burst_of_navigations_keeps_the_screens_already_built() {
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let mut view = RouterView::new(router.clone(), screen).with_hidden_limit(usize::MAX);
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(412.0, 900.0);
    view.layout(&mut engine, &ctx);
    let first = router
        .read(|nav| nav.state().top().map(|entry| entry.id()))
        .flatten()
        .unwrap();
    let first_screen = view.screen_id(first).unwrap();
    for id in 0..80 {
        router.push(Route::Camera { id });
    }
    view.layout(&mut engine, &ctx);
    assert_eq!(router.current(), Some(Route::Camera { id: 79 }));
    assert_eq!(
        view.screen_id(first),
        Some(first_screen),
        "the overflow rebuilt a screen that was already there"
    );
}
