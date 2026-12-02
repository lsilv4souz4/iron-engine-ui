#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Edges of navigation (guard redirects keep the action, `navigate`
//! closes the modal, `restore` settles typed results, timeline limit,
//! repeated deep links, guard loops).

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Route, Tab};
use iron_router::{Decision, NavAction, NavOutcome, NavState, Navigator, Transition};

fn stack_of(state: &NavState<Route>, tab: Tab) -> Vec<Route> {
    state
        .stacks()
        .iter()
        .find(|s| s.tab() == Some(tab))
        .map(|s| s.entries().iter().map(|e| e.route().clone()).collect())
        .unwrap_or_default()
}

fn plates(search: &str) -> Route {
    Route::Plates {
        search: Some(search.into()),
        page: 1,
    }
}

/// Redirects `from` to `to`, whatever the action.
fn redirect(
    from: Route,
    to: Route,
) -> impl Fn(&Transition<'_, Route>, &()) -> Decision<Route> + 'static {
    move |t, ()| match t.to {
        Some(target) if *target == from => Decision::Redirect(to.clone()),
        _ => Decision::Allow,
    }
}

#[test]
fn timeline_limit_keeps_the_nearest_forward_state() {
    let mut s = NavState::new(Route::Cameras);
    for id in 1..=3 {
        s.apply(NavAction::Push(Route::Camera { id })).unwrap();
    }
    for _ in 0..3 {
        assert!(s.history_back());
    }
    // Forward: Camera 1 (nearest), Camera 2, Camera 3.
    assert_eq!(
        s.history_forward_top().unwrap().route(),
        &Route::Camera { id: 1 }
    );
    s.set_timeline_limit(1);
    assert_eq!(
        s.history_forward_top().unwrap().route(),
        &Route::Camera { id: 1 },
        "the nearest state is the one kept"
    );
    assert_eq!(s.timeline_forward().count(), 1);
}

#[test]
fn restore_settles_open_typed_results() {
    let mut nav = Navigator::builder(Route::Cameras, ()).build();
    let seen: Rc<RefCell<Vec<Option<u32>>>> = Rc::default();
    let sink = Rc::clone(&seen);
    assert!(matches!(
        nav.push_for(Route::Camera { id: 1 }, move |v: Option<u32>| sink
            .borrow_mut()
            .push(v)),
        NavOutcome::Changed(_)
    ));
    // The saved state has an entry with the id of the one that opened the
    // typed result (#1): the old callback must not stay attached to it.
    let mut other = Navigator::builder(Route::Cameras, ()).build();
    other.push(Route::Camera { id: 9 });
    nav.restore(&other.save()).unwrap();
    assert_eq!(*seen.borrow(), [None], "the callback is called with None");
    nav.pop_with(5u32);
    assert_eq!(*seen.borrow(), [None], "the old callback is gone");
}

#[test]
fn restore_settles_a_pending_typed_result() {
    let mut nav = Navigator::builder(Route::Cameras, ())
        .guard(|t: &Transition<'_, Route>, ()| match t.to {
            Some(Route::Camera { .. }) => t.pending(),
            _ => Decision::Allow,
        })
        .build();
    let seen: Rc<RefCell<Vec<Option<u32>>>> = Rc::default();
    let sink = Rc::clone(&seen);
    assert!(matches!(
        nav.push_for(Route::Camera { id: 1 }, move |v: Option<u32>| sink
            .borrow_mut()
            .push(v)),
        NavOutcome::Pending(_)
    ));
    let saved = nav.save();
    nav.restore(&saved).unwrap();
    assert_eq!(*seen.borrow(), [None]);
    assert!(nav.pending().is_none());
}

#[test]
fn redirect_of_navigate_goes_to_the_tab_of_the_target() {
    let mut nav = Navigator::builder(Route::Cameras, ())
        .guard(redirect(Route::Camera { id: 7 }, Route::Camera { id: 8 }))
        .build();
    nav.switch_tab(Tab::Plates);
    assert_eq!(nav.state().active_tab(), Some(Tab::Plates));
    assert!(matches!(
        nav.navigate(Route::Camera { id: 7 }),
        NavOutcome::Changed(_)
    ));
    assert_eq!(nav.state().active_tab(), Some(Tab::Cameras));
    assert_eq!(
        stack_of(nav.state(), Tab::Cameras),
        [Route::Cameras, Route::Camera { id: 8 }]
    );
    assert_eq!(stack_of(nav.state(), Tab::Plates).len(), 1, "no stray push");
}

