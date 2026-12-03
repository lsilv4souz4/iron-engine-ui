//! Tests for hierarchy, orphan sweep, deferred release, pressure and report.
#![allow(clippy::panic, clippy::unwrap_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_runtime::guardian::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Log = Rc<RefCell<Vec<&'static str>>>;

fn log() -> Log {
    Rc::new(RefCell::new(Vec::new()))
}

fn push(l: &Log, n: &'static str) -> impl FnOnce() + 'static {
    let l = Rc::clone(l);
    move || l.borrow_mut().push(n)
}

/// Keeps a lease registered without dropping it (simulates a leak).
fn leak(l: Lease) {
    std::mem::forget(l);
}

#[test]
fn release_cascades_children_first() {
    let l = log();
    let (p, c, g) = (OwnerId(1), OwnerId(2), OwnerId(3));
    assert!(adopt(c, p));
    assert!(adopt(g, c));
    assert!(!adopt(p, g));
    leak(hold(p, "p", push(&l, "p")));
    leak(hold(c, "c", push(&l, "c")));
    leak(hold(g, "g", push(&l, "g")));
    assert_eq!(release_owner(p), 3);
    assert_eq!(*l.borrow(), vec!["g", "c", "p"]);
}

#[test]
fn fail_cascades_and_forget_owner_detaches() {
    let l = log();
    let (p, c) = (OwnerId(10), OwnerId(11));
    adopt(c, p);
    leak(hold(c, "c", push(&l, "c")));
    let f = fail(p, "x", "m");
    assert_eq!(f.cleanups_run, 1);
    let d = OwnerId(12);
    adopt(d, p);
    forget_owner(d);
    leak(hold(d, "d", push(&l, "d")));
    assert_eq!(release_owner(p), 0);
    assert_eq!(held(d), 1);
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads per-thread state; every wasm test shares one thread"
)]
fn orphan_sweep_runs_leaked_leases() {
    let hits = Rc::new(Cell::new(0));
    let h = Rc::clone(&hits);
    let o = OwnerId(20);
    let live = liveness(o);
    leak(hold(o, "leak", move || h.set(h.get() + 1)));
    assert!(!orphans_possible());
    assert_eq!(sweep_orphans(), 0);
    drop(live);
    assert!(orphans_possible());
    assert_eq!(sweep_orphans(), 1);
    assert_eq!(hits.get(), 1);
    assert!(!orphans_possible());
    assert_eq!(report().orphans_swept_total, 1);
    assert!(failures().is_empty());
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads per-thread state; every wasm test shares one thread"
)]
fn deferred_budget_fifo_and_owner_flush() {
    let l = log();
    defer(OwnerId(30), "a", push(&l, "a"));
    defer(OwnerId(31), "b", push(&l, "b"));
    defer(OwnerId(30), "c", push(&l, "c"));
    assert_eq!(pending_deferred(), 3);
    assert_eq!(end_frame(1), 1);
    assert_eq!(*l.borrow(), vec!["a"]);
    defer(OwnerId(31), "d", push(&l, "d"));
    assert_eq!(release_owner(OwnerId(31)), 2);
    assert_eq!(pending_deferred(), 1);
    assert_eq!(end_frame(10), 1);
    assert_eq!(pending_deferred(), 0);
    assert_eq!(*l.borrow(), vec!["a", "b", "d", "c"]);
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn pressure_and_phase() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = Rc::clone(&seen);
    let id = register_purgeable("cache", move |p| {
        s.borrow_mut().push(p);
        100
    });
    register_purgeable("bad", |_| panic!("nope"));
    let hit = Rc::new(Cell::new(false));
    let h = Rc::clone(&hit);
    defer(OwnerId(40), "big", move || h.set(true));
    assert_eq!(current_phase(), AppPhase::Foreground);
    assert_eq!(app_phase(AppPhase::Background), 100);
    assert_eq!(current_phase(), AppPhase::Background);
    assert!(!hit.get());
    assert_eq!(app_phase(AppPhase::Suspending), 100);
    assert!(hit.get());
    assert_eq!(*seen.borrow(), vec![Pressure::Moderate, Pressure::Critical]);
    assert!(unregister_purgeable(id));
    assert!(!unregister_purgeable(id));
    assert_eq!(memory_pressure(Pressure::Moderate), 0);
    assert_eq!(report().purged_bytes_total, 200);
}

#[test]
fn report_counts() {
    let a = hold(OwnerId(50), "x", || {});
    let b = hold(OwnerId(50), "x", || {});
    let c = hold(OwnerId(51), "y", || {});
    end_frame(0);
    end_frame(0);
    let r = report();
    assert_eq!(r.held_by_label, vec![("x", 2), ("y", 1)]);
    assert_eq!(r.oldest_frame_age, Some(2));
    fail(OwnerId(50), "f", "m");
    assert_eq!(report().failures_total, 1);
    drop((a, b, c));
    assert_eq!(report().oldest_frame_age, None);
}
