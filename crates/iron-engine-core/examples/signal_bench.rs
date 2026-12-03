//! Micro-benchmark of the reactive `Signal`, per operation.
//!
//! Run with `cargo run --release -p iron-engine-core --example signal_bench`.
//! Prints nanoseconds per operation. The cases from `peek` to `set (1000
//! effects)` are the ones of an external `signals_rs` probe, so the two
//! can be compared on one machine.

use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::graph::{Computed, Effect, Scope};
use iron_engine_core::time::Instant;
use std::hint::black_box;

const N: u64 = 20_000_000;

fn report(name: &str, iterations: u64, start: Instant) {
    let ns = start.elapsed().as_nanos() as f64 / iterations as f64;
    println!("{name:<28} {ns:>8.2} ns/op");
}

fn main() {
    let s = Signal::new(1_u64);
    let c = Computed::new(move || s.get() + 1);
    black_box(c.get());

    let start = Instant::now();
    let mut acc = 0_u64;
    for _ in 0..N {
        acc = acc.wrapping_add(black_box(s).get_untracked());
    }
    black_box(acc);
    report("peek", N, start);

    let start = Instant::now();
    for _ in 0..N {
        acc = acc.wrapping_add(black_box(s).get());
    }
    black_box(acc);
    report("get (no observer)", N, start);

    let start = Instant::now();
    for _ in 0..N {
        acc = acc.wrapping_add(black_box(c).get());
    }
    black_box(acc);
    report("computed.get (cached)", N, start);

    let inside = Signal::new(1_u64);
    let took = std::rc::Rc::new(std::cell::Cell::new(0.0_f64));
    let out = took.clone();
    let _e = Effect::new(move || {
        let start = Instant::now();
        let mut acc = 0_u64;
        for _ in 0..N {
            acc = acc.wrapping_add(black_box(inside).get());
        }
        black_box(acc);
        out.set(start.elapsed().as_nanos() as f64 / N as f64);
    });
    println!("{:<28} {:>8.2} ns/op", "get (inside effect)", took.get());

    let w = Signal::new(0_u64);
    let start = Instant::now();
    for i in 0..N {
        w.set(i);
    }
    report("set (no subscribers)", N, start);

    let w1 = Signal::new(0_u64);
    let _e1 = Effect::new(move || {
        black_box(w1.get());
    });
    let start = Instant::now();
    for i in 0..N / 4 {
        w1.set(i);
    }
    report("set (1 effect)", N / 4, start);

    let (w3, x, y) = (Signal::new(0_u64), Signal::new(1_u64), Signal::new(2_u64));
    let _e3 = Effect::new(move || {
        black_box(w3.get() + x.get() + y.get());
    });
    let start = Instant::now();
    for i in 0..N / 4 {
        w3.set(i);
    }
    report("set (1 effect, 3 sources)", N / 4, start);

    // Writes that reach the effect through computeds (the check walk).
    let base = Signal::new(0_u64);
    let doubled = Computed::new(move || base.get() * 2);
    let _ec = Effect::new(move || {
        black_box(doubled.get());
    });
    let start = Instant::now();
    for i in 0..N / 4 {
        base.set(i);
    }
    report("set (effect via computed)", N / 4, start);

    let head = Signal::new(0_u64);
    let mut link = Computed::new(move || head.get() + 1);
    for _ in 1..10 {
        let prev = link;
        link = Computed::new(move || prev.get() + 1);
    }
    let tail = link;
    let _el = Effect::new(move || {
        black_box(tail.get());
    });
    let start = Instant::now();
    for i in 0..N / 20 {
        head.set(i);
    }
    report("set (chain of 10 computeds)", N / 20, start);

    let top = Signal::new(0_u64);
    let left = Computed::new(move || top.get() + 1);
    let right = Computed::new(move || top.get() * 2);
    let bottom = Computed::new(move || left.get() + right.get());
    let _ed = Effect::new(move || {
        black_box(bottom.get());
    });
    let start = Instant::now();
    for i in 0..N / 8 {
        top.set(i);
    }
    report("set (diamond)", N / 8, start);

    let wide = Signal::new(0_u64);
    let scope = Scope::new();
    scope.run(|| {
        for _ in 0..1000 {
            Effect::new(move || {
                black_box(wide.get());
            });
        }
    });
    let writes = 2000;
    let start = Instant::now();
    for i in 0..writes {
        wide.set(i);
    }
    report("set (1000 effects), per one", writes * 1000, start);
    drop(scope);

    let s = Signal::new(0_u64);
    let _sub = s.subscribe_disposable(|| {
        black_box(());
    });
    let start = Instant::now();
    for i in 0..N / 4 {
        s.set(i);
    }
    report("set (1 listener)", N / 4, start);

    let n = 1_000_000;
    let scope = Scope::new();
    let start = Instant::now();
    scope.run(|| {
        for i in 0..n {
            black_box(Signal::new(i));
        }
    });
    report("create signal", n, start);
    let start = Instant::now();
    drop(scope);
    report("dispose signal", n, start);
}
