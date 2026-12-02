#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The navigator without UI — guards, diffs, the back gesture,
//! typed results, deep links, the handle and events.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::{Route, Tab};
use iron_router::{
    ActionError, Decision, NavAction, NavCause, NavEventKind, NavHandle, NavOutcome, Navigator,
    Transition,
};

#[derive(Debug, Default)]
struct App {
    logged_in: bool,
    unsaved: bool,
}

fn requires_login(t: &Transition<'_, Route>, app: &App) -> Decision<Route> {
    match t.to {
        Some(Route::Login) | None => Decision::Allow,
        Some(_) if app.logged_in => Decision::Allow,
        Some(_) => Decision::Redirect(Route::Login),
    }
}

fn confirm_discard(t: &Transition<'_, Route>, app: &App) -> Decision<Route> {
    match t.from {
        Some(Route::Edit { .. }) if app.unsaved => t.pending(),
        _ => Decision::Allow,
    }
}

fn navigator(logged_in: bool) -> Navigator<Route, App> {
    let root = if logged_in {
        Route::Cameras
    } else {
        Route::Login
    };
    Navigator::builder(
        root,
        App {
            logged_in,
            unsaved: false,
        },
    )
    .guard_named("requires_login", requires_login)
    .leave_guard_named("confirm_discard", confirm_discard)
    .build()
}

fn changed(outcome: NavOutcome<Route>) -> iron_router::NavDiff<Route> {
    match outcome {
        NavOutcome::Changed(diff) => diff,
        other => panic!("expected a change, got {other:?}"),
    }
}

fn stack(nav: &Navigator<Route, App>) -> Vec<Route> {
    nav.state()
        .active_stack()
        .unwrap()
        .entries()
        .iter()
        .map(|e| e.route().clone())
        .collect()
}

#[test]
fn login_deep_link_unsaved_back_and_logout() {
    let mut nav = navigator(false);

    // 1. Deep link while logged out: the guard redirects to the login.
    // The login is already the screen shown, so the redirected
    // deep link changes nothing; the redirect is still reported.
    assert_eq!(
        nav.open_url("app://cameras/12").unwrap(),
        NavOutcome::Unchanged
    );
    assert_eq!(nav.current(), Some(&Route::Login));
    let redirect = nav
        .events()
        .find(|e| e.kind == NavEventKind::Redirected)
        .unwrap();
    assert_eq!(redirect.guard, Some("requires_login"));
    assert_eq!(redirect.to, Some(Route::Login));

    // 2. Log in: the login itself stays allowed; the link now opens its stack.
    assert_eq!(
        nav.update_ctx(|app| app.logged_in = true),
        NavOutcome::Unchanged
    );
    let diff = changed(nav.open_url("app://cameras/12").unwrap());
    assert_eq!(stack(&nav), [Route::Cameras, Route::Camera { id: 12 }]);
    assert_eq!(nav.state().active_tab(), Some(Tab::Cameras));
    let created: Vec<Route> = diff.created.iter().map(|e| e.route().clone()).collect();
    assert_eq!(created, [Route::Cameras, Route::Camera { id: 12 }]);
    let shown: Vec<Route> = diff.shown.iter().map(|e| e.route().clone()).collect();
    assert_eq!(shown, [Route::Camera { id: 12 }]);
    assert_eq!(diff.removed.len(), 1, "the login entry is gone");

    // 3. Edit with unsaved changes: back waits for the user.
    changed(nav.push(Route::Edit { id: 12 }));
    nav.update_ctx(|app| app.unsaved = true);
    let NavOutcome::Pending(token) = nav.back() else {
        panic!("expected pending");
    };
    assert_eq!(nav.pending(), Some(token));
    assert_eq!(
        nav.current(),
        Some(&Route::Edit { id: 12 }),
        "nothing moved yet"
    );
    assert_eq!(
        nav.resolve(token, Decision::Block),
        Ok(NavOutcome::Blocked {
            guard: "confirm_discard"
        })
    );
    assert_eq!(nav.current(), Some(&Route::Edit { id: 12 }));
    assert!(nav.resolve(token, Decision::Allow).is_err(), "token used");
    let NavOutcome::Pending(token) = nav.back() else {
        panic!("expected pending");
    };
    let diff = changed(nav.resolve(token, Decision::Allow).unwrap());
    assert_eq!(diff.cause, NavCause::Pop);
    assert_eq!(nav.current(), Some(&Route::Camera { id: 12 }));
    nav.update_ctx(|app| app.unsaved = false);

    // 4. Logout: the protected screen goes back to the login.
    let diff = changed(nav.update_ctx(|app| app.logged_in = false));
    assert_eq!(diff.cause, NavCause::Reset);
    assert_eq!(nav.current(), Some(&Route::Login));
    assert_eq!(nav.state().stacks().len(), 1);
    assert_eq!(nav.back(), NavOutcome::ExitApp, "back at the root");
}

