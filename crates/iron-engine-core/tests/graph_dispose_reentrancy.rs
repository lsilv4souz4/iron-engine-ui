//! Tries, through the public API only, to drop graph nodes while the graph
//! itself is at work: a value whose `Drop` frees an owner, a closure that
//! owns an effect, a cleanup that frees a screen. None may fail to free
//! (`GraphStats::dispose_failures`), which would leak the node until the
//! thread ends.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use iron_engine_core::core::graph::{self, batch, on_cleanup, Computed, Effect, Owner, Signal};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

/// A value that owns a whole screen of nodes and frees it when dropped.
struct Holds(#[allow(dead_code)] Owner);

/// Never equal: a recomputed value always replaces (and drops) the old one.
impl PartialEq for Holds {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

fn screen() -> Holds {
    let owner = Owner::new();
    owner.run(|| {
        let a = Signal::new(1_u32);
        let b = Computed::new(move || a.get() + 1);
        let _inner = Effect::new(move || {
            let _ = b.get();
        });
        on_cleanup(|| {});
        a.set(2);
    });
    Holds(owner)
}

/// Runs `case`; says whether it panicked, how many disposes failed and how
/// many nodes it left.
fn check(name: &str, case: impl FnOnce()) -> (String, bool, u64, isize) {
    let nodes = graph::live_node_count() as isize;
    let before = graph::stats().dispose_failures;
    let panicked = catch_unwind(AssertUnwindSafe(case)).is_err();
    let failures = graph::stats().dispose_failures - before;
    let left = graph::live_node_count() as isize - nodes;
    (name.to_owned(), panicked, failures, left)
}

#[test]
fn nodes_dropped_while_the_graph_works_are_still_freed() {
    let mut results = Vec::new();

    results.push(check("set replaces a value that owns a screen", || {
        let owner = Owner::new();
        owner.run(|| {
            let slot = Signal::new(Some(Rc::new(screen())));
            let _watch = Effect::new(move || slot.with(|_| ()));
            slot.set(None);
        });
    }));
    results.push(check("update drops a screen inside its closure", || {
        let owner = Owner::new();
        owner.run(|| {
            let slot = Signal::new(Some(Rc::new(screen())));
            slot.update(|value| *value = None);
            let extra = screen();
            slot.update(move |_| drop(extra));
        });
    }));
    results.push(check(
        "owner dropped with a signal that owns a screen",
        || {
            let owner = Owner::new();
            owner.run(|| {
                let _slot = Signal::new(Some(Rc::new(screen())));
            });
            drop(owner);
        },
    ));
    results.push(check(
        "effect closure owns a screen; the effect is dropped",
        || {
            let held = screen();
            let effect = Effect::new(move || {
                let _ = &held;
            });
            effect.dispose();
        },
    ));
    results.push(check("effect frees a screen while it runs", || {
        let owner = Owner::new();
        owner.run(|| {
            let trigger = Signal::new(0_u32);
            let held = Rc::new(RefCell::new(Some(screen())));
            let _effect = Effect::new(move || {
                if trigger.get() > 0 {
                    drop(held.borrow_mut().take());
                }
            });
            trigger.set(1);
        });
    }));
    results.push(check(
        "computed value owns a screen and is recomputed",
        || {
            let owner = Owner::new();
            owner.run(|| {
                let trigger = Signal::new(0_u32);
                let made = Computed::new(move || {
                    let _ = trigger.get();
                    Rc::new(screen())
                });
                let _ = made.try_with(|_| ());
                trigger.set(1);
                let _ = made.try_with(|_| ());
            });
        },
    ));
    results.push(check("cleanup frees another screen", || {
        let owner = Owner::new();
        let other = screen();
        owner.run(|| on_cleanup(move || drop(other)));
        drop(owner);
    }));
    results.push(check(
        "a screen is freed inside a batch, by a listener",
        || {
            let owner = Owner::new();
            owner.run(|| {
                let trigger = Signal::new(0_u32);
                let held = Rc::new(RefCell::new(Some(screen())));
                let _sub = trigger.subscribe_disposable(move || {
                    drop(held.borrow_mut().take());
                });
                batch(|| {
                    trigger.set(1);
                    trigger.set(2);
                });
            });
        },
    ));
    results.push(check("an effect drops its own owner", || {
        let owner = Rc::new(RefCell::new(Some(Owner::new())));
        let inside = owner.clone();
        let running = owner.borrow().as_ref().map(|o| {
            o.run(|| {
                let trigger = Signal::new(0_u32);
                let _effect = Effect::new(move || {
                    if trigger.get() > 0 {
                        drop(inside.borrow_mut().take());
                    }
                });
                trigger
            })
        });
        if let Some(trigger) = running {
            trigger.set(1);
        }
    }));

    for (name, panicked, failures, left) in &results {
        println!("{name}: panicked={panicked} dispose_failures={failures} nodes_left={left}");
    }
    let bad: Vec<_> = results
        .iter()
        .filter(|(_, panicked, failures, left)| *panicked || *failures > 0 || *left != 0)
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}
