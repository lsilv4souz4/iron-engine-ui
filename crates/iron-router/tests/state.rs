#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Navigation state, every action and its edges, the timeline and
//! the saved text.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use common::{Route, Tab};
use iron_router::{ActionError, NavAction, NavState, RestoreError, Routable};

fn routes(state: &NavState<Route>) -> Vec<Route> {
    state
        .active_stack()
        .unwrap()
        .entries()
        .iter()
        .map(|e| e.route().clone())
        .collect()
}

fn top(state: &NavState<Route>) -> Route {
    state.top().unwrap().route().clone()
}

#[test]
fn hand_written_route_round_trips() {
    for route in [
        Route::Login,
        Route::Camera { id: 7 },
        Route::Plates {
            search: Some("São Paulo/ABC 1".into()),
            page: 3,
        },
        Route::Plates {
            search: None,
            page: 1,
        },
    ] {
        assert_eq!(Route::parse_url(&route.to_url()), Ok(route.clone()));
    }
    assert_eq!(
        Route::Plates {
            search: None,
            page: 1
        }
        .to_url(),
        "/plates"
    );
}

#[test]
fn push_pop_replace_and_pop_to_root() {
    let mut s = NavState::new(Route::Cameras);
    assert_eq!(s.active_tab(), Some(Tab::Cameras));
    assert!(s.at_root());
    assert_eq!(
        s.apply(NavAction::Pop),
        Err(ActionError::AtRoot),
        "back at the root"
    );
    assert_eq!(s.apply(NavAction::PopToRoot), Ok(false));

    s.apply(NavAction::Push(Route::Camera { id: 1 })).unwrap();
    s.apply(NavAction::Push(Route::Edit { id: 1 })).unwrap();
    assert_eq!(top(&s), Route::Edit { id: 1 });
    s.apply(NavAction::Replace(Route::Camera { id: 2 }))
        .unwrap();
    assert_eq!(
        routes(&s),
        [
            Route::Cameras,
            Route::Camera { id: 1 },
            Route::Camera { id: 2 }
        ]
    );
    s.apply(NavAction::Pop).unwrap();
    assert_eq!(top(&s), Route::Camera { id: 1 });
    assert_eq!(s.apply(NavAction::PopToRoot), Ok(true));
    assert_eq!(routes(&s), [Route::Cameras]);
}

#[test]
fn entry_ids_are_unique_even_for_the_same_route() {
    let mut s = NavState::new(Route::Cameras);
    s.apply(NavAction::Push(Route::Camera { id: 1 })).unwrap();
    s.apply(NavAction::Push(Route::Camera { id: 1 })).unwrap();
    let ids: Vec<_> = s.entries().map(|e| e.id()).collect();
    assert_eq!(ids.len(), 3);
    assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
    // Replace makes a new entry.
    let before = s.top().unwrap().id();
    s.apply(NavAction::Replace(Route::Camera { id: 1 }))
        .unwrap();
    assert_ne!(s.top().unwrap().id(), before);
}

#[test]
fn tabs_keep_their_own_stacks() {
    let mut s = NavState::new(Route::Cameras);
    s.apply(NavAction::Push(Route::Camera { id: 4 })).unwrap();
    assert_eq!(
        s.apply(NavAction::SwitchTab(Tab::Cameras)),
        Ok(false),
        "switching to the active tab is a no-op"
    );
    assert_eq!(s.apply(NavAction::SwitchTab(Tab::Plates)), Ok(true));
    assert_eq!(s.active_tab(), Some(Tab::Plates));
    assert_eq!(
        routes(&s),
        [Route::Plates {
            search: None,
            page: 1
        }]
    );
    s.apply(NavAction::SwitchTab(Tab::Cameras)).unwrap();
    assert_eq!(routes(&s), [Route::Cameras, Route::Camera { id: 4 }]);
    assert_eq!(s.stacks().len(), 2);
}