#[test]
fn diff_lists_created_removed_shown_and_hidden() {
    let mut nav = navigator(true);
    let diff = changed(nav.push(Route::Camera { id: 1 }));
    assert_eq!(diff.cause, NavCause::Push);
    assert_eq!(diff.created.len(), 1);
    assert_eq!(diff.shown[0].route(), &Route::Camera { id: 1 });
    assert_eq!(diff.hidden[0].route(), &Route::Cameras);
    assert!(diff.removed.is_empty());

    // A modal keeps the screen below visible.
    let diff = changed(nav.push(Route::Filter));
    assert_eq!(diff.cause, NavCause::Present);
    assert!(diff.hidden.is_empty());
    let diff = changed(nav.back());
    assert_eq!(diff.cause, NavCause::Dismiss);
    assert_eq!(diff.removed[0].route(), &Route::Filter);

    let diff = changed(nav.switch_tab(Tab::Plates));
    assert_eq!(diff.cause, NavCause::SwitchTab);
    assert_eq!(diff.hidden[0].route(), &Route::Camera { id: 1 });
    assert!(diff.removed.is_empty(), "the other tab stays alive");
    assert_eq!(nav.switch_tab(Tab::Plates), NavOutcome::Unchanged);

    assert_eq!(
        nav.pop_to_root(),
        NavOutcome::Unchanged,
        "already at the root"
    );
    assert_eq!(nav.dismiss(), NavOutcome::Refused(ActionError::NoModal));
    assert_eq!(
        nav.reset(vec![]),
        NavOutcome::Refused(ActionError::EmptyReset)
    );
}

#[test]
fn redirects_stop_at_the_limit() {
    fn ping_pong(t: &Transition<'_, Route>, _: &()) -> Decision<Route> {
        match t.to {
            Some(Route::Login) => Decision::Redirect(Route::Cameras),
            Some(Route::Cameras) => Decision::Redirect(Route::Login),
            _ => Decision::Allow,
        }
    }
    let mut nav = Navigator::builder(
        Route::Plates {
            search: None,
            page: 1,
        },
        (),
    )
    .guard_named("ping_pong", ping_pong)
    .redirect_limit(3)
    .build();
    assert_eq!(
        nav.push(Route::Login),
        NavOutcome::RedirectLoop { guard: "ping_pong" }
    );
    assert_eq!(
        nav.events()
            .filter(|e| e.kind == NavEventKind::Redirected)
            .count(),
        3
    );
    assert!(nav.events().any(|e| e.kind == NavEventKind::RedirectLimit));
    assert_eq!(
        nav.current(),
        Some(&Route::Plates {
            search: None,
            page: 1
        })
    );
}

#[test]
fn guard_names_default_to_the_function_type() {
    let mut nav = Navigator::builder(Route::Cameras, App::default())
        .guard(requires_login)
        .build();
    let NavOutcome::Changed(_) = nav.push(Route::Camera { id: 1 }) else {
        panic!()
    };
    let event = nav
        .events()
        .find(|e| e.kind == NavEventKind::Redirected)
        .unwrap();
    assert!(event.guard.unwrap().ends_with("requires_login"));
}

#[test]
fn a_new_request_replaces_a_pending_one() {
    let mut nav = navigator(true);
    nav.push(Route::Edit { id: 3 });
    nav.update_ctx(|app| app.unsaved = true);
    let NavOutcome::Pending(first) = nav.back() else {
        panic!()
    };
    changed(nav.push(Route::Camera { id: 4 }));
    assert_eq!(nav.pending(), None);
    assert!(nav.resolve(first, Decision::Allow).is_err());
    // A pending answered with a redirect.
    nav.pop();
    let NavOutcome::Pending(token) = nav.back() else {
        panic!()
    };
    changed(
        nav.resolve(token, Decision::Redirect(Route::Login))
            .unwrap(),
    );
    assert_eq!(nav.current(), Some(&Route::Login));
}

