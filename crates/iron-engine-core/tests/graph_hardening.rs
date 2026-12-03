//! Hardening of the reactive graph.
//!
//! * Every place where the graph calls user code (computed closure, effect,
//!   cleanup, equality closure, listener, `Drop` of a value, `watch`
//!   callback, selector source) panics once; the runtime must keep working.
//! * Random graphs (seeded, no extra crates) are checked against a naive
//!   evaluator: effects never see a mix of old and new values, and every
//!   computed equals the recomputation from the signals.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::graph::{
    batch, live_node_count, on_cleanup, untrack, watch, Computed, Effect, Owner, Selector, Signal,
};
use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

/// The graph still reads, derives, runs effects and batches.
fn runtime_works() {
    let a = Signal::new(1);
    let doubled = Computed::new(move || a.get() * 2);
    let seen = Rc::new(Cell::new(0));
    let s = seen.clone();
    let _e = Effect::new(move || s.set(doubled.get()));
    batch(|| {
        a.set(2);
        a.set(3);
    });
    assert_eq!(seen.get(), 6);
    assert_eq!(untrack(|| doubled.get()), 6);
}

fn panics(f: impl FnOnce()) {
    let result = catch_unwind(AssertUnwindSafe(f));
    assert!(result.is_err(), "the closure was expected to panic");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn panic_in_a_computed_closure() {
    let boom = Signal::new(true);
    let c = Computed::new(move || {
        assert!(!boom.get(), "computed failed");
        1
    });
    panics(|| {
        c.get();
    });
    runtime_works();
    boom.set(false);
    assert_eq!(c.get(), 1, "the computed recovers");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn panic_in_an_effect_inside_a_flush() {
    let trigger = Signal::new(0);
    let ok_runs = Rc::new(Cell::new(0));
    let r = ok_runs.clone();
    let _bad = Effect::new(move || {
        assert!(trigger.get() != 1, "effect failed");
    });
    let _good = Effect::new(move || {
        trigger.get();
        r.set(r.get() + 1);
    });
    panics(|| trigger.set(1));
    runtime_works();
    // The failed effect stays subscribed and runs again on the next change.
    trigger.set(2);
    assert!(ok_runs.get() >= 2);
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn panic_in_an_effect_inside_a_batch() {
    let a = Signal::new(0);
    let _bad = Effect::new(move || assert!(a.get() < 1, "effect failed"));
    panics(|| batch(|| a.set(1)));
    runtime_works();
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn panic_in_a_cleanup_of_an_effect_rerun() {
    let a = Signal::new(0);
    let _e = Effect::new(move || {
        if a.get() == 0 {
            on_cleanup(|| panic!("cleanup failed"));
        }
    });
    panics(|| a.set(1));
    runtime_works();
    a.set(2);
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn panic_in_an_equality_closure() {
    let a = Signal::new(1.0_f32);
    panics(|| {
        a.set_with(2.0, |_, _| panic!("equality failed"));
    });
    runtime_works();
    let x = Signal::new(1);
    let c = Computed::new_with(move || x.get(), |_, _| panic!("equality failed"));
    c.get();
    x.set(2);
    panics(|| {
        c.get();
    });
    runtime_works();
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn panic_in_a_listener() {
    let a = Signal::new(0);
    let _sub = a.subscribe_disposable(|| panic!("listener failed"));
    panics(|| a.set(1));
    runtime_works();
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn panic_in_the_drop_of_a_value() {
    struct Bomb(bool);
    impl Drop for Bomb {
        fn drop(&mut self) {
            if self.0 && !std::thread::panicking() {
                panic!("drop failed");
            }
        }
    }
    let owner = Owner::new();
    owner.run(|| {
        let _ = Signal::new(Bomb(true));
    });
    let before = live_node_count();
    panics(move || drop(owner));
    assert!(live_node_count() < before, "the node was freed");
    runtime_works();
    let s = Signal::new(Bomb(true));
    panics(|| s.set(Bomb(false)));
    runtime_works();
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn panic_in_a_watch_callback_and_a_selector_source() {
    let a = Signal::new(0);
    let _w = watch(move || a.get(), |_, _| panic!("callback failed"));
    panics(|| a.set(1));
    runtime_works();
    let b = Signal::new(0);
    let selector = Selector::new(move || {
        assert!(b.get() != 1, "source failed");
        b.get()
    });
    panics(|| b.set(1));
    runtime_works();
    b.set(2);
    assert!(selector.is_selected(&2));
}

// --- Random graphs against a naive evaluator --------------------------------

/// splitmix64, seeded: every run checks the same graphs.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Node `i` of the reference: a signal, or `Sum(sources) + k` over earlier
/// nodes (a DAG).
#[derive(Clone)]
enum Spec {
    Signal,
    Sum(Vec<usize>, i64),
}

fn naive(specs: &[Spec], values: &[i64]) -> Vec<i64> {
    let mut out = vec![0_i64; specs.len()];
    let mut signal = 0;
    for (i, spec) in specs.iter().enumerate() {
        out[i] = match spec {
            Spec::Signal => {
                let v = values[signal];
                signal += 1;
                v
            }
            Spec::Sum(sources, k) => sources.iter().map(|s| out[*s]).sum::<i64>() + k,
        };
    }
    out
}

#[derive(Clone, Copy)]
enum Node {
    Signal(Signal<i64>),
    Computed(Computed<i64>),
}

impl Node {
    fn get(self) -> i64 {
        match self {
            Node::Signal(s) => s.get(),
            Node::Computed(c) => c.get(),
        }
    }
}

#[test]
fn random_graphs_match_a_naive_evaluator_and_effects_see_no_glitch() {
    for seed in 1..=40_u64 {
        let mut rng = Rng(seed);
        let owner = Owner::new();
        let count = 8 + rng.below(40);
        let mut specs = Vec::new();
        for i in 0..count {
            if i < 3 || rng.below(4) == 0 {
                specs.push(Spec::Signal);
            } else {
                let fan = 1 + rng.below(3);
                let sources = (0..fan).map(|_| rng.below(i)).collect();
                specs.push(Spec::Sum(sources, rng.below(5) as i64));
            }
        }
        let signal_count = specs.iter().filter(|s| matches!(s, Spec::Signal)).count();
        let values = Rc::new(RefCell::new(vec![0_i64; signal_count]));
        let glitches = Rc::new(Cell::new(0_u32));
        owner.run(|| {
            let mut nodes: Vec<Node> = Vec::new();
            for spec in &specs {
                let node = match spec {
                    Spec::Signal => Node::Signal(Signal::new(0)),
                    Spec::Sum(sources, k) => {
                        let inputs: Vec<Node> = sources.iter().map(|s| nodes[*s]).collect();
                        let k = *k;
                        let c =
                            Computed::new(move || inputs.iter().map(|n| n.get()).sum::<i64>() + k);
                        if rng.below(2) == 0 {
                            c.get(); // some read at creation, some lazily
                        }
                        Node::Computed(c)
                    }
                };
                nodes.push(node);
            }
            let signals: Vec<Signal<i64>> = nodes
                .iter()
                .filter_map(|n| match n {
                    Node::Signal(s) => Some(*s),
                    Node::Computed(_) => None,
                })
                .collect();
            // Effects over random pairs of nodes compare every value they
            // read with the reference computed from the signals right now.
            for _ in 0..(2 + rng.below(6)) {
                let picked: Vec<(usize, Node)> = (0..2)
                    .map(|_| {
                        let i = rng.below(nodes.len());
                        (i, nodes[i])
                    })
                    .collect();
                let specs = specs.clone();
                let signals = signals.clone();
                let glitches = glitches.clone();
                Effect::new(move || {
                    let read: Vec<(usize, i64)> =
                        picked.iter().map(|(i, n)| (*i, n.get())).collect();
                    let now: Vec<i64> = untrack(|| signals.iter().map(|s| s.get()).collect());
                    let reference = naive(&specs, &now);
                    for (i, v) in read {
                        if reference[i] != v {
                            glitches.set(glitches.get() + 1);
                        }
                    }
                });
            }
            for step in 0..60 {
                let writes = 1 + rng.below(3);
                let mut planned = Vec::new();
                for _ in 0..writes {
                    planned.push((rng.below(signals.len()), rng.below(10) as i64));
                }
                let apply = |(s, v): (usize, i64)| {
                    signals[s].set(v);
                    values.borrow_mut()[s] = v;
                };
                if step % 3 == 0 {
                    batch(|| planned.iter().copied().for_each(apply));
                } else {
                    planned.iter().copied().for_each(apply);
                }
                let reference = naive(&specs, &values.borrow());
                for (i, node) in nodes.iter().enumerate() {
                    assert_eq!(
                        node.get(),
                        reference[i],
                        "seed {seed}, step {step}, node {i}"
                    );
                }
            }
        });
        assert_eq!(
            glitches.get(),
            0,
            "seed {seed}: an effect saw old and new values"
        );
        drop(owner);
    }
}
