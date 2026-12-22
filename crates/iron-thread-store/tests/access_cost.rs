//! What one access costs, against the standard `thread_local!`. Prints the
//! numbers; run with `cargo test --release -p iron-thread-store --test
//! access_cost -- --ignored --nocapture`.

use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::time::Instant;

iron_thread_store::thread_store! {
    static STORE_CELL: Cell<u64> = const { Cell::new(0) };
    static STORE_VEC: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

std::thread_local! {
    static STD_CELL: Cell<u64> = const { Cell::new(0) };
    static STD_VEC: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

const ROUNDS: u64 = 20_000_000;

/// Nanoseconds per call of `step`, the best of five runs.
fn cost(mut step: impl FnMut(u64)) -> f64 {
    let mut best = f64::MAX;
    for _ in 0..5 {
        let started = Instant::now();
        for i in 0..ROUNDS {
            step(black_box(i));
        }
        best = best.min(started.elapsed().as_secs_f64() * 1e9 / ROUNDS as f64);
    }
    best
}

#[test]
#[ignore = "a measurement, not a check"]
fn one_access_against_the_standard_thread_local() {
    let store_cell = cost(|i| STORE_CELL.set(STORE_CELL.get().wrapping_add(i)));
    let std_cell = cost(|i| STD_CELL.set(STD_CELL.get().wrapping_add(i)));
    let store_vec = cost(|i| {
        STORE_VEC.with_borrow_mut(|v| {
            if v.len() > 64 {
                v.clear();
            }
            v.push(i);
        });
    });
    let std_vec = cost(|i| {
        STD_VEC.with_borrow_mut(|v| {
            if v.len() > 64 {
                v.clear();
            }
            v.push(i);
        });
    });
    // One `with` around the whole loop: what a caller with a hot loop can
    // already do, with no handle to keep.
    let hoisted = STORE_CELL.with(|cell| cost(|i| cell.set(cell.get().wrapping_add(i))));
    println!("Cell get + set:      store {store_cell:.2} ns, std {std_cell:.2} ns");
    println!("  one `with` around the loop: {hoisted:.2} ns");
    println!("RefCell borrow_mut:  store {store_vec:.2} ns, std {std_vec:.2} ns");
    black_box((STORE_CELL.get(), STD_CELL.get()));
}