#[test]
fn back_gesture_previews_then_commits_or_cancels() {
    let mut nav = navigator(true);
    assert_eq!(nav.begin_back(), None, "nothing to go back to");
    nav.push(Route::Camera { id: 1 });
    let gesture = nav.begin_back().unwrap();
    assert_eq!(gesture.from.route(), &Route::Camera { id: 1 });
    assert_eq!(gesture.to.unwrap().route(), &Route::Cameras);
    assert!(!gesture.guarded);
    assert_eq!(
        nav.current(),
        Some(&Route::Camera { id: 1 }),
        "preview only"
    );
    nav.cancel();
    assert_eq!(nav.commit(), NavOutcome::Unchanged, "cancelled");
    assert_eq!(nav.current(), Some(&Route::Camera { id: 1 }));

    nav.begin_back().unwrap();
    changed(nav.commit());
    assert_eq!(nav.current(), Some(&Route::Cameras));

    // A gesture becomes stale when the state changes before the commit.
    nav.push(Route::Camera { id: 2 });
    nav.begin_back().unwrap();
    nav.push(Route::Camera { id: 3 });
    assert_eq!(nav.commit(), NavOutcome::Unchanged);

    // Over a modal, the gesture closes the modal.
    nav.push(Route::Filter);
    let gesture = nav.begin_back().unwrap();
    assert_eq!(gesture.from.route(), &Route::Filter);
    assert_eq!(gesture.to.unwrap().route(), &Route::Camera { id: 3 });

    // A leave guard that would not allow it marks the gesture.
    nav.dismiss();
    nav.push(Route::Edit { id: 3 });
    nav.update_ctx(|app| app.unsaved = true);
    assert!(nav.begin_back().unwrap().guarded);
    assert!(matches!(nav.commit(), NavOutcome::Pending(_)));
}

#[test]
fn typed_results_reach_the_opener() {
    let mut nav = navigator(true);
    let got: Rc<RefCell<Vec<Option<u32>>>> = Rc::default();

    let sink = Rc::clone(&got);
    nav.push_for(Route::Filter, move |value: Option<u32>| {
        sink.borrow_mut().push(value)
    });
    assert_eq!(
        nav.current(),
        Some(&Route::Filter),
        "a modal route presents"
    );
    changed(nav.pop_with(7_u32));
    assert_eq!(*got.borrow(), [Some(7)]);

    // Closed without a value: `None`.
    let sink = Rc::clone(&got);
    nav.push_for(Route::Camera { id: 1 }, move |value: Option<u32>| {
        sink.borrow_mut().push(value)
    });
    nav.back();
    assert_eq!(*got.borrow(), [Some(7), None]);

    // A value of another type arrives as `None`.
    let sink = Rc::clone(&got);
    nav.push_for(Route::Camera { id: 2 }, move |value: Option<u32>| {
        sink.borrow_mut().push(value)
    });
    changed(nav.pop_with("text"));
    assert_eq!(*got.borrow(), [Some(7), None, None]);

    // At the root pop_with is refused.
    assert_eq!(
        nav.pop_with(1_u32),
        NavOutcome::Refused(ActionError::AtRoot)
    );
}

