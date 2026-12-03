//! `store!`, `watch`, effects with the previous value, `Selector`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::graph::{
    batch, live_node_count, stats, watch, watch_immediate, Effect, Owner, Selector, Signal,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

iron_engine_core::store! {
    #[derive(Clone, Debug, PartialEq)]
    struct User => UserStore {
        name: String,
        age: u32,
    }
}

fn counter() -> (Rc<Cell<u32>>, impl Fn() -> u32) {
    let c = Rc::new(Cell::new(0));
    let r = c.clone();
    (c, move || r.get())
}

/// Ported from the `signals_rs` draft (`store_notifica_por_campo`).
#[test]
fn store_notifies_per_field() {
    let (name_runs, names) = counter();
    let (all_runs, alls) = counter();
    let user = UserStore::new(User {
        name: "Ana".into(),
        age: 30,
    });
    let _a = Effect::new(move || {
        user.name.with(String::len);
        name_runs.set(name_runs.get() + 1);
    });
    let _b = Effect::new(move || {
        user.snapshot();
        all_runs.set(all_runs.get() + 1);
    });
    user.age.set(31);
    assert_eq!(names(), 1, "who reads only `name` does not re-run");
    assert_eq!(alls(), 2);
    user.replace(User {
        name: "Bia".into(),
        age: 40,
    });
    assert_eq!(names(), 2);
    assert_eq!(alls(), 3, "replace is one batch");
    user.replace(User {
        name: "Bia".into(),
        age: 41,
    });
    assert_eq!(names(), 2, "an unchanged field stays silent");
    assert_eq!(
        user.snapshot(),
        Some(User {
            name: "Bia".into(),
            age: 41
        })
    );
}

#[test]
fn store_lives_in_its_owner() {
    let owner = Owner::new();
    let user = UserStore::new_in(
        &owner,
        User {
            name: "Ana".into(),
            age: 1,
        },
    );
    assert!(user.snapshot().is_some());
    drop(owner);
    assert_eq!(user.snapshot(), None);
}

#[test]
fn watch_fires_only_for_its_sources_and_not_on_creation() {
    let a = Signal::new(1);
    let other = Signal::new(100);
    let log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let w = watch(
        move || a.get(),
        move |new, old| l.borrow_mut().push((*new, old.copied(), other.get())),
    );
    assert!(log.borrow().is_empty(), "no call on creation");
    a.set(2);
    other.set(200); // read in the callback only: not a dependency
    a.set(3);
    assert_eq!(*log.borrow(), [(2, Some(1), 100), (3, Some(2), 200)]);
    w.dispose();
    a.set(4);
    assert_eq!(log.borrow().len(), 2);
}

#[test]
fn watch_immediate_with_several_sources_in_a_batch() {
    let (a, b) = (Signal::new(1), Signal::new("x"));
    let log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let _w = watch_immediate(
        move || (a.get(), b.get()),
        move |new, old| l.borrow_mut().push((*new, old.copied())),
    );
    b.set("y");
    batch(|| {
        a.set(2);
        b.set("z");
    });
    assert_eq!(
        *log.borrow(),
        [
            ((1, "x"), None),
            ((1, "y"), Some((1, "x"))),
            ((2, "z"), Some((1, "y")))
        ]
    );
}

#[test]
fn a_watch_callback_may_write_its_own_source() {
    let a = Signal::new(0);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    let _w = watch(
        move || a.get(),
        move |new, _| {
            s.borrow_mut().push(*new);
            if *new < 3 {
                a.set(*new + 1);
            }
        },
    );
    a.set(1);
    assert_eq!(a.get(), 3);
    assert_eq!(*seen.borrow(), [1, 2, 3]);
}

#[test]
fn effect_new_with_gets_the_previous_value() {
    let a = Signal::new(1);
    let log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let _e = Effect::new_with(move |previous: Option<i32>| {
        let now = a.get();
        l.borrow_mut().push((previous, now));
        now
    });
    a.set(5);
    a.set(7);
    assert_eq!(*log.borrow(), [(None, 1), (Some(1), 5), (Some(5), 7)]);
}

/// The reason for `Selector`: with 50 observers of "is my key selected",
/// a change wakes 2 of them instead of 50.
#[test]
fn selector_wakes_only_the_keys_that_changed() {
    let selected = Signal::new(Some(0_usize));
    let selector = Selector::new(move || selected.get());
    let runs = Rc::new(RefCell::new(vec![0_u32; 50]));
    let owner = Owner::new();
    owner.run(|| {
        for key in 0..50 {
            let selector = selector.clone();
            let runs = runs.clone();
            Effect::new(move || {
                let _ = selector.is_selected(&Some(key));
                runs.borrow_mut()[key] += 1;
            });
        }
    });
    let before = stats();
    selected.set(Some(7));
    let woke: Vec<usize> = runs
        .borrow()
        .iter()
        .enumerate()
        .filter(|(_, n)| **n > 1)
        .map(|(k, _)| k)
        .collect();
    assert_eq!(woke, [0, 7], "only the old and the new key woke");
    // The selector's own effect plus the two observers.
    assert_eq!(stats().since(before).effect_runs, 3);
    assert!(selector.is_selected(&Some(7)));
    assert!(!selector.is_selected(&Some(0)));
    assert_eq!(selector.selected(), Some(Some(7)));

    // The same value again wakes nobody.
    let before = stats();
    selected.set(Some(7));
    assert_eq!(stats().since(before).effect_runs, 1, "only the selector");
}

#[test]
fn selector_nodes_go_with_the_selector() {
    let before = live_node_count();
    let selected = Signal::new(1_u32);
    let selector = Selector::new(move || selected.get());
    for key in 0..10 {
        let _ = selector.signal_for(&key);
    }
    let copy = selector.clone();
    drop(selector);
    assert!(copy.is_selected(&1), "a clone keeps it alive");
    drop(copy);
    assert_eq!(live_node_count(), before + 1, "only `selected` is left");
}
