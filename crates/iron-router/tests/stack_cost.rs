#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout
)]
//! The cost of a deep stack. `measure_pushes` is the
//! measurement (`cargo test --release -p iron-router --test stack_cost --
//! --nocapture`, `IRON_PUSH_N` sets the count, default 10000); with
//! `IRON_TIME_BUDGETS` set the cost of a push is held to a budget. The other
//! test keeps the ceiling honest.

#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::time::Instant;

use common::Route;
use iron_router::{NavAction, NavState, Navigator, DEFAULT_STACK_LIMIT};

/// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
/// battery sets it, alone and in release).
fn time_budgets() -> bool {
    std::env::var_os("IRON_TIME_BUDGETS").is_some()
}

fn count() -> usize {
    std::env::var("IRON_PUSH_N")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(10_000)
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn measure_pushes() {
    let n = count();
    let size = std::mem::size_of::<iron_router::Entry<Route>>();
    println!("entry size: {size} bytes; pushes: {n}");

    let mut state = NavState::new(Route::Cameras);
    let start = Instant::now();
    for i in 0..n {
        let id = u32::try_from(i).unwrap();
        state.apply(NavAction::Push(Route::Camera { id })).unwrap();
    }
    let elapsed = start.elapsed();
    let state_per_push = elapsed / u32::try_from(n).unwrap();
    let depth = state.active_stack().unwrap().entries().len();
    println!(
        "NavState::apply x{n}: {elapsed:?} ({:?}/push), final depth {depth}, \
         timeline holds {} states",
        elapsed / u32::try_from(n).unwrap(),
        state.timeline_back().count()
    );

    let mut nav = Navigator::builder(Route::Cameras, ()).build();
    let start = Instant::now();
    for i in 0..n {
        let id = u32::try_from(i).unwrap();
        nav.push(Route::Camera { id });
    }
    let elapsed = start.elapsed();
    let nav_per_push = elapsed / u32::try_from(n).unwrap();
    let depth = nav.state().active_stack().unwrap().entries().len();
    println!(
        "Navigator::push x{n}: {elapsed:?} ({:?}/push), final depth {depth}",
        elapsed / u32::try_from(n).unwrap()
    );
    if time_budgets() {
        // About 0.74 us (NavState::apply) and 40.7 us (Navigator::push) a push
        // (release, Windows); the limit leaves room for a slower run.
        assert!(
            state_per_push < std::time::Duration::from_micros(2),
            "NavState::apply: {state_per_push:?} a push"
        );
        assert!(
            nav_per_push < std::time::Duration::from_micros(105),
            "Navigator::push: {nav_per_push:?} a push"
        );
    }
}

#[test]
fn a_stack_has_a_ceiling() {
    let mut nav = Navigator::builder(Route::Cameras, ()).build();
    let mut limit = DEFAULT_STACK_LIMIT;
    if cfg!(miri) {
        // The interpreter takes over ten minutes to fill the default stack.
        limit = 16;
        nav = Navigator::builder(Route::Cameras, ())
            .stack_limit(limit)
            .build();
    }
    let n = limit * 4;
    for i in 0..n {
        nav.push(Route::Camera {
            id: u32::try_from(i).unwrap(),
        });
    }
    let stack = nav.state().active_stack().unwrap();
    assert_eq!(stack.entries().len(), limit);
    // The root stays, the oldest screens above it go, the newest stay.
    assert_eq!(stack.entries()[0].route(), &Route::Cameras);
    assert_eq!(
        stack.top().unwrap().route(),
        &Route::Camera {
            id: u32::try_from(n - 1).unwrap()
        }
    );
    // The screen right above the root is the oldest one that survived.
    assert_eq!(
        stack.entries()[1].route(),
        &Route::Camera {
            id: u32::try_from(n - limit + 1).unwrap()
        }
    );
    // Popping walks back down to the root without a gap.
    for _ in 1..limit {
        assert!(matches!(nav.pop(), iron_router::NavOutcome::Changed(_)));
    }
    assert!(nav.state().at_root());

    // The limit is the app's to change.
    let mut state = NavState::new(Route::Cameras);
    state.set_stack_limit(3);
    for id in 0..10 {
        state.apply(NavAction::Push(Route::Camera { id })).unwrap();
    }
    assert_eq!(state.active_stack().unwrap().entries().len(), 3);
}
