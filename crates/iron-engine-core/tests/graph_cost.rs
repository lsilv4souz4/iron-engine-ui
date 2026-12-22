//! What the reactive graph's common operations cost. Prints the numbers; run
//! with `cargo test --release -p iron-engine-core --test graph_cost --
//! --ignored --nocapture`.

use iron_engine_core::core::graph::{batch, Computed, Effect, Owner, Signal};
use iron_engine_core::time::Instant;
use std::hint::black_box;

/// Nanoseconds per call of `step`, the best of five runs of `rounds` calls.
fn cost(rounds: u64, mut step: impl FnMut(u64)) -> f64 {
    let mut best = f64::MAX;
    for _ in 0..5 {
        let started = Instant::now();
        for i in 0..rounds {
            step(black_box(i));
        }
        best = best.min(started.elapsed().as_secs_f64() * 1e9 / rounds as f64);
    }
    best
}

#[test]
#[ignore = "a measurement, not a check"]
fn the_common_operations_of_the_graph() {
    let owner = Owner::new();
    owner.run(|| {
        let signal = Signal::new(0_u64);
        let read = cost(5_000_000, |_| {
            black_box(signal.get_untracked());
        });
        let lone_write = cost(5_000_000, |i| signal.set(i));

        let source = Signal::new(0_u64);
        let double = Computed::new(move || source.get() * 2);
        let seen = Signal::new(0_u64);
        let _effect = Effect::new(move || seen.set(double.get()));
        let chain = cost(1_000_000, |i| source.set(i));

        let many: Vec<Signal<u64>> = (0..100).map(Signal::new).collect();
        let total = Computed::new({
            let many = many.clone();
            move || many.iter().map(Signal::get).sum::<u64>()
        });
        let fan_in = cost(100_000, |i| {
            batch(|| {
                for signal in &many {
                    signal.set(i);
                }
            });
            black_box(total.get());
        });

        let create = cost(200, |_| {
            let scope = Owner::new();
            scope.run(|| {
                for i in 0..1000 {
                    black_box(Signal::new(i));
                }
            });
        });
        println!("read (untracked):                       {read:8.2} ns");
        println!("write, no reader:                       {lone_write:8.2} ns");
        println!("write -> computed value -> effect:      {chain:8.2} ns");
        println!("100 writes in a batch + computed value: {fan_in:8.2} ns");
        println!("1000 signals created and freed:         {create:8.2} ns");
    });
}
