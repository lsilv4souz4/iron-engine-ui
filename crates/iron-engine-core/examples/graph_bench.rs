//! Micro-benchmark of the reactive graph (`core::graph`). Prints samples in the
//! `iron-bench --samples` format (`key<TAB>ms ms ...`), so two builds can be
//! compared with `cargo run --release -p iron-bench -- compare BEFORE AFTER`.
//!
//! `cargo run --release -p iron-engine-core --example graph_bench -- 15`
#![allow(clippy::disallowed_types)] // wall-clock timing of a benchmark (examples only)
use iron_engine_core::core::graph::{batch, Computed, Effect, Owner, Signal};
use std::time::Instant;

fn time(f: impl FnOnce()) -> f64 {
    let t = Instant::now();
    f();
    t.elapsed().as_secs_f64() * 1000.0
}

/// One signal read by 2000 computeds, each observed by one effect; 200 writes.
fn wide() -> f64 {
    let owner = Owner::new();
    owner.run(|| {
        let s = Signal::new(0_u64);
        for i in 0..2000_u64 {
            let c = Computed::new(move || s.get() + i);
            Effect::new(move || {
                std::hint::black_box(c.get());
            });
        }
        time(|| {
            for v in 1..=200 {
                s.set(v);
            }
        })
    })
}

/// Chain of 1000 computeds with an effect at the end; 500 writes.
fn deep() -> f64 {
    let owner = Owner::new();
    owner.run(|| {
        let s = Signal::new(0_u64);
        let mut last = Computed::new(move || s.get());
        for _ in 0..1000 {
            let prev = last;
            last = Computed::new(move || prev.get() + 1);
        }
        Effect::new(move || {
            std::hint::black_box(last.get());
        });
        time(|| {
            for v in 1..=500 {
                s.set(v);
            }
        })
    })
}

/// 5000 independent effects written in one batch, 50 times.
fn batched() -> f64 {
    let owner = Owner::new();
    owner.run(|| {
        let sigs: Vec<Signal<u64>> = (0..5000).map(|_| Signal::new(0)).collect();
        for s in &sigs {
            let s = *s;
            Effect::new(move || {
                std::hint::black_box(s.get());
            });
        }
        time(|| {
            for v in 1..=50 {
                batch(|| sigs.iter().for_each(|s| s.set(v)));
            }
        })
    })
}

/// Builds and drops 30k nodes (owner churn).
fn churn() -> f64 {
    time(|| {
        for _ in 0..20 {
            let owner = Owner::new();
            owner.run(|| {
                for _ in 0..500 {
                    let s = Signal::new(1_u32);
                    let c = Computed::new(move || s.get() * 2);
                    Effect::new(move || {
                        std::hint::black_box(c.get());
                    });
                }
            });
        }
    })
}

type Case = (&'static str, fn() -> f64);

fn main() {
    let rounds: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(15);
    let cases: [Case; 4] = [
        ("graph/wide", wide),
        ("graph/deep", deep),
        ("graph/batched", batched),
        ("graph/churn", churn),
    ];
    for (name, f) in cases {
        let samples: Vec<String> = (0..rounds).map(|_| format!("{:.4}", f())).collect();
        println!("{name}\t{}", samples.join(" "));
    }
}