#[test]
fn modal_layer_sits_above_the_stacks() {
    let mut s = NavState::new(Route::Cameras);
    assert_eq!(s.apply(NavAction::Dismiss), Err(ActionError::NoModal));
    s.apply(NavAction::Present(Route::Filter)).unwrap();
    assert_eq!(top(&s), Route::Filter);
    assert!(!s.at_root());
    let visible: Vec<Route> = s.visible().iter().map(|e| e.route().clone()).collect();
    assert_eq!(visible, [Route::Cameras, Route::Filter]);
    s.apply(NavAction::Dismiss).unwrap();
    assert_eq!(top(&s), Route::Cameras);
    // Switching tabs closes the modal layer, even to the active tab.
    s.apply(NavAction::Present(Route::Filter)).unwrap();
    assert_eq!(s.apply(NavAction::SwitchTab(Tab::Cameras)), Ok(true));
    assert!(s.modals().is_empty());
}

#[test]
fn reset_replaces_everything_and_refuses_empty() {
    let mut s = NavState::new(Route::Cameras);
    s.apply(NavAction::SwitchTab(Tab::Plates)).unwrap();
    s.apply(NavAction::Present(Route::Filter)).unwrap();
    assert_eq!(
        s.apply(NavAction::Reset(vec![])),
        Err(ActionError::EmptyReset)
    );
    assert_eq!(s.stacks().len(), 2, "a refused action changes nothing");
    s.apply(NavAction::Reset(vec![Route::Login])).unwrap();
    assert_eq!(s.stacks().len(), 1);
    assert!(s.modals().is_empty());
    assert_eq!(s.active_tab(), None);
    assert_eq!(
        s.apply(NavAction::SwitchTab(Tab::Cameras)),
        Ok(true),
        "tab_root builds a missing stack"
    );
}

#[test]
fn timeline_goes_back_and_forward_with_a_limit() {
    let mut s = NavState::new(Route::Cameras);
    assert!(!s.history_back());
    s.apply(NavAction::Push(Route::Camera { id: 1 })).unwrap();
    s.apply(NavAction::SwitchTab(Tab::Plates)).unwrap();
    let plates_id = s.top().unwrap().id();
    assert!(s.history_back());
    assert_eq!(top(&s), Route::Camera { id: 1 });
    assert!(s.history_back());
    assert_eq!(top(&s), Route::Cameras);
    assert!(!s.can_history_back());
    assert!(s.history_forward() && s.history_forward());
    assert_eq!(s.top().unwrap().id(), plates_id, "entries keep their ids");
    assert!(!s.history_forward());

    // A new action clears the forward states.
    s.history_back();
    s.apply(NavAction::Push(Route::Camera { id: 9 })).unwrap();
    assert!(!s.can_history_forward());
    // Refused actions and no-ops are not recorded.
    let _ = s.apply(NavAction::Dismiss);
    let _ = s.apply(NavAction::SwitchTab(Tab::Cameras));
    assert!(s.history_back());
    assert_eq!(top(&s), Route::Camera { id: 1 });

    let mut limited = NavState::new(Route::Cameras);
    limited.set_timeline_limit(2);
    for id in 0..5 {
        limited
            .apply(NavAction::Push(Route::Camera { id }))
            .unwrap();
    }
    assert!(limited.history_back() && limited.history_back());
    assert!(!limited.history_back());
    assert_eq!(top(&limited), Route::Camera { id: 2 });
    let mut off = NavState::new(Route::Cameras);
    off.set_timeline_limit(0);
    off.apply(NavAction::Push(Route::Login)).unwrap();
    assert!(!off.can_history_back());
}

