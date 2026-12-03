//! Integration tests for the guardian.
#![allow(clippy::panic, clippy::unwrap_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_runtime::guardian::*;
use std::cell::Cell;
use std::rc::Rc;

fn counter() -> (Rc<Cell<u32>>, impl FnOnce() + 'static) {
    let c = Rc::new(Cell::new(0));
    let c2 = Rc::clone(&c);
    (c, move || c2.set(c2.get() + 1))
}

#[test]
fn lease_drop_runs_once() {
    let (c, f) = counter();
    let l = hold(OwnerId(1), "a", f);
    assert_eq!(held(OwnerId(1)), 1);
    drop(l);
    assert_eq!(c.get(), 1);
    assert_eq!(held(OwnerId(1)), 0);
}

#[test]
fn release_runs_now() {
    let (c, f) = counter();
    let l = hold(OwnerId(2), "a", f);
    assert_eq!(l.owner(), OwnerId(2));
    l.release();
    assert_eq!(c.get(), 1);
}

#[test]
fn forget_skips_cleanup() {
    let (c, f) = counter();
    hold(OwnerId(3), "a", f).forget();
    assert_eq!(c.get(), 0);
    assert_eq!(held(OwnerId(3)), 0);
}

#[test]
fn guard_ok_passes_value() {
    assert_eq!(guard(OwnerId(4), "x", || 7), Ok(7));
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn guard_panic_runs_only_owner_cleanups() {
    clear_failures();
    let (a, fa) = counter();
    let (b, fb) = counter();
    let la = hold(OwnerId(10), "a", fa);
    let lb = hold(OwnerId(11), "b", fb);
    let r = guard(OwnerId(10), "comp", || -> u8 { panic!("boom") });
    let f = r.unwrap_err();
    assert_eq!(f.owner, OwnerId(10));
    assert_eq!(f.label, "comp");
    assert_eq!(f.message, "boom");
    assert_eq!(f.cleanups_run, 1);
    assert_eq!(a.get(), 1);
    assert_eq!(b.get(), 0);
    drop(la);
    assert_eq!(a.get(), 1);
    assert_eq!(failures().last(), Some(&f));
    drop(lb);
    assert_eq!(b.get(), 1);
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn panicking_cleanup_is_isolated() {
    let (c, f) = counter();
    let l1 = hold(OwnerId(20), "bad", || panic!("cleanup bad"));
    let l2 = hold(OwnerId(20), "ok", f);
    let failure = fail(OwnerId(20), "c", "why");
    assert_eq!(failure.cleanups_run, 2);
    assert_eq!(c.get(), 1);
    assert!(failure.message.starts_with("why"));
    assert!(failure.message.contains("cleanup bad"));
    drop((l1, l2));
}

#[test]
fn reentrant_hold_inside_cleanup() {
    let (c, f) = counter();
    let seen = Rc::new(Cell::new(usize::MAX));
    let s2 = Rc::clone(&seen);
    let l = hold(OwnerId(30), "outer", move || {
        let inner = hold(OwnerId(31), "inner", f);
        s2.set(held(OwnerId(31)));
        inner.forget();
    });
    assert_eq!(release_owner(OwnerId(30)), 1);
    assert_eq!(seen.get(), 1);
    assert_eq!(c.get(), 0);
    assert_eq!(held(OwnerId(31)), 0);
    drop(l);
}

#[test]
fn observer_notified_and_removable() {
    let seen = Rc::new(Cell::new(0));
    let s2 = Rc::clone(&seen);
    let id = on_failure(move |f| {
        s2.set(s2.get() + 1);
        let id2 = on_failure(|_| {});
        remove_observer(id2);
        assert_eq!(f.owner, OwnerId(40));
    });
    fail(OwnerId(40), "o", "m");
    assert_eq!(seen.get(), 1);
    assert!(remove_observer(id));
    assert!(!remove_observer(id));
    fail(OwnerId(40), "o", "m");
    assert_eq!(seen.get(), 1);
}

#[test]
fn release_owner_is_quiet() {
    clear_failures();
    let (c, f) = counter();
    let l = hold(OwnerId(50), "a", f);
    assert_eq!(release_owner(OwnerId(50)), 1);
    assert_eq!(c.get(), 1);
    assert!(failures().is_empty());
    drop(l);
    assert_eq!(c.get(), 1);
}

#[test]
fn failures_capped_at_64() {
    clear_failures();
    for i in 0..70 {
        fail(OwnerId(60), "l", format!("m{i}"));
    }
    let v = failures();
    assert_eq!(v.len(), 64);
    assert_eq!(v[0].message, "m6");
    assert_eq!(v[63].message, "m69");
}