#[test]
fn open_url_builds_the_stack_and_can_be_overridden() {
    let mut nav = navigator(true);
    changed(nav.open_url("/cameras/5/edit").unwrap());
    assert_eq!(
        stack(&nav),
        [
            Route::Cameras,
            Route::Camera { id: 5 },
            Route::Edit { id: 5 }
        ]
    );
    changed(nav.open_url("/plates?search=abc").unwrap());
    assert_eq!(nav.state().active_tab(), Some(Tab::Plates));
    assert_eq!(nav.state().stacks().len(), 2, "the cameras tab is kept");
    changed(nav.open_url("/plates/filter").unwrap());
    assert_eq!(nav.state().modals().len(), 1, "a modal route presents");
    assert!(nav.open_url("/nowhere").is_err());

    let mut flat = Navigator::builder(Route::Cameras, App::default())
        .stack_for(|route: &Route| vec![route.clone()])
        .build();
    changed(flat.open_url("/cameras/5/edit").unwrap());
    assert_eq!(stack(&flat), [Route::Edit { id: 5 }]);
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn handle_queues_from_other_threads_and_wakes() {
    fn assert_send_clone<T: Send + Sync + Clone>() {}
    assert_send_clone::<NavHandle<Route>>();

    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&wakes);
    let mut nav = Navigator::builder(
        Route::Cameras,
        App {
            logged_in: true,
            unsaved: false,
        },
    )
    .waker(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    })
    .build();
    let handle = nav.handle();
    let worker = handle.clone();
    std::thread::spawn(move || {
        assert!(worker.push(Route::Camera { id: 1 }));
        assert!(worker.open_url("/plates"));
        assert!(worker.open_url("not a url"));
        assert!(worker.back());
    })
    .join()
    .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 4);
    assert_eq!(
        nav.current(),
        Some(&Route::Cameras),
        "nothing runs before drain"
    );
    let outcomes = nav.drain();
    assert_eq!(outcomes.len(), 4);
    assert!(matches!(outcomes[0], NavOutcome::Changed(_)));
    assert!(matches!(outcomes[1], NavOutcome::Changed(_)));
    assert_eq!(outcomes[2], NavOutcome::Unchanged);
    assert_eq!(outcomes[3], NavOutcome::ExitApp);
    assert!(nav.drain().is_empty());
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn pending_guard_resolved_through_the_handle() {
    let mut nav = navigator(true);
    nav.push(Route::Edit { id: 1 });
    nav.update_ctx(|app| app.unsaved = true);
    let NavOutcome::Pending(token) = nav.back() else {
        panic!()
    };
    let handle = nav.handle();
    std::thread::spawn(move || handle.resolve(token, Decision::Allow))
        .join()
        .unwrap();
    let outcomes = nav.drain();
    assert!(matches!(outcomes[..], [NavOutcome::Changed(_)]));
    assert_eq!(nav.current(), Some(&Route::Cameras));
}

#[test]
fn events_keep_the_last_ones_and_reach_listeners() {
    let mut nav = Navigator::builder(
        Route::Cameras,
        App {
            logged_in: true,
            unsaved: false,
        },
    )
    .event_capacity(3)
    .build();
    let seen: Rc<RefCell<Vec<NavCause>>> = Rc::default();
    let sink = Rc::clone(&seen);
    let id = nav.subscribe(move |event| sink.borrow_mut().push(event.cause));
    for n in 0..5 {
        nav.push(Route::Camera { id: n });
    }
    let seqs: Vec<u64> = nav.events().map(|e| e.seq).collect();
    assert_eq!(seqs, [2, 3, 4]);
    assert_eq!(seen.borrow().len(), 5);
    let last = nav.events().last().unwrap();
    assert_eq!(last.from, Some(Route::Camera { id: 3 }));
    assert_eq!(last.to, Some(Route::Camera { id: 4 }));
    assert_eq!(last.kind, NavEventKind::Committed);
    assert!(nav.unsubscribe(id));
    assert!(!nav.unsubscribe(id));
    nav.pop();
    assert_eq!(seen.borrow().len(), 5);
}

#[test]
fn timeline_and_restore_through_the_navigator() {
    let mut nav = navigator(true);
    nav.push(Route::Camera { id: 1 });
    nav.switch_tab(Tab::Plates);
    let diff = changed(nav.history_back());
    assert_eq!(diff.cause, NavCause::Traverse);
    assert_eq!(nav.current(), Some(&Route::Camera { id: 1 }));
    changed(nav.history_forward());
    assert_eq!(nav.history_forward(), NavOutcome::Unchanged);

    let saved = nav.save();
    let mut other = navigator(true);
    let (outcome, dropped) = other.restore(&saved).unwrap();
    assert_eq!(dropped, 0);
    let NavOutcome::Rebuild(diff) = outcome else {
        panic!()
    };
    assert_eq!(diff.cause, NavCause::Restore);
    assert_eq!(other.save(), saved);
    assert_eq!(
        other.apply(NavAction::Dismiss),
        NavOutcome::Refused(ActionError::NoModal)
    );
}

