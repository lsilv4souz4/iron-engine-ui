#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! What the UI binding needs from the core — routes updated in
//! place, showing a route in its own tab, tab roots from the builder, a
//! waker set after the build and a timeline that can start over.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::{Route, Tab};
use iron_router::{NavAction, NavCause, NavOutcome, Navigator};

fn changed(outcome: NavOutcome<Route>) -> iron_router::NavDiff<Route> {
    match outcome {
        NavOutcome::Changed(diff) => diff,
        other => panic!("expected a change, got {other:?}"),
    }
}

fn nav() -> Navigator<Route, ()> {
    Navigator::builder(Route::Cameras, ()).build()
}

#[test]
fn update_keeps_the_entry_and_the_timeline_brings_the_old_route_back() {
    let mut nav = nav();
    changed(nav.push(Route::Camera { id: 1 }));
    let id = nav.state().top().unwrap().id();
    let diff = changed(nav.update(Route::Camera { id: 2 }));
    assert_eq!(diff.cause, NavCause::Update);
    assert!(diff.created.is_empty() && diff.removed.is_empty());
    assert!(diff.shown.is_empty() && diff.hidden.is_empty());
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].id(), id, "same entry");
    assert_eq!(diff.updated[0].route(), &Route::Camera { id: 2 });
    assert_eq!(nav.state().top().unwrap().id(), id);
    assert_eq!(nav.update(Route::Camera { id: 2 }), NavOutcome::Unchanged);

    // The timeline restores the old route on the same entry.
    let diff = changed(nav.history_back());
    assert_eq!(diff.cause, NavCause::Traverse);
    assert!(diff.created.is_empty() && diff.removed.is_empty());
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].route(), &Route::Camera { id: 1 });
    assert_eq!(nav.state().top().unwrap().id(), id);
    // And through apply.
    let diff = changed(nav.apply(NavAction::Update(Route::Camera { id: 3 })));
    assert_eq!(diff.cause, NavCause::Update);
}

#[test]
fn navigate_shows_a_route_on_its_own_tab() {
    let mut nav = nav();
    // Another tab without a stack: it starts with the route.
    let plates = Route::Plates {
        search: Some("abc".into()),
        page: 2,
    };
    let diff = changed(nav.navigate(plates.clone()));
    assert_eq!(diff.cause, NavCause::SwitchTab);
    assert_eq!(nav.state().active_tab(), Some(Tab::Plates));
    assert_eq!(nav.state().active_stack().unwrap().entries().len(), 1);
    assert_eq!(nav.current(), Some(&plates));

    // Back to the first tab: the route is pushed on its stack.
    let diff = changed(nav.navigate(Route::Camera { id: 3 }));
    assert_eq!(diff.cause, NavCause::SwitchTab);
    assert_eq!(nav.state().active_tab(), Some(Tab::Cameras));
    let routes: Vec<Route> = nav
        .state()
        .active_stack()
        .unwrap()
        .entries()
        .iter()
        .map(|e| e.route().clone())
        .collect();
    assert_eq!(routes, [Route::Cameras, Route::Camera { id: 3 }]);

    // Already on top: nothing.
    assert_eq!(nav.navigate(Route::Camera { id: 3 }), NavOutcome::Unchanged);
    // The same tab: a push.
    let diff = changed(nav.navigate(Route::Camera { id: 4 }));
    assert_eq!(diff.cause, NavCause::Push);
    // Another tab whose top is the route: only the switch.
    let diff = changed(nav.navigate(plates.clone()));
    assert_eq!(diff.cause, NavCause::SwitchTab);
    assert_eq!(nav.state().active_stack().unwrap().entries().len(), 1);
    // A modal route presents.
    let diff = changed(nav.navigate(Route::Filter));
    assert_eq!(diff.cause, NavCause::Present);
    // A tab change closes the modal layer.
    changed(nav.navigate(Route::Camera { id: 4 }));
    assert!(nav.state().modals().is_empty());
}

#[test]
fn the_builder_gives_roots_to_tabs_the_routes_cannot_build() {
    let mut nav = Navigator::builder(Route::Cameras, ())
        .tab_root(|tab| match tab {
            Tab::Plates => Some(Route::Plates {
                search: Some("first".into()),
                page: 1,
            }),
            Tab::Cameras => None,
        })
        .build();
    changed(nav.switch_tab(Tab::Plates));
    assert_eq!(
        nav.current(),
        Some(&Route::Plates {
            search: Some("first".into()),
            page: 1
        })
    );
}

#[test]
fn a_waker_set_after_the_build_hears_the_handle() {
    let mut nav = nav();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    nav.set_waker(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    let handle = nav.handle();
    assert!(handle.push(Route::Camera { id: 1 }));
    assert!(handle.history_back());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let outcomes = nav.drain();
    assert_eq!(outcomes.len(), 2);
    assert_eq!(nav.current(), Some(&Route::Cameras));
}

#[test]
fn the_timeline_can_start_over() {
    let mut nav = nav();
    changed(nav.push(Route::Camera { id: 1 }));
    assert!(nav.state().can_history_back());
    nav.clear_history();
    assert!(!nav.state().can_history_back());
    assert!(!nav.state().can_history_forward());
    assert_eq!(nav.history_back(), NavOutcome::Unchanged);
    assert_eq!(nav.current(), Some(&Route::Camera { id: 1 }));
}

/// A restored navigation keeps the builder's timeline limit.
#[test]
fn restore_keeps_the_timeline_limit() {
    let mut nav = Navigator::builder(Route::Cameras, ())
        .timeline_limit(2)
        .build();
    assert_eq!(nav.state().timeline_limit(), 2);
    changed(nav.push(Route::Camera { id: 1 }));
    let text = nav.save();
    let mut other = Navigator::builder(Route::Cameras, ())
        .timeline_limit(2)
        .build();
    other.restore(&text).unwrap();
    assert_eq!(other.state().timeline_limit(), 2);
    for id in 2..6 {
        changed(other.push(Route::Camera { id }));
    }
    let mut steps = 0;
    while matches!(other.history_back(), NavOutcome::Changed(_)) {
        steps += 1;
    }
    assert_eq!(steps, 2);
}
