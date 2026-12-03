//! Owners form a tree, an effect owns what its run creates,
//! `on_cleanup`, and effects run parent before child.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::graph::{
    live_node_count, on_cleanup, stats, untrack, Computed, Effect, Owner, Signal,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

fn log() -> Log {
    Rc::new(RefCell::new(Vec::new()))
}

/// The defect found by the probe: a child effect created by a parent
/// effect survived the parent's re-run, so children piled up and ran twice.
#[test]
fn nested_effect_is_disposed_on_rerun() {
    let before = live_node_count();
    let entries = log();
    let b = Signal::new(0);
    let l = entries.clone();
    let parent = Effect::new(move || {
        let l2 = l.clone();
        Effect::new(move || l2.borrow_mut().push(format!("child({})", b.get())));
        l.borrow_mut().push(format!("parent({})", b.get()));
    });
    entries.borrow_mut().clear();
    b.set(1);
    b.set(2);
    assert_eq!(
        *entries.borrow(),
        ["child(1)", "parent(1)", "child(2)", "parent(2)"],
        "the new child runs as it is created; the old child never runs"
    );
    // signal + parent + one child
    assert_eq!(live_node_count(), before + 3);
    parent.dispose();
    assert_eq!(
        live_node_count(),
        before + 1,
        "the child goes with the parent"
    );
}

#[test]
fn parent_runs_before_a_child_that_read_first() {
    let entries = log();
    let b = Signal::new(0);
    let l = entries.clone();
    let _parent = Effect::new(move || {
        let l2 = l.clone();
        // The child subscribes to `b` before the parent reads it.
        Effect::new(move || l2.borrow_mut().push(format!("child({})", b.get())));
        l.borrow_mut().push(format!("parent({})", b.get()));
    });
    entries.borrow_mut().clear();
    b.set(1);
    // A FIFO queue would run the stale child first (`child(1)` twice). The
    // parent runs first, disposes it and creates a new child that runs once.
    assert_eq!(*entries.borrow(), ["child(1)", "parent(1)"]);
}

#[test]
fn siblings_keep_creation_order() {
    let entries = log();
    let a = Signal::new(0);
    for name in ["x", "y", "z"] {
        let l = entries.clone();
        Effect::new(move || {
            a.get();
            l.borrow_mut().push(name.to_owned());
        });
    }
    entries.borrow_mut().clear();
    a.set(1);
    assert_eq!(*entries.borrow(), ["x", "y", "z"]);
}

#[test]
fn signals_created_in_a_run_live_until_the_next_run() {
    let before = live_node_count();
    let a = Signal::new(1);
    let inner: Rc<Cell<Option<Signal<i32>>>> = Rc::default();
    let keep = inner.clone();
    let _e = Effect::new(move || {
        let s = Signal::new(a.get() * 10);
        keep.set(Some(s));
    });
    let first = inner.get().unwrap();
    assert_eq!(first.get(), 10);
    a.set(2);
    assert!(!first.is_alive(), "the previous run's signal was disposed");
    assert_eq!(inner.get().unwrap().get(), 20);
    assert_eq!(live_node_count(), before + 3);
}

#[test]
fn child_owner_is_disposed_with_its_parent() {
    let before = live_node_count();
    let parent = Owner::new();
    let child = parent.child();
    let grandchild = child.child();
    let s = grandchild.run(|| Signal::new(1));
    child.run(|| Signal::new(2));
    assert_eq!(live_node_count(), before + 2);
    drop(parent);
    assert!(!s.is_alive());
    assert_eq!(live_node_count(), before);
    // Handles of disposed children stay usable and empty.
    let late = child.run(|| Signal::new(3));
    assert!(late.is_alive());
    drop(child);
    assert!(!late.is_alive());
    drop(grandchild);
    assert_eq!(live_node_count(), before);
}

#[test]
fn dropping_a_child_first_detaches_it() {
    let parent = Owner::new();
    let child = parent.child();
    let s = child.run(|| Signal::new(1));
    drop(child);
    assert!(!s.is_alive());
    let kept = parent.run(|| Signal::new(2));
    drop(parent);
    assert!(!kept.is_alive());
}

#[test]
fn cleanups_run_newest_first_then_nodes_go() {
    let entries = log();
    let owner = Owner::new();
    let s = owner.run(|| {
        for i in 0..3 {
            let l = entries.clone();
            on_cleanup(move || l.borrow_mut().push(i.to_string()));
        }
        let s = Signal::new(5);
        let l = entries.clone();
        // A cleanup may still read the owner's signals: nodes go last.
        on_cleanup(move || l.borrow_mut().push(format!("read {}", s.get())));
        s
    });
    drop(owner);
    assert_eq!(*entries.borrow(), ["read 5", "2", "1", "0"]);
    assert!(!s.is_alive());
}

#[test]
fn effect_cleanup_runs_before_each_rerun_and_untracked() {
    let entries = log();
    let page = Signal::new(1);
    let other = Signal::new(0);
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    let l = entries.clone();
    let effect = Effect::new(move || {
        r.set(r.get() + 1);
        let p = page.get();
        let l = l.clone();
        on_cleanup(move || {
            // Read inside a cleanup: must not become a dependency.
            let _ = other.get();
            l.borrow_mut().push(format!("close {p}"));
        });
    });
    page.set(2);
    other.set(1);
    assert_eq!(runs.get(), 2, "`other` was read only in a cleanup");
    effect.dispose();
    assert_eq!(*entries.borrow(), ["close 1", "close 2"]);
}

#[test]
fn cleanup_with_no_owner_is_counted() {
    let before = stats().orphan_cleanups;
    let ran = Rc::new(Cell::new(false));
    let r = ran.clone();
    on_cleanup(move || r.set(true));
    assert_eq!(stats().orphan_cleanups, before + 1);
    assert!(!ran.get());
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn panic_in_a_cleanup_still_frees_the_nodes() {
    let before = live_node_count();
    let owner = Owner::new();
    let s = owner.run(|| {
        on_cleanup(|| panic!("cleanup failed"));
        Signal::new(1)
    });
    let dropped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(owner)));
    assert!(dropped.is_err());
    assert!(!s.is_alive());
    assert_eq!(live_node_count(), before);
    // The runtime keeps working.
    let a = Signal::new(1);
    let c = Computed::new(move || a.get() + 1);
    let seen = Rc::new(Cell::new(0));
    let k = seen.clone();
    let _e = Effect::new(move || k.set(c.get()));
    a.set(5);
    assert_eq!(seen.get(), 6);
    assert_eq!(untrack(|| c.get()), 6);
}

#[test]
fn owner_clear_empties_and_keeps_it_usable() {
    let owner = Owner::new();
    let s = owner.run(|| Signal::new(1));
    owner.clear();
    assert!(!s.is_alive());
    assert!(owner.is_empty());
    let t = owner.run(|| Signal::new(2));
    assert!(t.is_alive());
}