#[test]
fn saved_text_round_trips() {
    let mut s = NavState::new(Route::Cameras);
    s.apply(NavAction::Push(Route::Camera { id: 12 })).unwrap();
    s.apply(NavAction::SwitchTab(Tab::Plates)).unwrap();
    s.apply(NavAction::Replace(Route::Plates {
        search: Some("a b/ç".into()),
        page: 2,
    }))
    .unwrap();
    s.apply(NavAction::Present(Route::Filter)).unwrap();
    let text = s.save();
    assert!(text.starts_with("iron-router-nav 2\n"), "{text}");
    let restored = NavState::<Route>::restore(&text).unwrap();
    assert_eq!(restored.dropped, 0);
    let r = restored.state;
    assert_eq!(r.active_tab(), Some(Tab::Plates));
    assert_eq!(r.save(), text);
    let ids: Vec<_> = r.entries().map(|e| e.id()).collect();
    assert_eq!(ids, s.entries().map(|e| e.id()).collect::<Vec<_>>());
    // New entries never reuse a saved id.
    let mut r = r;
    r.apply(NavAction::Push(Route::Login)).unwrap();
    let new_id = r.active_stack().unwrap().top().unwrap().id();
    assert!(ids.iter().all(|id| *id < new_id));
}

#[test]
fn restore_drops_routes_that_no_longer_exist() {
    let text = "iron-router-nav 1\nnext 9\nactive 1\nstack\ne 1 /gone\nstack\ne 2 /cameras\ne 3 /removed/7\ne 4 /cameras/7\nmodal\ne 5 /old-modal\n";
    let restored = NavState::<Route>::restore(text).unwrap();
    assert_eq!(restored.dropped, 3);
    let s = restored.state;
    assert_eq!(s.stacks().len(), 1, "the stack left empty is dropped");
    assert_eq!(routes(&s), [Route::Cameras, Route::Camera { id: 7 }]);
    assert_eq!(s.active_tab(), Some(Tab::Cameras));
    assert!(s.modals().is_empty());

    assert_eq!(
        NavState::<Route>::restore("iron-router-nav 1\nstack\ne 1 /gone\n").err(),
        Some(RestoreError::Empty { dropped: 1 })
    );
}

