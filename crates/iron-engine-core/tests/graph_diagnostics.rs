//! Re-entrant access and deep nesting are diagnosed, never a panic;
//! checked accesses say why; custom equality for signals and computeds.
#![allow(clippy::unwrap_used, clippy::expect_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::graph::{
    stats, Computed, Effect, Owner, Signal, SignalError, MAX_COMPUTE_DEPTH,
};
use std::cell::Cell;
use std::rc::Rc;

#[test]
fn a_read_inside_the_own_update_is_counted_and_gives_the_default() {
    let before = stats().reentrant_accesses;
    let s = Signal::new(vec![1, 2]);
    let mut seen = None;
    let mut checked = None;
    s.update(|v| {
        seen = Some(s.with(|inner| inner.len()));
        checked = Some(s.read(|inner| inner.len()));
        v.push(3);
    });
    assert_eq!(seen, Some(0), "default, not a panic");
    assert_eq!(checked, Some(Err(SignalError::Busy)));
    assert_eq!(stats().reentrant_accesses, before + 2);
    assert_eq!(s.read(Vec::len), Ok(3), "the outer update went through");
}

#[test]
fn a_nested_update_is_skipped_and_reported() {
    let before = stats().reentrant_accesses;
    let s = Signal::new(1);
    let mut inner = None;
    s.update(|v| {
        inner = Some(s.write(|w| *w = 100));
        *v += 1;
    });
    assert_eq!(inner, Some(Err(SignalError::Busy)));
    assert_eq!(s.get(), 2);
    assert_eq!(stats().reentrant_accesses, before + 1);
    assert_eq!(s.write(|w| *w = 5), Ok(()));
    assert_eq!(s.get(), 5);
}

#[test]
fn checked_access_to_a_disposed_node_says_disposed() {
    let owner = Owner::new();
    let (s, c) = owner.run(|| {
        let s = Signal::new(1);
        (s, Computed::new(move || s.get() + 1))
    });
    assert_eq!(c.read(|v| *v), Ok(2));
    drop(owner);
    assert_eq!(s.read(|v| *v), Err(SignalError::Disposed));
    assert_eq!(s.write(|v| *v = 3), Err(SignalError::Disposed));
    assert_eq!(c.read(|v| *v), Err(SignalError::Disposed));
}

#[test]
fn a_computed_reading_itself_says_cycle() {
    let slot: Rc<Cell<Option<Computed<i32>>>> = Rc::default();
    let inner = slot.clone();
    let result = Rc::new(Cell::new(None));
    let r = result.clone();
    let c = Computed::new(move || {
        if let Some(me) = inner.get() {
            r.set(Some(me.read(|v| *v)));
        }
        1
    });
    slot.set(Some(c));
    assert_eq!(c.get(), 1);
    assert_eq!(result.get(), Some(Err(SignalError::Cycle)));
}

/// The probe: 3000 computeds never read, then the last one is read on
/// a 1 MB stack. Before, the process aborted with a stack overflow; now the
/// read is finished in passes and the value is exact.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn a_deep_first_read_finishes_in_passes_instead_of_overflowing_the_stack() {
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(|| {
            let before = stats().depth_cuts;
            let a = Signal::new(0_u64);
            let mut last = Computed::new(move || a.get());
            for _ in 0..3000 {
                let prev = last;
                last = Computed::new(move || prev.get() + 1);
            }
            assert_eq!(last.get(), 3000, "exact on the first read");
            assert!(stats().depth_cuts > before, "it took several passes");
            // Later changes propagate through the whole chain.
            a.set(5);
            assert_eq!(last.get(), 3005);
            // An effect over a deep chain sees the exact value too.
            let c = Signal::new(0_u64);
            let mut deep = Computed::new(move || c.get());
            for _ in 0..2000 {
                let prev = deep;
                deep = Computed::new(move || prev.get() + 1);
            }
            let seen = Rc::new(Cell::new(0_u64));
            let k = seen.clone();
            let _e = Effect::new(move || k.set(deep.get()));
            assert_eq!(seen.get(), 2000);
            c.set(1);
            assert_eq!(seen.get(), 2001);
            // Read from the bottom up, each level is shallow: exact values.
            let b = Signal::new(0_u64);
            let mut chain = Computed::new(move || b.get());
            chain.get();
            for _ in 0..(MAX_COMPUTE_DEPTH * 4) {
                let prev = chain;
                chain = Computed::new(move || prev.get() + 1);
                chain.get();
            }
            b.set(1);
            assert_eq!(chain.get(), (MAX_COMPUTE_DEPTH * 4) as u64 + 1);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn set_with_and_new_with_use_the_given_equality() {
    let bits = |a: &f32, b: &f32| a.to_bits() == b.to_bits();
    let x = Signal::new(f32::NAN);
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    let _e = Effect::new(move || {
        x.get();
        r.set(r.get() + 1);
    });
    assert!(!x.set_with(f32::NAN, bits));
    assert_eq!(runs.get(), 1, "NaN over NaN by bits: no re-run");
    assert!(x.set_with(1.0, bits));
    assert_eq!(runs.get(), 2);

    // A computed of NaN: `!=` would notify on every recompute.
    let product = Computed::new_with(move || x.get() * f32::NAN, bits);
    let seen = Rc::new(Cell::new(0));
    let k = seen.clone();
    let _e2 = Effect::new(move || {
        product.get();
        k.set(k.get() + 1);
    });
    x.set_with(2.0, bits);
    assert_eq!(seen.get(), 1, "NaN to NaN does not propagate");
}

#[test]
fn new_with_needs_no_partial_eq() {
    struct Report {
        lines: Vec<String>,
    }
    let n = Signal::new(2_usize);
    let report = Computed::new_with(
        move || Report {
            lines: (0..n.get()).map(|i| i.to_string()).collect(),
        },
        |a, b| a.lines.len() == b.lines.len(),
    );
    assert_eq!(report.try_with(|r| r.lines.len()), Some(2));
    n.set(3);
    assert_eq!(report.read(|r| r.lines.join(",")), Ok("0,1,2".to_owned()));
}
