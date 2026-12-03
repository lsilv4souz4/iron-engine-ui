//! the smallest program that uses the reactive graph (signal,
//! computed, effect, owner, batch), to measure what the graph adds to a wasm
//! binary. Measured by `tools/check-graph-size.sh`.
use iron_engine_core::core::graph::{batch, Computed, Effect, Owner, Signal};

fn main() {
    let owner = Owner::new();
    owner.run(|| {
        let a = Signal::new(1_u32);
        let doubled = Computed::new(move || a.get() * 2);
        Effect::new(move || {
            std::hint::black_box(doubled.get());
        });
        a.set(2);
        batch(|| a.set(3));
    });
}