#[test]
fn restore_refuses_damaged_text() {
    let cases = [
        ("", RestoreError::Malformed { line: 1 }),
        (
            "iron-router-nav 3\n",
            RestoreError::UnknownVersion("3".into()),
        ),
        (
            "iron-router-nav 1\ne 1 /cameras\n",
            RestoreError::Malformed { line: 2 },
        ),
        (
            "iron-router-nav 1\nstack\ne x /cameras\n",
            RestoreError::Malformed { line: 3 },
        ),
        (
            "iron-router-nav 1\nstack\ne 1 /cameras\ne 1 /login\n",
            RestoreError::Malformed { line: 4 },
        ),
        (
            "iron-router-nav 1\nstack\nwhat\n",
            RestoreError::Malformed { line: 3 },
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(
            NavState::<Route>::restore(text).err(),
            Some(expected),
            "{text:?}"
        );
    }
    let huge = format!("iron-router-nav 1\nstack\n{}", "e 1 /x\n".repeat(20_000));
    assert_eq!(
        NavState::<Route>::restore(&huge).err(),
        Some(RestoreError::TooLarge)
    );
}

#[test]
fn reset_tab_replaces_only_that_tab() {
    let mut s = NavState::new(Route::Cameras);
    s.apply(NavAction::Push(Route::Camera { id: 1 })).unwrap();
    s.apply(NavAction::SwitchTab(Tab::Plates)).unwrap();
    s.apply(NavAction::Present(Route::Filter)).unwrap();
    assert_eq!(
        s.apply(NavAction::ResetTab(vec![])),
        Err(ActionError::EmptyReset)
    );
    s.apply(NavAction::ResetTab(vec![
        Route::Cameras,
        Route::Camera { id: 12 },
    ]))
    .unwrap();
    assert_eq!(s.active_tab(), Some(Tab::Cameras));
    assert_eq!(routes(&s), [Route::Cameras, Route::Camera { id: 12 }]);
    assert!(s.modals().is_empty());
    assert_eq!(s.stacks().len(), 2, "the plates stack is kept");
    // A tab without a stack gets a new one.
    let mut fresh = NavState::new(Route::Login);
    fresh
        .apply(NavAction::ResetTab(vec![Route::Plates {
            search: None,
            page: 4,
        }]))
        .unwrap();
    assert_eq!(fresh.active_tab(), Some(Tab::Plates));
    assert_eq!(
        fresh.stacks().len(),
        1,
        "the login stack outside the tabs goes away"
    );
}

#[test]
fn a_stack_outside_the_tabs_goes_away_when_a_tab_opens() {
    let mut s = NavState::new(Route::Login);
    s.apply(NavAction::SwitchTab(Tab::Cameras)).unwrap();
    assert_eq!(s.stacks().len(), 1, "the login stack is dropped");
    assert_eq!(s.active_tab(), Some(Tab::Cameras));

    let mut s = NavState::new(Route::Login);
    s.apply(NavAction::ResetTab(vec![Route::Cameras])).unwrap();
    assert_eq!(s.stacks().len(), 1);
    assert_eq!(routes(&s), [Route::Cameras]);
    // A stack outside the tabs that is the target stays.
    s.apply(NavAction::ResetTab(vec![Route::Login])).unwrap();
    assert_eq!(s.active_tab(), None);
    assert_eq!(s.stacks().len(), 2, "tab stacks are kept");
}

#[test]
fn saved_text_keeps_the_timeline() {
    let mut s = NavState::new(Route::Cameras);
    s.apply(NavAction::Push(Route::Camera { id: 1 })).unwrap();
    s.apply(NavAction::Push(Route::Camera { id: 2 })).unwrap();
    s.apply(NavAction::Present(Route::Filter)).unwrap();
    assert!(s.history_back());
    let text = s.save();
    let mut r = NavState::<Route>::restore(&text).unwrap().state;
    assert_eq!(r.save(), text);
    assert_eq!(top(&r), Route::Camera { id: 2 });
    assert!(r.can_history_back() && r.can_history_forward());
    assert!(r.history_forward());
    assert_eq!(r.modals().len(), 1);
    assert!(r.history_back() && r.history_back() && r.history_back());
    assert_eq!(routes(&r), [Route::Cameras]);
    assert!(!r.history_back());
}

#[test]
fn version_one_text_still_restores_without_a_timeline() {
    let text = "iron-router-nav 1\nnext 4\nactive 0\nstack\ne 1 /cameras\ne 3 /cameras/7\n";
    let r = NavState::<Route>::restore(text).unwrap().state;
    assert_eq!(routes(&r), [Route::Cameras, Route::Camera { id: 7 }]);
    assert!(!r.can_history_back() && !r.can_history_forward());
}

#[test]
fn timeline_states_with_gone_routes_are_dropped() {
    let text = "iron-router-nav 2\nnext 9\nactive 0\nstack\ne 1 /cameras\nback\nactive 0\nstack\ne 1 /gone\nback\nactive 0\nstack\ne 2 /cameras/4\n";
    let restored = NavState::<Route>::restore(text).unwrap();
    assert_eq!(restored.dropped, 1);
    let mut r = restored.state;
    assert!(r.history_back());
    assert_eq!(top(&r), Route::Camera { id: 4 });
    assert!(!r.history_back(), "the state left empty was dropped");
}

#[test]
fn saving_a_long_timeline_drops_the_oldest_states() {
    let mut s = NavState::new(Route::Cameras);
    s.set_timeline_limit(5_000);
    for id in 0..1_500 {
        s.apply(NavAction::Push(Route::Camera { id })).unwrap();
        s.apply(NavAction::Pop).unwrap();
    }
    let text = s.save();
    let restored = NavState::<Route>::restore(&text).unwrap();
    assert_eq!(restored.state.save(), text);
    let mut r = restored.state;
    let mut steps = 0;
    while r.history_back() {
        steps += 1;
    }
    assert!(steps > 100 && steps < 3_000, "{steps}");
}