/// A screen with unsaved changes holds the exit on every path,
/// the timeline (`history_back`/`history_forward`) and `pop_with` included.
#[test]
fn timeline_and_pop_with_run_the_leave_guards() {
    let mut nav = navigator(true);
    changed(nav.push(Route::Edit { id: 3 }));
    nav.update_ctx(|app| app.unsaved = true);

    // history_back waits for the user; Block keeps the screen.
    let NavOutcome::Pending(token) = nav.history_back() else {
        panic!("history_back must ask the leave guard");
    };
    assert_eq!(nav.current(), Some(&Route::Edit { id: 3 }));
    assert_eq!(
        nav.resolve(token, Decision::Block),
        Ok(NavOutcome::Blocked {
            guard: "confirm_discard"
        })
    );
    assert_eq!(nav.current(), Some(&Route::Edit { id: 3 }));
    let NavOutcome::Pending(token) = nav.history_back() else {
        panic!("expected pending");
    };
    let diff = changed(nav.resolve(token, Decision::Allow).unwrap());
    assert_eq!(diff.cause, NavCause::Traverse);
    assert_eq!(nav.current(), Some(&Route::Cameras));

    // Forward leaves `Cameras`, which has nothing unsaved.
    let diff = changed(nav.history_forward());
    assert_eq!(diff.cause, NavCause::Traverse);
    assert_eq!(nav.current(), Some(&Route::Edit { id: 3 }));
    // And going forward away from the edit screen is guarded too.
    nav.update_ctx(|app| app.unsaved = false);
    changed(nav.history_back());
    nav.update_ctx(|app| app.unsaved = true);
    assert_eq!(
        nav.current(),
        Some(&Route::Cameras),
        "the guard only asks when the edit screen leaves"
    );

    // pop_with asks the leave guard before the value is delivered.
    let got: Rc<RefCell<Vec<Option<u32>>>> = Rc::default();
    let sink = Rc::clone(&got);
    nav.push_for(Route::Edit { id: 4 }, move |value: Option<u32>| {
        sink.borrow_mut().push(value)
    });
    let NavOutcome::Pending(token) = nav.pop_with(5_u32) else {
        panic!("pop_with must ask the leave guard");
    };
    assert!(got.borrow().is_empty(), "nothing delivered while pending");
    assert_eq!(nav.current(), Some(&Route::Edit { id: 4 }));
    assert_eq!(
        nav.resolve(token, Decision::Block),
        Ok(NavOutcome::Blocked {
            guard: "confirm_discard"
        })
    );
    assert!(
        got.borrow().is_empty(),
        "a blocked pop_with delivers nothing"
    );
    assert_eq!(nav.current(), Some(&Route::Edit { id: 4 }));
    let NavOutcome::Pending(token) = nav.pop_with(6_u32) else {
        panic!("expected pending");
    };
    let diff = changed(nav.resolve(token, Decision::Allow).unwrap());
    assert_eq!(diff.cause, NavCause::Pop);
    assert_eq!(*got.borrow(), [Some(6)]);
    assert_eq!(nav.current(), Some(&Route::Cameras));
}

/// The timeline runs the enter guards of the route it shows.
#[test]
fn timeline_runs_the_enter_guards() {
    let mut nav = Navigator::builder(Route::Cameras, App::default())
        .guard_named(
            "camera_locked",
            |t: &Transition<'_, Route>, app: &App| match t.to {
                Some(Route::Camera { .. }) if app.unsaved => Decision::Block,
                _ => Decision::Allow,
            },
        )
        .build();
    changed(nav.push(Route::Camera { id: 1 }));
    changed(nav.history_back());
    assert_eq!(
        nav.update_ctx(|app| app.unsaved = true),
        NavOutcome::Unchanged
    );
    assert_eq!(
        nav.history_forward(),
        NavOutcome::Blocked {
            guard: "camera_locked"
        }
    );
    assert_eq!(nav.current(), Some(&Route::Cameras));
    assert!(nav.state().can_history_forward(), "a blocked step stays");
}

/// A timeline with nowhere to go asks no guard.
#[test]
fn timeline_ends_ask_no_guard() {
    let mut nav = navigator(true);
    changed(nav.push(Route::Edit { id: 3 }));
    nav.update_ctx(|app| app.unsaved = true);
    assert_eq!(nav.history_forward(), NavOutcome::Unchanged);
    assert_eq!(nav.pending(), None);
}