#[test]
fn redirect_of_switch_tab_switches_to_the_tab_of_the_target() {
    let root = Route::Plates {
        search: None,
        page: 1,
    };
    let mut nav = Navigator::builder(Route::Cameras, ())
        .guard(redirect(root, plates("vip")))
        .build();
    assert!(matches!(
        nav.switch_tab(Tab::Plates),
        NavOutcome::Changed(_)
    ));
    assert_eq!(nav.state().active_tab(), Some(Tab::Plates));
    assert_eq!(nav.current(), Some(&plates("vip")));
    assert_eq!(
        stack_of(nav.state(), Tab::Cameras),
        [Route::Cameras],
        "the other tab did not receive the route"
    );
}

#[test]
fn redirect_of_open_url_resets_only_the_target_tab() {
    let mut nav = Navigator::builder(Route::Cameras, ())
        .guard(redirect(Route::Camera { id: 3 }, Route::Camera { id: 9 }))
        .build();
    nav.switch_tab(Tab::Plates);
    nav.push(plates("a"));
    assert_eq!(stack_of(nav.state(), Tab::Plates).len(), 2);
    assert!(matches!(
        nav.open_url("/cameras/3").unwrap(),
        NavOutcome::Changed(_)
    ));
    assert_eq!(nav.state().active_tab(), Some(Tab::Cameras));
    assert_eq!(
        stack_of(nav.state(), Tab::Cameras),
        [Route::Cameras, Route::Camera { id: 9 }]
    );
    assert_eq!(
        stack_of(nav.state(), Tab::Plates).len(),
        2,
        "the other tab keeps its stack"
    );
}

#[test]
fn navigate_in_the_same_tab_closes_the_modal() {
    let mut s = NavState::new(Route::Cameras);
    s.apply(NavAction::Present(Route::Filter)).unwrap();
    assert_eq!(
        s.apply(NavAction::Navigate(Route::Camera { id: 2 })),
        Ok(true)
    );
    assert!(s.modals().is_empty());
    assert_eq!(s.top().unwrap().route(), &Route::Camera { id: 2 });
    assert_eq!(
        stack_of(&s, Tab::Cameras),
        [Route::Cameras, Route::Camera { id: 2 }]
    );

    // The route is already on top of the stack: the modal closes and
    // nothing is pushed twice.
    s.apply(NavAction::Present(Route::Filter)).unwrap();
    assert_eq!(
        s.apply(NavAction::Navigate(Route::Camera { id: 2 })),
        Ok(true)
    );
    assert!(s.modals().is_empty());
    assert_eq!(stack_of(&s, Tab::Cameras).len(), 2);

    // Without a modal, a route already on top changes nothing.
    assert_eq!(
        s.apply(NavAction::Navigate(Route::Camera { id: 2 })),
        Ok(false)
    );
}

#[test]
fn the_same_deep_link_twice_changes_nothing() {
    let mut nav = Navigator::builder(Route::Cameras, ()).build();
    assert!(matches!(
        nav.open_url("/cameras/3").unwrap(),
        NavOutcome::Changed(_)
    ));
    let ids: Vec<_> = nav.state().entries().map(|e| e.id()).collect();
    let version = nav.save();
    assert_eq!(nav.open_url("/cameras/3").unwrap(), NavOutcome::Unchanged);
    let after: Vec<_> = nav.state().entries().map(|e| e.id()).collect();
    assert_eq!(ids, after, "no screen was rebuilt");
    assert_eq!(version, nav.save(), "no timeline entry either");

    // A modal link: the same modal on top is not opened again.
    assert!(matches!(
        nav.open_url("/plates/filter").unwrap(),
        NavOutcome::Changed(_)
    ));
    assert_eq!(
        nav.open_url("/plates/filter").unwrap(),
        NavOutcome::Unchanged
    );
    assert_eq!(nav.state().modals().len(), 1);
}

#[test]
fn a_guard_loop_has_its_own_outcome() {
    let ping_pong = |t: &Transition<'_, Route>, (): &()| match t.to {
        Some(Route::Login) => Decision::Redirect(Route::Cameras),
        Some(Route::Cameras) => Decision::Redirect(Route::Login),
        _ => Decision::Allow,
    };
    let mut nav = Navigator::builder(Route::Camera { id: 1 }, ())
        .guard_named("ping_pong", ping_pong)
        .redirect_limit(3)
        .build();
    assert_eq!(
        nav.push(Route::Login),
        NavOutcome::RedirectLoop { guard: "ping_pong" }
    );
    // A plain refusal stays `Blocked`.
    let mut nav = Navigator::builder(Route::Cameras, ())
        .guard_named("no_login", |t: &Transition<'_, Route>, (): &()| {
            match t.to {
                Some(Route::Login) => Decision::Block,
                _ => Decision::Allow,
            }
        })
        .build();
    assert_eq!(
        nav.push(Route::Login),
        NavOutcome::Blocked { guard: "no_login" }
    );
}
